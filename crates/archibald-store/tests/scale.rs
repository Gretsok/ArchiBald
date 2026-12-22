//! Durées sur un gros projet et un long historique. À lancer à la main, en `--release` :
//! `cargo test --release -p archibald-store --test scale -- --ignored --nocapture`.

use archibald_core::*;
use archibald_store::{Location, Signature, Store};
use std::time::{Duration, Instant};

fn timed<T>(what: &str, limit_ms: u64, run: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = run();
    let elapsed = start.elapsed();
    eprintln!("{what} : {elapsed:?}");
    assert!(elapsed < Duration::from_millis(limit_ms), "{what}");
    out
}

/// 500 systèmes de 5 classes de 4 attributs : 13 000 entités.
fn big() -> (Project, SystemId) {
    let mut project = Project::new("Gros");
    let mut created = Vec::new();
    let mut system = project.root();
    for s in 0..500 {
        let parent = if s % 10 == 0 { project.root() } else { system };
        let new = System::new(Some(parent), format!("S{s}"), Position::default());
        system = new.id;
        created.push(Change::created(new));
        for c in 0..5 {
            let class = Class::new(system, format!("C{c}"), Position::default());
            for a in 0..4 {
                created.push(Change::created(Attribute {
                    id: AttributeId::new(),
                    class: class.id,
                    name: format!("a{a}"),
                    description: "Une description de longueur ordinaire".into(),
                    spec: TypeSpec::default(),
                    order: a,
                    comment: String::new(),
                }));
            }
            created.push(Change::created(class));
        }
    }
    project.apply(&ChangeSet(created));
    (project, system)
}

#[test]
#[ignore = "mesure, en release"]
fn long_history_and_big_project_stay_fast() {
    let dir = tempfile::tempdir().unwrap();
    let location = Location::Sqlite(dir.path().join("p.archibald"));
    let (project, id) = big();
    let mut store = timed("créer", 5_000, || Store::create(&location, &project))
        .unwrap()
        .0;
    let mut ws = Workspace::new(project);
    let mut step = |store: &mut Store, n: usize| {
        let to = Position::new((n % 1_000) as f32, n as f32);
        let moves = Command::MoveNodes(vec![(NodeId::System(id), to)]);
        store.commit_to_main(&ws.execute(moves).unwrap()).unwrap();
    };
    timed("10 premiers commits", 2_000, || {
        (1..=10).for_each(|n| step(&mut store, n));
    });
    timed("9 980 commits", 600_000, || {
        (11..=9_990).for_each(|n| step(&mut store, n));
    });
    timed("10 derniers commits", 2_000, || {
        (9_991..=10_000).for_each(|n| step(&mut store, n));
    });
    timed("sonder", 20, || store.read_change_counters().unwrap());
    timed("une page d'historique", 100, || {
        store.history(None, 50).unwrap()
    });
    timed("une page ancienne", 100, || {
        store.history(Some(100), 50).unwrap()
    });
    timed("ouvrir", 2_000, || Store::open(&location).unwrap());
    let by = Signature::default();
    let t = timed("commencer une transaction", 2_000, || {
        store.begin_transaction(&by).unwrap()
    });
    let t = t.transaction.id;
    timed("relire la transaction", 2_000, || {
        store.read_transaction(t).unwrap()
    });

    // Supprimer la moitié du projet, fusionner, annuler.
    let main = store.read_project().unwrap();
    let mut ws = Workspace::new(main.project.clone());
    let doomed = main.project.child_systems(main.project.root());
    let doomed = doomed.take(25).map(|s| EntityId::System(s.id)).collect();
    let deletion = ws.execute(Command::Delete(doomed)).unwrap();
    let none = Resolutions::new();
    let merged = timed("fusionner une grosse suppression", 5_000, || {
        merge(&main.project, &deletion, &none).unwrap()
    });
    timed("l'écrire", 5_000, || {
        store.commit_at_revision(main.revision, &merged).unwrap()
    });
    let now = store.read_project().unwrap();
    let back = timed("l'annuler", 5_000, || {
        merge(&now.project, &merged.inverse(), &none).unwrap()
    });
    store.commit_at_revision(now.revision, &back).unwrap();
    assert_eq!(store.read_project().unwrap().project, main.project);
}
