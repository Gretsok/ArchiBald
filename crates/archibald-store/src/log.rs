//! Historique et transactions, à la manière de Git.
//!
//! - La **version principale** est le projet lui-même. Chaque écriture y ajoute un commit.
//! - Une **transaction** part d'une version du projet, accumule ses propres commits sans y toucher,
//!   puis est *appliquée* (fusion sur la version principale du moment) ou *abandonnée*.

use crate::sql::{Conn, Result, Row, TxMode, Value};
use crate::{Commit, Revision, Store, StoreError, main_version, now_ms, repo, schema, write_main};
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
    /// Effet net de tous ses commits (`ChangeSet::net`), à donner à `archibald_core::merge`.
    pub changes: ChangeSet,
}

/// Les deux compteurs à surveiller, lus en une seule requête légère.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pulse {
    pub revision: Revision,
    /// Augmente à chaque création, commit ou changement de statut d'une transaction.
    pub transactions: i64,
}

// --- Aides ---

fn corrupt(msg: impl Into<String>) -> StoreError {
    StoreError::Corrupt(msg.into())
}

fn uuid(s: &str) -> Result<Uuid> {
    Uuid::parse_str(s).map_err(|e| corrupt(format!("invalid identifier {s:?}: {e}")))
}

fn status_text(s: TransactionStatus) -> &'static str {
    match s {
        TransactionStatus::Open => "open",
        TransactionStatus::Submitted => "submitted",
        TransactionStatus::Applied => "applied",
        TransactionStatus::Discarded => "discarded",
    }
}

fn status_from(s: &str) -> Result<TransactionStatus> {
    match s {
        "open" => Ok(TransactionStatus::Open),
        "submitted" => Ok(TransactionStatus::Submitted),
        "applied" => Ok(TransactionStatus::Applied),
        "discarded" => Ok(TransactionStatus::Discarded),
        other => Err(corrupt(format!("unknown transaction status {other:?}"))),
    }
}

fn is_closed(s: TransactionStatus) -> bool {
    matches!(s, TransactionStatus::Applied | TransactionStatus::Discarded)
}

fn tid(id: TransactionId) -> Value {
    Value::Text(id.0.to_string())
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| corrupt(format!("cannot encode JSON: {e}")))
}

fn from_json<T: serde::de::DeserializeOwned>(text: &str, what: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|e| corrupt(format!("invalid {what} JSON: {e}")))
}

const TX_COLS: &str = "id, author, by_ai, message, status, base_revision, base_updated_at_ms, \
                       commit_count, created_at_ms, updated_at_ms";

/// À la suite de [`TX_COLS`] dans une lecture.
const TX_AI: &str = "CASE WHEN EXISTS (SELECT 1 FROM commits WHERE \
                     commits.transaction_id = transactions.id AND commits.seq IS NOT NULL \
                     AND commits.by_ai = 1) THEN 1 ELSE 0 END";

fn transaction_from(r: &Row) -> Result<Transaction> {
    Ok(Transaction {
        id: TransactionId(uuid(&r.text(0)?)?),
        signature: Signature {
            author: r.text(1)?,
            by_ai: r.flag(2)?,
            message: r.text(3)?,
        },
        status: status_from(&r.text(4)?)?,
        base: Revision {
            number: r.int(5)?,
            updated_at_ms: r.int(6)?,
        },
        commits: r.int(7)?,
        created_at_ms: r.int(8)?,
        updated_at_ms: r.int(9)?,
        has_ai_commits: r.flag(10)?,
    })
}

fn fetch_transaction(c: &mut Conn, id: TransactionId) -> Result<Transaction> {
    let rows = c.query(
        &format!("SELECT {TX_COLS}, {TX_AI} FROM transactions WHERE id = ?"),
        &[tid(id)],
    )?;
    rows.first()
        .ok_or(StoreError::TransactionNotFound)
        .and_then(transaction_from)
}

/// Incrémente le compteur de `sync_state` (sous le verrou d'écriture) et le renvoie : il sert aussi
/// d'ordre de modification des transactions.
fn next_counter(c: &mut Conn) -> Result<i64> {
    let rows = c.query(
        "SELECT transactions FROM sync_state WHERE id = ?",
        &[Value::Int(1)],
    )?;
    let current = rows
        .first()
        .ok_or_else(|| corrupt("sync_state is empty"))?
        .int(0)?;
    let next = current
        .checked_add(1)
        .ok_or_else(|| corrupt("the transaction counter is exhausted"))?;
    c.execute(
        "UPDATE sync_state SET transactions = ? WHERE id = ?",
        &[Value::Int(next), Value::Int(1)],
    )?;
    Ok(next)
}

fn insert_commit(
    c: &mut Conn,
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
            Value::Text(Uuid::now_v7().to_string()),
            transaction.map(|t| t.0.to_string()).into(),
            Value::opt_int(revision),
            Value::opt_int(seq),
            signature.author.as_str().into(),
            signature.by_ai.into(),
            signature.message.as_str().into(),
            created_at_ms.into(),
            to_json(changes)?.into(),
        ],
    )?;
    Ok(())
}

/// Entrée d'historique d'une écriture dans la version principale (dans la même transaction SQL).
pub(crate) fn record_main(
    c: &mut Conn,
    signature: &Signature,
    changes: &ChangeSet,
    after: Revision,
    transaction: Option<TransactionId>,
) -> Result<()> {
    insert_commit(
        c,
        signature,
        changes,
        transaction,
        Some(after.number),
        None,
        after.updated_at_ms,
    )
}

const COMMIT_COLS: &str = "id, author, by_ai, message, created_at_ms, revision, transaction_id, \
                           changes, CASE WHEN by_ai = 1 OR (revision IS NOT NULL AND EXISTS \
                           (SELECT 1 FROM commits AS part WHERE \
                           part.transaction_id = commits.transaction_id AND part.seq IS NOT NULL \
                           AND part.by_ai = 1)) THEN 1 ELSE 0 END";

fn commit_from(r: &Row) -> Result<LoggedCommit> {
    let changes: ChangeSet = from_json(&r.text(7)?, "commit")?;
    for change in &changes.0 {
        // Rien d'autre ne relie un changement à son entité : les deux états doivent s'accorder.
        let (before, after) = (change.before.as_ref(), change.after.as_ref());
        if before.or(after).map(Entity::id) != after.or(before).map(Entity::id) {
            return Err(corrupt("a logged change mixes two entities"));
        }
    }
    Ok(LoggedCommit {
        id: CommitId(uuid(&r.text(0)?)?),
        signature: Signature {
            author: r.text(1)?,
            by_ai: r.flag(2)?,
            message: r.text(3)?,
        },
        created_at_ms: r.int(4)?,
        revision: r.opt_int(5)?,
        transaction: r
            .opt_text(6)?
            .map(|s| uuid(&s).map(TransactionId))
            .transpose()?,
        includes_ai: r.flag(8)?,
        changes,
    })
}

fn transaction_commits(c: &mut Conn, id: TransactionId) -> Result<Vec<LoggedCommit>> {
    c.query(
        &format!(
            "SELECT {COMMIT_COLS} FROM commits WHERE transaction_id = ? AND seq IS NOT NULL \
             ORDER BY seq"
        ),
        &[tid(id)],
    )?
    .iter()
    .map(commit_from)
    .collect()
}

fn load_snapshot(c: &mut Conn, id: TransactionId) -> Result<TransactionSnapshot> {
    let transaction = fetch_transaction(c, id)?;
    let rows = c.query(
        "SELECT entities FROM transaction_snapshots WHERE transaction_id = ?",
        &[tid(id)],
    )?;
    let json = rows
        .first()
        .ok_or_else(|| corrupt("transaction without snapshot"))?
        .text(0)?;
    let entities: Vec<Entity> = from_json(&json, "snapshot")?;
    let base = Project::from_entities(entities)
        .ok_or_else(|| corrupt("the transaction snapshot is not sound"))?;
    let commits = transaction_commits(c, id)?;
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
        changes: ChangeSet(all).net(),
    })
}

/// Base ouverte en lecture seule avant l'arrivée de l'historique (V1), et toujours pas migrée.
fn lacks_log(c: &mut Conn, legacy: bool) -> Result<bool> {
    Ok(legacy && schema::read_version(c)? < schema::WITH_LOG)
}

fn set_status(
    c: &mut Conn,
    id: TransactionId,
    status: TransactionStatus,
    counter: i64,
) -> Result<()> {
    c.execute(
        "UPDATE transactions SET status = ?, updated_at_ms = ?, touched = ? WHERE id = ?",
        &[
            status_text(status).into(),
            now_ms().into(),
            counter.into(),
            tid(id),
        ],
    )?;
    Ok(())
}

impl Store {
    /// Les deux compteurs en une seule requête.
    pub fn pulse(&mut self) -> Result<Pulse> {
        let legacy = self.legacy;
        self.read(|c| {
            // Lue à chaque battement : un poste resté ouvert apprend ainsi qu'une version plus
            // récente a mis le projet à jour.
            crate::schema::check_version(c)?;
            let sql = match lacks_log(c, legacy)? {
                true => "SELECT revision, updated_at_ms, 0 FROM sync_state WHERE id = ?",
                false => {
                    "SELECT revision, updated_at_ms, transactions FROM sync_state WHERE id = ?"
                }
            };
            let rows = c.query(sql, &[Value::Int(1)])?;
            let r = rows.first().ok_or_else(|| corrupt("sync_state is empty"))?;
            Ok(Pulse {
                revision: Revision {
                    number: r.int(0)?,
                    updated_at_ms: r.int(1)?,
                },
                transactions: r.int(2)?,
            })
        })
    }

    /// Comme `commit` (`expected: None`) ou `commit_expecting`, en signant l'entrée d'historique.
    pub fn commit_signed(
        &mut self,
        expected: Option<Revision>,
        changes: &ChangeSet,
        signature: &Signature,
    ) -> Result<Commit> {
        self.write(expected.map(|r| r.number), changes, signature)
    }

    /// Commits de la version principale, du plus récent au plus ancien, avant la révision donnée.
    /// Ne lit jamais les instantanés de transactions.
    pub fn history(&mut self, before: Option<i64>, limit: usize) -> Result<Vec<LoggedCommit>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let legacy = self.legacy;
        self.read(|c| {
            if lacks_log(c, legacy)? {
                return Ok(Vec::new());
            }
            let rows = c.query(
                &format!(
                    "SELECT {COMMIT_COLS} FROM commits WHERE revision IS NOT NULL AND revision < ? \
                     ORDER BY revision DESC LIMIT ?"
                ),
                &[Value::Int(before.unwrap_or(i64::MAX)), Value::Int(limit)],
            )?;
            rows.iter().map(commit_from).collect()
        })
    }

    /// Ouvre une transaction à partir de la version principale actuelle. L'instantané et la
    /// révision sont lus sous le verrou d'écriture : ils sont cohérents.
    pub fn begin(&mut self, signature: &Signature) -> Result<TransactionSnapshot> {
        self.in_write(|c, revision| {
            let counter = next_counter(c)?;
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
                    "INSERT INTO transactions ({TX_COLS}, touched) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
                ),
                &[
                    tid(transaction.id),
                    signature.author.as_str().into(),
                    signature.by_ai.into(),
                    signature.message.as_str().into(),
                    status_text(transaction.status).into(),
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
                &[tid(transaction.id), to_json(&project.entities())?.into()],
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
    pub fn transactions(&mut self, closed: bool) -> Result<Vec<Transaction>> {
        let filter = if closed {
            ""
        } else {
            "WHERE status IN ('open', 'submitted') "
        };
        let legacy = self.legacy;
        self.read(|c| {
            if lacks_log(c, legacy)? {
                return Ok(Vec::new());
            }
            c.query(
                &format!(
                    "SELECT {TX_COLS}, {TX_AI} FROM transactions {filter}ORDER BY touched DESC"
                ),
                &[],
            )?
            .iter()
            .map(transaction_from)
            .collect()
        })
    }

    pub fn transaction(&mut self, id: TransactionId) -> Result<TransactionSnapshot> {
        let legacy = self.legacy;
        self.read(|c| {
            c.transaction(TxMode::Read, |c| match lacks_log(c, legacy)? {
                true => Err(StoreError::TransactionNotFound),
                false => load_snapshot(c, id),
            })
        })
    }

    /// Commits d'une transaction, du plus ancien au plus récent.
    pub fn transaction_log(&mut self, id: TransactionId) -> Result<Vec<LoggedCommit>> {
        let legacy = self.legacy;
        self.read(|c| {
            c.transaction(TxMode::Read, |c| {
                if lacks_log(c, legacy)? {
                    return Err(StoreError::TransactionNotFound);
                }
                fetch_transaction(c, id)?;
                transaction_commits(c, id)
            })
        })
    }

    /// Ajoute un commit. `expected` est le nombre de commits connu de l'appelant :
    /// `TransactionStale` si un autre y a écrit, `TransactionClosed` si elle est terminée. Ne
    /// touche jamais la version principale ni sa révision. Un `ChangeSet` vide n'écrit rien.
    pub fn commit_to(
        &mut self,
        id: TransactionId,
        expected: i64,
        changes: &ChangeSet,
        signature: &Signature,
    ) -> Result<Transaction> {
        self.in_write(|c, _| {
            let current = fetch_transaction(c, id)?;
            if is_closed(current.status) {
                return Err(StoreError::TransactionClosed);
            }
            if current.commits != expected {
                return Err(StoreError::TransactionStale {
                    current: Box::new(current),
                });
            }
            if changes.is_empty() {
                return Ok(current);
            }
            let counter = next_counter(c)?;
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
                    status_text(TransactionStatus::Open).into(),
                    now.into(),
                    counter.into(),
                    tid(id),
                ],
            )?;
            fetch_transaction(c, id)
        })
    }

    /// Passe à `Submitted`.
    pub fn submit(&mut self, id: TransactionId) -> Result<Transaction> {
        self.in_write(|c, _| {
            let current = fetch_transaction(c, id)?;
            if is_closed(current.status) {
                return Err(StoreError::TransactionClosed);
            }
            if current.status == TransactionStatus::Submitted {
                return Ok(current);
            }
            let counter = next_counter(c)?;
            set_status(c, id, TransactionStatus::Submitted, counter)?;
            fetch_transaction(c, id)
        })
    }

    /// Abandonne la transaction ; son contenu reste consultable.
    pub fn discard(&mut self, id: TransactionId) -> Result<Transaction> {
        self.in_write(|c, _| {
            let current = fetch_transaction(c, id)?;
            if is_closed(current.status) {
                return Err(StoreError::TransactionClosed);
            }
            let counter = next_counter(c)?;
            set_status(c, id, TransactionStatus::Discarded, counter)?;
            fetch_transaction(c, id)
        })
    }

    /// Termine la transaction : écrit `merged` (résultat de `archibald_core::merge` sur la révision
    /// `expected`) dans la version principale, et la marque `Applied`, d'un seul bloc. `Stale` ou
    /// `TransactionStale` si l'un des deux côtés a bougé : refaire la fusion.
    /// `applied_by.message` vide = titre de la transaction. Un `merged` vide (tout est déjà en
    /// place) marque `Applied` sans nouvelle révision ni entrée d'historique : `before == after`.
    pub fn apply(
        &mut self,
        id: TransactionId,
        expected_commits: i64,
        expected: Revision,
        merged: &ChangeSet,
        applied_by: &Signature,
    ) -> Result<Commit> {
        let cached = self.main.take();
        let (commit, main) = self.in_write(|c, before| {
            let current = fetch_transaction(c, id)?;
            if is_closed(current.status) {
                return Err(StoreError::TransactionClosed);
            }
            if before.number != expected.number {
                return Err(StoreError::Stale { current: before });
            }
            if current.commits != expected_commits {
                return Err(StoreError::TransactionStale {
                    current: Box::new(current),
                });
            }
            let mut signature = applied_by.clone();
            if signature.message.is_empty() {
                signature.message = current.signature.message.clone();
            }
            let project = main_version(c, cached, before)?;
            let (after, project) = write_main(c, before, project, merged, &signature, Some(id))?;
            let counter = next_counter(c)?;
            set_status(c, id, TransactionStatus::Applied, counter)?;
            Ok((Commit { before, after }, (after.number, project)))
        })?;
        self.main = Some(main);
        Ok(commit)
    }
}
