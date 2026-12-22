//! Plusieurs vrais processus écrivent le même fichier SQLite, certains tués en pleine écriture.
//! Le binaire de test se relance lui-même, une fois par processus, sur le test `worker`.

#[allow(dead_code)]
#[path = "../../archibald-core/tests/core/generator.rs"]
mod generator;

use archibald_core::*;
use archibald_store::{Location, Signature, Store, StoreError};
use generator::{Ids, Step, check_integrity, resolve};
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

const VARIABLE: &str = "ARCHIBALD_ENDURANCE";

/// Générateur déterministe, pour rejouer un échec.
struct Random(u64);

impl Random {
    fn next(&mut self, max: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = self.0.wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % max
    }

    /// Plus de créations que de suppressions, sinon le projet reste minuscule.
    fn step(&mut self) -> Step {
        let kind = match self.next(22) as u8 {
            18 if self.next(4) > 0 => 0,
            kind => kind,
        };
        let (a, b, c) = (self.next(64), self.next(64), self.next(64));
        Step { kind, a, b, c }
    }
}

struct Worker {
    store: Store,
    by: Signature,
    random: Random,
    ids: Ids,
    /// Révisions que la base a confirmées à ce processus.
    confirmed: std::fs::File,
}

impl Worker {
    fn change(&mut self, ws: &mut Workspace, count: usize) -> ChangeSet {
        let mut log = ChangeSet::default();
        for _ in 0..count {
            let command = resolve(&self.random.step(), ws.project(), &mut self.ids);
            if let Some(Ok(changes)) = command.map(|c| ws.execute(c)) {
                log.0.extend(changes.0);
            }
        }
        log
    }

    fn confirm(&mut self, revision: i64) {
        writeln!(self.confirmed, "{revision}").unwrap();
    }

    /// Comme l'application : écrit à l'aveugle, ne se recharge que de temps en temps.
    fn main_version(&mut self, size: usize) {
        let mut ws = Workspace::new(self.store.read_project().unwrap().project);
        for _ in 0..5 {
            let changes = self.change(&mut ws, size);
            match self.store.commit_signed(None, &changes, &self.by) {
                Ok(c) if c.before != c.after => self.confirm(c.after.number),
                Ok(_) => {}
                Err(StoreError::Conflict(_)) => return,
                Err(e) => panic!("{e}"),
            }
        }
    }

    /// Comme l'IA puis l'utilisateur : une transaction, relue puis appliquée.
    fn transaction(&mut self) {
        let snapshot = self.store.begin_transaction(&self.by).unwrap();
        let id = snapshot.transaction.id;
        let mut ws = Workspace::new(snapshot.project);
        let mut count = 0;
        for _ in 0..3 {
            let changes = self.change(&mut ws, 3);
            let transaction = self
                .store
                .commit_to_transaction(id, count, &changes, &self.by);
            count = transaction.unwrap().commits;
        }
        if self.random.next(4) == 0 {
            self.store.discard_transaction(id).unwrap();
            return;
        }
        loop {
            let main = self.store.read_project().unwrap();
            let changes = self.store.read_transaction(id).unwrap().changes;
            let mut keep = Resolutions::new();
            let merged = loop {
                match merge(&main.project, &changes, &keep) {
                    Ok(merged) => break merged,
                    Err(conflicts) => {
                        keep.extend(conflicts.iter().map(|c| (c.entity, Resolution::KeepTarget)))
                    }
                }
            };
            let applied = self
                .store
                .apply_transaction(id, count, main.revision, &merged, &self.by);
            match applied {
                Ok(c) if c.before != c.after => return self.confirm(c.after.number),
                Ok(_) => return,
                Err(StoreError::Stale { .. }) => {}
                Err(e) => panic!("{e}"),
            }
        }
    }
}

/// Corps d'un processus ; sans effet si on ne l'a pas lancé exprès.
#[test]
#[ignore = "lancé par les tests d'endurance"]
fn worker() {
    let Ok(orders) = std::env::var(VARIABLE) else {
        return;
    };
    let orders: Vec<_> = orders.split('|').collect();
    let [path, log, role, seed, millis] = orders[..] else {
        panic!("{orders:?}");
    };
    let seed: u64 = seed.parse().unwrap();
    let end = Instant::now() + Duration::from_millis(millis.parse().unwrap());
    let open = || Store::open(&Location::Sqlite(path.into())).unwrap().0;
    let mut worker = Worker {
        store: open(),
        by: Signature {
            author: format!("{role} {seed}"),
            by_ai: false,
            message: String::new(),
        },
        random: Random(seed),
        ids: Ids(u128::from(seed) << 64),
        confirmed: std::fs::File::create(log).unwrap(),
    };
    while Instant::now() < end {
        match role {
            "transaction" => worker.transaction(),
            "victime" => worker.main_version(60),
            _ => worker.main_version(1),
        }
        // Ouvrir et fermer fait aussi travailler la reprise du journal.
        if worker.random.next(10) == 0 {
            worker.store = open();
        }
    }
}

fn launch(dir: &Path, role: &str, seed: u64, time: Duration) -> Child {
    let path = dir.join("p.archibald");
    let log = dir.join(format!("{seed}.log"));
    let orders = format!(
        "{}|{}|{role}|{seed}|{}",
        path.display(),
        log.display(),
        time.as_millis()
    );
    Process::new(std::env::current_exe().unwrap())
        .args(["worker", "--exact", "--ignored", "--nocapture"])
        .env(VARIABLE, orders)
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

fn endure(time: Duration) {
    let dir = tempfile::tempdir().unwrap();
    let location = Location::Sqlite(dir.path().join("p.archibald"));
    let start = Project::new("Projet");
    drop(Store::create(&location, &start).unwrap());

    let end = Instant::now() + time;
    let roles = ["direct", "direct", "transaction", "transaction"];
    let mut roster: Vec<_> = (1..).zip(roles).collect();
    let mut steady: Vec<_> = roster
        .iter()
        .map(|(seed, role)| launch(dir.path(), role, *seed, time))
        .collect();
    let mut seed = 100;
    let mut killed = 0;
    while Instant::now() < end {
        let mut victim = launch(dir.path(), "victime", seed, time * 10);
        std::thread::sleep(Duration::from_millis(250 + seed * 37 % 300));
        victim.kill().unwrap();
        victim.wait().unwrap();
        roster.push((seed, "victime"));
        seed += 1;
        killed += 1;
    }
    for child in &mut steady {
        assert!(child.wait().unwrap().success());
    }

    let (mut store, snapshot) = Store::open(&location).unwrap();
    check_integrity(&snapshot.project);
    let mut history = store.history(None, usize::MAX).unwrap();
    history.reverse();
    assert_eq!(history.len() as i64, snapshot.revision.number);
    let mut replayed = start;
    for (commit, number) in history.iter().zip(1..) {
        assert_eq!(commit.revision, Some(number));
        for change in &commit.changes.0 {
            assert_eq!(replayed.entity(change.entity_id().unwrap()), change.before);
            replayed.apply(&ChangeSet(vec![change.clone()]));
        }
    }
    assert_eq!(replayed, snapshot.project);

    // Tout ce qui a été confirmé est là, même à un processus tué juste après.
    let mut confirmed = 0;
    for (seed, role) in &roster {
        let log = std::fs::read_to_string(dir.path().join(format!("{seed}.log")));
        for line in log.unwrap_or_default().split_inclusive('\n') {
            let Some(number) = line.strip_suffix('\n') else {
                continue;
            };
            let commit = &history[number.parse::<usize>().unwrap() - 1];
            assert_eq!(commit.signature.author, format!("{role} {seed}"));
            confirmed += 1;
        }
    }
    for transaction in store.list_transactions(true).unwrap() {
        let content = store.read_transaction(transaction.id).unwrap();
        check_integrity(&content.project);
    }
    let raw = rusqlite::Connection::open(dir.path().join("p.archibald")).unwrap();
    let sane: String = raw
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sane, "ok");
    let mut dangling = raw.prepare("PRAGMA foreign_key_check").unwrap();
    assert!(!dangling.exists([]).unwrap());
    eprintln!(
        "{} révisions, {confirmed} confirmées, {killed} processus tués, {} entités",
        history.len(),
        snapshot.project.entities().len()
    );
    assert!(confirmed > 0 && killed > 0);
}

#[test]
fn processes_share_a_file_and_survive_kills() {
    endure(Duration::from_secs(3));
}

#[test]
#[ignore = "une minute"]
fn processes_share_a_file_for_long() {
    endure(Duration::from_secs(60));
}
