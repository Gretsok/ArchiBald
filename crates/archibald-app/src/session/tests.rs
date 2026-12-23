use super::{
    backend::{Backend, FailureKind, Opened, ReviewedTransaction, StoreConnector},
    *,
};
use archibald_core::{Change, Position, Resolutions, System, merge};
use archibald_store::{
    ChangeCounters, LoggedCommit, OpenMark, OpenProjects, ProjectAtRevision, RevisionChange,
    Signature, Store, TransactionSnapshot,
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
    /// Panne de chaque relevé (`pulse`) tant qu'elle est présente.
    pulse_down: Option<Failure>,
    /// Panne de chaque lecture complète tant qu'elle est présente.
    load_down: Option<Failure>,
    /// Ouvertures en lecture seule, et mises à jour demandées (avec la copie éventuelle).
    read_only_opened: usize,
    upgraded: Vec<Option<std::path::PathBuf>>,
    /// Une base d'équipe, ses paramètres, et les droits de qui l'ouvre.
    shared: bool,
    info: archibald_store::ProjectInfo,
    maintainer: bool,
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
            pulse_down: None,
            load_down: None,
            read_only_opened: 0,
            upgraded: Vec::new(),
            shared: false,
            info: archibald_store::ProjectInfo {
                format: archibald_store::FORMAT,
                pin: None,
                pin_offered: false,
            },
            maintainer: true,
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
        self.session_from(OpenRequest::Open(Location::Sqlite("x".into())))
    }

    fn session_from(&self, start: OpenRequest) -> Session {
        let timing = StoreTiming {
            poll: Duration::from_millis(15),
            busy_retry: Duration::from_millis(5),
            busy_patience: Duration::from_millis(200),
            failure_retry: Duration::from_secs(60),
        };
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
        let snapshot = self.clone().read_project()?;
        Ok((Box::new(self.clone()), snapshot))
    }
    fn create(&self, location: &Location, _: &Project) -> Result<Opened, Failure> {
        self.open(location)
    }
    fn open_read_only(&self, location: &Location) -> Result<Opened, Failure> {
        self.with(|s| s.read_only_opened += 1);
        self.open(location)
    }
    fn upgrade(
        &self,
        location: &Location,
        backup: Option<&std::path::Path>,
    ) -> Result<Opened, Failure> {
        self.with(|s| s.upgraded.push(backup.map(std::path::Path::to_path_buf)));
        self.open(location)
    }
}

impl Backend for FakeDb {
    fn is_shared(&self) -> bool {
        self.with(|s| s.shared)
    }
    fn read_info(&mut self) -> Result<archibald_store::ProjectInfo, Failure> {
        Ok(self.with(|s| s.info.clone()))
    }
    fn is_maintainer(&mut self) -> Result<bool, Failure> {
        Ok(self.with(|s| s.maintainer))
    }
    fn answer_pin(&mut self, pin: Option<archibald_store::PinnedVersion>) -> Result<(), Failure> {
        self.with(|s| {
            s.info.pin = pin;
            s.info.pin_offered = true;
        });
        Ok(())
    }
    fn read_project(&mut self) -> Result<ProjectAtRevision, Failure> {
        if let Some(failure) = self.with(|s| s.load_down.clone()) {
            return Err(failure);
        }
        Ok(self.with(|s| ProjectAtRevision {
            project: s.project.clone(),
            revision: FakeDb::revision(s),
        }))
    }
    fn read_change_counters(&mut self) -> Result<ChangeCounters, Failure> {
        self.with(|s| match &s.pulse_down {
            Some(failure) => Err(failure.clone()),
            None => Ok(ChangeCounters {
                revision: FakeDb::revision(s),
                transactions: 0,
            }),
        })
    }
    fn list_transactions(&mut self) -> Result<Vec<Transaction>, Failure> {
        Ok(Vec::new())
    }
    fn history(&mut self, _: Option<i64>, _: usize) -> Result<Vec<LoggedCommit>, Failure> {
        Ok(Vec::new())
    }
    // Les transactions sont testées sur une vraie base, plus bas.
    fn begin_transaction(&mut self, _: &Signature) -> Result<TransactionSnapshot, Failure> {
        Err(failure(FailureKind::Other))
    }
    fn read_transaction(&mut self, _: TransactionId) -> Result<TransactionSnapshot, Failure> {
        Err(failure(FailureKind::Other))
    }
    fn commit_to_transaction(
        &mut self,
        _: ReviewedTransaction,
        _: &ChangeSet,
        _: &Signature,
    ) -> Result<Transaction, Failure> {
        Err(failure(FailureKind::Other))
    }
    fn discard_transaction(&mut self, _: TransactionId) -> Result<(), Failure> {
        Err(failure(FailureKind::Other))
    }
    fn apply_transaction(
        &mut self,
        _: ReviewedTransaction,
        _: Revision,
        _: &ChangeSet,
        _: &Signature,
    ) -> Result<RevisionChange, Failure> {
        Err(failure(FailureKind::Other))
    }
    fn commit_to_main(
        &mut self,
        _: Option<Revision>,
        changes: &ChangeSet,
        _: &Signature,
    ) -> Result<RevisionChange, Failure> {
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
            Ok(RevisionChange { before, after })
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

// --- Versions de l'application ---

/// Une version plus récente a mis le projet à jour pendant qu'il était ouvert ici : il passe en
/// lecture seule, sans rien perdre de ce qui était écrit, et ne plante pas.
#[test]
fn a_project_updated_by_a_newer_version_becomes_read_only() {
    let db = FakeDb::new();
    let mut session = db.session();
    add(&mut session, "Paiement");
    until(&mut session, true, |s| s.unwritten_count() == 0);
    assert_eq!(session.read_only(), None);
    db.with(|s| s.pulse_down = Some(failure(FailureKind::NewerSchema)));
    until(&mut session, true, |s| s.read_only().is_some());
    assert_eq!(session.read_only(), Some(ReadOnly::Newer { lost: 0 }));
    assert_eq!(session.status(), SyncStatus::Saved);
    // Plus rien n'est envoyé à la base.
    add(&mut session, "Refusé");
    session.undo();
    assert_eq!(session.unwritten_count(), 0);
    assert_eq!(db.names(), ["Paiement"]);
    assert_eq!(names(session.project()), ["Paiement"]);
}

/// Ce qui n'était pas encore écrit quand la version plus récente est passée ne le sera jamais :
/// on le dit, au lieu de réessayer sans fin.
#[test]
fn unwritten_changes_are_counted_as_lost_when_a_newer_version_took_over() {
    let db = FakeDb::new();
    let mut session = db.session();
    db.with(|s| s.down = Some(failure(FailureKind::NewerSchema)));
    add(&mut session, "Perdu");
    until(&mut session, true, |s| s.read_only().is_some());
    assert_eq!(session.read_only(), Some(ReadOnly::Newer { lost: 1 }));
    assert_eq!(session.unwritten_count(), 0);
    assert_eq!(session.status(), SyncStatus::Saved);
}

#[test]
fn a_project_opened_read_only_is_never_written() {
    let db = FakeDb::new();
    let mut session = db.session_from(OpenRequest::ReadOnly(Location::Sqlite("x".into())));
    assert_eq!(session.read_only(), Some(ReadOnly::Outdated));
    add(&mut session, "Refusé");
    assert_eq!(session.unwritten_count(), 0);
    assert!(names(session.project()).is_empty());
    db.with(|s| {
        assert_eq!(s.read_only_opened, 1);
        assert_eq!(s.commits, 0);
    });
}

#[test]
fn an_upgrade_keeps_the_copy_asked_for_then_opens_for_writing() {
    let db = FakeDb::new();
    let copy = std::path::PathBuf::from("avant.archibald");
    let mut session = db.session_from(OpenRequest::Upgrade(
        Location::Sqlite("x".into()),
        Some(copy.clone()),
    ));
    assert_eq!(session.read_only(), None);
    db.with(|s| assert_eq!(s.upgraded, [Some(copy)]));
    add(&mut session, "Paiement");
    until(&mut session, true, |s| s.unwritten_count() == 0);
    assert_eq!(db.names(), ["Paiement"]);
}

fn offered(session: &mut Session) -> bool {
    // Assez longtemps pour que le fil ait parlé s'il devait le faire.
    for _ in 0..50 {
        session.poll(true);
        if session
            .take_events()
            .iter()
            .any(|e| matches!(e, SessionEvent::PinOffered(_)))
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// À la première ouverture d'une base d'équipe par son responsable, on propose de la figer sur
/// cette version ; la réponse, quelle qu'elle soit, est gardée pour ne plus la poser.
#[test]
fn a_shared_project_is_offered_a_pin_once_by_its_maintainer() {
    let db = FakeDb::new();
    db.with(|s| s.shared = true);
    let mut session = db.session();
    assert!(offered(&mut session));
    let pin: archibald_store::PinnedVersion = "0.1".parse().unwrap();
    session.answer_pin(Some(pin));
    until(&mut session, true, |_| db.with(|s| s.info.pin_offered));
    db.with(|s| assert_eq!(s.info.pin, Some(pin)));
    drop(session);

    let mut again = db.session();
    assert!(!offered(&mut again));
}

#[test]
fn no_pin_is_offered_to_a_member_a_local_file_or_a_pinned_project() {
    let member = FakeDb::new();
    member.with(|s| {
        s.shared = true;
        s.maintainer = false;
    });
    assert!(!offered(&mut member.session()));

    let local = FakeDb::new();
    assert!(!offered(&mut local.session()));

    let pinned = FakeDb::new();
    pinned.with(|s| {
        s.shared = true;
        s.info.pin = Some("0.1".parse().unwrap());
    });
    assert!(!offered(&mut pinned.session()));

    let reading = FakeDb::new();
    reading.with(|s| s.shared = true);
    let mut session = reading.session_from(OpenRequest::ReadOnly(Location::Sqlite("x".into())));
    assert!(!offered(&mut session));
}

#[test]
fn declining_the_pin_is_remembered_too() {
    let db = FakeDb::new();
    db.with(|s| s.shared = true);
    let mut session = db.session();
    assert!(offered(&mut session));
    session.answer_pin(None);
    until(&mut session, true, |_| db.with(|s| s.info.pin_offered));
    db.with(|s| assert_eq!(s.info.pin, None));
}

#[test]
fn every_change_is_written_in_order() {
    let db = FakeDb::new();
    let mut session = db.session();
    add(&mut session, "A");
    add(&mut session, "B");
    session.undo();
    assert!(session.wait_until_written(Duration::from_secs(2)));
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
        SessionEvent::ChangedElsewhere(batch) => Some(batch.diff),
        _ => None,
    });
    assert_eq!((diff.added.len(), diff.removed.len()), (1, 0));
    until(&mut session, true, Session::has_current_findings);
}

#[test]
fn nothing_is_reloaded_while_the_user_is_typing() {
    let db = FakeDb::new();
    let mut session = db.session();
    db.write_elsewhere("Ailleurs");
    until(&mut session, false, |s| s.has_unread_changes);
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
    while session.unwritten_count() > 0 {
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
    assert_eq!(session.unwritten_count(), 2);
    assert!(!session.wait_until_written(Duration::from_millis(20)));

    db.with(|s| s.down = None);
    session.retry_writes();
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
    assert_eq!(session.unwritten_count(), 0);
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

    fn marks(&self) -> OpenProjects {
        OpenProjects::in_folder(self.dir.path().join("marks"))
    }

    fn session(&self) -> Session {
        let connector = Arc::new(MarkingConnector(self.marks()));
        let timing = StoreTiming {
            poll: Duration::from_millis(15),
            busy_retry: Duration::from_millis(5),
            ..StoreTiming::default()
        };
        let start = OpenRequest::Open(self.location());
        let wake: InterfaceWaker = Arc::new(|| {});
        let mut opening = Opening::start(start, connector, timing, wake, "Léa".into());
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

/// La vraie base, mais qui marque ses projets ouverts dans le dossier de l'essai.
struct MarkingConnector(OpenProjects);

impl Connector for MarkingConnector {
    fn open(&self, location: &Location) -> Result<Opened, Failure> {
        StoreConnector.open(location)
    }
    fn create(&self, location: &Location, project: &Project) -> Result<Opened, Failure> {
        StoreConnector.create(location, project)
    }
    fn open_read_only(&self, location: &Location) -> Result<Opened, Failure> {
        StoreConnector.open_read_only(location)
    }
    fn upgrade(
        &self,
        location: &Location,
        backup: Option<&std::path::Path>,
    ) -> Result<Opened, Failure> {
        StoreConnector.upgrade(location, backup)
    }
    fn is_present(&self, location: &Location) -> bool {
        StoreConnector.is_present(location)
    }
    fn mark_open(&self, location: &Location) -> Option<OpenMark> {
        self.0.mark_open(location).ok()
    }
}

#[test]
fn other_programs_know_that_the_project_is_open_until_it_is_closed() {
    let disk = Disk::new();
    let marks = disk.marks();
    let session = disk.session();
    assert!(marks.is_open(&disk.location()));
    drop(session);
    for _ in 0..1000 {
        if !marks.is_open(&disk.location()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("still marked as open");
}

fn begin(session: &mut Session, title: &str) -> TransactionId {
    session.begin_transaction(title.into());
    until(session, true, |s| s.transaction().is_some());
    session.transaction().unwrap().id
}

fn event<T>(session: &mut Session, pick: impl Fn(SessionEvent) -> Option<T>) -> T {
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
    assert!(session.wait_until_written(Duration::from_secs(2)));
    assert!(names(&disk.store().read_project().unwrap().project).is_empty());

    session.ask_review(Some(id));
    let data = event(&mut session, |e| match e {
        SessionEvent::ReviewReady(data) => Some(data),
        _ => None,
    });
    let review = data.transaction.unwrap();
    assert_eq!(names(&review.project), ["A"]);
    let merged = merge(&data.main.project, &review.changes, &Resolutions::new()).unwrap();
    session.apply_merge(MergeToApply {
        transaction: Some(ReviewedTransaction {
            id,
            commits: review.transaction.commits,
        }),
        expected: data.main.revision,
        merged,
        message: String::new(),
    });
    until(&mut session, true, |s| s.transaction().is_none());
    assert_eq!(names(session.project()), ["A"]);
    assert_eq!(names(&disk.store().read_project().unwrap().project), ["A"]);

    session.ask_history(None);
    let page = event(&mut session, |e| match e {
        SessionEvent::HistoryRead(page) => Some(page),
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
    let snapshot = other.read_transaction(id).unwrap();
    let theirs = created(&snapshot.project, "Ailleurs");
    other
        .commit_to_transaction(id, 0, &theirs, &Signature::default())
        .unwrap();
    add(&mut session, "Ici");
    until(&mut session, true, |s| names(s.project()).len() == 2);
    assert!(session.write_failure().is_none());
    assert_eq!(names(&other.read_transaction(id).unwrap().project).len(), 2);
}

#[test]
fn work_continues_in_a_new_transaction_when_the_first_is_closed_elsewhere() {
    let disk = Disk::new();
    let mut session = disk.session();
    let id = begin(&mut session, "Stock");
    add(&mut session, "A");
    assert!(session.wait_until_written(Duration::from_secs(2)));
    disk.store().discard_transaction(id).unwrap();
    add(&mut session, "B");
    event(&mut session, |e| {
        matches!(e, SessionEvent::ContinuedInNewTransaction).then_some(())
    });
    until(&mut session, true, |s| {
        s.transaction().is_some_and(|t| t.id != id)
    });
    assert_eq!(names(session.project()), ["A", "B"]);
    let open = session.transaction().unwrap();
    assert_eq!(open.signature.message, "Stock");
    assert!(names(&disk.store().read_project().unwrap().project).is_empty());
}

#[test]
fn a_transaction_closed_elsewhere_leads_back_to_the_main_version() {
    let disk = Disk::new();
    let mut session = disk.session();
    let id = begin(&mut session, "Stock");
    disk.store().discard_transaction(id).unwrap();
    let status = event(&mut session, |e| match e {
        SessionEvent::TransactionClosed(status) => Some(status),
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
    let id = other.begin_transaction(&by).unwrap().transaction.id;
    other.submit_transaction(id).unwrap();
    let new = event(&mut session, |e| match e {
        SessionEvent::TransactionsSubmitted(new) => Some(new),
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
    let id = other.begin_transaction(&by).unwrap().transaction.id;
    other.submit_transaction(id).unwrap();
    let mut session = disk.session();
    let new = event(&mut session, |e| match e {
        SessionEvent::TransactionsSubmitted(new) => Some(new),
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
    session.retry_writes();
    until(&mut session, true, |s| s.unwritten_count() == 0);
    assert_eq!(db.names(), ["A"]);
}

#[test]
fn a_change_that_cannot_be_kept_is_said_and_blocks_nothing() {
    let disk = Disk::new();
    let mut session = disk.session();
    add(&mut session, "A");
    assert!(session.wait_until_written(Duration::from_secs(2)));
    // Supprimé ailleurs, puis rempli ici avant que la session ne l'apprenne.
    let mut other = disk.store();
    let project = other.read_project().unwrap().project;
    let gone = project.systems().find(|s| s.name == "A").unwrap().clone();
    let delete = ChangeSet(vec![Change::deleted(gone)]);
    other.commit_to_main(&delete).unwrap();
    let mut systems = session.project().systems();
    let parent = systems.find(|s| s.name == "A").map(|s| s.id);
    drop(systems);
    let child = System::new(parent, "Enfant", Position::default());
    session.execute(Command::Create(child.into())).unwrap();
    add(&mut session, "B");
    event(&mut session, |e| {
        matches!(e, SessionEvent::ChangeDropped).then_some(())
    });
    until(&mut session, true, |s| names(s.project()) == ["B"]);
    assert_eq!(session.status(), SyncStatus::Saved);
    assert_eq!(names(&disk.store().read_project().unwrap().project), ["B"]);
}

#[test]
fn an_ordinary_reading_does_not_end_a_move() {
    let disk = Disk::new();
    let mut session = disk.session();
    let mut other = disk.store();
    let changes = created(&other.read_project().unwrap().project, "Ailleurs");
    other.commit_to_main(&changes).unwrap();
    until(&mut session, false, |s| s.has_unread_changes);
    session.poll(true);
    assert!(session.reading);
    session.begin_transaction("Stock".into());
    until(&mut session, true, |s| !s.is_moving());
    assert!(session.transaction().is_some());
}

#[test]
fn a_move_finished_during_a_gesture_waits_for_its_end() {
    let disk = Disk::new();
    let mut session = disk.session();
    session.begin_transaction("Stock".into());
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
    session.move_to(None);
    let asked = event(&mut session, |e| match e {
        SessionEvent::RequestRefused(asked, _) => Some(asked),
        _ => None,
    });
    assert_eq!(asked, RequestKind::Review);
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
            assert!(reloaded.place_changed);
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
    session.retry_writes();
    until(&mut session, true, |s| s.unwritten_count() == 0);
    assert_eq!(names(&disk.store().read_project().unwrap().project), ["A"]);
}

#[test]
fn an_export_written_before_a_change_is_not_shown() {
    use analysis::ExportFormat;
    let db = FakeDb::new();
    let mut session = db.session();
    let spec = ExportSpec {
        scope: session.project().root(),
        format: ExportFormat::Markdown,
        lang: archibald_i18n::Lang::Fr,
    };
    session.ask_export(spec);
    add(&mut session, "Nouveau");
    // Le contrôle suit l'export dans le même fil : une fois là, l'export ancien est arrivé aussi.
    until(&mut session, false, Session::has_current_findings);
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

// --- Versions de l'application, sur une vraie base ---

impl Disk {
    fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("p.archibald")
    }

    /// Ce que ferait une autre version : un vrai projet d'un format plus ancien, ou le numéro
    /// d'un format plus récent.
    fn set_format(&self, format: i64) {
        if format < archibald_store::FORMAT {
            archibald_store::rewrite_sqlite_at_format(&self.path(), format).unwrap();
            return;
        }
        let conn = rusqlite::Connection::open(self.path()).unwrap();
        conn.execute("UPDATE schema_version SET version = ?1", [format])
            .unwrap();
    }
}

#[test]
fn an_old_project_is_refused_then_read_or_upgraded_with_a_copy() {
    let disk = Disk::new();
    disk.set_format(3);
    let location = disk.location();
    let refused = StoreConnector.open(&location).err().unwrap();
    assert_eq!(refused.kind, FailureKind::OutdatedSchema);

    let (_, snapshot) = StoreConnector.open_read_only(&location).unwrap();
    assert_eq!(snapshot.project.name(), "Boutique");
    assert_eq!(
        Store::read_info_without_opening(&location).unwrap().format,
        3
    );

    // Une copie impossible (le fichier existe) arrête tout.
    let taken = disk.dir.path().join("pris.archibald");
    std::fs::write(&taken, "").unwrap();
    let failed = StoreConnector
        .upgrade(&location, Some(&taken))
        .err()
        .unwrap();
    assert_eq!(failed.kind, FailureKind::BackupFailed);
    assert_eq!(
        Store::read_info_without_opening(&location).unwrap().format,
        3
    );

    let copy = disk.dir.path().join("avant.archibald");
    StoreConnector.upgrade(&location, Some(&copy)).unwrap();
    assert_eq!(
        Store::read_info_without_opening(&location).unwrap().format,
        archibald_store::FORMAT
    );
    assert_eq!(
        Store::read_info_without_opening(&Location::Sqlite(copy))
            .unwrap()
            .format,
        3
    );
}

#[test]
fn a_real_project_upgraded_elsewhere_turns_read_only() {
    let disk = Disk::new();
    let mut session = disk.session();
    disk.set_format(archibald_store::FORMAT + 1);
    until(&mut session, true, |s| s.read_only().is_some());
    assert_eq!(session.read_only(), Some(ReadOnly::Newer { lost: 0 }));
}

// --- Rafraîchir à la main ---

#[test]
fn a_refresh_with_nothing_new_says_so() {
    let db = FakeDb::new();
    let mut session = db.session();
    session.refresh();
    assert!(session.is_refreshing());
    event(&mut session, |e| {
        matches!(e, SessionEvent::AlreadyUpToDate).then_some(())
    });
    assert!(!session.is_refreshing());
}

#[test]
fn a_refresh_writes_what_waits_then_reads_the_database() {
    let db = FakeDb::new();
    let mut session = db.session();
    add(&mut session, "Ici");
    db.write_elsewhere("Ailleurs");
    session.refresh();
    until(&mut session, true, |s| !s.is_refreshing());
    assert_eq!(names(session.project()), ["Ailleurs", "Ici"]);
    assert_eq!(db.names(), ["Ailleurs", "Ici"]);
    assert_eq!(session.unwritten_count(), 0);
}

#[test]
fn a_refresh_waits_for_the_user_to_stop_typing() {
    let db = FakeDb::new();
    let mut session = db.session();
    db.write_elsewhere("Ailleurs");
    session.refresh();
    for _ in 0..30 {
        assert!(session.poll(false).is_none());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(session.is_refreshing(), "still shown as running");
    until(&mut session, false, Session::has_changes_to_show);
    assert_eq!(session.unread_change_count(), Some(1));
    until(&mut session, true, |s| !s.is_refreshing());
    assert_eq!(names(session.project()), ["Ailleurs"]);
}

#[test]
fn a_failed_refresh_is_reported_and_ends() {
    let db = FakeDb::new();
    let mut session = db.session();
    db.with(|s| s.load_down = Some(failure(FailureKind::Connection)));
    session.refresh();
    let failed = event(&mut session, |e| match e {
        SessionEvent::RefreshFailed(f) => Some(f),
        _ => None,
    });
    assert_eq!(failed.kind, FailureKind::Connection);
    assert!(!session.is_refreshing());
}
