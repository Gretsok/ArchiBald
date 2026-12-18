use super::{
    backend::{Backend, FailureKind, Opened, Reviewed, Stores},
    *,
};
use archibald_core::{Change, Position, Resolutions, System, merge};
use archibald_store::{
    Commit, LoggedCommit, Pulse, Signature, Snapshot, Store, TransactionSnapshot,
};
use std::sync::Mutex;

/// Base simulée, partagée entre la session testée et un « autre poste ».
struct Shared {
    project: Project,
    number: i64,
    /// Pannes à servir, une par écriture.
    failures: Vec<Failure>,
    /// Panne de toutes les écritures tant qu'elle est présente.
    down: Option<Failure>,
    commits: usize,
    opened: usize,
}

#[derive(Clone)]
struct FakeDb(Arc<Mutex<Shared>>);

impl FakeDb {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Shared {
            project: Project::new("Boutique"),
            number: 1,
            failures: Vec::new(),
            down: None,
            commits: 0,
            opened: 0,
        })))
    }

    fn with<T>(&self, f: impl FnOnce(&mut Shared) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }

    fn revision(shared: &Shared) -> Revision {
        Revision {
            number: shared.number,
            updated_at_ms: shared.number * 1000,
        }
    }

    /// Un autre processus ajoute un système.
    fn write_elsewhere(&self, name: &str) {
        self.with(|s| {
            let system = System::new(Some(s.project.root()), name, Position::default());
            s.project.apply(&ChangeSet(vec![Change::created(system)]));
            s.number += 1;
        });
    }

    fn names(&self) -> Vec<String> {
        self.with(|s| names(&s.project))
    }

    fn session(&self) -> Session {
        let timing = Timing {
            poll: Duration::from_millis(15),
            busy_retry: Duration::from_millis(5),
            busy_patience: Duration::from_millis(200),
            failure_retry: Duration::from_secs(60),
        };
        let start = Start::Open(Location::Sqlite("x".into()));
        let mut opening = Opening::start(
            start,
            Arc::new(self.clone()),
            timing,
            Arc::new(|| {}),
            "Léa".into(),
        );
        loop {
            match opening.poll() {
                OpeningState::Ready(session) => return *session,
                OpeningState::Failed(failure) => panic!("{failure:?}"),
                OpeningState::Pending(o) => opening = o,
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Connector for FakeDb {
    fn open(&self, _: &Location) -> Result<Opened, Failure> {
        self.with(|s| s.opened += 1);
        let snapshot = self.clone().load()?;
        Ok((Box::new(self.clone()), snapshot))
    }
    fn create(&self, location: &Location, _: &Project) -> Result<Opened, Failure> {
        self.open(location)
    }
}

impl Backend for FakeDb {
    fn load(&mut self) -> Result<Snapshot, Failure> {
        Ok(self.with(|s| Snapshot {
            project: s.project.clone(),
            revision: FakeDb::revision(s),
        }))
    }
    fn pulse(&mut self) -> Result<Pulse, Failure> {
        Ok(self.with(|s| Pulse {
            revision: FakeDb::revision(s),
            transactions: 0,
        }))
    }
    fn transactions(&mut self) -> Result<Vec<Transaction>, Failure> {
        Ok(Vec::new())
    }
    fn history(&mut self, _: Option<i64>, _: usize) -> Result<Vec<LoggedCommit>, Failure> {
        Ok(Vec::new())
    }
    // Les transactions sont testées sur une vraie base, plus bas.
    fn begin(&mut self, _: &Signature) -> Result<TransactionSnapshot, Failure> {
        Err(failure(FailureKind::Other))
    }
    fn transaction(&mut self, _: TransactionId) -> Result<TransactionSnapshot, Failure> {
        Err(failure(FailureKind::Other))
    }
    fn commit_to(
        &mut self,
        _: Reviewed,
        _: &ChangeSet,
        _: &Signature,
    ) -> Result<Transaction, Failure> {
        Err(failure(FailureKind::Other))
    }
    fn discard(&mut self, _: TransactionId) -> Result<(), Failure> {
        Err(failure(FailureKind::Other))
    }
    fn apply(
        &mut self,
        _: Reviewed,
        _: Revision,
        _: &ChangeSet,
        _: &Signature,
    ) -> Result<Commit, Failure> {
        Err(failure(FailureKind::Other))
    }
    fn commit(
        &mut self,
        _: Option<Revision>,
        changes: &ChangeSet,
        _: &Signature,
    ) -> Result<Commit, Failure> {
        self.with(|s| {
            if let Some(failure) = &s.down {
                return Err(failure.clone());
            }
            if let Some(failure) = s.failures.pop() {
                return Err(failure);
            }
            let before = FakeDb::revision(s);
            s.project.apply(changes);
            s.number += 1;
            s.commits += 1;
            let after = FakeDb::revision(s);
            Ok(Commit { before, after })
        })
    }
}

fn names(project: &Project) -> Vec<String> {
    let mut v: Vec<_> = project
        .child_systems(project.root())
        .map(|s| s.name.clone())
        .collect();
    v.sort();
    v
}

fn failure(kind: FailureKind) -> Failure {
    Failure {
        kind,
        detail: "x".into(),
    }
}

fn add(session: &mut Session, name: &str) {
    let root = session.project().root();
    let system = System::new(Some(root), name, Position::default());
    session.execute(Command::Create(system.into())).unwrap();
}

/// Fait vivre la session jusqu'à `done`, comme le ferait l'interface image après image.
fn until(session: &mut Session, may_reload: bool, mut done: impl FnMut(&Session) -> bool) -> bool {
    let mut replaced = false;
    for _ in 0..2000 {
        replaced |= session.poll(may_reload).is_some();
        if done(session) {
            return replaced;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("timeout");
}

#[test]
fn every_change_is_written_in_order() {
    let db = FakeDb::new();
    let mut session = db.session();
    add(&mut session, "A");
    add(&mut session, "B");
    session.undo();
    assert!(session.settle(Duration::from_secs(2)));
    assert_eq!(db.names(), ["A"]);
    assert_eq!(db.with(|s| s.commits), 3);
    assert_eq!(session.status(), SyncStatus::Saved);
    assert_eq!(session.revision().number, 4);
}

#[test]
fn a_change_made_elsewhere_is_loaded_and_the_old_project_returned() {
    let db = FakeDb::new();
    let mut session = db.session();
    db.write_elsewhere("Ailleurs");
    let replaced = until(&mut session, true, |s| !names(s.project()).is_empty());
    assert!(replaced);
    assert_eq!(names(session.project()), ["Ailleurs"]);
    let diff = event(&mut session, |e| match e {
        Event::Changed(diff) => Some(diff),
        _ => None,
    });
    assert_eq!((diff.added.len(), diff.removed.len()), (1, 0));
    until(&mut session, true, Session::is_examined);
}

#[test]
fn nothing_is_reloaded_while_the_user_is_typing() {
    let db = FakeDb::new();
    let mut session = db.session();
    db.write_elsewhere("Ailleurs");
    until(&mut session, false, |s| s.stale);
    for _ in 0..30 {
        assert!(session.poll(false).is_none());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(names(session.project()).is_empty());
    until(&mut session, true, |s| !names(s.project()).is_empty());
}

#[test]
fn concurrent_changes_end_up_merged() {
    let db = FakeDb::new();
    let mut session = db.session();
    db.write_elsewhere("Ailleurs");
    add(&mut session, "Ici");
    until(&mut session, true, |s| names(s.project()).len() == 2);
    assert_eq!(names(session.project()), ["Ailleurs", "Ici"]);
    assert_eq!(db.names(), ["Ailleurs", "Ici"]);
}

#[test]
fn a_busy_database_is_retried_silently() {
    let db = FakeDb::new();
    db.with(|s| s.failures = vec![failure(FailureKind::Busy); 4]);
    let mut session = db.session();
    add(&mut session, "A");
    while session.pending() > 0 {
        session.poll(true);
        assert_ne!(session.status(), SyncStatus::Failed);
    }
    assert_eq!(db.names(), ["A"]);
}

#[test]
fn a_database_busy_for_too_long_is_reported() {
    let db = FakeDb::new();
    db.with(|s| s.down = Some(failure(FailureKind::Busy)));
    let mut session = db.session();
    add(&mut session, "A");
    until(&mut session, true, |s| s.status() == SyncStatus::Failed);
}

#[test]
fn failed_changes_stay_queued_in_order_until_retry() {
    let db = FakeDb::new();
    db.with(|s| s.down = Some(failure(FailureKind::Connection)));
    let mut session = db.session();
    add(&mut session, "A");
    until(&mut session, true, |s| s.status() == SyncStatus::Failed);
    add(&mut session, "B");
    db.write_elsewhere("Ailleurs");
    for _ in 0..30 {
        assert!(session.poll(true).is_none(), "local changes are not lost");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(session.pending(), 2);
    assert!(!session.settle(Duration::from_millis(20)));

    db.with(|s| s.down = None);
    session.retry();
    until(&mut session, true, |s| names(s.project()).len() == 3);
    assert_eq!(session.status(), SyncStatus::Saved);
    assert_eq!(db.names(), ["A", "Ailleurs", "B"]);
    assert_eq!(db.with(|s| s.opened), 2, "the connection is reopened");
}

#[test]
fn unwritten_changes_can_be_given_up() {
    let db = FakeDb::new();
    db.with(|s| s.down = Some(failure(FailureKind::Other)));
    let mut session = db.session();
    add(&mut session, "A");
    until(&mut session, true, |s| s.status() == SyncStatus::Failed);
    session.discard_unwritten();
    until(&mut session, true, |s| names(s.project()).is_empty());
    assert_eq!(session.pending(), 0);
}

#[test]
fn closing_the_session_still_writes_what_is_queued() {
    let db = FakeDb::new();
    let mut session = db.session();
    add(&mut session, "A");
    drop(session);
    for _ in 0..1000 {
        if db.names() == ["A"] {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("lost change");
}

// --- Transactions, sur une vraie base ---

struct Disk {
    dir: tempfile::TempDir,
}

impl Disk {
    fn new() -> Self {
        let disk = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        Store::create(&disk.location(), &Project::new("Boutique")).unwrap();
        disk
    }

    fn location(&self) -> Location {
        Location::Sqlite(self.dir.path().join("p.archibald"))
    }

    fn store(&self) -> Store {
        Store::open(&self.location()).unwrap().0
    }

    fn session(&self) -> Session {
        let timing = Timing {
            poll: Duration::from_millis(15),
            busy_retry: Duration::from_millis(5),
            ..Timing::default()
        };
        let start = Start::Open(self.location());
        let wake: Waker = Arc::new(|| {});
        let mut opening = Opening::start(start, Arc::new(Stores), timing, wake, "Léa".into());
        loop {
            match opening.poll() {
                OpeningState::Ready(session) => return *session,
                OpeningState::Failed(failure) => panic!("{failure:?}"),
                OpeningState::Pending(o) => opening = o,
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn begin(session: &mut Session, title: &str) -> TransactionId {
    session.begin(title.into());
    until(session, true, |s| s.transaction().is_some());
    session.transaction().unwrap().id
}

fn event<T>(session: &mut Session, pick: impl Fn(Event) -> Option<T>) -> T {
    for _ in 0..2000 {
        session.poll(true);
        for event in session.take_events() {
            if let Some(found) = pick(event) {
                return found;
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("no such event");
}

fn created(project: &Project, name: &str) -> ChangeSet {
    let system = System::new(Some(project.root()), name, Position::default());
    ChangeSet(vec![Change::created(system)])
}

#[test]
fn a_transaction_is_written_apart_then_applied() {
    let disk = Disk::new();
    let mut session = disk.session();
    let id = begin(&mut session, "Stock");
    add(&mut session, "A");
    add(&mut session, "B");
    session.undo();
    assert!(session.settle(Duration::from_secs(2)));
    assert!(names(&disk.store().load().unwrap().project).is_empty());

    session.ask_review(Some(id));
    let data = event(&mut session, |e| match e {
        Event::Review(data) => Some(data),
        _ => None,
    });
    let review = data.transaction.unwrap();
    assert_eq!(names(&review.project), ["A"]);
    let merged = merge(&data.main.project, &review.changes, &Resolutions::new()).unwrap();
    session.apply(Application {
        transaction: Some(Reviewed {
            id,
            commits: review.transaction.commits,
        }),
        expected: data.main.revision,
        merged,
        message: String::new(),
    });
    until(&mut session, true, |s| s.transaction().is_none());
    assert_eq!(names(session.project()), ["A"]);
    assert_eq!(names(&disk.store().load().unwrap().project), ["A"]);

    session.ask_history(None);
    let page = event(&mut session, |e| match e {
        Event::History(page) => Some(page),
        _ => None,
    });
    assert_eq!(page.commits[0].signature.author, "Léa");
    assert_eq!(page.commits[0].signature.message, "Stock");
}

#[test]
fn writing_to_a_transaction_changed_elsewhere_keeps_both_sides() {
    let disk = Disk::new();
    let mut session = disk.session();
    let id = begin(&mut session, "Stock");
    let mut other = disk.store();
    let snapshot = other.transaction(id).unwrap();
    let theirs = created(&snapshot.project, "Ailleurs");
    other
        .commit_to(id, 0, &theirs, &Signature::default())
        .unwrap();
    add(&mut session, "Ici");
    until(&mut session, true, |s| names(s.project()).len() == 2);
    assert!(session.failure().is_none());
    assert_eq!(names(&other.transaction(id).unwrap().project).len(), 2);
}

#[test]
fn work_continues_in_a_new_transaction_when_the_first_is_closed_elsewhere() {
    let disk = Disk::new();
    let mut session = disk.session();
    let id = begin(&mut session, "Stock");
    add(&mut session, "A");
    assert!(session.settle(Duration::from_secs(2)));
    disk.store().discard(id).unwrap();
    add(&mut session, "B");
    event(&mut session, |e| {
        matches!(e, Event::Continued).then_some(())
    });
    until(&mut session, true, |s| {
        s.transaction().is_some_and(|t| t.id != id)
    });
    assert_eq!(names(session.project()), ["A", "B"]);
    let open = session.transaction().unwrap();
    assert_eq!(open.signature.message, "Stock");
    assert!(names(&disk.store().load().unwrap().project).is_empty());
}

#[test]
fn a_transaction_closed_elsewhere_leads_back_to_the_main_version() {
    let disk = Disk::new();
    let mut session = disk.session();
    let id = begin(&mut session, "Stock");
    disk.store().discard(id).unwrap();
    let status = event(&mut session, |e| match e {
        Event::Closed(status) => Some(status),
        _ => None,
    });
    assert_eq!(status, TransactionStatus::Discarded);
    until(&mut session, true, |s| s.transaction().is_none());
}

#[test]
fn a_transaction_submitted_elsewhere_is_announced_once() {
    let disk = Disk::new();
    let mut session = disk.session();
    let mut other = disk.store();
    let by = Signature {
        author: "Claude".into(),
        by_ai: true,
        message: "Panier".into(),
    };
    let id = other.begin(&by).unwrap().transaction.id;
    other.submit(id).unwrap();
    let new = event(&mut session, |e| match e {
        Event::Submitted(new) => Some(new),
        _ => None,
    });
    assert_eq!(new[0].id, id);
    for _ in 0..30 {
        session.poll(true);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(session.transactions().len(), 1);
    assert!(session.take_events().is_empty());
}

#[test]
fn a_transaction_already_waiting_is_announced_on_opening() {
    let disk = Disk::new();
    let mut other = disk.store();
    let by = Signature {
        author: "Claude".into(),
        by_ai: true,
        message: "Panier".into(),
    };
    let id = other.begin(&by).unwrap().transaction.id;
    other.submit(id).unwrap();
    let mut session = disk.session();
    let new = event(&mut session, |e| match e {
        Event::Submitted(new) => Some(new),
        _ => None,
    });
    assert_eq!(new[0].id, id);
}

// --- Refus, courses et pertes ---

#[test]
fn a_write_refused_too_often_can_still_be_retried() {
    let db = FakeDb::new();
    db.with(|s| s.failures = vec![failure(FailureKind::Conflict); 5]);
    let mut session = db.session();
    add(&mut session, "A");
    until(&mut session, true, |s| s.status() == SyncStatus::Failed);
    session.retry();
    until(&mut session, true, |s| s.pending() == 0);
    assert_eq!(db.names(), ["A"]);
}

#[test]
fn a_change_that_cannot_be_kept_is_said_and_blocks_nothing() {
    let disk = Disk::new();
    let mut session = disk.session();
    add(&mut session, "A");
    assert!(session.settle(Duration::from_secs(2)));
    // Supprimé ailleurs, puis rempli ici avant que la session ne l'apprenne.
    let mut other = disk.store();
    let project = other.load().unwrap().project;
    let gone = project.systems().find(|s| s.name == "A").unwrap().clone();
    let delete = ChangeSet(vec![Change::deleted(gone)]);
    other.commit(&delete).unwrap();
    let mut systems = session.project().systems();
    let parent = systems.find(|s| s.name == "A").map(|s| s.id);
    drop(systems);
    let child = System::new(parent, "Enfant", Position::default());
    session.execute(Command::Create(child.into())).unwrap();
    add(&mut session, "B");
    event(&mut session, |e| matches!(e, Event::Dropped).then_some(()));
    until(&mut session, true, |s| names(s.project()) == ["B"]);
    assert_eq!(session.status(), SyncStatus::Saved);
    assert_eq!(names(&disk.store().load().unwrap().project), ["B"]);
}

#[test]
fn an_ordinary_reading_does_not_end_a_move() {
    let disk = Disk::new();
    let mut session = disk.session();
    let mut other = disk.store();
    let changes = created(&other.load().unwrap().project, "Ailleurs");
    other.commit(&changes).unwrap();
    until(&mut session, false, |s| s.stale);
    session.poll(true);
    assert!(session.loading);
    session.begin("Stock".into());
    until(&mut session, true, |s| !s.is_moving());
    assert!(session.transaction().is_some());
}

#[test]
fn a_move_finished_during_a_gesture_waits_for_its_end() {
    let disk = Disk::new();
    let mut session = disk.session();
    session.begin("Stock".into());
    for _ in 0..200 {
        session.poll(false);
        assert!(session.is_moving(), "the old version is still shown");
        std::thread::sleep(Duration::from_millis(1));
    }
    until(&mut session, true, |s| !s.is_moving());
    assert!(session.transaction().is_some());
}

#[test]
fn a_refused_reading_does_not_end_a_move() {
    let db = FakeDb::new();
    let mut session = db.session();
    session.ask_review(Some(TransactionId(Default::default())));
    session.switch(None);
    let asked = event(&mut session, |e| match e {
        Event::Refused(asked, _) => Some(asked),
        _ => None,
    });
    assert_eq!(asked, Asked::Review);
}

#[test]
fn giving_up_unwritten_changes_is_not_announced_as_coming_from_elsewhere() {
    let db = FakeDb::new();
    db.with(|s| s.down = Some(failure(FailureKind::Other)));
    let mut session = db.session();
    add(&mut session, "A");
    until(&mut session, true, |s| s.status() == SyncStatus::Failed);
    session.discard_unwritten();
    for _ in 0..1000 {
        if let Some(reloaded) = session.poll(true) {
            assert!(reloaded.moved);
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("not reloaded");
}

#[test]
fn a_project_file_removed_during_use_is_not_silently_written() {
    let disk = Disk::new();
    let mut session = disk.session();
    let Location::Sqlite(path) = disk.location() else {
        unreachable!()
    };
    // Windows refuse de retirer un fichier ouvert : rien à craindre alors.
    if std::fs::rename(&path, path.with_extension("bak")).is_err() {
        return;
    }
    add(&mut session, "A");
    until(&mut session, true, |s| s.status() == SyncStatus::Failed);
    std::fs::rename(path.with_extension("bak"), &path).unwrap();
    session.retry();
    until(&mut session, true, |s| s.pending() == 0);
    assert_eq!(names(&disk.store().load().unwrap().project), ["A"]);
}

#[test]
fn an_export_written_before_a_change_is_not_shown() {
    use analysis::Format;
    let db = FakeDb::new();
    let mut session = db.session();
    let spec = ExportSpec {
        scope: session.project().root(),
        format: Format::Markdown,
        lang: archibald_i18n::Lang::Fr,
    };
    session.ask_export(spec);
    add(&mut session, "Nouveau");
    // Le contrôle suit l'export dans le même fil : une fois là, l'export ancien est arrivé aussi.
    until(&mut session, false, Session::is_examined);
    assert_eq!(session.exported(spec), None);

    session.ask_export(spec);
    until(&mut session, false, |s| s.exported(spec).is_some());
    assert!(session.exported(spec).unwrap().contains("Nouveau"));
    let english = ExportSpec {
        lang: archibald_i18n::Lang::En,
        ..spec
    };
    assert_eq!(session.exported(english), None, "another language");
}
