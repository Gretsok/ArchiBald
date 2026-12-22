//! Projet ouvert : état en mémoire, écritures en attente et synchronisation.

pub mod analysis;
pub mod backend;
mod rebase;
pub mod worker;

use crate::live::{Previous, Story};
use analysis::{ExportSpec, Exported, Findings, Job, Report, Tell};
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
    Application, Asked, HistoryPage, Loaded, Reply, Request, ReviewData, Stamp, Start, Timing,
    Waker,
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
    wake: Waker,
}

pub enum OpeningState {
    Pending(Opening),
    Ready(Box<Session>),
    Failed(Failure),
}

impl Opening {
    pub fn start(
        start: Start,
        connector: Arc<dyn Connector>,
        timing: Timing,
        wake: Waker,
        author: String,
    ) -> Self {
        let location = start.location().clone();
        let read_only = matches!(start, Start::ReadOnly(_));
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
                    tell: Tell::Nothing,
                });
                OpeningState::Ready(Box::new(Session {
                    workspace: Workspace::new(loaded.project),
                    location: self.location,
                    tx: self.tx,
                    rx: self.rx,
                    sent: 0,
                    acked: 0,
                    revision: loaded.main,
                    shown_main: loaded.main.number,
                    failure: None,
                    offline: None,
                    stale: false,
                    loading: false,
                    refreshing: false,
                    epoch: 0,
                    transaction: None,
                    transactions: Vec::new(),
                    listed: false,
                    announced: HashSet::new(),
                    watching: None,
                    restored: false,
                    moving: false,
                    landing: false,
                    expected: false,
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
    sent: u64,
    acked: u64,
    revision: Revision,
    failure: Option<Failure>,
    offline: Option<Failure>,
    /// La base contient des changements que nous n'avons pas encore lus.
    stale: bool,
    loading: bool,
    /// L'utilisateur a demandé de relire la base ; vrai jusqu'à ce que la lecture soit montrée ou
    /// ait échoué.
    refreshing: bool,
    /// Révision de la version principale que reflète le projet affiché, écritures d'ici
    /// comprises : l'écart avec `revision` compte ce que d'autres ont publié depuis.
    shown_main: i64,
    epoch: u64,
    /// La transaction où l'on travaille.
    transaction: Option<Transaction>,
    /// Transactions en cours.
    transactions: Vec<Transaction>,
    /// La liste des transactions a été lue au moins une fois : la suite est nouvelle.
    listed: bool,
    /// Transactions où l'on a déjà dit qu'une IA travaille.
    announced: HashSet<TransactionId>,
    /// Transaction où l'on entre pour voir ce qui s'y est fait depuis son départ.
    watching: Option<TransactionId>,
    /// Des éléments supprimés viennent de revenir dans `shown`, pour mémoire.
    restored: bool,
    /// Un changement d'endroit est demandé : rien ne doit être modifié d'ici là.
    moving: bool,
    /// Le fil de la base a changé d'endroit ; reste à afficher le projet qui s'y trouve.
    landing: bool,
    /// La prochaine lecture répond à ce que l'utilisateur vient de demander ici : fusion appliquée
    /// ou changements abandonnés.
    expected: bool,
    events: Vec<Event>,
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
    pub moved: bool,
    /// On entre dans une transaction pour la regarder depuis son départ.
    pub watched: bool,
    /// Ce qui était affiché.
    pub previous: Previous,
    /// Époque du projet qui l'a remplacé en premier ; les suivants ont suivi dans la même image.
    pub since: u64,
}

/// Réponses ponctuelles du fil de la base, à traiter une fois.
pub enum Event {
    /// Ce qu'une version venue d'ailleurs a changé ; suit un `Reloaded` sans déplacement, ou
    /// l'entrée dans une transaction que l'on veut regarder.
    Changed(Box<Story>),
    /// Une IA écrit dans cette transaction, où l'on n'est pas. Une fois par transaction.
    AiWorking(Transaction),
    /// Transactions soumises depuis la dernière fois.
    Submitted(Vec<Transaction>),
    Closed(TransactionStatus),
    Continued,
    /// Un changement fait ici n'a pas pu être gardé.
    Dropped,
    Review(Box<ReviewData>),
    History(Box<HistoryPage>),
    Applied,
    Discarded,
    Refused(Asked, Failure),
    /// Proposer de figer le projet sur cette version : base d'équipe, à son responsable, une fois.
    OfferPin(archibald_store::Pin),
    /// Le rafraîchissement demandé n'a rien trouvé de nouveau. S'il a trouvé quelque chose,
    /// `Changed` le dit.
    UpToDate,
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
    pub fn shown(&self) -> &Project {
        let shown = self.findings().and_then(|f| f.with_removed.as_deref());
        shown.unwrap_or_else(|| self.project())
    }

    /// Montré pour mémoire : la transaction ouverte l'a supprimé.
    pub fn is_removed(&self, id: EntityId) -> bool {
        self.project().get(id).is_none() && self.shown().get(id).is_some()
    }

    /// Vrai si `findings` correspond au projet affiché.
    pub fn is_examined(&self) -> bool {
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

    pub fn transactions(&self) -> &[Transaction] {
        &self.transactions
    }

    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// Vrai si `shown` vient de retrouver des éléments supprimés, depuis le dernier appel.
    pub fn take_restored(&mut self) -> bool {
        std::mem::take(&mut self.restored)
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Va travailler dans cette transaction, ou dans la version principale.
    pub fn switch(&mut self, to: Option<TransactionId>) {
        self.move_with(Request::Switch(to));
    }

    /// Entre dans cette transaction ; `Event::Changed` racontera ce qui s'y est fait depuis son
    /// départ.
    pub fn watch(&mut self, id: TransactionId) {
        self.watching = Some(id);
        self.switch(Some(id));
    }

    pub fn begin(&mut self, title: String) {
        if self.read_only.is_some() {
            return;
        }
        self.move_with(Request::Begin(title));
    }

    fn move_with(&mut self, request: Request) {
        self.moving = self.tx.send(request).is_ok();
    }

    pub fn ask_review(&mut self, id: Option<TransactionId>) {
        let _ = self.tx.send(Request::Review(id));
    }

    pub fn ask_history(&mut self, before: Option<i64>) {
        let _ = self.tx.send(Request::History { before });
    }

    pub fn apply(&mut self, application: Application) {
        if self.read_only.is_some() {
            return;
        }
        self.move_with(Request::Apply(Box::new(application)));
    }

    /// Fige le projet sur `pin`, ou le laisse libre ; la question ne sera plus posée.
    pub fn answer_pin(&mut self, pin: Option<archibald_store::Pin>) {
        let _ = self.tx.send(Request::AnswerPin(pin));
    }

    pub fn discard_transaction(&mut self, id: TransactionId) {
        if self.read_only.is_some() {
            return;
        }
        self.move_with(Request::Discard(id));
    }

    pub fn failure(&self) -> Option<&Failure> {
        self.failure.as_ref()
    }

    pub fn read_only(&self) -> Option<ReadOnly> {
        self.read_only
    }

    /// Le format du projet est plus récent que celui de cette version : ce qui reste à écrire ne
    /// le sera jamais, et réessayer n'y changerait rien.
    fn outdated_by_newer(&mut self) {
        if matches!(self.read_only, Some(ReadOnly::Newer { .. })) {
            return;
        }
        let lost = self.pending();
        self.acked = self.sent;
        self.failure = None;
        self.offline = None;
        self.stale = false;
        self.read_only = Some(ReadOnly::Newer { lost });
        // Le fil oublie sa file d'attente ; la relecture qui suit échoue sans conséquence.
        let _ = self.tx.send(Request::DiscardAndLoad);
    }

    pub fn offline(&self) -> Option<&Failure> {
        self.offline.as_ref()
    }

    /// Nombre d'étapes pas encore écrites.
    pub fn pending(&self) -> u64 {
        self.sent - self.acked
    }

    pub fn status(&self) -> SyncStatus {
        if self.failure.is_some() {
            SyncStatus::Failed
        } else if self.offline.is_some() {
            SyncStatus::Offline
        } else if self.pending() > 0 {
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
        self.send(&changes);
        Ok(changes)
    }

    pub fn undo(&mut self) {
        if self.read_only.is_some() {
            return;
        }
        if let Some(changes) = self.workspace.undo() {
            self.send(&changes);
        }
    }

    pub fn redo(&mut self) {
        if self.read_only.is_some() {
            return;
        }
        if let Some(changes) = self.workspace.redo() {
            self.send(&changes);
        }
    }

    fn send(&mut self, changes: &ChangeSet) {
        if changes.is_empty() {
            return;
        }
        self.epoch += 1;
        let _ = self.jobs.send(Job::Change {
            epoch: self.epoch,
            changes: changes.clone(),
        });
        if let Some(findings) = &mut self.findings {
            findings.follow(changes);
        }
        self.forget_missing();
        self.sent += 1;
        let request = Request::Commit {
            seq: self.sent,
            place: self.transaction.as_ref().map(|t| t.id),
            changes: changes.clone(),
        };
        if self.tx.send(request).is_err() {
            self.failure = Some(Failure::other("store thread stopped"));
        }
    }

    pub fn retry(&mut self) {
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
        self.loading |= self.refreshing;
    }

    /// Un rafraîchissement demandé est en cours.
    pub fn is_refreshing(&self) -> bool {
        self.refreshing
    }

    /// La base contient des changements venus d'ailleurs, pas encore affichés (par exemple
    /// pendant une saisie).
    pub fn knows_newer(&self) -> bool {
        self.stale && self.read_only.is_none()
    }

    /// Combien de changements de la version principale attendent d'être affichés, quand la
    /// session le sait : au moins un dès qu'elle sait que la base a avancé.
    pub fn newer_count(&self) -> Option<i64> {
        let behind = self.revision.number - self.shown_main;
        self.knows_newer().then_some(behind.max(1))
    }

    /// Renonce aux changements non écrits et relit la base.
    pub fn discard_unwritten(&mut self) {
        self.failure = None;
        self.acked = self.sent;
        self.loading = true;
        self.expected = true;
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
            if let Some(new) = self.receive(reply, may_reload) {
                let moved = new.moved;
                // Le premier dit ce qui était affiché, sauf si l'on a changé d'endroit depuis.
                if moved || replaced.is_none() {
                    replaced = Some(new);
                }
            }
        }
        while let Ok(report) = self.reports.try_recv() {
            match report {
                Report::Changed(story) => self.events.push(Event::Changed(story)),
                Report::Exported(exported) => self.exported = Some(exported),
                Report::Findings(mut findings) => {
                    if findings.epoch != self.epoch
                        && let Some(previous) = &mut self.findings
                    {
                        findings.keep_shown(previous);
                    }
                    let old = self.findings.as_ref().map(|f| &f.with_removed);
                    let new = &findings.with_removed;
                    self.restored |= new.is_some() && old != Some(new);
                    self.findings = Some(findings);
                    self.forget_missing();
                }
            }
        }
        let free = !self.moving || self.landing;
        let wants_load = self.stale && !self.loading && free && self.offline.is_none();
        if wants_load && self.pending() == 0 && may_reload {
            self.loading = self.tx.send(Request::Load).is_ok();
        }
        replaced
    }

    fn receive(&mut self, reply: Reply, may_reload: bool) -> Option<Reloaded> {
        let newer = |failure: &Failure| failure.kind == FailureKind::NewerSchema;
        match &reply {
            Reply::WriteFailed(f)
            | Reply::LoadFailed(f)
            | Reply::Refused(_, f)
            | Reply::Connection(Some(f))
                if newer(f) =>
            {
                if let Reply::Refused(Asked::Move, _) = reply {
                    self.moving = false;
                }
                self.loading = false;
                self.refreshing = false;
                self.outdated_by_newer();
                return None;
            }
            _ => {}
        }
        match reply {
            Reply::Written { seq, at } => {
                self.acked = self.acked.max(seq);
                match (at, &mut self.transaction) {
                    (Stamp::Main(revision), _) => {
                        self.shown_main = self.shown_main.max(revision.number);
                        self.revision = revision;
                    }
                    (Stamp::Transaction(info), Some(open)) if open.id == info.id => {
                        *open = *info;
                    }
                    (Stamp::Transaction(_), _) => {}
                }
                self.failure = None;
            }
            // Un échec peut arriver après que l'on a renoncé à ce qu'il concernait.
            Reply::WriteFailed(failure) if self.pending() > 0 => self.failure = Some(failure),
            Reply::WriteFailed(_) => {}
            Reply::RemoteChanged => self.stale = true,
            Reply::MainMoved(revision) => self.revision = revision,
            Reply::Transactions(list) => self.receive_transactions(list),
            Reply::Closed(status) => self.events.push(Event::Closed(status)),
            Reply::Continued => self.events.push(Event::Continued),
            Reply::Dropped => self.events.push(Event::Dropped),
            Reply::Review(data) => self.events.push(Event::Review(data)),
            Reply::History(page) => self.events.push(Event::History(page)),
            // `moving` reste vrai jusqu'à la lecture du projet, qui suit toujours.
            Reply::Applied => {
                self.expected = true;
                self.landing = true;
                self.events.push(Event::Applied);
            }
            Reply::Discarded => {
                self.landing = true;
                self.events.push(Event::Discarded);
            }
            Reply::Refused(asked, failure) => {
                if asked == Asked::Move {
                    self.moving = false;
                    self.watching = None;
                }
                self.events.push(Event::Refused(asked, failure));
            }
            Reply::Connection(offline) => self.offline = offline,
            Reply::OfferPin(pin) => self.events.push(Event::OfferPin(pin)),
            Reply::LoadFailed(failure) => {
                self.loading = false;
                if std::mem::take(&mut self.refreshing) {
                    self.events.push(Event::RefreshFailed(failure.clone()));
                }
                self.offline = Some(failure);
                self.stale = true;
            }
            Reply::Loaded {
                snapshot,
                seq,
                moved,
            } => {
                self.loading = false;
                self.landing |= moved;
                self.stale = seq != self.sent || self.pending() > 0 || !may_reload;
                // Sinon, la surveillance relira plus tard ; le rafraîchissement reste en cours.
                if !self.stale {
                    if std::mem::take(&mut self.landing) {
                        self.moving = false;
                    }
                    let replaced = self.replace(*snapshot);
                    if std::mem::take(&mut self.refreshing) && replaced.is_none() {
                        self.events.push(Event::UpToDate);
                    }
                    return replaced;
                }
            }
            Reply::Opened(_) | Reply::OpenFailed(_) => {}
        }
        None
    }

    fn replace(&mut self, loaded: Loaded) -> Option<Reloaded> {
        self.revision = loaded.main;
        self.shown_main = loaded.main.number;
        let here = self.transaction.as_ref().map(|t| t.id);
        let (transaction, base) = loaded.transaction.unzip();
        let there = transaction.as_ref().map(|t: &Transaction| t.id);
        self.transaction = transaction;
        let moved = std::mem::take(&mut self.expected) || here != there;
        if !moved && loaded.project == *self.project() {
            return None;
        }
        let watching = self.watching.take();
        let watched = moved && there.is_some() && there == watching;
        let workspace = std::mem::replace(&mut self.workspace, Workspace::new(loaded.project));
        self.epoch += 1;
        let _ = self.jobs.send(Job::Load {
            epoch: self.epoch,
            project: Box::new(loaded.copy),
            base: base.map(Box::new),
            tell: match (moved, watched) {
                (_, true) => Tell::SinceBase,
                (true, false) => Tell::Nothing,
                (false, false) => Tell::SincePrevious,
            },
        });
        // Marques d'une autre version : mieux vaut rien, le temps du calcul.
        let marked = self.findings.as_mut().map(|f| f.forget_transaction());
        let (marks, with_removed) = marked.unwrap_or_default();
        self.forget_missing();
        Some(Reloaded {
            moved,
            watched,
            previous: Previous {
                workspace,
                with_removed,
                marks,
            },
            since: self.epoch,
        })
    }

    fn forget_missing(&mut self) {
        if let Some(findings) = &mut self.findings {
            findings.forget_missing(self.workspace.project());
        }
    }

    fn receive_transactions(&mut self, list: Vec<Transaction>) {
        let submitted = |t: &&Transaction| t.status == TransactionStatus::Submitted;
        let known: Vec<_> = self.transactions.iter().filter(submitted).collect();
        let new = list.iter().filter(submitted);
        // À l'ouverture du projet, celles qui attendaient déjà comptent comme nouvelles.
        let new: Vec<_> = new.filter(|t| known.iter().all(|k| k.id != t.id)).collect();
        if !new.is_empty() {
            let new = new.into_iter().cloned().collect();
            self.events.push(Event::Submitted(new));
        }
        let here = self.transaction.as_ref().map(|t| t.id);
        self.announced.extend(here);
        for transaction in &list {
            let known = self.transactions.iter().find(|k| k.id == transaction.id);
            let advanced = known.is_none_or(|k| k.commits != transaction.commits);
            let working = transaction.has_ai_commits
                && matches!(
                    transaction.status,
                    // Une IA rapide a pu la soumettre entre deux lectures.
                    TransactionStatus::Open | TransactionStatus::Submitted
                )
                && advanced
                && self.listed;
            if working && self.announced.insert(transaction.id) {
                self.events.push(Event::AiWorking(transaction.clone()));
            }
        }
        self.listed = true;
        self.transactions = list;
    }

    /// Attend au plus `patience` que tout soit écrit. Faux s'il reste des changements ; la session
    /// reste alors utilisable, pour laisser choisir entre réessayer et renoncer.
    pub fn settle(&mut self, patience: Duration) -> bool {
        let deadline = Instant::now() + patience;
        while self.pending() > 0 && self.failure.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(reply) => drop(self.receive(reply, false)),
                Err(_) => break,
            }
        }
        self.pending() == 0
    }
}

#[cfg(test)]
mod tests;
