//! Historique et transactions, à la manière de Git.
//!
//! - La **version principale** est le projet lui-même. Chaque écriture y ajoute un commit.
//! - Une **transaction** part d'une version du projet, accumule ses propres commits sans y toucher,
//!   puis est *appliquée* (fusion sur la version principale du moment) ou *abandonnée*.

use crate::packed::{pack, unpack};
use crate::sql::{Connection, Result, Row, TransactionMode, Value, corrupt};
use crate::{
    Revision, RevisionChange, Store, StoreError, now_ms, read_main_version, repo, schema,
    write_to_main_version,
};
use archibald_core::{ChangeSet, Entity, Project};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TransactionId(pub Uuid);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommitId(pub Uuid);

/// Qui écrit, et pourquoi.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signature {
    /// Nom affiché : « Claude », nom de session…
    pub author: String,
    pub by_ai: bool,
    /// Vide pour une modification directe dans l'interface, que l'affichage décrit d'après son
    /// contenu.
    pub message: String,
}

impl From<TransactionId> for Value {
    fn from(id: TransactionId) -> Self {
        id.0.into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransactionStatus {
    /// En cours d'écriture.
    Open,
    /// Son auteur la juge finie et demande qu'on l'applique. Peut encore recevoir des commits, ce
    /// qui la remet en `Open`.
    Submitted,
    Applied,
    Discarded,
}

impl TransactionStatus {
    fn is_closed(self) -> bool {
        matches!(self, Self::Applied | Self::Discarded)
    }
}

/// `signature.message` est le titre de la transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    pub id: TransactionId,
    pub signature: Signature,
    pub status: TransactionStatus,
    /// Version principale dont elle est partie.
    pub base: Revision,
    /// Nombre de commits ; sert aussi de numéro de version de la transaction.
    pub commits: i64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    /// Une IA y a écrit au moins un commit, qui que soit celui qui l'a ouverte.
    pub has_ai_commits: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoggedCommit {
    pub id: CommitId,
    pub signature: Signature,
    pub created_at_ms: i64,
    /// Révision obtenue, pour un commit de la version principale.
    pub revision: Option<i64>,
    /// Transaction dont il est l'application, ou à laquelle il appartient.
    pub transaction: Option<TransactionId>,
    /// Écrit par une IA, ou application d'une transaction où une IA a écrit. La signature ne suffit
    /// pas : elle nomme celui qui a appliqué.
    pub includes_ai: bool,
    pub changes: ChangeSet,
}

/// Contenu d'une transaction. `base` + `changes` = `project`.
#[derive(Clone, Debug)]
pub struct TransactionSnapshot {
    pub transaction: Transaction,
    pub base: Project,
    /// Le projet tel que la transaction le voit.
    pub project: Project,
    /// Effet net de tous ses commits (`ChangeSet::net_effect`), à donner à `archibald_core::merge`.
    pub changes: ChangeSet,
}

/// Les deux compteurs à surveiller, lus en une seule requête légère.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeCounters {
    pub revision: Revision,
    /// Augmente à chaque création, commit ou changement de statut d'une transaction.
    pub transactions: i64,
}

// --- Lignes des tables ---

fn to_json<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| corrupt(format!("cannot encode JSON: {e}")))
}

fn from_json<T: serde::de::DeserializeOwned>(text: &str, what: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|e| corrupt(format!("invalid {what} JSON: {e}")))
}

const TRANSACTION_COLUMNS: &str = "id, author, by_ai, message, status, base_revision, \
                                   base_updated_at_ms, commit_count, created_at_ms, updated_at_ms";

/// À la suite de [`TRANSACTION_COLUMNS`] dans une lecture.
const HAS_AI_COMMITS: &str = "CASE WHEN EXISTS (SELECT 1 FROM commits WHERE \
                     commits.transaction_id = transactions.id AND commits.seq IS NOT NULL \
                     AND commits.by_ai = 1) THEN 1 ELSE 0 END";

/// Les colonnes `author, by_ai, message`, aux mêmes places dans les deux tables.
fn signature_from_row(r: &Row) -> Result<Signature> {
    Ok(Signature {
        author: r.text(1)?,
        by_ai: r.boolean(2)?,
        message: r.text(3)?,
    })
}

fn transaction_from_row(r: &Row) -> Result<Transaction> {
    Ok(Transaction {
        id: TransactionId(r.uuid(0)?),
        signature: signature_from_row(r)?,
        status: r.named(4)?,
        base: Revision {
            number: r.int(5)?,
            updated_at_ms: r.int(6)?,
        },
        commits: r.int(7)?,
        created_at_ms: r.int(8)?,
        updated_at_ms: r.int(9)?,
        has_ai_commits: r.boolean(10)?,
    })
}

fn read_transaction(c: &mut Connection, id: TransactionId) -> Result<Transaction> {
    let rows = c.query(
        &format!("SELECT {TRANSACTION_COLUMNS}, {HAS_AI_COMMITS} FROM transactions WHERE id = ?"),
        &[id.into()],
    )?;
    rows.first()
        .ok_or(StoreError::TransactionNotFound)
        .and_then(transaction_from_row)
}

/// La transaction, si elle peut encore changer.
fn read_open_transaction(c: &mut Connection, id: TransactionId) -> Result<Transaction> {
    let transaction = read_transaction(c, id)?;
    match transaction.status.is_closed() {
        true => Err(StoreError::TransactionClosed),
        false => Ok(transaction),
    }
}

/// Refuse si un autre auteur a écrit dans la transaction depuis la version `expected` que connaît
/// l'appelant.
fn expect_commit_count(current: &Transaction, expected: i64) -> Result<()> {
    match current.commits == expected {
        true => Ok(()),
        false => Err(StoreError::TransactionStale {
            current: Box::new(current.clone()),
        }),
    }
}

/// Incrémente le compteur de `sync_state` (sous le verrou d'écriture) et le renvoie : il sert aussi
/// d'ordre de modification des transactions.
fn increment_transaction_counter(c: &mut Connection) -> Result<i64> {
    let sql = "SELECT transactions FROM sync_state WHERE id = 1";
    let current = c.query_single_row(sql, &[], "sync_state")?.int(0)?;
    let next = current
        .checked_add(1)
        .ok_or_else(|| corrupt("the transaction counter is exhausted"))?;
    c.execute(
        "UPDATE sync_state SET transactions = ? WHERE id = 1",
        &[next.into()],
    )?;
    Ok(next)
}

/// Note un commit : `revision` pour une écriture dans la version principale (dans la même
/// transaction SQL), `seq`, son rang, pour un commit gardé dans une transaction.
pub(crate) fn insert_commit(
    c: &mut Connection,
    signature: &Signature,
    changes: &ChangeSet,
    transaction: Option<TransactionId>,
    revision: Option<i64>,
    seq: Option<i64>,
    created_at_ms: i64,
) -> Result<()> {
    c.execute(
        "INSERT INTO commits (id, transaction_id, revision, seq, author, by_ai, message, \
         created_at_ms, changes) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        &[
            Uuid::now_v7().into(),
            transaction.into(),
            Value::from_optional_int(revision),
            Value::from_optional_int(seq),
            signature.author.as_str().into(),
            signature.by_ai.into(),
            signature.message.as_str().into(),
            created_at_ms.into(),
            to_json(changes)?.into(),
        ],
    )?;
    Ok(())
}

const COMMIT_COLUMNS: &str = "id, author, by_ai, message, created_at_ms, revision, transaction_id, \
                           changes, CASE WHEN by_ai = 1 OR (revision IS NOT NULL AND EXISTS \
                           (SELECT 1 FROM commits AS part WHERE \
                           part.transaction_id = commits.transaction_id AND part.seq IS NOT NULL \
                           AND part.by_ai = 1)) THEN 1 ELSE 0 END";

fn commit_from_row(r: &Row) -> Result<LoggedCommit> {
    let changes: ChangeSet = from_json(&r.text(7)?, "commit")?;
    for change in &changes.0 {
        // Rien d'autre ne relie un changement à son entité : les deux états doivent s'accorder.
        let (before, after) = (change.before.as_ref(), change.after.as_ref());
        if before.or(after).map(Entity::id) != after.or(before).map(Entity::id) {
            return Err(corrupt("a logged change mixes two entities"));
        }
    }
    Ok(LoggedCommit {
        id: CommitId(r.uuid(0)?),
        signature: signature_from_row(r)?,
        created_at_ms: r.int(4)?,
        revision: r.opt_int(5)?,
        transaction: r.opt_uuid(6)?.map(TransactionId),
        includes_ai: r.boolean(8)?,
        changes,
    })
}

fn read_transaction_commits(c: &mut Connection, id: TransactionId) -> Result<Vec<LoggedCommit>> {
    c.query(
        &format!(
            "SELECT {COMMIT_COLUMNS} FROM commits WHERE transaction_id = ? AND seq IS NOT NULL \
             ORDER BY seq"
        ),
        &[id.into()],
    )?
    .iter()
    .map(commit_from_row)
    .collect()
}

fn read_transaction_snapshot(c: &mut Connection, id: TransactionId) -> Result<TransactionSnapshot> {
    let transaction = read_transaction(c, id)?;
    let rows = c.query(
        "SELECT entities FROM transaction_snapshots WHERE transaction_id = ?",
        &[id.into()],
    )?;
    let json = rows
        .first()
        .ok_or_else(|| corrupt("transaction without snapshot"))?
        .text(0)?;
    let entities: Vec<Entity> = from_json(&unpack(&json)?, "snapshot")?;
    let base = Project::from_entities(entities)
        .ok_or_else(|| corrupt("the transaction snapshot is not sound"))?;
    let commits = read_transaction_commits(c, id)?;
    if i64::try_from(commits.len()).ok() != Some(transaction.commits) {
        return Err(corrupt("transaction commit count does not match its log"));
    }
    let mut project = base.clone();
    let mut all = Vec::new();
    for commit in commits {
        project.apply(&commit.changes);
        all.extend(commit.changes.0);
    }
    // `apply` ne contrôle rien, et ces commits viennent d'un fichier.
    if !project.is_valid() {
        return Err(corrupt("the transaction commits are not sound"));
    }
    Ok(TransactionSnapshot {
        transaction,
        base,
        project,
        changes: ChangeSet(all).net_effect(),
    })
}

/// Change le statut, et place la transaction en tête des plus récemment modifiées.
fn write_status(c: &mut Connection, id: TransactionId, status: TransactionStatus) -> Result<()> {
    let counter = increment_transaction_counter(c)?;
    c.execute(
        "UPDATE transactions SET status = ?, updated_at_ms = ?, touched = ? WHERE id = ?",
        &[status.into(), now_ms().into(), counter.into(), id.into()],
    )?;
    Ok(())
}

impl Store {
    /// Lit l'historique ou les transactions. `without_history` répond pour un projet ouvert en
    /// lecture seule dans un format qui n'en avait pas, et toujours pas mis à jour.
    fn read_history<T>(
        &mut self,
        without_history: impl Fn() -> Result<T>,
        read: impl Fn(&mut Connection) -> Result<T>,
    ) -> Result<T> {
        let opened_without_history = self.opened_without_history;
        self.read(|c| {
            match opened_without_history && schema::read_version(c)? < schema::HISTORY_SINCE {
                true => without_history(),
                false => read(c),
            }
        })
    }

    /// Les deux compteurs en une seule requête.
    pub fn read_change_counters(&mut self) -> Result<ChangeCounters> {
        self.read(|c| {
            // Lue à chaque battement : un poste resté ouvert apprend ainsi qu'une version plus
            // récente a mis le projet à jour.
            let transactions = match schema::check_version(c)? < schema::HISTORY_SINCE {
                true => "0",
                false => "transactions",
            };
            let sql = format!(
                "SELECT revision, updated_at_ms, {transactions} FROM sync_state WHERE id = 1"
            );
            let row = c.query_single_row(&sql, &[], "sync_state")?;
            Ok(ChangeCounters {
                revision: Revision {
                    number: row.int(0)?,
                    updated_at_ms: row.int(1)?,
                },
                transactions: row.int(2)?,
            })
        })
    }

    /// Comme `commit_to_main` (`expected: None`) ou `commit_at_revision`, en signant l'entrée d'historique.
    pub fn commit_signed(
        &mut self,
        expected: Option<Revision>,
        changes: &ChangeSet,
        signature: &Signature,
    ) -> Result<RevisionChange> {
        self.commit_to_main_version(expected.map(|r| r.number), changes, signature)
    }

    /// Commits de la version principale, du plus récent au plus ancien, avant la révision donnée.
    /// Ne lit jamais les instantanés de transactions.
    pub fn history(&mut self, before: Option<i64>, limit: usize) -> Result<Vec<LoggedCommit>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let empty = || Ok(Vec::new());
        self.read_history(empty, |c| {
            let rows = c.query(
                &format!(
                    "SELECT {COMMIT_COLUMNS} FROM commits WHERE revision IS NOT NULL \
                     AND revision < ? ORDER BY revision DESC LIMIT ?"
                ),
                &[Value::Int(before.unwrap_or(i64::MAX)), Value::Int(limit)],
            )?;
            rows.iter().map(commit_from_row).collect()
        })
    }

    /// Ouvre une transaction à partir de la version principale actuelle. L'instantané et la
    /// révision sont lus sous le verrou d'écriture : ils sont cohérents.
    pub fn begin_transaction(&mut self, signature: &Signature) -> Result<TransactionSnapshot> {
        self.in_write_transaction(|c, revision| {
            let counter = increment_transaction_counter(c)?;
            let project = repo::read_project(c)?;
            let now = now_ms();
            let transaction = Transaction {
                id: TransactionId(Uuid::now_v7()),
                signature: signature.clone(),
                status: TransactionStatus::Open,
                base: revision,
                commits: 0,
                created_at_ms: now,
                updated_at_ms: now,
                has_ai_commits: false,
            };
            c.execute(
                &format!(
                    "INSERT INTO transactions ({TRANSACTION_COLUMNS}, touched) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
                ),
                &[
                    transaction.id.into(),
                    signature.author.as_str().into(),
                    signature.by_ai.into(),
                    signature.message.as_str().into(),
                    transaction.status.into(),
                    revision.number.into(),
                    revision.updated_at_ms.into(),
                    0i64.into(),
                    now.into(),
                    now.into(),
                    counter.into(),
                ],
            )?;
            c.execute(
                "INSERT INTO transaction_snapshots (transaction_id, entities) VALUES (?, ?)",
                &[transaction.id.into(), pack(&project.entities())?.into()],
            )?;
            Ok(TransactionSnapshot {
                transaction,
                base: project.clone(),
                project,
                changes: ChangeSet::default(),
            })
        })
    }

    /// Les plus récemment modifiées d'abord. `closed` ajoute les appliquées et abandonnées.
    /// Ne lit pas les instantanés.
    pub fn list_transactions(&mut self, closed: bool) -> Result<Vec<Transaction>> {
        let filter = if closed {
            ""
        } else {
            "WHERE status IN ('open', 'submitted') "
        };
        let empty = || Ok(Vec::new());
        self.read_history(empty, |c| {
            c.query(
                &format!(
                    "SELECT {TRANSACTION_COLUMNS}, {HAS_AI_COMMITS} FROM transactions \
                     {filter}ORDER BY touched DESC"
                ),
                &[],
            )?
            .iter()
            .map(transaction_from_row)
            .collect()
        })
    }

    pub fn read_transaction(&mut self, id: TransactionId) -> Result<TransactionSnapshot> {
        let not_found = || Err(StoreError::TransactionNotFound);
        self.read_history(not_found, |c| {
            c.transaction(TransactionMode::Read, |c| read_transaction_snapshot(c, id))
        })
    }

    /// Commits d'une transaction, du plus ancien au plus récent.
    pub fn read_transaction_commits(&mut self, id: TransactionId) -> Result<Vec<LoggedCommit>> {
        let not_found = || Err(StoreError::TransactionNotFound);
        self.read_history(not_found, |c| {
            c.transaction(TransactionMode::Read, |c| {
                read_transaction(c, id)?;
                read_transaction_commits(c, id)
            })
        })
    }

    /// Ajoute un commit. `expected` est le nombre de commits connu de l'appelant :
    /// `TransactionStale` si un autre y a écrit, `TransactionClosed` si elle est terminée. Ne
    /// touche jamais la version principale ni sa révision. Un `ChangeSet` vide n'écrit rien.
    pub fn commit_to_transaction(
        &mut self,
        id: TransactionId,
        expected: i64,
        changes: &ChangeSet,
        signature: &Signature,
    ) -> Result<Transaction> {
        self.in_write_transaction(|c, _| {
            let current = read_open_transaction(c, id)?;
            expect_commit_count(&current, expected)?;
            if changes.is_empty() {
                return Ok(current);
            }
            let counter = increment_transaction_counter(c)?;
            let now = now_ms();
            let count = expected
                .checked_add(1)
                .ok_or_else(|| corrupt("the transaction is full"))?;
            insert_commit(c, signature, changes, Some(id), None, Some(count), now)?;
            c.execute(
                "UPDATE transactions SET commit_count = ?, status = ?, updated_at_ms = ?, \
                 touched = ? WHERE id = ?",
                &[
                    count.into(),
                    TransactionStatus::Open.into(),
                    now.into(),
                    counter.into(),
                    id.into(),
                ],
            )?;
            read_transaction(c, id)
        })
    }

    /// Passe à `Submitted`.
    pub fn submit_transaction(&mut self, id: TransactionId) -> Result<Transaction> {
        self.change_status(id, TransactionStatus::Submitted)
    }

    /// Abandonne la transaction ; son contenu reste consultable.
    pub fn discard_transaction(&mut self, id: TransactionId) -> Result<Transaction> {
        self.change_status(id, TransactionStatus::Discarded)
    }

    fn change_status(
        &mut self,
        id: TransactionId,
        status: TransactionStatus,
    ) -> Result<Transaction> {
        self.in_write_transaction(|c, _| {
            let current = read_open_transaction(c, id)?;
            if current.status == status {
                return Ok(current);
            }
            write_status(c, id, status)?;
            read_transaction(c, id)
        })
    }

    /// Termine la transaction : écrit `merged` (résultat de `archibald_core::merge` sur la révision
    /// `expected`) dans la version principale, et la marque `Applied`, d'un seul bloc. `Stale` ou
    /// `TransactionStale` si l'un des deux côtés a bougé : refaire la fusion.
    /// `applied_by.message` vide = titre de la transaction. Un `merged` vide (tout est déjà en
    /// place) marque `Applied` sans nouvelle révision ni entrée d'historique : `before == after`.
    pub fn apply_transaction(
        &mut self,
        id: TransactionId,
        expected_commits: i64,
        expected: Revision,
        merged: &ChangeSet,
        applied_by: &Signature,
    ) -> Result<RevisionChange> {
        self.write_main_version(|c, before, cached| {
            // D'abord si elle est fermée : refaire la fusion n'y changerait rien.
            let current = read_open_transaction(c, id)?;
            if before.number != expected.number {
                return Err(StoreError::Stale { current: before });
            }
            expect_commit_count(&current, expected_commits)?;
            let mut signature = applied_by.clone();
            if signature.message.is_empty() {
                signature.message = current.signature.message;
            }
            let project = read_main_version(c, cached, before)?;
            let written = write_to_main_version(c, before, project, merged, &signature, Some(id))?;
            write_status(c, id, TransactionStatus::Applied)?;
            Ok(written)
        })
    }
}
