//! Fil qui possède la base. L'interface lui parle par messages et ne l'attend jamais.

use super::{
    SessionEvent,
    backend::{self, Backend, Connector, Failure, FailureKind, ReviewedTransaction},
    rebase::rebase_pending,
};
use archibald_core::{ChangeSet, Project};
use archibald_store::{
    ChangeCounters, Location, LoggedCommit, PinnedVersion, ProjectAtRevision, Revision, Signature,
    Transaction, TransactionId, TransactionSnapshot, TransactionStatus,
};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug)]
pub struct StoreTiming {
    /// Intervalle entre deux lectures de la révision.
    pub poll: Duration,
    /// Attente entre deux essais quand un autre processus occupe la base.
    pub busy_retry: Duration,
    /// Au-delà, une base toujours occupée est signalée.
    pub busy_patience: Duration,
    /// Nouvel essai automatique après un échec signalé.
    pub failure_retry: Duration,
}

impl Default for StoreTiming {
    fn default() -> Self {
        Self {
            poll: Duration::from_secs(2),
            busy_retry: Duration::from_millis(120),
            busy_patience: Duration::from_secs(10),
            failure_retry: Duration::from_secs(15),
        }
    }
}

pub enum Request {
    Commit {
        seq: u64,
        /// Où l'utilisateur travaillait : la transaction a pu être terminée entre-temps.
        place: Option<TransactionId>,
        changes: ChangeSet,
    },
    Load,
    Retry,
    /// Abandonne les changements en attente et relit la base.
    DiscardAndLoad,
    /// Travaille désormais dans cette transaction, ou dans la version principale.
    Switch(Option<TransactionId>),
    /// Ouvre une transaction de ce titre et y travaille.
    Begin(String),
    /// De quoi relire une transaction, ou annuler un commit (`None`).
    Review(Option<TransactionId>),
    Apply(Box<MergeToApply>),
    Discard(TransactionId),
    /// Page de l'historique avant cette révision.
    History {
        before: Option<i64>,
    },
    /// Réponse à la proposition de figer le projet (`None` : le laisser libre).
    AnswerPin(Option<PinnedVersion>),
}

/// Résultat d'une fusion à écrire dans la version principale.
pub struct MergeToApply {
    /// `None` : annulation d'un commit.
    pub transaction: Option<ReviewedTransaction>,
    /// Version principale sur laquelle la fusion a été calculée.
    pub expected: Revision,
    pub merged: ChangeSet,
    pub message: String,
}

/// Le projet tel qu'il est à l'endroit où l'on travaille.
pub struct LoadedProject {
    pub project: Project,
    /// Le même, pour le fil d'analyse : recopié ici plutôt que dans celui de l'interface.
    pub copy: Project,
    /// Révision de la version principale.
    pub main: Revision,
    /// La transaction ouverte, et le projet dont elle est partie.
    pub transaction: Option<(Transaction, Project)>,
}

impl LoadedProject {
    fn new(project: Project, main: Revision, transaction: Option<(Transaction, Project)>) -> Self {
        Self {
            copy: project.clone(),
            project,
            main,
            transaction,
        }
    }
}

#[derive(Clone)]
pub struct ReviewSnapshots {
    pub main: ProjectAtRevision,
    pub transaction: Option<TransactionSnapshot>,
}

pub struct HistoryPage {
    pub before: Option<i64>,
    pub commits: Vec<LoggedCommit>,
    /// Version principale à la lecture de la première page.
    pub main: Option<ProjectAtRevision>,
}

/// Commits par page d'historique.
pub const HISTORY_PAGE_SIZE: usize = 30;

pub enum Reply {
    Opened(Box<LoadedProject>),
    OpenFailed(Failure),
    Written {
        seq: u64,
        at: WrittenVersion,
    },
    WriteFailed(Failure),
    /// Un autre processus a écrit : la version locale est périmée.
    RemoteChanged,
    /// La version principale a avancé, même si l'on travaille dans une transaction.
    MainMoved(Revision),
    /// Transactions ouvertes ou soumises.
    Transactions(Vec<Transaction>),
    /// Rien à faire dans la session : l'interface le lira tel quel.
    Notify(SessionEvent),
    Applied,
    Discarded,
    /// Cette demande a échoué ; rien n'a changé.
    Refused(RequestKind, Failure),
    /// `seq` : dernier changement pris en compte dans cette lecture. `place_changed` :
    /// elle répond à un changement d'endroit.
    Loaded {
        snapshot: Box<LoadedProject>,
        seq: u64,
        place_changed: bool,
    },
    LoadFailed(Failure),
    /// La surveillance a échoué, ou de nouveau réussi (`None`).
    Connection(Option<Failure>),
}

/// Le genre d'une demande refusée : ce qu'il faut défaire dans l'interface en dépend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    /// `Switch`, `Begin`, `Apply` ou `Discard`.
    Move,
    Review,
    History,
    Pin,
}

/// Version obtenue après une écriture.
pub enum WrittenVersion {
    Main(Revision),
    Transaction(Box<Transaction>),
}

pub enum OpenRequest {
    Open(Location),
    Create(Location, Box<Project>),
    /// Un projet d'une version plus ancienne, lu tel quel.
    ReadOnly(Location),
    /// Un projet d'une version plus ancienne, mis à jour (après une copie, si un chemin est
    /// donné) puis ouvert.
    Upgrade(Location, Option<PathBuf>),
}

impl OpenRequest {
    pub fn location(&self) -> &Location {
        match self {
            Self::Open(location)
            | Self::Create(location, _)
            | Self::ReadOnly(location)
            | Self::Upgrade(location, _) => location,
        }
    }
}

/// Adaptations successives de la file avant de signaler que l'écriture échoue.
const MAX_QUEUE_ADAPTATIONS: u8 = 3;

pub type InterfaceWaker = Arc<dyn Fn() + Send + Sync>;

pub fn spawn(
    request: OpenRequest,
    connector: Arc<dyn Connector>,
    timing: StoreTiming,
    wake: InterfaceWaker,
    author: String,
) -> (Sender<Request>, Receiver<Reply>) {
    let (request_tx, request_rx) = channel();
    let (reply_tx, reply_rx) = channel();
    let fallback = reply_tx.clone();
    let out = ReplySender { tx: reply_tx, wake };
    let body = move || {
        let location = request.location().clone();
        let opened = match &request {
            OpenRequest::Open(location) => connector.open(location),
            OpenRequest::Create(location, project) => connector.create(location, project),
            OpenRequest::ReadOnly(location) => connector.open_read_only(location),
            OpenRequest::Upgrade(location, backup) => {
                connector.upgrade(location, backup.as_deref())
            }
        };
        match opened {
            Ok((mut backend, snapshot)) => {
                // Tenue jusqu'à la fin de ce fil, donc du projet.
                let _open_mark = connector.mark_open(&location);
                let revision = snapshot.revision;
                // Un échec de lecture ici ne doit rien empêcher : la question attendra.
                let should_offer_pin = !matches!(request, OpenRequest::ReadOnly(_))
                    && backend::should_offer_pin(backend.as_mut()).unwrap_or(false);
                let loaded = LoadedProject::new(snapshot.project, revision, None);
                out.send(Reply::Opened(Box::new(loaded)));
                if should_offer_pin {
                    out.send(Reply::Notify(SessionEvent::PinOffered(
                        crate::versions::current_pin(),
                    )));
                }
                let known_pulse = ChangeCounters {
                    revision,
                    // Jamais égal : la première lecture demande la liste des transactions.
                    transactions: -1,
                };
                let worker = StoreWorker {
                    backend,
                    connector,
                    location,
                    author,
                    place: None,
                    continued: None,
                    known_pulse,
                    timing,
                    out,
                    queue: VecDeque::new(),
                    last_seq: 0,
                    write_state: WriteState::Ready,
                    connection_suspect: false,
                    offline: false,
                    next_poll: Instant::now(),
                    adaptations: 0,
                    adapted: false,
                };
                worker.serve_requests(&request_rx);
            }
            Err(failure) => out.send(Reply::OpenFailed(failure)),
        }
    };
    let name = "archibald-store".to_owned();
    if let Err(error) = thread::Builder::new().name(name).spawn(body) {
        // Le récepteur est encore dans cette fonction : l'envoi ne peut pas échouer.
        let _ = fallback.send(Reply::OpenFailed(Failure::other(error.to_string())));
    }
    (request_tx, reply_rx)
}

struct ReplySender {
    tx: Sender<Reply>,
    wake: InterfaceWaker,
}

impl ReplySender {
    fn send(&self, reply: Reply) {
        // L'interface a pu fermer la session entre-temps : il n'y a alors plus rien à prévenir.
        let _ = self.tx.send(reply);
        (self.wake)();
    }
}

#[derive(Clone, Copy)]
enum WriteState {
    Ready,
    /// Base occupée depuis `since` ; nouvel essai à `retry_at`.
    Busy {
        since: Instant,
        retry_at: Instant,
    },
    /// Échec signalé ; nouvel essai à `retry_at` ou sur demande.
    Failed {
        retry_at: Instant,
    },
}

struct StoreWorker {
    backend: Box<dyn Backend>,
    connector: Arc<dyn Connector>,
    location: Location,
    /// Nom écrit dans l'historique.
    author: String,
    /// Transaction où vont les écritures, à la version connue ; `None` : version principale.
    place: Option<ReviewedTransaction>,
    /// Transaction terminée ailleurs que `place` prolonge.
    continued: Option<TransactionId>,
    known_pulse: ChangeCounters,
    timing: StoreTiming,
    out: ReplySender,
    queue: VecDeque<(u64, ChangeSet)>,
    last_seq: u64,
    write_state: WriteState,
    /// La connexion est peut-être morte : la rouvrir avant le prochain accès.
    connection_suspect: bool,
    offline: bool,
    next_poll: Instant,
    /// Combien de fois la file a été adaptée à une base qui avait avancé, depuis la dernière
    /// écriture.
    adaptations: u8,
    /// La file a été adaptée : le projet affiché diffère de ce qui sera écrit.
    adapted: bool,
}

impl StoreWorker {
    fn serve_requests(mut self, requests: &Receiver<Request>) {
        loop {
            let wait = self
                .next_deadline()
                .saturating_duration_since(Instant::now());
            match requests.recv_timeout(wait) {
                Ok(Request::Commit {
                    seq,
                    place,
                    changes,
                }) => {
                    self.direct_writes_to(place);
                    self.queue.push_back((seq, changes));
                }
                Ok(Request::Load) => self.reload(),
                Ok(Request::Retry) => self.write_state = WriteState::Ready,
                Ok(Request::DiscardAndLoad) => {
                    if let Some((seq, _)) = self.queue.back() {
                        self.last_seq = *seq;
                    }
                    self.queue.clear();
                    self.adaptations = 0;
                    self.adapted = false;
                    self.write_state = WriteState::Ready;
                    self.reload();
                }
                Ok(request) => self.serve_after_writing(request),
                // Session fermée.
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.write_queue();
            if self.queue.is_empty() && Instant::now() >= self.next_poll {
                self.poll();
            }
        }
        self.write_remaining();
    }

    fn next_deadline(&self) -> Instant {
        if self.queue.is_empty() {
            return self.next_poll;
        }
        match self.write_state {
            WriteState::Ready => Instant::now(),
            WriteState::Busy { retry_at, .. } | WriteState::Failed { retry_at } => retry_at,
        }
    }

    /// Écrit dans l'ordre jusqu'au premier échec : un changement ne double jamais le précédent.
    fn write_queue(&mut self) {
        while let Some((seq, changes)) = self.queue.front() {
            let (seq, changes) = (*seq, changes.clone());
            let now = Instant::now();
            let busy_since = match self.write_state {
                WriteState::Busy { retry_at, .. } | WriteState::Failed { retry_at }
                    if retry_at > now =>
                {
                    return;
                }
                WriteState::Busy { since, .. } => since,
                _ => now,
            };
            let result = self
                .ensure_store_available()
                .and_then(|()| self.write_changes(&changes));
            match result {
                Ok((at, foreign)) => {
                    self.queue.pop_front();
                    self.last_seq = self.last_seq.max(seq);
                    self.write_state = WriteState::Ready;
                    self.connection_suspect = false;
                    self.out.send(Reply::Written { seq, at });
                    self.report_online();
                    self.adaptations = 0;
                    if std::mem::take(&mut self.adapted) || foreign {
                        self.out.send(Reply::RemoteChanged);
                    }
                }
                Err(mut failure) => {
                    let refused = matches!(
                        failure.kind,
                        FailureKind::Stale | FailureKind::TransactionClosed | FailureKind::Conflict
                    );
                    if refused && self.adaptations < MAX_QUEUE_ADAPTATIONS {
                        match self.adapt_queue_to_store(failure.kind) {
                            Ok(()) => continue,
                            Err(error) => failure = error,
                        }
                    }
                    let busy = failure.kind == FailureKind::Busy;
                    if busy && now.duration_since(busy_since) < self.timing.busy_patience {
                        self.write_state = WriteState::Busy {
                            since: busy_since,
                            retry_at: Instant::now() + self.timing.busy_retry,
                        };
                    } else {
                        self.connection_suspect = may_be_disconnected(failure.kind);
                        // Le prochain essai pourra de nouveau s'adapter à la base.
                        self.adaptations = 0;
                        self.write_state = WriteState::Failed {
                            retry_at: Instant::now() + self.timing.failure_retry,
                        };
                        self.out.send(Reply::WriteFailed(failure));
                    }
                    return;
                }
            }
        }
    }

    /// À appeler avant chaque accès : la base est en place, rouverte s'il le faut.
    fn ensure_store_available(&mut self) -> Result<(), Failure> {
        if !self.connector.is_present(&self.location) {
            return Err(FailureKind::Missing.into());
        }
        if self.connection_suspect {
            self.backend = self.connector.open(&self.location)?.0;
        }
        Ok(())
    }

    /// Accès en lecture : rouvre la connexion si besoin et patiente si la base est occupée.
    fn read_with_retry<T>(
        &mut self,
        read: impl Fn(&mut dyn Backend) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let started = Instant::now();
        loop {
            let result = self
                .ensure_store_available()
                .and_then(|()| read(&mut *self.backend));
            match result {
                Ok(value) => {
                    self.connection_suspect = false;
                    return Ok(value);
                }
                Err(failure) if failure.kind == FailureKind::Busy => {
                    if started.elapsed() >= self.timing.busy_patience {
                        return Err(failure);
                    }
                    thread::sleep(self.timing.busy_retry);
                }
                Err(failure) => {
                    self.connection_suspect = may_be_disconnected(failure.kind);
                    return Err(failure);
                }
            }
        }
    }

    fn reload(&mut self) {
        // Ce qui est en file doit être écrit d'abord, sinon la lecture l'ignorerait.
        self.write_queue();
        match self.read_current_place() {
            Ok(snapshot) => {
                self.known_pulse.revision = snapshot.main;
                self.out.send(Reply::Loaded {
                    snapshot: Box::new(snapshot),
                    seq: self.last_seq,
                    place_changed: false,
                });
                self.report_online();
            }
            Err(failure) => {
                self.offline = true;
                self.out.send(Reply::LoadFailed(failure));
            }
        }
    }

    /// Un changement s'écrit là où il a été fait, même si sa transaction vient d'être terminée :
    /// `adapt_queue_to_store` la prolongera. L'envoyer dans la version principale passerait outre
    /// l'accord de l'utilisateur.
    fn direct_writes_to(&mut self, place: Option<TransactionId>) {
        if place.is_some() && place == self.continued {
            return;
        }
        if self.place.map(|p| p.id) != place {
            self.place = place.map(ReviewedTransaction::not_read_yet);
        }
    }

    /// Écrit là où l'on travaille. Vrai si quelqu'un d'autre a écrit entre-temps.
    fn write_changes(&mut self, changes: &ChangeSet) -> Result<(WrittenVersion, bool), Failure> {
        let by = self.signature(String::new());
        let Some(place) = &mut self.place else {
            let commit = self.backend.commit_to_main(None, changes, &by)?;
            let foreign = commit.before.number != self.known_pulse.revision.number;
            self.known_pulse.revision = commit.after;
            return Ok((WrittenVersion::Main(commit.after), foreign));
        };
        let transaction = self.backend.commit_to_transaction(*place, changes, &by)?;
        place.commits = transaction.commits;
        Ok((WrittenVersion::Transaction(Box::new(transaction)), false))
    }

    /// La base a refusé un changement car elle a avancé : adapte toute la file à son état actuel.
    fn adapt_queue_to_store(&mut self, kind: FailureKind) -> Result<(), Failure> {
        let target = match self.place {
            None => self.backend.read_project()?.project,
            Some(place) if kind == FailureKind::TransactionClosed => {
                // Appliquée ou abandonnée ailleurs : rien ne doit entrer dans la version principale
                // sans accord. Le travail continue dans une nouvelle transaction.
                let closed = self.backend.read_transaction(place.id)?;
                let by = self.signature(closed.transaction.signature.message);
                let fresh = self.backend.begin_transaction(&by)?;
                self.place = Some(ReviewedTransaction::from(&fresh.transaction));
                self.continued = Some(place.id);
                self.out
                    .send(Reply::Notify(SessionEvent::ContinuedInNewTransaction));
                // Si elle avait été appliquée, son contenu est déjà là et la fusion le rend vide.
                self.queue.push_front((0, closed.changes));
                fresh.project
            }
            Some(place) => {
                let current = self.backend.read_transaction(place.id)?;
                self.place = Some(ReviewedTransaction::from(&current.transaction));
                current.project
            }
        };
        let (adapted, dropped) =
            rebase_pending(&target, self.queue.iter().map(|(_, changes)| changes));
        for ((_, changes), adapted) in self.queue.iter_mut().zip(adapted) {
            *changes = adapted;
        }
        self.adaptations += 1;
        self.adapted = true;
        if dropped {
            self.out.send(Reply::Notify(SessionEvent::ChangeDropped));
        }
        Ok(())
    }

    fn signature(&self, message: String) -> Signature {
        Signature {
            author: self.author.clone(),
            by_ai: false,
            message,
        }
    }

    fn read_current_place(&mut self) -> Result<LoadedProject, Failure> {
        if let Some(place) = self.place {
            let main = self.read_with_retry(|b| b.read_change_counters())?.revision;
            let snapshot = self.read_with_retry(|b| b.read_transaction(place.id))?;
            let status = snapshot.transaction.status;
            if is_in_progress(status) {
                self.place = Some(ReviewedTransaction::from(&snapshot.transaction));
                let transaction = Some((snapshot.transaction, snapshot.base));
                return Ok(LoadedProject::new(snapshot.project, main, transaction));
            }
            self.place = None;
            self.out
                .send(Reply::Notify(SessionEvent::TransactionClosed(status)));
        }
        let snapshot = self.read_with_retry(|b| b.read_project())?;
        Ok(LoadedProject::new(
            snapshot.project,
            snapshot.revision,
            None,
        ))
    }

    fn serve_after_writing(&mut self, request: Request) {
        // Ces demandes portent sur ce que l'utilisateur voit : tout doit d'abord être écrit.
        self.write_queue();
        let kind = match &request {
            Request::Review(_) => RequestKind::Review,
            Request::History { .. } => RequestKind::History,
            Request::AnswerPin(_) => RequestKind::Pin,
            _ => RequestKind::Move,
        };
        let result = if self.queue.is_empty() {
            self.serve(request)
        } else {
            Err(FailureKind::Busy.into())
        };
        if let Err(failure) = result {
            self.out.send(Reply::Refused(kind, failure));
        }
        // Les compteurs ont sans doute bougé.
        self.next_poll = Instant::now();
    }

    fn serve(&mut self, request: Request) -> Result<(), Failure> {
        match request {
            Request::Switch(id) => {
                self.move_to(id.map(ReviewedTransaction::not_read_yet))?;
            }
            Request::Begin(title) => {
                let by = self.signature(title);
                let id = self
                    .read_with_retry(|b| b.begin_transaction(&by))?
                    .transaction
                    .id;
                self.move_to(Some(ReviewedTransaction::not_read_yet(id)))?;
            }
            Request::Review(id) => {
                let main = self.read_with_retry(|b| b.read_project())?;
                let transaction = id
                    .map(|id| self.read_with_retry(|b| b.read_transaction(id)))
                    .transpose()?;
                let data = ReviewSnapshots { main, transaction };
                self.out
                    .send(Reply::Notify(SessionEvent::ReviewReady(Box::new(data))));
            }
            Request::Apply(application) => {
                let by = self.signature(application.message);
                let (expected, merged) = (application.expected, &application.merged);
                let commit = self.read_with_retry(|b| match application.transaction {
                    Some(reviewed) => b.apply_transaction(reviewed, expected, merged, &by),
                    None => b.commit_to_main(Some(expected), merged, &by),
                })?;
                self.known_pulse.revision = commit.after;
                self.out.send(Reply::Applied);
                let applied = application.transaction.map(|r| r.id);
                self.move_to_after_write(self.place.filter(|p| Some(p.id) != applied));
            }
            Request::Discard(id) => {
                self.read_with_retry(|b| b.discard_transaction(id))?;
                self.out.send(Reply::Discarded);
                self.move_to_after_write(self.place.filter(|p| p.id != id));
            }
            Request::History { before } => {
                let main = match before {
                    None => Some(self.read_with_retry(|b| b.read_project())?),
                    Some(_) => None,
                };
                let mut commits = self.read_with_retry(|b| b.history(before, HISTORY_PAGE_SIZE))?;
                // Un commit arrivé entre les deux lectures serait en trop.
                if let Some(main) = &main {
                    commits.retain(|c| c.revision <= Some(main.revision.number));
                }
                let page = HistoryPage {
                    before,
                    commits,
                    main,
                };
                self.out
                    .send(Reply::Notify(SessionEvent::HistoryRead(Box::new(page))));
            }
            Request::AnswerPin(pin) => self.read_with_retry(|b| b.answer_pin(pin))?,
            // Traitées par `serve_requests`.
            Request::Commit { .. } | Request::Load | Request::Retry | Request::DiscardAndLoad => {}
        }
        Ok(())
    }

    /// Change d'endroit et lit le projet qui s'y trouve ; reste sur place si c'est impossible.
    fn move_to(&mut self, place: Option<ReviewedTransaction>) -> Result<(), Failure> {
        let previous = std::mem::replace(&mut self.place, place);
        match self.read_current_place() {
            Ok(snapshot) => {
                self.known_pulse.revision = snapshot.main;
                self.out.send(Reply::Loaded {
                    snapshot: Box::new(snapshot),
                    seq: self.last_seq,
                    place_changed: true,
                });
                Ok(())
            }
            Err(failure) => {
                self.place = previous;
                Err(failure)
            }
        }
    }

    /// Comme `move_to`, mais une fois l'écriture faite : il n'y a plus rien à refuser. Si la lecture
    /// échoue, elle sera refaite.
    fn move_to_after_write(&mut self, place: Option<ReviewedTransaction>) {
        if let Err(failure) = self.move_to(place) {
            self.place = place;
            self.offline = true;
            self.out.send(Reply::LoadFailed(failure));
        }
    }

    /// Compare les compteurs de la base à ceux que l'on connaît.
    fn check_for_outside_changes(&mut self) -> Result<(), Failure> {
        let pulse = self.read_with_retry(|b| b.read_change_counters())?;
        if pulse.revision.number != self.known_pulse.revision.number {
            self.known_pulse.revision = pulse.revision;
            self.out.send(Reply::MainMoved(pulse.revision));
            if self.place.is_none() {
                self.out.send(Reply::RemoteChanged);
            }
        }
        if pulse.transactions != self.known_pulse.transactions {
            let transactions = self.read_with_retry(|b| b.list_transactions())?;
            self.known_pulse.transactions = pulse.transactions;
            if let Some(place) = self.place {
                let current = transactions.iter().find(|t| t.id == place.id);
                if current.is_none_or(|t| t.commits != place.commits) {
                    self.out.send(Reply::RemoteChanged);
                }
            }
            self.out.send(Reply::Transactions(transactions));
        }
        Ok(())
    }

    fn poll(&mut self) {
        match self.check_for_outside_changes() {
            Ok(()) => self.report_online(),
            Err(failure) => {
                if !std::mem::replace(&mut self.offline, true) {
                    self.out.send(Reply::Connection(Some(failure)));
                }
            }
        }
        self.next_poll = Instant::now() + self.timing.poll;
    }

    fn report_online(&mut self) {
        if std::mem::take(&mut self.offline) {
            self.out.send(Reply::Connection(None));
        }
    }

    /// Dernières écritures avant l'arrêt. Un échec déjà signalé a droit à un seul essai de plus.
    fn write_remaining(mut self) {
        self.write_state = WriteState::Ready;
        loop {
            self.write_queue();
            match self.write_state {
                WriteState::Busy { .. } => thread::sleep(self.timing.busy_retry),
                _ => break,
            }
        }
    }
}

/// La transaction n'est ni appliquée ni abandonnée. Soumise, elle accepte encore des commits.
pub fn is_in_progress(status: TransactionStatus) -> bool {
    matches!(
        status,
        TransactionStatus::Open | TransactionStatus::Submitted
    )
}

/// Une erreur de la base elle-même, et non un refus : la connexion est peut-être morte.
fn may_be_disconnected(kind: FailureKind) -> bool {
    matches!(
        kind,
        FailureKind::Connection | FailureKind::Other | FailureKind::Corrupt | FailureKind::Missing
    )
}
