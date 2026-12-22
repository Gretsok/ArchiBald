//! Projet ouvert : état en mémoire, écritures en attente et synchronisation.

pub mod analysis;
pub mod backend;
mod rebase;
pub mod worker;

use crate::replay::{ChangeBatch, ReplacedProject};
use analysis::{Baseline, ExportSpec, Exported, Findings, Job, Report};
use archibald_core::{ChangeSet, Command, CommandError, EntityId, Project, Workspace};
use archibald_store::{Location, Revision, Transaction, TransactionId, TransactionStatus};
use backend::{Connector, Failure, FailureKind};
use std::{
    collections::HashSet,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};
use worker::{
    HistoryPage, InterfaceWaker, LoadedProject, MergeToApply, OpenRequest, Reply, Request,
    RequestKind, ReviewSnapshots, StoreTiming, WrittenVersion, is_in_progress,
};

/// Pourquoi le projet ouvert ne peut pas être modifié ici.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnly {
    /// Il vient d'une version plus ancienne, et l'utilisateur a choisi de ne pas le mettre à jour.
    Outdated,
    /// Une version plus récente l'a mis à jour pendant qu'il était ouvert ici ; `lost` étapes
    /// faites ici n'avaient pas encore été écrites, et ne le seront pas.
    Newer { lost: u64 },
}

/// Ouverture en cours dans le fil de la base.
pub struct Opening {
    pub location: Location,
    read_only: bool,
    tx: Sender<Request>,
    rx: Receiver<Reply>,
    wake: InterfaceWaker,
}

pub enum OpeningState {
    Pending(Opening),
    Ready(Box<Session>),
    Failed(Failure),
}

impl Opening {
    pub fn start(
        start: OpenRequest,
        connector: Arc<dyn Connector>,
        timing: StoreTiming,
        wake: InterfaceWaker,
        author: String,
    ) -> Self {
        let location = start.location().clone();
        let read_only = matches!(start, OpenRequest::ReadOnly(_));
        let (tx, rx) = worker::spawn(start, connector, timing, wake.clone(), author);
        Self {
            location,
            read_only,
            tx,
            rx,
            wake,
        }
    }

    pub fn poll(self) -> OpeningState {
        match self.rx.try_recv() {
            Ok(Reply::Opened(loaded)) => {
                let (jobs, reports) = analysis::spawn(self.wake);
                let _ = jobs.send(Job::Load {
                    epoch: 0,
                    project: Box::new(loaded.copy),
                    base: None,
                    baseline: Baseline::None,
                });
                OpeningState::Ready(Box::new(Session {
                    workspace: Workspace::new(loaded.project),
                    location: self.location,
                    tx: self.tx,
                    rx: self.rx,
                    last_sent: 0,
                    last_written: 0,
                    revision: loaded.main,
                    displayed_revision: loaded.main.number,
                    failure: None,
                    offline: None,
                    has_unread_changes: false,
                    reading: false,
                    refreshing: false,
                    epoch: 0,
                    transaction: None,
                    transactions: Vec::new(),
                    knows_transactions: false,
                    announced_ai_work: HashSet::new(),
                    entering_to_replay: None,
                    removed_reappeared: false,
                    moving: false,
                    has_moved: false,
                    reload_is_ours: false,
                    events: Vec::new(),
                    jobs,
                    reports,
                    findings: None,
                    exported: None,
                    read_only: self.read_only.then_some(ReadOnly::Outdated),
                }))
            }
            Ok(Reply::OpenFailed(failure)) => OpeningState::Failed(failure),
            Ok(_) | Err(TryRecvError::Empty) => OpeningState::Pending(self),
            Err(TryRecvError::Disconnected) => {
                OpeningState::Failed(Failure::other("store thread stopped"))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStatus {
    Saved,
    Saving,
    Failed,
    Offline,
}

pub struct Session {
    pub location: Location,
    workspace: Workspace,
    tx: Sender<Request>,
    rx: Receiver<Reply>,
    /// Numéros du dernier changement envoyé et du dernier changement écrit.
    last_sent: u64,
    last_written: u64,
    revision: Revision,
    failure: Option<Failure>,
    offline: Option<Failure>,
    /// La base contient des changements que nous n'avons pas encore lus.
    has_unread_changes: bool,
    /// Une lecture de la base est demandée.
    reading: bool,
    /// L'utilisateur a demandé de relire la base ; vrai jusqu'à ce que la lecture soit montrée ou
    /// ait échoué.
    refreshing: bool,
    /// Révision de la version principale que reflète le projet affiché, écritures d'ici
    /// comprises : l'écart avec `revision` compte ce que d'autres ont publié depuis.
    displayed_revision: i64,
    epoch: u64,
    /// La transaction où l'on travaille.
    transaction: Option<Transaction>,
    /// Transactions en cours.
    transactions: Vec<Transaction>,
    /// La liste des transactions a été lue au moins une fois : la suite est nouvelle.
    knows_transactions: bool,
    /// Transactions où l'on a déjà dit qu'une IA travaille.
    announced_ai_work: HashSet<TransactionId>,
    /// Transaction où l'on entre pour voir ce qui s'y est fait depuis son départ.
    entering_to_replay: Option<TransactionId>,
    /// Des éléments supprimés viennent de revenir dans `project_with_removed`, pour mémoire.
    removed_reappeared: bool,
    /// Un changement d'endroit est demandé : rien ne doit être modifié d'ici là.
    moving: bool,
    /// Le fil de la base a changé d'endroit ; reste à afficher le projet qui s'y trouve.
    has_moved: bool,
    /// La prochaine lecture répond à ce que l'utilisateur vient de demander ici : fusion appliquée
    /// ou changements abandonnés.
    reload_is_ours: bool,
    events: Vec<SessionEvent>,
    jobs: Sender<Job>,
    reports: Receiver<Report>,
    findings: Option<Box<Findings>>,
    /// Dernier export reçu, qui peut ne plus correspondre au projet affiché.
    exported: Option<Box<Exported>>,
    /// Plus rien n'est envoyé à la base : chaque modification est ignorée. L'interface le dit
    /// avant d'en arriver là.
    read_only: Option<ReadOnly>,
}

/// Le projet affiché vient d'être remplacé.
pub struct Reloaded {
    /// On a changé d'endroit, ou appliqué une fusion : rien n'est venu d'ailleurs.
    pub place_changed: bool,
    /// On entre dans une transaction pour la regarder depuis son départ.
    pub from_base: bool,
    /// Ce qui était affiché.
    pub replaced: ReplacedProject,
    /// Époque du projet qui l'a remplacé en premier ; les suivants ont suivi dans la même image.
    pub epoch: u64,
}

/// Réponses ponctuelles du fil de la base, à traiter une fois.
pub enum SessionEvent {
    /// Ce qu'une version venue d'ailleurs a changé ; suit un `Reloaded` sans déplacement, ou
    /// l'entrée dans une transaction que l'on veut regarder.
    ChangedElsewhere(Box<ChangeBatch>),
    /// Une IA écrit dans cette transaction, où l'on n'est pas. Une fois par transaction.
    AiWorking(Transaction),
    /// Transactions soumises depuis la dernière fois.
    TransactionsSubmitted(Vec<Transaction>),
    /// La transaction ouverte a été terminée ailleurs : retour à la version principale.
    TransactionClosed(TransactionStatus),
    /// Elle l'a été alors que des changements attendaient : ils continuent dans une nouvelle.
    ContinuedInNewTransaction,
    /// Un changement fait ici ne pouvait plus s'appliquer à ce que d'autres ont écrit.
    ChangeDropped,
    ReviewReady(Box<ReviewSnapshots>),
    HistoryRead(Box<HistoryPage>),
    /// La fusion relue est écrite dans la version principale.
    MergeApplied,
    TransactionDiscarded,
    /// Cette demande a échoué ; rien n'a changé.
    RequestRefused(RequestKind, Failure),
    /// Proposer de figer le projet sur cette version : base d'équipe, à son responsable, une fois.
    PinOffered(archibald_store::PinnedVersion),
    /// Le rafraîchissement demandé n'a rien trouvé de nouveau. S'il a trouvé quelque chose,
    /// `ChangedElsewhere` le dit.
    AlreadyUpToDate,
    /// Le rafraîchissement demandé n'a pas pu lire la base.
    RefreshFailed(Failure),
}

impl Session {
    pub fn project(&self) -> &Project {
        self.workspace.project()
    }

    /// Change à chaque modification du projet : sert de clé aux calculs mis en cache.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Résultat du dernier contrôle, qui peut dater d'avant les dernières modifications. `None`
    /// tant que le premier n'est pas fini.
    pub fn findings(&self) -> Option<&Findings> {
        self.findings.as_deref()
    }

    /// Le projet tel que le graphe le montre : avec ce que la transaction ouverte a supprimé.
    pub fn project_with_removed(&self) -> &Project {
        let shown = self.findings().and_then(|f| f.with_removed.as_deref());
        shown.unwrap_or_else(|| self.project())
    }

    /// Montré pour mémoire : la transaction ouverte l'a supprimé.
    pub fn is_removed(&self, id: EntityId) -> bool {
        self.project().entity(id).is_none() && self.project_with_removed().entity(id).is_some()
    }

    /// Vrai si `findings` correspond au projet affiché.
    pub fn has_current_findings(&self) -> bool {
        self.findings().is_some_and(|f| f.epoch == self.epoch)
    }

    /// Demande l'export du projet affiché ; il est écrit par le fil des contrôles, qui en tient
    /// une copie à jour.
    pub fn ask_export(&mut self, spec: ExportSpec) {
        let epoch = self.epoch;
        let _ = self.jobs.send(Job::Export { epoch, spec });
    }

    /// L'export demandé, s'il est prêt et décrit bien le projet affiché.
    pub fn exported(&self, spec: ExportSpec) -> Option<&str> {
        let exported = self.exported.as_deref()?;
        let current = exported.epoch == self.epoch && exported.spec == spec;
        current.then_some(exported.text.as_str())
    }

    pub fn can_undo(&self) -> bool {
        self.workspace.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.workspace.can_redo()
    }

    /// Révision de la version principale.
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// Dernière écriture à l'endroit où l'on travaille.
    pub fn updated_at_ms(&self) -> i64 {
        let here = self.transaction.as_ref().map(|t| t.updated_at_ms);
        here.unwrap_or(self.revision.updated_at_ms)
    }

    pub fn transaction(&self) -> Option<&Transaction> {
        self.transaction.as_ref()
    }

    /// Où l'on travaille ; `None` : dans la version principale.
    pub fn transaction_id(&self) -> Option<TransactionId> {
        self.transaction.as_ref().map(|t| t.id)
    }

    /// Transactions en cours.
    pub fn transactions(&self) -> &[Transaction] {
        &self.transactions
    }

    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// Vrai si `project_with_removed` vient de retrouver des éléments supprimés, depuis le dernier appel.
    pub fn take_removed_reappeared(&mut self) -> bool {
        std::mem::take(&mut self.removed_reappeared)
    }

    pub fn take_events(&mut self) -> Vec<SessionEvent> {
        std::mem::take(&mut self.events)
    }

    /// Va travailler dans cette transaction, ou dans la version principale.
    pub fn move_to(&mut self, to: Option<TransactionId>) {
        self.request_move(Request::Switch(to));
    }

    /// Entre dans cette transaction ; `SessionEvent::ChangedElsewhere` dira ce qui s'y est fait
    /// depuis son départ.
    pub fn enter_and_replay(&mut self, id: TransactionId) {
        self.entering_to_replay = Some(id);
        self.move_to(Some(id));
    }

    pub fn begin_transaction(&mut self, title: String) {
        self.request_move(Request::Begin(title));
    }

    /// En lecture seule, on peut encore aller voir ailleurs, mais rien écrire.
    fn request_move(&mut self, request: Request) {
        if self.read_only.is_some() && !matches!(request, Request::Switch(_)) {
            return;
        }
        self.moving = self.tx.send(request).is_ok();
    }

    pub fn ask_review(&mut self, id: Option<TransactionId>) {
        let _ = self.tx.send(Request::Review(id));
    }

    pub fn ask_history(&mut self, before: Option<i64>) {
        let _ = self.tx.send(Request::History { before });
    }

    pub fn apply_merge(&mut self, application: MergeToApply) {
        self.request_move(Request::Apply(Box::new(application)));
    }

    /// Fige le projet sur `pin`, ou le laisse libre ; la question ne sera plus posée.
    pub fn answer_pin(&mut self, pin: Option<archibald_store::PinnedVersion>) {
        let _ = self.tx.send(Request::AnswerPin(pin));
    }

    pub fn discard_transaction(&mut self, id: TransactionId) {
        self.request_move(Request::Discard(id));
    }

    pub fn write_failure(&self) -> Option<&Failure> {
        self.failure.as_ref()
    }

    pub fn read_only(&self) -> Option<ReadOnly> {
        self.read_only
    }

    /// Le format du projet est plus récent que celui de cette version : ce qui reste à écrire ne
    /// le sera jamais, et réessayer n'y changerait rien.
    fn become_read_only(&mut self) {
        if matches!(self.read_only, Some(ReadOnly::Newer { .. })) {
            return;
        }
        let lost = self.unwritten_count();
        self.last_written = self.last_sent;
        self.failure = None;
        self.offline = None;
        self.has_unread_changes = false;
        self.read_only = Some(ReadOnly::Newer { lost });
        // Le fil oublie sa file d'attente ; la relecture qui suit échoue sans conséquence.
        let _ = self.tx.send(Request::DiscardAndLoad);
    }

    pub fn connection_failure(&self) -> Option<&Failure> {
        self.offline.as_ref()
    }

    /// Nombre d'étapes pas encore écrites.
    pub fn unwritten_count(&self) -> u64 {
        self.last_sent - self.last_written
    }

    pub fn status(&self) -> SyncStatus {
        if self.failure.is_some() {
            SyncStatus::Failed
        } else if self.offline.is_some() {
            SyncStatus::Offline
        } else if self.unwritten_count() > 0 {
            SyncStatus::Saving
        } else {
            SyncStatus::Saved
        }
    }

    pub fn execute(&mut self, command: Command) -> Result<ChangeSet, CommandError> {
        if self.read_only.is_some() {
            return Ok(ChangeSet(Vec::new()));
        }
        let changes = self.workspace.execute(command)?;
        self.record_changes(&changes);
        Ok(changes)
    }

    /// Vrai si quelque chose a été annulé.
    pub fn undo(&mut self) -> bool {
        if self.read_only.is_some() {
            return false;
        }
        let changes = self.workspace.undo();
        changes.inspect(|c| self.record_changes(c)).is_some()
    }

    /// Vrai si quelque chose a été rétabli.
    pub fn redo(&mut self) -> bool {
        if self.read_only.is_some() {
            return false;
        }
        let changes = self.workspace.redo();
        changes.inspect(|c| self.record_changes(c)).is_some()
    }

    fn record_changes(&mut self, changes: &ChangeSet) {
        if changes.is_empty() {
            return;
        }
        self.epoch += 1;
        let _ = self.jobs.send(Job::Change {
            epoch: self.epoch,
            changes: changes.clone(),
        });
        if let Some(findings) = &mut self.findings {
            findings.apply_changes(changes);
        }
        self.drop_missing_diagnostics();
        self.last_sent += 1;
        let request = Request::Commit {
            seq: self.last_sent,
            place: self.transaction_id(),
            changes: changes.clone(),
        };
        if self.tx.send(request).is_err() {
            self.failure = Some(Failure::other("store thread stopped"));
        }
    }

    pub fn retry_writes(&mut self) {
        self.failure = None;
        let _ = self.tx.send(Request::Retry);
    }

    /// Relit tout de suite la base, sans attendre la prochaine surveillance : un collègue vient
    /// peut-être d'écrire. Ce qui attend d'être écrit l'est d'abord, par le fil de la base, dans
    /// l'ordre ; rien n'est perdu. Dans une transaction, c'est elle qui est relue, avec la
    /// révision de la version principale : rien n'est appliqué ni fusionné.
    pub fn refresh(&mut self) {
        if self.refreshing || self.moving {
            return;
        }
        self.refreshing = self.tx.send(Request::Load).is_ok();
        // La surveillance n'en demande pas une seconde pendant celle-ci.
        self.reading |= self.refreshing;
    }

    /// Un rafraîchissement demandé est en cours.
    pub fn is_refreshing(&self) -> bool {
        self.refreshing
    }

    /// La base contient des changements venus d'ailleurs, pas encore affichés (par exemple
    /// pendant une saisie).
    pub fn has_changes_to_show(&self) -> bool {
        self.has_unread_changes && self.read_only.is_none()
    }

    /// Combien de changements de la version principale attendent d'être affichés, quand la
    /// session le sait : au moins un dès qu'elle sait que la base a avancé.
    pub fn unread_change_count(&self) -> Option<i64> {
        let behind = self.revision.number - self.displayed_revision;
        self.has_changes_to_show().then_some(behind.max(1))
    }

    /// Renonce aux changements non écrits et relit la base.
    pub fn discard_unwritten(&mut self) {
        self.failure = None;
        self.last_written = self.last_sent;
        self.reading = true;
        self.reload_is_ours = true;
        let _ = self.tx.send(Request::DiscardAndLoad);
    }

    /// Traite les réponses du fil. Avec `may_reload`, remplace le projet si la base en contient une
    /// version plus récente ; renvoie alors l'ancien, pour dire ce qui a changé.
    ///
    /// Une lecture n'est acceptée que si rien n'a été modifié ici depuis qu'elle a été faite ;
    /// sinon elle est refaite plus tard.
    pub fn poll(&mut self, may_reload: bool) -> Option<Reloaded> {
        let mut replaced: Option<Reloaded> = None;
        while let Ok(reply) = self.rx.try_recv() {
            // Le premier dit ce qui était affiché, sauf si l'on a changé d'endroit depuis.
            if let Some(new) = self.receive_reply(reply, may_reload)
                && (new.place_changed || replaced.is_none())
            {
                replaced = Some(new);
            }
        }
        while let Ok(report) = self.reports.try_recv() {
            match report {
                Report::Changed(batch) => self.events.push(SessionEvent::ChangedElsewhere(batch)),
                Report::Exported(exported) => self.exported = Some(exported),
                Report::Findings(mut findings) => {
                    if findings.epoch != self.epoch
                        && let Some(previous) = &mut self.findings
                    {
                        findings.keep_displayed_marks(previous);
                    }
                    let old = self.findings.as_ref().map(|f| &f.with_removed);
                    let new = &findings.with_removed;
                    self.removed_reappeared |= new.is_some() && old != Some(new);
                    self.findings = Some(findings);
                    self.drop_missing_diagnostics();
                }
            }
        }
        let free = !self.moving || self.has_moved;
        let wants_load = self.has_unread_changes && !self.reading && free && self.offline.is_none();
        if wants_load && self.unwritten_count() == 0 && may_reload {
            self.reading = self.tx.send(Request::Load).is_ok();
        }
        replaced
    }

    fn receive_reply(&mut self, reply: Reply, may_reload: bool) -> Option<Reloaded> {
        let newer = |failure: &Failure| failure.kind == FailureKind::NewerSchema;
        match &reply {
            Reply::WriteFailed(f)
            | Reply::LoadFailed(f)
            | Reply::Refused(_, f)
            | Reply::Connection(Some(f))
                if newer(f) =>
            {
                if let Reply::Refused(RequestKind::Move, _) = reply {
                    self.moving = false;
                }
                self.reading = false;
                self.refreshing = false;
                self.become_read_only();
                return None;
            }
            _ => {}
        }
        match reply {
            Reply::Written { seq, at } => {
                self.last_written = self.last_written.max(seq);
                match (at, &mut self.transaction) {
                    (WrittenVersion::Main(revision), _) => {
                        self.displayed_revision = self.displayed_revision.max(revision.number);
                        self.revision = revision;
                    }
                    (WrittenVersion::Transaction(info), Some(open)) if open.id == info.id => {
                        *open = *info;
                    }
                    (WrittenVersion::Transaction(_), _) => {}
                }
                self.failure = None;
            }
            // Un échec peut arriver après que l'on a renoncé à ce qu'il concernait.
            Reply::WriteFailed(failure) if self.unwritten_count() > 0 => {
                self.failure = Some(failure)
            }
            Reply::WriteFailed(_) => {}
            Reply::RemoteChanged => self.has_unread_changes = true,
            Reply::MainMoved(revision) => self.revision = revision,
            Reply::Transactions(list) => self.receive_transactions(list),
            Reply::Notify(event) => self.events.push(event),
            // `moving` reste vrai jusqu'à la lecture du projet, qui suit toujours.
            Reply::Applied => {
                self.reload_is_ours = true;
                self.has_moved = true;
                self.events.push(SessionEvent::MergeApplied);
            }
            Reply::Discarded => {
                self.has_moved = true;
                self.events.push(SessionEvent::TransactionDiscarded);
            }
            Reply::Refused(kind, failure) => {
                if kind == RequestKind::Move {
                    self.moving = false;
                    self.entering_to_replay = None;
                }
                self.events
                    .push(SessionEvent::RequestRefused(kind, failure));
            }
            Reply::Connection(offline) => self.offline = offline,
            Reply::LoadFailed(failure) => {
                self.reading = false;
                if std::mem::take(&mut self.refreshing) {
                    self.events
                        .push(SessionEvent::RefreshFailed(failure.clone()));
                }
                self.offline = Some(failure);
                self.has_unread_changes = true;
            }
            Reply::Loaded {
                snapshot,
                seq,
                place_changed,
            } => {
                self.reading = false;
                self.has_moved |= place_changed;
                self.has_unread_changes =
                    seq != self.last_sent || self.unwritten_count() > 0 || !may_reload;
                // Sinon, la surveillance relira plus tard ; le rafraîchissement reste en cours.
                if !self.has_unread_changes {
                    if std::mem::take(&mut self.has_moved) {
                        self.moving = false;
                    }
                    let replaced = self.replace_project(*snapshot);
                    if std::mem::take(&mut self.refreshing) && replaced.is_none() {
                        self.events.push(SessionEvent::AlreadyUpToDate);
                    }
                    return replaced;
                }
            }
            Reply::Opened(_) | Reply::OpenFailed(_) => {}
        }
        None
    }

    fn replace_project(&mut self, loaded: LoadedProject) -> Option<Reloaded> {
        self.revision = loaded.main;
        self.displayed_revision = loaded.main.number;
        let here = self.transaction_id();
        let (transaction, base) = loaded.transaction.unzip();
        let there = transaction.as_ref().map(|t: &Transaction| t.id);
        self.transaction = transaction;
        let place_changed = std::mem::take(&mut self.reload_is_ours) || here != there;
        if !place_changed && loaded.project == *self.project() {
            return None;
        }
        let to_replay = self.entering_to_replay.take();
        let from_base = place_changed && there.is_some() && there == to_replay;
        let workspace = std::mem::replace(&mut self.workspace, Workspace::new(loaded.project));
        self.epoch += 1;
        let _ = self.jobs.send(Job::Load {
            epoch: self.epoch,
            project: Box::new(loaded.copy),
            base: base.map(Box::new),
            baseline: match (place_changed, from_base) {
                (_, true) => Baseline::TransactionBase,
                (true, false) => Baseline::None,
                (false, false) => Baseline::PreviousVersion,
            },
        });
        // Marques d'une autre version : mieux vaut rien, le temps du calcul.
        let marked = self.findings.as_mut().map(|f| f.take_transaction_marks());
        let (marks, with_removed) = marked.unwrap_or_default();
        self.drop_missing_diagnostics();
        Some(Reloaded {
            place_changed,
            from_base,
            replaced: ReplacedProject {
                workspace,
                with_removed,
                marks,
            },
            epoch: self.epoch,
        })
    }

    fn drop_missing_diagnostics(&mut self) {
        if let Some(findings) = &mut self.findings {
            findings.drop_missing_diagnostics(self.workspace.project());
        }
    }

    fn receive_transactions(&mut self, list: Vec<Transaction>) {
        let is_submitted = |t: &Transaction| t.status == TransactionStatus::Submitted;
        let was_submitted = |t: &Transaction| {
            let mut known = self.transactions.iter();
            known.any(|known| known.id == t.id && is_submitted(known))
        };
        // À l'ouverture du projet, celles qui attendaient déjà comptent comme nouvelles.
        let new = list.iter().filter(|t| is_submitted(t) && !was_submitted(t));
        let new: Vec<_> = new.cloned().collect();
        if !new.is_empty() {
            self.events.push(SessionEvent::TransactionsSubmitted(new));
        }
        self.announced_ai_work.extend(self.transaction_id());
        for transaction in &list {
            let known = self.transactions.iter().find(|k| k.id == transaction.id);
            let advanced = known.is_none_or(|k| k.commits != transaction.commits);
            // Une IA rapide a pu la soumettre entre deux lectures.
            let working = transaction.has_ai_commits
                && is_in_progress(transaction.status)
                && advanced
                && self.knows_transactions;
            if working && self.announced_ai_work.insert(transaction.id) {
                self.events
                    .push(SessionEvent::AiWorking(transaction.clone()));
            }
        }
        self.knows_transactions = true;
        self.transactions = list;
    }

    /// Attend au plus `patience` que tout soit écrit. Faux s'il reste des changements ; la session
    /// reste alors utilisable, pour laisser choisir entre réessayer et renoncer.
    pub fn wait_until_written(&mut self, patience: Duration) -> bool {
        let deadline = Instant::now() + patience;
        while self.unwritten_count() > 0 && self.failure.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(reply) => drop(self.receive_reply(reply, false)),
                Err(_) => break,
            }
        }
        self.unwritten_count() == 0
    }
}

#[cfg(test)]
mod tests;
