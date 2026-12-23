//! Frontière avec le magasin, pour pouvoir tester la session avec une base simulée.

use archibald_core::{ChangeSet, Project};
use archibald_store::{
    ChangeCounters, Location, LoggedCommit, OpenMark, OpenProjects, PinnedVersion,
    ProjectAtRevision, ProjectInfo, Revision, RevisionChange, Signature, Store, StoreError,
    Transaction, TransactionId, TransactionSnapshot,
};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    /// Un autre processus écrit : réessayer suffit.
    Busy,
    AlreadyExists,
    NotAProject,
    /// Le fichier du projet ouvert n'est plus là.
    Missing,
    NewerSchema,
    /// Le projet vient d'une version plus ancienne et doit être mis à jour.
    OutdatedSchema,
    /// Seul le responsable du projet peut le mettre à jour.
    NotMaintainer,
    /// La copie demandée avant une mise à jour n'a pas pu être faite : rien n'a été mis à jour.
    BackupFailed,
    Corrupt,
    /// L'élément a été modifié ou supprimé ailleurs : réessayer ne suffira pas.
    Conflict,
    /// La base a avancé depuis la version attendue : refaire la fusion.
    Stale,
    /// La transaction a été appliquée ou abandonnée ailleurs.
    TransactionClosed,
    /// Connexion distante impossible ou perdue.
    Connection,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    /// Message technique d'origine, affiché en complément du texte traduit.
    pub detail: String,
}

impl Failure {
    pub fn other(detail: impl Into<String>) -> Self {
        Self {
            kind: FailureKind::Other,
            detail: detail.into(),
        }
    }

    /// Clé du texte qui dit ce qui s'est passé et quoi faire.
    pub fn message_key(&self) -> &'static str {
        match self.kind {
            FailureKind::Busy => "failure.busy",
            FailureKind::AlreadyExists => "failure.already_exists",
            FailureKind::NotAProject => "failure.not_a_project",
            FailureKind::Missing => "failure.missing",
            FailureKind::NewerSchema => "failure.newer_schema",
            FailureKind::OutdatedSchema => "failure.outdated_schema",
            FailureKind::NotMaintainer => "failure.not_maintainer",
            FailureKind::BackupFailed => "failure.backup_failed",
            FailureKind::Corrupt => "failure.corrupt",
            FailureKind::Conflict | FailureKind::Stale => "failure.conflict",
            FailureKind::TransactionClosed => "failure.transaction_closed",
            FailureKind::Connection => "failure.connection",
            FailureKind::Other => "failure.other",
        }
    }
}

/// Sans message technique : il n'y a rien à ajouter au texte traduit.
impl From<FailureKind> for Failure {
    fn from(kind: FailureKind) -> Self {
        Self {
            kind,
            detail: String::new(),
        }
    }
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        let detail = full_message(&error);
        let kind = match &error {
            StoreError::AlreadyExists => FailureKind::AlreadyExists,
            StoreError::NotAProject => FailureKind::NotAProject,
            StoreError::NewerSchema { .. } => FailureKind::NewerSchema,
            StoreError::OutdatedSchema { .. } => FailureKind::OutdatedSchema,
            StoreError::Conflict(_) => FailureKind::Conflict,
            StoreError::Stale { .. } | StoreError::TransactionStale { .. } => FailureKind::Stale,
            StoreError::TransactionClosed | StoreError::TransactionNotFound => {
                FailureKind::TransactionClosed
            }
            StoreError::InvalidLocation(_) => FailureKind::Connection,
            StoreError::Corrupt(_) => FailureKind::Corrupt,
            StoreError::Sqlite(_) if is_sqlite_busy(&detail) => FailureKind::Busy,
            StoreError::Sqlite(_) | StoreError::ReadOnly => FailureKind::Other,
            StoreError::Postgres(_) | StoreError::Tls(_) => FailureKind::Connection,
        };
        Self { kind, detail }
    }
}

/// `postgres::Error` ne dit que « db error » : la cause utile est dans sa source.
fn full_message(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text = format!("{text}: {cause_text}");
        }
        source = cause.source();
    }
    text
}

fn is_sqlite_busy(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("locked") || message.contains("busy")
}

/// Transaction à appliquer, et version de celle-ci qui a été relue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewedTransaction {
    pub id: TransactionId,
    pub commits: i64,
}

impl ReviewedTransaction {
    /// Sa version sera connue à la prochaine lecture ; d'ici là, la base refuserait d'y écrire.
    pub fn not_read_yet(id: TransactionId) -> Self {
        Self { id, commits: 0 }
    }
}

impl From<&Transaction> for ReviewedTransaction {
    fn from(transaction: &Transaction) -> Self {
        Self {
            id: transaction.id,
            commits: transaction.commits,
        }
    }
}

/// Les opérations de [`Store`], de même nom et de même sens.
pub trait Backend: Send {
    fn read_project(&mut self) -> Result<ProjectAtRevision, Failure>;
    fn read_change_counters(&mut self) -> Result<ChangeCounters, Failure>;
    fn commit_to_main(
        &mut self,
        expected: Option<Revision>,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<RevisionChange, Failure>;
    fn history(&mut self, before: Option<i64>, limit: usize) -> Result<Vec<LoggedCommit>, Failure>;
    fn begin_transaction(&mut self, by: &Signature) -> Result<TransactionSnapshot, Failure>;
    fn list_transactions(&mut self) -> Result<Vec<Transaction>, Failure>;
    fn read_transaction(&mut self, id: TransactionId) -> Result<TransactionSnapshot, Failure>;
    fn commit_to_transaction(
        &mut self,
        to: ReviewedTransaction,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<Transaction, Failure>;
    fn discard_transaction(&mut self, id: TransactionId) -> Result<(), Failure>;
    fn apply_transaction(
        &mut self,
        reviewed: ReviewedTransaction,
        expected: Revision,
        merged: &ChangeSet,
        by: &Signature,
    ) -> Result<RevisionChange, Failure>;

    /// Une base d'équipe. Par défaut non : rien n'est alors proposé.
    fn is_shared(&self) -> bool {
        false
    }
    fn read_info(&mut self) -> Result<ProjectInfo, Failure>;
    fn is_maintainer(&mut self) -> Result<bool, Failure>;
    /// Fige le projet sur `pin`, ou le laisse libre (`None`), et note que la question est posée.
    fn answer_pin(&mut self, pin: Option<PinnedVersion>) -> Result<(), Failure>;
}

/// Faut-il proposer de figer le projet sur cette version ? Oui pour une base d'équipe pas encore figée, à qui en est responsable, une fois.
pub fn should_offer_pin(backend: &mut dyn Backend) -> Result<bool, Failure> {
    if !backend.is_shared() {
        return Ok(false);
    }
    let info = backend.read_info()?;
    if info.pin_offered || info.pin.is_some() {
        return Ok(false);
    }
    backend.is_maintainer()
}

pub type Opened = (Box<dyn Backend>, ProjectAtRevision);

pub trait Connector: Send + Sync {
    fn open(&self, location: &Location) -> Result<Opened, Failure>;
    fn create(&self, location: &Location, project: &Project) -> Result<Opened, Failure>;
    /// Ouvre sans jamais écrire, quel que soit le format : un projet d'une version plus ancienne
    /// que l'on ne veut pas (ou ne peut pas) mettre à jour.
    fn open_read_only(&self, location: &Location) -> Result<Opened, Failure>;
    /// Met à jour un projet d'une version plus ancienne, après en avoir fait la copie `backup`
    /// (à l'ancien format) si elle est demandée, puis l'ouvre. Une copie impossible arrête tout.
    fn upgrade(&self, location: &Location, backup: Option<&Path>) -> Result<Opened, Failure>;

    /// Faux si la base ouverte n'est plus à sa place. Hors de Windows, un fichier supprimé reste
    /// accessible à qui l'a ouvert : on y écrirait sans erreur, et tout serait perdu.
    fn is_present(&self, _: &Location) -> bool {
        true
    }

    /// Fait savoir aux autres programmes de cet ordinateur que le projet est ouvert, tant que la
    /// marque existe. Simple confort : un échec ne se signale pas.
    fn mark_open(&self, _: &Location) -> Option<OpenMark> {
        None
    }
}

impl Backend for Store {
    fn read_project(&mut self) -> Result<ProjectAtRevision, Failure> {
        Ok(Store::read_project(self)?)
    }
    fn read_change_counters(&mut self) -> Result<ChangeCounters, Failure> {
        Ok(Store::read_change_counters(self)?)
    }
    fn commit_to_main(
        &mut self,
        expected: Option<Revision>,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<RevisionChange, Failure> {
        Ok(self.commit_signed(expected, changes, by)?)
    }
    fn history(&mut self, before: Option<i64>, limit: usize) -> Result<Vec<LoggedCommit>, Failure> {
        Ok(Store::history(self, before, limit)?)
    }
    fn begin_transaction(&mut self, by: &Signature) -> Result<TransactionSnapshot, Failure> {
        Ok(Store::begin_transaction(self, by)?)
    }
    fn list_transactions(&mut self) -> Result<Vec<Transaction>, Failure> {
        Ok(Store::list_transactions(self, false)?)
    }
    fn read_transaction(&mut self, id: TransactionId) -> Result<TransactionSnapshot, Failure> {
        Ok(Store::read_transaction(self, id)?)
    }
    fn commit_to_transaction(
        &mut self,
        to: ReviewedTransaction,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<Transaction, Failure> {
        Ok(Store::commit_to_transaction(
            self, to.id, to.commits, changes, by,
        )?)
    }
    fn discard_transaction(&mut self, id: TransactionId) -> Result<(), Failure> {
        Store::discard_transaction(self, id)?;
        Ok(())
    }
    fn apply_transaction(
        &mut self,
        reviewed: ReviewedTransaction,
        expected: Revision,
        merged: &ChangeSet,
        by: &Signature,
    ) -> Result<RevisionChange, Failure> {
        let ReviewedTransaction { id, commits } = reviewed;
        Ok(Store::apply_transaction(
            self, id, commits, expected, merged, by,
        )?)
    }
    fn is_shared(&self) -> bool {
        Store::is_shared(self)
    }
    fn read_info(&mut self) -> Result<ProjectInfo, Failure> {
        Ok(Store::read_info(self)?)
    }
    fn is_maintainer(&mut self) -> Result<bool, Failure> {
        Ok(Store::is_maintainer(self)?)
    }
    fn answer_pin(&mut self, pin: Option<PinnedVersion>) -> Result<(), Failure> {
        if pin.is_some() {
            self.set_pinned_version(pin)?;
        }
        Ok(self.mark_pin_offered()?)
    }
}

/// Les vraies bases, SQLite et PostgreSQL.
pub struct StoreConnector;

impl Connector for StoreConnector {
    fn is_present(&self, location: &Location) -> bool {
        match location {
            Location::Sqlite(path) => path.exists(),
            Location::Postgres(_) => true,
        }
    }

    fn mark_open(&self, location: &Location) -> Option<OpenMark> {
        OpenProjects::of_this_user()?.mark_open(location).ok()
    }

    fn open(&self, location: &Location) -> Result<Opened, Failure> {
        let (store, snapshot) = Store::open(location)?;
        Ok((Box::new(store), snapshot))
    }

    fn open_read_only(&self, location: &Location) -> Result<Opened, Failure> {
        let (store, snapshot) = Store::open_read_only(location)?;
        Ok((Box::new(store), snapshot))
    }

    fn upgrade(&self, location: &Location, backup: Option<&Path>) -> Result<Opened, Failure> {
        if !Store::can_upgrade_format(location)? {
            return Err(FailureKind::NotMaintainer.into());
        }
        if let Some(dest) = backup {
            Store::backup(location, dest).map_err(|e| Failure {
                kind: FailureKind::BackupFailed,
                detail: full_message(&e),
            })?;
        }
        Store::upgrade_format(location)?;
        self.open(location)
    }

    fn create(&self, location: &Location, project: &Project) -> Result<Opened, Failure> {
        if let Location::Sqlite(path) = location
            && let Some(dir) = path.parent()
        {
            std::fs::create_dir_all(dir).map_err(|e| Failure::other(e.to_string()))?;
        }
        let (store, revision) = Store::create(location, project)?;
        let snapshot = ProjectAtRevision {
            project: project.clone(),
            revision,
        };
        Ok((Box::new(store), snapshot))
    }
}
