//! Fil qui possède la base. L'interface lui parle par messages et ne l'attend jamais.

use super::{
    backend::{self, Backend, Connector, Failure, FailureKind, Reviewed},
    rebase::rebase,
};
use archibald_core::{ChangeSet, Project};
use archibald_store::{
    Location, LoggedCommit, Pin, Pulse, Revision, Signature, Snapshot, Transaction, TransactionId,
    TransactionSnapshot, TransactionStatus,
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
pub struct Timing {
    /// Intervalle entre deux lectures de la révision.
    pub poll: Duration,
    /// Attente entre deux essais quand un autre processus occupe la base.
    pub busy_retry: Duration,
    /// Au-delà, une base toujours occupée est signalée.
    pub busy_patience: Duration,
    /// Nouvel essai automatique après un échec signalé.
    pub failure_retry: Duration,
}

impl Default for Timing {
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
    Apply(Box<Application>),
    Discard(TransactionId),
    /// Page de l'historique avant cette révision.
    History {
        before: Option<i64>,
    },
    /// Réponse à la proposition de figer le projet (`None` : le laisser libre).
    AnswerPin(Option<Pin>),
}

/// Résultat d'une fusion à écrire dans la version principale.
pub struct Application {
    /// `None` : annulation d'un commit.
    pub transaction: Option<Reviewed>,
    /// Version principale sur laquelle la fusion a été calculée.
    pub expected: Revision,
    pub merged: ChangeSet,
    pub message: String,
}

/// Le projet tel qu'il est à l'endroit où l'on travaille.
pub struct Loaded {
    pub project: Project,
    /// Le même, pour le fil d'analyse : recopié ici plutôt que dans celui de l'interface.
    pub copy: Project,
    /// Révision de la version principale.
    pub main: Revision,
    /// La transaction ouverte, et le projet dont elle est partie.
    pub transaction: Option<(Transaction, Project)>,
}

#[derive(Clone)]
pub struct ReviewData {
    pub main: Snapshot,
    pub transaction: Option<TransactionSnapshot>,
}

pub struct HistoryPage {
    pub before: Option<i64>,
    pub commits: Vec<LoggedCommit>,
    /// Version principale à la lecture de la première page.
    pub main: Option<Snapshot>,
}

/// Commits par page d'historique.
pub const PAGE: usize = 30;

pub enum Reply {
    Opened(Box<Loaded>),
    OpenFailed(Failure),
    Written {
        seq: u64,
        at: Stamp,
    },
    WriteFailed(Failure),
    /// Un autre processus a écrit : la version locale est périmée.
    RemoteChanged,
    /// La version principale a avancé, même si l'on travaille dans une transaction.
    MainMoved(Revision),
    /// Transactions ouvertes ou soumises.
    Transactions(Vec<Transaction>),
    /// La transaction ouverte a été terminée ailleurs : retour à la version principale.
    Closed(TransactionStatus),
    /// Elle l'a été alors que des changements attendaient : ils continuent dans une nouvelle.
    Continued,
    /// Un changement local ne pouvait plus s'appliquer à ce que d'autres ont écrit.
    Dropped,
    Review(Box<ReviewData>),
    History(Box<HistoryPage>),
    Applied,
    Discarded,
    /// Cette demande a échoué ; rien n'a changé.
    Refused(Asked, Failure),
    /// `seq` : dernier changement pris en compte dans cette lecture. `moved` : elle répond à un
    /// changement d'endroit.
    Loaded {
        snapshot: Box<Loaded>,
        seq: u64,
        moved: bool,
    },
    LoadFailed(Failure),
    /// La surveillance a échoué, ou de nouveau réussi (`None`).
    Connection(Option<Failure>),
    /// Base d'équipe ouverte par son responsable, jamais figée : proposer de la figer sur cette
    /// version de l'application.
    OfferPin(Pin),
}

/// Ce qu'une demande refusée voulait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// `Switch`, `Begin`, `Apply` ou `Discard`.
    Move,
    Review,
    History,
    Pin,
}

/// Version obtenue après une écriture.
pub enum Stamp {
    Main(Revision),
    Transaction(Box<Transaction>),
}

pub enum Start {
    Open(Location),
    Create(Location, Box<Project>),
    /// Un projet d'une version plus ancienne, lu tel quel.
    ReadOnly(Location),
    /// Un projet d'une version plus ancienne, mis à jour (après une copie, si un chemin est
    /// donné) puis ouvert.
    Upgrade(Location, Option<PathBuf>),
}

impl Start {
    pub fn location(&self) -> &Location {
        match self {
            Self::Open(location)
            | Self::Create(location, _)
            | Self::ReadOnly(location)
            | Self::Upgrade(location, _) => location,
        }
    }
}

/// Adaptations successives avant de signaler que l'écriture échoue.
const MAX_CATCH_UPS: u8 = 3;

pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub fn spawn(
    start: Start,
    connector: Arc<dyn Connector>,
    timing: Timing,
    wake: Waker,
    author: String,
) -> (Sender<Request>, Receiver<Reply>) {
    let (request_tx, request_rx) = channel();
    let (reply_tx, reply_rx) = channel();
    let fallback = reply_tx.clone();
    let out = Outbox { tx: reply_tx, wake };
    let body = move || {
        let location = start.location().clone();
        let opened = match &start {
            Start::Open(location) => connector.open(location),
            Start::Create(location, project) => connector.create(location, project),
            Start::ReadOnly(location) => connector.open_read_only(location),
            Start::Upgrade(location, backup) => connector.upgrade(location, backup.as_deref()),
        };
        match opened {
            Ok((mut backend, snapshot)) => {
                let known = snapshot.revision;
                // Un échec de lecture ici ne doit rien empêcher : la question attendra.
                let offer = !matches!(start, Start::ReadOnly(_))
                    && backend::offers_pin(backend.as_mut()).unwrap_or(false);
                out.send(Reply::Opened(Box::new(Loaded {
                    copy: snapshot.project.clone(),
                    project: snapshot.project,
                    main: known,
                    transaction: None,
                })));
                if offer {
                    out.send(Reply::OfferPin(crate::versions::current_pin()));
                }
                let mut worker = Worker::new(backend, connector, location, known, timing, out);
                worker.author = author;
                worker.run(&request_rx);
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

struct Outbox {
    tx: Sender<Reply>,
    wake: Waker,
}

impl Outbox {
    fn send(&self, reply: Reply) {
        // L'interface a pu fermer la session entre-temps : il n'y a alors plus rien à prévenir.
        let _ = self.tx.send(reply);
        (self.wake)();
    }
}

#[derive(Clone, Copy)]
enum Writing {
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

struct Worker {
    backend: Box<dyn Backend>,
    connector: Arc<dyn Connector>,
    location: Location,
    /// Nom écrit dans l'historique.
    author: String,
    /// Transaction où vont les écritures, à la version connue ; `None` : version principale.
    place: Option<Reviewed>,
    /// Transaction terminée ailleurs que `place` prolonge.
    continued: Option<TransactionId>,
    known: Pulse,
    timing: Timing,
    out: Outbox,
    queue: VecDeque<(u64, ChangeSet)>,
    last_seq: u64,
    writing: Writing,
    /// La connexion est peut-être morte : rouvrir avant le prochain accès.
    broken: bool,
    offline: bool,
    next_poll: Instant,
    /// Fois où la file a été adaptée à une base qui avait avancé, depuis la dernière écriture.
    catching_up: u8,
    /// La file a été adaptée : le projet affiché diffère de ce qui sera écrit.
    adapted: bool,
}

impl Worker {
    fn new(
        backend: Box<dyn Backend>,
        connector: Arc<dyn Connector>,
        location: Location,
        known: Revision,
        timing: Timing,
        out: Outbox,
    ) -> Self {
        Self {
            backend,
            connector,
            location,
            author: String::new(),
            place: None,
            continued: None,
            known: Pulse {
                revision: known,
                // Jamais égal : la première lecture demande la liste des transactions.
                transactions: -1,
            },
            timing,
            out,
            queue: VecDeque::new(),
            last_seq: 0,
            writing: Writing::Ready,
            broken: false,
            offline: false,
            next_poll: Instant::now(),
            catching_up: 0,
            adapted: false,
        }
    }

    fn run(mut self, requests: &Receiver<Request>) {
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
                    self.return_to(place);
                    self.queue.push_back((seq, changes));
                }
                Ok(Request::Load) => self.load(),
                Ok(Request::Retry) => self.writing = Writing::Ready,
                Ok(Request::DiscardAndLoad) => {
                    if let Some((seq, _)) = self.queue.back() {
                        self.last_seq = *seq;
                    }
                    self.queue.clear();
                    self.catching_up = 0;
                    self.adapted = false;
                    self.writing = Writing::Ready;
                    self.load();
                }
                Ok(request) => self.serve(request),
                // Session fermée.
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.write_queue();
            if self.queue.is_empty() && Instant::now() >= self.next_poll {
                self.poll();
            }
        }
        self.finish();
    }

    fn next_deadline(&self) -> Instant {
        if self.queue.is_empty() {
            return self.next_poll;
        }
        match self.writing {
            Writing::Ready => Instant::now(),
            Writing::Busy { retry_at, .. } | Writing::Failed { retry_at } => retry_at,
        }
    }

    /// Écrit dans l'ordre jusqu'au premier échec : un changement ne double jamais le précédent.
    fn write_queue(&mut self) {
        while let Some((seq, changes)) = self.queue.front() {
            let (seq, changes) = (*seq, changes.clone());
            let now = Instant::now();
            let busy_since = match self.writing {
                Writing::Busy { retry_at, .. } | Writing::Failed { retry_at } if retry_at > now => {
                    return;
                }
                Writing::Busy { since, .. } => since,
                _ => now,
            };
            let result = self.ready().and_then(|()| self.write(&changes));
            match result {
                Ok((at, foreign)) => {
                    self.queue.pop_front();
                    self.last_seq = self.last_seq.max(seq);
                    self.writing = Writing::Ready;
                    self.broken = false;
                    self.out.send(Reply::Written { seq, at });
                    self.set_online();
                    self.catching_up = 0;
                    if std::mem::take(&mut self.adapted) || foreign {
                        self.out.send(Reply::RemoteChanged);
                    }
                }
                Err(mut failure) => {
                    let refused = matches!(
                        failure.kind,
                        FailureKind::Stale | FailureKind::TransactionClosed | FailureKind::Conflict
                    );
                    if refused && self.catching_up < MAX_CATCH_UPS {
                        match self.catch_up(failure.kind) {
                            Ok(()) => continue,
                            Err(error) => failure = error,
                        }
                    }
                    let busy = failure.kind == FailureKind::Busy;
                    if busy && now.duration_since(busy_since) < self.timing.busy_patience {
                        self.writing = Writing::Busy {
                            since: busy_since,
                            retry_at: Instant::now() + self.timing.busy_retry,
                        };
                    } else {
                        self.broken = may_be_disconnected(failure.kind);
                        // Le prochain essai pourra de nouveau s'adapter à la base.
                        self.catching_up = 0;
                        self.writing = Writing::Failed {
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
    fn ready(&mut self) -> Result<(), Failure> {
        if !self.connector.is_present(&self.location) {
            return Err(Failure {
                kind: FailureKind::Missing,
                detail: String::new(),
            });
        }
        if self.broken {
            self.backend = self.connector.open(&self.location)?.0;
        }
        Ok(())
    }

    /// Accès en lecture : rouvre la connexion si besoin et patiente si la base est occupée.
    fn read<T>(
        &mut self,
        read: impl Fn(&mut dyn Backend) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let started = Instant::now();
        loop {
            let result = self.ready().and_then(|()| read(&mut *self.backend));
            match result {
                Ok(value) => {
                    self.broken = false;
                    return Ok(value);
                }
                Err(failure) if failure.kind == FailureKind::Busy => {
                    if started.elapsed() >= self.timing.busy_patience {
                        return Err(failure);
                    }
                    thread::sleep(self.timing.busy_retry);
                }
                Err(failure) => {
                    self.broken = may_be_disconnected(failure.kind);
                    return Err(failure);
                }
            }
        }
    }

    fn load(&mut self) {
        // Ce qui est en file doit être écrit d'abord, sinon la lecture l'ignorerait.
        self.write_queue();
        match self.load_place() {
            Ok(snapshot) => {
                self.known.revision = snapshot.main;
                self.out.send(Reply::Loaded {
                    snapshot: Box::new(snapshot),
                    seq: self.last_seq,
                    moved: false,
                });
                self.set_online();
            }
            Err(failure) => {
                self.offline = true;
                self.out.send(Reply::LoadFailed(failure));
            }
        }
    }

    /// Un changement s'écrit là où il a été fait, même si sa transaction vient d'être terminée :
    /// `catch_up` la prolongera. L'envoyer dans la version principale passerait outre l'accord de
    /// l'utilisateur.
    fn return_to(&mut self, place: Option<TransactionId>) {
        if place.is_some() && place == self.continued {
            return;
        }
        if self.place.map(|p| p.id) != place {
            self.place = place.map(|id| Reviewed { id, commits: 0 });
        }
    }

    /// Écrit là où l'on travaille. Vrai si quelqu'un d'autre a écrit entre-temps.
    fn write(&mut self, changes: &ChangeSet) -> Result<(Stamp, bool), Failure> {
        let by = self.signature(String::new());
        let Some(place) = &mut self.place else {
            let commit = self.backend.commit(None, changes, &by)?;
            let foreign = commit.before.number != self.known.revision.number;
            self.known.revision = commit.after;
            return Ok((Stamp::Main(commit.after), foreign));
        };
        let transaction = self.backend.commit_to(*place, changes, &by)?;
        place.commits = transaction.commits;
        Ok((Stamp::Transaction(Box::new(transaction)), false))
    }

    /// La base a refusé un changement car elle a avancé : adapte toute la file à son état actuel.
    fn catch_up(&mut self, kind: FailureKind) -> Result<(), Failure> {
        let target = match self.place {
            None => self.backend.load()?.project,
            Some(place) if kind == FailureKind::TransactionClosed => {
                // Appliquée ou abandonnée ailleurs : rien ne doit entrer dans la version principale
                // sans accord. Le travail continue dans une nouvelle transaction.
                let closed = self.backend.transaction(place.id)?;
                let by = self.signature(closed.transaction.signature.message);
                let fresh = self.backend.begin(&by)?;
                self.place = Some(Reviewed {
                    id: fresh.transaction.id,
                    commits: fresh.transaction.commits,
                });
                self.continued = Some(place.id);
                self.out.send(Reply::Continued);
                // Si elle avait été appliquée, son contenu est déjà là et la fusion le rend vide.
                self.queue.push_front((0, closed.changes));
                fresh.project
            }
            Some(place) => {
                let current = self.backend.transaction(place.id)?;
                self.place = Some(Reviewed {
                    commits: current.transaction.commits,
                    ..place
                });
                current.project
            }
        };
        let (adapted, dropped) = rebase(&target, self.queue.iter().map(|(_, changes)| changes));
        for ((_, changes), adapted) in self.queue.iter_mut().zip(adapted) {
            *changes = adapted;
        }
        self.catching_up += 1;
        self.adapted = true;
        if dropped {
            self.out.send(Reply::Dropped);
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

    fn load_place(&mut self) -> Result<Loaded, Failure> {
        if let Some(place) = self.place {
            let main = self.read(|b| b.pulse())?.revision;
            let snapshot = self.read(|b| b.transaction(place.id))?;
            let status = snapshot.transaction.status;
            if matches!(
                status,
                TransactionStatus::Open | TransactionStatus::Submitted
            ) {
                self.place = Some(Reviewed {
                    commits: snapshot.transaction.commits,
                    ..place
                });
                return Ok(Loaded {
                    copy: snapshot.project.clone(),
                    project: snapshot.project,
                    main,
                    transaction: Some((snapshot.transaction, snapshot.base)),
                });
            }
            self.place = None;
            self.out.send(Reply::Closed(status));
        }
        let snapshot = self.read(|b| b.load())?;
        Ok(Loaded {
            copy: snapshot.project.clone(),
            project: snapshot.project,
            main: snapshot.revision,
            transaction: None,
        })
    }

    fn serve(&mut self, request: Request) {
        // Ces demandes portent sur ce que l'utilisateur voit : tout doit d'abord être écrit.
        self.write_queue();
        let asked = match &request {
            Request::Review(_) => Asked::Review,
            Request::History { .. } => Asked::History,
            Request::AnswerPin(_) => Asked::Pin,
            _ => Asked::Move,
        };
        let result = if self.queue.is_empty() {
            self.try_serve(request)
        } else {
            Err(Failure {
                kind: FailureKind::Busy,
                detail: String::new(),
            })
        };
        if let Err(failure) = result {
            self.out.send(Reply::Refused(asked, failure));
        }
        // Les compteurs ont sans doute bougé.
        self.next_poll = Instant::now();
    }

    fn try_serve(&mut self, request: Request) -> Result<(), Failure> {
        match request {
            Request::Switch(id) => {
                self.go_to(id.map(|id| Reviewed { id, commits: 0 }))?;
            }
            Request::Begin(title) => {
                let by = self.signature(title);
                let id = self.read(|b| b.begin(&by))?.transaction.id;
                self.go_to(Some(Reviewed { id, commits: 0 }))?;
            }
            Request::Review(id) => {
                let main = self.read(|b| b.load())?;
                let transaction = id.map(|id| self.read(|b| b.transaction(id))).transpose()?;
                let data = ReviewData { main, transaction };
                self.out.send(Reply::Review(Box::new(data)));
            }
            Request::Apply(request) => {
                let by = self.signature(request.message);
                let (expected, merged) = (request.expected, &request.merged);
                let commit = self.read(|b| match request.transaction {
                    Some(reviewed) => b.apply(reviewed, expected, merged, &by),
                    None => b.commit(Some(expected), merged, &by),
                })?;
                self.known.revision = commit.after;
                self.out.send(Reply::Applied);
                let applied = request.transaction.map(|r| r.id);
                self.land(self.place.filter(|p| Some(p.id) != applied));
            }
            Request::Discard(id) => {
                self.read(|b| b.discard(id))?;
                self.out.send(Reply::Discarded);
                self.land(self.place.filter(|p| p.id != id));
            }
            Request::History { before } => {
                let main = match before {
                    None => Some(self.read(|b| b.load())?),
                    Some(_) => None,
                };
                let mut commits = self.read(|b| b.history(before, PAGE))?;
                // Un commit arrivé entre les deux lectures serait en trop.
                if let Some(main) = &main {
                    commits.retain(|c| c.revision <= Some(main.revision.number));
                }
                let page = HistoryPage {
                    before,
                    commits,
                    main,
                };
                self.out.send(Reply::History(Box::new(page)));
            }
            Request::AnswerPin(pin) => self.read(|b| b.answer_pin(pin))?,
            // Traitées par `run`.
            Request::Commit { .. } | Request::Load | Request::Retry | Request::DiscardAndLoad => {}
        }
        Ok(())
    }

    /// Change d'endroit et lit le projet qui s'y trouve ; reste sur place si c'est impossible.
    fn go_to(&mut self, place: Option<Reviewed>) -> Result<(), Failure> {
        let previous = std::mem::replace(&mut self.place, place);
        match self.load_place() {
            Ok(snapshot) => {
                self.known.revision = snapshot.main;
                self.out.send(Reply::Loaded {
                    snapshot: Box::new(snapshot),
                    seq: self.last_seq,
                    moved: true,
                });
                Ok(())
            }
            Err(failure) => {
                self.place = previous;
                Err(failure)
            }
        }
    }

    /// Comme `go_to`, après une écriture faite : il n'y a plus rien à refuser. Si la lecture
    /// échoue, elle sera refaite.
    fn land(&mut self, place: Option<Reviewed>) {
        if let Err(failure) = self.go_to(place) {
            self.place = place;
            self.offline = true;
            self.out.send(Reply::LoadFailed(failure));
        }
    }

    /// Compare les compteurs de la base à ceux que l'on connaît.
    fn watch(&mut self) -> Result<(), Failure> {
        let pulse = self.read(|b| b.pulse())?;
        if pulse.revision.number != self.known.revision.number {
            self.known.revision = pulse.revision;
            self.out.send(Reply::MainMoved(pulse.revision));
            if self.place.is_none() {
                self.out.send(Reply::RemoteChanged);
            }
        }
        if pulse.transactions != self.known.transactions {
            let transactions = self.read(|b| b.transactions())?;
            self.known.transactions = pulse.transactions;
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
        match self.watch() {
            Ok(()) => self.set_online(),
            Err(failure) => {
                if !std::mem::replace(&mut self.offline, true) {
                    self.out.send(Reply::Connection(Some(failure)));
                }
            }
        }
        self.next_poll = Instant::now() + self.timing.poll;
    }

    fn set_online(&mut self) {
        if std::mem::take(&mut self.offline) {
            self.out.send(Reply::Connection(None));
        }
    }

    /// Dernières écritures avant l'arrêt. Un échec déjà signalé a droit à un seul essai de plus.
    fn finish(mut self) {
        self.writing = Writing::Ready;
        loop {
            self.write_queue();
            match self.writing {
                Writing::Busy { .. } => thread::sleep(self.timing.busy_retry),
                _ => break,
            }
        }
    }
}

/// Une erreur de la base elle-même, et non un refus : la connexion est peut-être morte.
fn may_be_disconnected(kind: FailureKind) -> bool {
    matches!(
        kind,
        FailureKind::Connection | FailureKind::Other | FailureKind::Corrupt | FailureKind::Missing
    )
}
