//! Frontière avec le magasin, pour pouvoir tester la session avec une base simulée.

use archibald_core::{ChangeSet, Project};
use archibald_store::{
    Commit, Location, LoggedCommit, Pulse, Revision, Signature, Snapshot, Store, StoreError,
    Transaction, TransactionId, TransactionSnapshot,
};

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

    /// Ce qui s'est passé et quoi faire.
    pub fn message_key(&self) -> &'static str {
        match self.kind {
            FailureKind::Busy => "failure.busy",
            FailureKind::AlreadyExists => "failure.already_exists",
            FailureKind::NotAProject => "failure.not_a_project",
            FailureKind::Missing => "failure.missing",
            FailureKind::NewerSchema => "failure.newer_schema",
            FailureKind::OutdatedSchema => "failure.outdated_schema",
            FailureKind::Corrupt => "failure.corrupt",
            FailureKind::Conflict | FailureKind::Stale => "failure.conflict",
            FailureKind::TransactionClosed => "failure.transaction_closed",
            FailureKind::Connection => "failure.connection",
            FailureKind::Other => "failure.other",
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
pub struct Reviewed {
    pub id: TransactionId,
    pub commits: i64,
}

/// Les opérations de [`Store`], de même nom et de même sens.
pub trait Backend: Send {
    fn load(&mut self) -> Result<Snapshot, Failure>;
    fn pulse(&mut self) -> Result<Pulse, Failure>;
    fn commit(
        &mut self,
        expected: Option<Revision>,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<Commit, Failure>;
    fn history(&mut self, before: Option<i64>, limit: usize) -> Result<Vec<LoggedCommit>, Failure>;
    fn begin(&mut self, by: &Signature) -> Result<TransactionSnapshot, Failure>;
    fn transactions(&mut self) -> Result<Vec<Transaction>, Failure>;
    fn transaction(&mut self, id: TransactionId) -> Result<TransactionSnapshot, Failure>;
    fn commit_to(
        &mut self,
        to: Reviewed,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<Transaction, Failure>;
    fn discard(&mut self, id: TransactionId) -> Result<(), Failure>;
    fn apply(
        &mut self,
        reviewed: Reviewed,
        expected: Revision,
        merged: &ChangeSet,
        by: &Signature,
    ) -> Result<Commit, Failure>;
}

pub type Opened = (Box<dyn Backend>, Snapshot);

pub trait Connector: Send + Sync {
    fn open(&self, location: &Location) -> Result<Opened, Failure>;
    fn create(&self, location: &Location, project: &Project) -> Result<Opened, Failure>;

    /// Faux si la base ouverte n'est plus à sa place. Hors de Windows, un fichier supprimé reste
    /// accessible à qui l'a ouvert : on y écrirait sans erreur, et tout serait perdu.
    fn is_present(&self, _: &Location) -> bool {
        true
    }
}

impl Backend for Store {
    fn load(&mut self) -> Result<Snapshot, Failure> {
        Ok(Store::load(self)?)
    }
    fn pulse(&mut self) -> Result<Pulse, Failure> {
        Ok(Store::pulse(self)?)
    }
    fn commit(
        &mut self,
        expected: Option<Revision>,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<Commit, Failure> {
        Ok(self.commit_signed(expected, changes, by)?)
    }
    fn history(&mut self, before: Option<i64>, limit: usize) -> Result<Vec<LoggedCommit>, Failure> {
        Ok(Store::history(self, before, limit)?)
    }
    fn begin(&mut self, by: &Signature) -> Result<TransactionSnapshot, Failure> {
        Ok(Store::begin(self, by)?)
    }
    fn transactions(&mut self) -> Result<Vec<Transaction>, Failure> {
        Ok(Store::transactions(self, false)?)
    }
    fn transaction(&mut self, id: TransactionId) -> Result<TransactionSnapshot, Failure> {
        Ok(Store::transaction(self, id)?)
    }
    fn commit_to(
        &mut self,
        to: Reviewed,
        changes: &ChangeSet,
        by: &Signature,
    ) -> Result<Transaction, Failure> {
        Ok(Store::commit_to(self, to.id, to.commits, changes, by)?)
    }
    fn discard(&mut self, id: TransactionId) -> Result<(), Failure> {
        Store::discard(self, id)?;
        Ok(())
    }
    fn apply(
        &mut self,
        reviewed: Reviewed,
        expected: Revision,
        merged: &ChangeSet,
        by: &Signature,
    ) -> Result<Commit, Failure> {
        let Reviewed { id, commits } = reviewed;
        Ok(Store::apply(self, id, commits, expected, merged, by)?)
    }
}

/// Les vraies bases.
pub struct Stores;

impl Connector for Stores {
    fn is_present(&self, location: &Location) -> bool {
        match location {
            Location::Sqlite(path) => path.exists(),
            Location::Postgres(_) => true,
        }
    }

    fn open(&self, location: &Location) -> Result<Opened, Failure> {
        // En attendant la fenêtre qui demande l'accord (tasks.md, section 5, étape 4), l'application
        // met à jour le projet comme avant.
        Store::upgrade(location)?;
        let (store, snapshot) = Store::open(location)?;
        Ok((Box::new(store), snapshot))
    }

    fn create(&self, location: &Location, project: &Project) -> Result<Opened, Failure> {
        if let Location::Sqlite(path) = location
            && let Some(dir) = path.parent()
        {
            std::fs::create_dir_all(dir).map_err(|e| Failure::other(e.to_string()))?;
        }
        let (store, revision) = Store::create(location, project)?;
        let snapshot = Snapshot {
            project: project.clone(),
            revision,
        };
        Ok((Box::new(store), snapshot))
    }
}
