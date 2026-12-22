//! Commandes aléatoires de bout en bout : `Workspace` → `Store` → relecture, transactions fusionnées
//! et annulations. Après chaque scénario, la base est saine, le projet respecte ses règles et
//! l'historique rejoué depuis le début redonne exactement le projet.

#[path = "../../archibald-core/tests/core/generator.rs"]
mod generator;

use archibald_core::*;
use archibald_store::{Location, Signature, Store, StoreError};
use generator::{Ids, Step, check_integrity, resolve, step};
use proptest::prelude::*;

struct Bench {
    dir: tempfile::TempDir,
    start: Project,
}

impl Bench {
    fn new() -> (Self, Store) {
        let dir = tempfile::tempdir().unwrap();
        let start = Project::new("Projet");
        let bench = Self { dir, start };
        let store = Store::create(&bench.location(), &bench.start).unwrap().0;
        (bench, store)
    }

    fn location(&self) -> Location {
        Location::Sqlite(self.dir.path().join("p.archibald"))
    }

    /// Contrôles de fin ; rend le projet relu par une connexion neuve.
    fn check(&self) -> Project {
        let (mut store, snapshot) = Store::open(&self.location()).unwrap();
        check_integrity(&snapshot.project);
        let history = store.history(None, usize::MAX).unwrap();
        assert_eq!(history.len() as i64, snapshot.revision.number);
        let mut replayed = self.start.clone();
        for commit in history.iter().rev() {
            for change in &commit.changes.0 {
                let id = change.entity_id().unwrap();
                assert_eq!(replayed.entity(id), change.before);
                replayed.apply(&ChangeSet(vec![change.clone()]));
            }
        }
        assert_eq!(replayed, snapshot.project);
        let raw = rusqlite::Connection::open(self.dir.path().join("p.archibald")).unwrap();
        let sane: String = raw
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sane, "ok");
        let mut dangling = raw.prepare("PRAGMA foreign_key_check").unwrap();
        assert!(!dangling.exists([]).unwrap());
        snapshot.project
    }
}

/// Résout les conflits selon `choices`, puis toujours en gardant la cible.
fn settle(target: &Project, changes: &ChangeSet, choices: &[bool]) -> ChangeSet {
    let mut choices = choices.iter().copied();
    let mut resolutions = Resolutions::new();
    loop {
        match merge(target, changes, &resolutions) {
            Ok(merged) => return merged,
            Err(conflicts) => {
                for c in conflicts {
                    let take = !matches!(c.kind, ConflictKind::Invalid(_))
                        && choices.next().unwrap_or(false);
                    let choice = match take {
                        true => Resolution::TakeIncoming,
                        false => Resolution::KeepTarget,
                    };
                    resolutions.insert(c.entity, choice);
                }
            }
        }
    }
}

fn run(ws: &mut Workspace, step: &Step, ids: &mut Ids) -> Option<ChangeSet> {
    let command = resolve(step, ws.project(), ids)?;
    ws.execute(command).ok().filter(|c| !c.is_empty())
}

fn steps(max: usize) -> impl Strategy<Value = Vec<Step>> {
    prop::collection::vec(step(), 1..max)
}

/// Chaque cas crée une vraie base. `PROPTEST_CASES=500` pour chercher plus longtemps.
fn cases() -> u32 {
    let wanted = std::env::var("PROPTEST_CASES").ok();
    wanted.and_then(|n| n.parse().ok()).unwrap_or(12)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), failure_persistence: None, ..Default::default() })]

    /// `kinds` : annuler, rétablir, lot de cinq, ou commande seule.
    #[test]
    fn commands_survive_the_database(
        steps in steps(150),
        kinds in prop::collection::vec(0u8..10, 150),
        expecting in any::<bool>(),
    ) {
        let (bench, mut store) = Bench::new();
        let mut ws = Workspace::new(bench.start.clone());
        let mut ids = Ids(100);
        let mut revision = store.read_revision().unwrap();
        for (i, step) in steps.iter().enumerate() {
            let changes = match kinds[i] {
                0 => ws.undo(),
                1 => ws.redo(),
                2 => {
                    let project = ws.project();
                    let batch = steps[i..].iter().take(5);
                    let batch = batch.filter_map(|s| resolve(s, project, &mut ids)).collect();
                    ws.execute(Command::Batch(batch)).ok()
                }
                _ => run(&mut ws, step, &mut ids),
            };
            let changes = changes.unwrap_or_default();
            let expected = expecting.then_some(revision);
            revision = store.commit_signed(expected, &changes, &Signature::default()).unwrap().after;
            if i % 10 == 0 {
                prop_assert_eq!(&store.read_project().unwrap().project, ws.project());
            }
        }
        prop_assert_eq!(&bench.check(), ws.project());
    }

    /// Deux postes jamais rechargés écrivent à l'aveugle, comme l'application entre deux
    /// relectures.
    #[test]
    fn stale_writers_leave_a_sound_project(
        common in steps(40),
        steps in prop::collection::vec((any::<bool>(), step()), 1..40),
    ) {
        let (bench, mut first) = Bench::new();
        let mut ids = Ids(100);
        let mut ws = Workspace::new(bench.start.clone());
        for step in &common {
            if let Some(changes) = run(&mut ws, step, &mut ids) {
                first.commit_to_main(&changes).unwrap();
            }
        }
        let mut second = Store::open(&bench.location()).unwrap().0;
        let mut other = ws.clone();
        for (mine, step) in &steps {
            let (store, ws) = match mine {
                true => (&mut first, &mut ws),
                false => (&mut second, &mut other),
            };
            if let Some(changes) = run(ws, step, &mut ids) {
                match store.commit_to_main(&changes) {
                    Ok(_) => {}
                    // Refusé : le poste se recharge.
                    Err(StoreError::Conflict(_)) => ws.replace_project(store.read_project().unwrap().project),
                    Err(e) => panic!("{e}"),
                }
            }
        }
        bench.check();
    }

    /// Trois transactions parties de versions différentes, appliquées avec des réponses quelconques,
    /// puis annulation de commits quelconques.
    #[test]
    fn transactions_and_reverts_survive_the_database(
        rounds in prop::collection::vec((steps(15), steps(15)), 1..4),
        choices in prop::collection::vec(any::<bool>(), 8),
        reverts in prop::collection::vec(any::<prop::sample::Index>(), 1..6),
    ) {
        let (bench, mut store) = Bench::new();
        let mut ids = Ids(100);
        let by = Signature::default();
        let mut opened = Vec::new();
        for (main, transaction) in &rounds {
            let mut ws = Workspace::new(store.read_project().unwrap().project);
            for step in main {
                if let Some(changes) = run(&mut ws, step, &mut ids) {
                    store.commit_to_main(&changes).unwrap();
                }
            }
            let snapshot = store.begin_transaction(&by).unwrap();
            let id = snapshot.transaction.id;
            let mut ws = Workspace::new(snapshot.project);
            let mut count = 0;
            for step in transaction {
                if let Some(changes) = run(&mut ws, step, &mut ids) {
                    count = store.commit_to_transaction(id, count, &changes, &by).unwrap().commits;
                }
            }
            prop_assert_eq!(&store.read_transaction(id).unwrap().project, ws.project());
            opened.push((id, count));
        }
        for (id, count) in opened {
            let main = store.read_project().unwrap();
            let changes = store.read_transaction(id).unwrap().changes;
            let merged = settle(&main.project, &changes, &choices);
            store.apply_transaction(id, count, main.revision, &merged, &by).unwrap();
            let mut expected = main.project;
            expected.apply(&merged);
            prop_assert_eq!(&store.read_project().unwrap().project, &expected);
        }
        for index in reverts {
            let main = store.read_project().unwrap();
            let history = store.history(None, usize::MAX).unwrap();
            if history.is_empty() {
                continue;
            }
            let inverse = index.get(&history).changes.inverse();
            let merged = settle(&main.project, &inverse, &choices);
            store.commit_signed(Some(main.revision), &merged, &by).unwrap();
            let mut expected = main.project;
            expected.apply(&merged);
            prop_assert_eq!(&store.read_project().unwrap().project, &expected);
        }
        bench.check();
    }
}
