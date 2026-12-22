//! Petite couche SQL commune aux deux moteurs : valeurs simples, `execute` / `query`, transactions.
//!
//! Le SQL est écrit une seule fois avec des `?` ; les différences de dialecte (numérotation des
//! paramètres, verrous, existence d'une table) sont toutes traitées ici ou dans `schema.rs` via
//! [`Dialect`]. Toutes les valeurs passent en paramètres, jamais dans le texte SQL.

use crate::stored_names::StoredName;
use crate::{Location, PostgresConfig, StoreError};
use postgres::NoTls;
use postgres::types::{ToSql, Type};
use rusqlite::types::ValueRef;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(crate) type Result<T> = std::result::Result<T, StoreError>;

pub(crate) fn corrupt(message: impl Into<String>) -> StoreError {
    StoreError::Corrupt(message.into())
}

/// Délai de connexion PostgreSQL : un serveur injoignable ne doit pas figer l'application.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Attente maximale d'un verrou SQLite tenu par un autre poste.
const SQLITE_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dialect {
    Sqlite,
    Postgres,
}

/// Valeur échangée avec la base. `Null` ne sert qu'aux colonnes `TEXT` (seules nullables).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    /// `NULL` pour une colonne `BIGINT` (PostgreSQL type les paramètres).
    NullInt,
    Int(i64),
    Real(f64),
    Text(String),
}

impl Value {
    pub(crate) fn from_optional_int(v: Option<i64>) -> Self {
        v.map_or(Self::NullInt, Self::Int)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Self::Text(v.to_owned())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}
impl From<Uuid> for Value {
    fn from(v: Uuid) -> Self {
        Self::Text(v.to_string())
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}
impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Self::Int(i64::from(v))
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::Int(i64::from(v))
    }
}
impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Self::Real(f64::from(v))
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        v.map_or(Self::Null, Into::into)
    }
}

fn sqlite_params(params: &[Value]) -> Vec<rusqlite::types::Value> {
    use rusqlite::types::Value as V;
    params
        .iter()
        .map(|v| match v {
            Value::Null | Value::NullInt => V::Null,
            Value::Int(i) => V::Integer(*i),
            Value::Real(r) => V::Real(*r),
            Value::Text(s) => V::Text(s.clone()),
        })
        .collect()
}

/// Une ligne de résultat.
pub(crate) struct Row(Vec<Value>);

impl Row {
    pub(crate) fn values(&self) -> &[Value] {
        &self.0
    }

    fn unexpected(i: usize, expected: &str) -> StoreError {
        corrupt(format!("column {i}: expected {expected}"))
    }
    pub(crate) fn text(&self, i: usize) -> Result<String> {
        match self.0.get(i) {
            Some(Value::Text(s)) => Ok(s.clone()),
            _ => Err(Self::unexpected(i, "text")),
        }
    }
    pub(crate) fn opt_text(&self, i: usize) -> Result<Option<String>> {
        match self.0.get(i) {
            Some(Value::Text(s)) => Ok(Some(s.clone())),
            Some(Value::Null) => Ok(None),
            _ => Err(Self::unexpected(i, "text or null")),
        }
    }
    pub(crate) fn uuid(&self, i: usize) -> Result<Uuid> {
        self.opt_uuid(i)?.ok_or_else(|| Self::unexpected(i, "text"))
    }
    pub(crate) fn opt_uuid(&self, i: usize) -> Result<Option<Uuid>> {
        let parse = |text: String| {
            Uuid::parse_str(&text).map_err(|e| corrupt(format!("invalid identifier {text:?}: {e}")))
        };
        self.opt_text(i)?.map(parse).transpose()
    }
    /// Une valeur énumérée, écrite sous son nom stable.
    pub(crate) fn named<T: StoredName>(&self, i: usize) -> Result<T> {
        T::from_stored_name(&self.text(i)?)
    }
    pub(crate) fn int(&self, i: usize) -> Result<i64> {
        match self.0.get(i) {
            Some(Value::Int(n)) => Ok(*n),
            _ => Err(Self::unexpected(i, "integer")),
        }
    }
    pub(crate) fn opt_int(&self, i: usize) -> Result<Option<i64>> {
        match self.0.get(i) {
            Some(Value::Int(n)) => Ok(Some(*n)),
            Some(Value::Null) => Ok(None),
            _ => Err(Self::unexpected(i, "integer or null")),
        }
    }
    pub(crate) fn real(&self, i: usize) -> Result<f64> {
        match self.0.get(i) {
            Some(Value::Real(r)) => Ok(*r),
            // Un réel entier peut revenir comme entier selon le moteur.
            #[allow(clippy::cast_precision_loss)]
            Some(Value::Int(n)) => Ok(*n as f64),
            _ => Err(Self::unexpected(i, "real")),
        }
    }
    pub(crate) fn boolean(&self, i: usize) -> Result<bool> {
        Ok(self.int(i)? != 0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransactionMode {
    Read,
    Write,
}

/// Au-delà, une requête de quelques millisecondes n'est plus honnête : on l'interrompt.
const SQLITE_STATEMENT_TIMEOUT: Duration = Duration::from_secs(30);
/// Taille maximale d'une valeur ou d'une ligne SQLite.
const SQLITE_MAX_LENGTH: i32 = 64 * 1024 * 1024;

pub(crate) struct SqliteConnection {
    db: rusqlite::Connection,
    /// Fin autorisée de la requête en cours, en millisecondes depuis `opened`.
    deadline: Arc<AtomicU64>,
    opened: Instant,
}

impl SqliteConnection {
    /// Un projet peut venir de n'importe où : rien de ce que contient le fichier ne doit s'exécuter.
    /// Les cascades des clés étrangères ne sont pas des déclencheurs et restent actives.
    fn new(mut db: rusqlite::Connection) -> Result<Self> {
        use rusqlite::config::DbConfig;
        use rusqlite::limits::Limit;
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
        db.set_limit(Limit::SQLITE_LIMIT_LENGTH, SQLITE_MAX_LENGTH)?;
        db.busy_timeout(SQLITE_BUSY_TIMEOUT)?;
        let opened = Instant::now();
        let deadline = Arc::new(AtomicU64::new(u64::MAX));
        let limit = Arc::clone(&deadline);
        let is_late = move || milliseconds_since(opened) > limit.load(Ordering::Relaxed);
        db.progress_handler(10_000, Some(is_late))?;
        Ok(Self {
            db,
            deadline,
            opened,
        })
    }

    fn start_statement_timer(&self) {
        let limit = u64::try_from(SQLITE_STATEMENT_TIMEOUT.as_millis()).unwrap_or(u64::MAX);
        let end = milliseconds_since(self.opened).saturating_add(limit);
        self.deadline.store(end, Ordering::Relaxed);
    }
}

fn milliseconds_since(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(crate) struct PostgresConnection {
    client: postgres::Client,
    config: PostgresConfig,
    read_only: bool,
    /// Requêtes préparées, par texte SQL : évite un aller-retour réseau par écriture.
    statements: HashMap<String, postgres::Statement>,
}

impl PostgresConnection {
    fn prepare_once(&mut self, sql: &str) -> Result<postgres::Statement> {
        if let Some(s) = self.statements.get(sql) {
            return Ok(s.clone());
        }
        let stmt = self.client.prepare(&number_placeholders(sql))?;
        self.statements.insert(sql.to_owned(), stmt.clone());
        Ok(stmt)
    }
}

/// `?` → `$1`, `$2`… (PostgreSQL). Aucun `?` littéral n'apparaît dans nos requêtes.
fn number_placeholders(sql: &str) -> String {
    let mut n = 0;
    let mut out = String::with_capacity(sql.len() + 8);
    for ch in sql.chars() {
        if ch == '?' {
            n += 1;
            out.push('$');
            out.push_str(&n.to_string());
        } else {
            out.push(ch);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileAccess {
    Read,
    Write,
    Create,
}

pub(crate) enum Connection {
    Sqlite(SqliteConnection),
    Postgres(Box<PostgresConnection>),
}

static NULL_TEXT: Option<String> = None;
static NULL_INT: Option<i64> = None;

fn postgres_params(params: &[Value]) -> Vec<&(dyn ToSql + Sync)> {
    params
        .iter()
        .map(|v| -> &(dyn ToSql + Sync) {
            match v {
                Value::Null => &NULL_TEXT,
                Value::NullInt => &NULL_INT,
                Value::Int(i) => i,
                Value::Real(r) => r,
                Value::Text(s) => s,
            }
        })
        .collect()
}

fn postgres_value(row: &postgres::Row, i: usize) -> Result<Value> {
    let ty = row.columns()[i].type_();
    Ok(
        if *ty == Type::TEXT || *ty == Type::VARCHAR || *ty == Type::NAME {
            row.try_get::<_, Option<String>>(i)?
                .map_or(Value::Null, Value::Text)
        } else if *ty == Type::INT8 {
            row.try_get::<_, Option<i64>>(i)?
                .map_or(Value::Null, Value::Int)
        } else if *ty == Type::INT4 {
            row.try_get::<_, Option<i32>>(i)?
                .map_or(Value::Null, |n| Value::Int(i64::from(n)))
        } else if *ty == Type::FLOAT8 {
            row.try_get::<_, Option<f64>>(i)?
                .map_or(Value::Null, Value::Real)
        } else {
            return Err(corrupt(format!("unsupported column type {ty}")));
        },
    )
}

fn connect_postgres(cfg: &PostgresConfig, read_only: bool) -> Result<postgres::Client> {
    let mut c = postgres::Config::new();
    c.host(&cfg.host)
        .port(cfg.port)
        .dbname(&cfg.database)
        .user(&cfg.user)
        .connect_timeout(CONNECT_TIMEOUT)
        .application_name("archibald");
    if read_only {
        c.options("-c default_transaction_read_only=on");
    }
    if !cfg.password.is_empty() {
        c.password(&cfg.password);
    }
    if cfg.tls {
        c.ssl_mode(postgres::config::SslMode::Require);
        let connector =
            postgres_native_tls::MakeTlsConnector::new(native_tls::TlsConnector::new()?);
        Ok(c.connect(connector)?)
    } else {
        c.ssl_mode(postgres::config::SslMode::Disable);
        Ok(c.connect(NoTls)?)
    }
}

impl Connection {
    pub(crate) fn connect_postgres(cfg: &PostgresConfig, read_only: bool) -> Result<Self> {
        Ok(Self::Postgres(Box::new(PostgresConnection {
            client: connect_postgres(cfg, read_only)?,
            read_only,
            config: cfg.clone(),
            statements: HashMap::new(),
        })))
    }

    /// Se connecte à une base déjà là, sans contrôler qu'elle contient un projet. Ne crée rien.
    pub(crate) fn open_existing(location: &Location, read_only: bool) -> Result<Self> {
        match location {
            Location::Sqlite(path) if !path.is_file() => Err(StoreError::NotAProject),
            Location::Sqlite(path) if read_only => Self::open_sqlite(path, FileAccess::Read),
            Location::Sqlite(path) => Self::open_sqlite(path, FileAccess::Write),
            Location::Postgres(cfg) => Self::connect_postgres(cfg, read_only),
        }
    }

    /// Ouvre un fichier SQLite ; seul [`FileAccess::Create`] peut le créer. Les réglages qui
    /// modifient le fichier (WAL) sont appliqués plus tard par [`Connection::configure_sqlite`].
    pub(crate) fn open_sqlite(path: &Path, access: FileAccess) -> Result<Self> {
        use rusqlite::OpenFlags;
        let flags = match access {
            FileAccess::Read => OpenFlags::SQLITE_OPEN_READ_ONLY,
            FileAccess::Write => OpenFlags::SQLITE_OPEN_READ_WRITE,
            FileAccess::Create => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        };
        let flags = flags | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = rusqlite::Connection::open_with_flags(path, flags)?;
        Ok(Self::Sqlite(SqliteConnection::new(db)?))
    }

    /// Base vide en mémoire, pour connaître le schéma attendu.
    pub(crate) fn sqlite_in_memory() -> Result<Self> {
        let db = rusqlite::Connection::open_in_memory()?;
        Ok(Self::Sqlite(SqliteConnection::new(db)?))
    }

    /// WAL (lecteurs et écrivain ne se bloquent pas), `synchronous = NORMAL`, clés étrangères.
    pub(crate) fn configure_sqlite(&mut self) -> Result<()> {
        self.execute_script(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
        )
    }

    pub(crate) fn dialect(&self) -> Dialect {
        match self {
            Self::Sqlite(_) => Dialect::Sqlite,
            Self::Postgres(_) => Dialect::Postgres,
        }
    }

    pub(crate) fn execute(&mut self, sql: &str, params: &[Value]) -> Result<u64> {
        match self {
            Self::Sqlite(c) => {
                c.start_statement_timer();
                let mut stmt = c.db.prepare_cached(sql)?;
                Ok(stmt.execute(rusqlite::params_from_iter(sqlite_params(params)))? as u64)
            }
            Self::Postgres(c) => {
                let stmt = c.prepare_once(sql)?;
                Ok(c.client.execute(&stmt, &postgres_params(params))?)
            }
        }
    }

    pub(crate) fn query(&mut self, sql: &str, params: &[Value]) -> Result<Vec<Row>> {
        match self {
            Self::Sqlite(c) => {
                c.start_statement_timer();
                let mut stmt = c.db.prepare_cached(sql)?;
                let n = stmt.column_count();
                let mut rows = stmt.query(rusqlite::params_from_iter(sqlite_params(params)))?;
                let mut out = Vec::new();
                while let Some(row) = rows.next()? {
                    let mut vals = Vec::with_capacity(n);
                    for i in 0..n {
                        vals.push(match row.get_ref(i)? {
                            ValueRef::Null => Value::Null,
                            ValueRef::Integer(v) => Value::Int(v),
                            ValueRef::Real(v) => Value::Real(v),
                            ValueRef::Text(b) => Value::Text(
                                String::from_utf8(b.to_vec())
                                    .map_err(|_| corrupt("text is not UTF-8"))?,
                            ),
                            ValueRef::Blob(_) => {
                                return Err(corrupt("unexpected blob"));
                            }
                        });
                    }
                    out.push(Row(vals));
                }
                Ok(out)
            }
            Self::Postgres(c) => {
                let stmt = c.prepare_once(sql)?;
                let rows = c.client.query(&stmt, &postgres_params(params))?;
                rows.iter()
                    .map(|r| {
                        (0..r.len())
                            .map(|i| postgres_value(r, i))
                            .collect::<Result<Vec<_>>>()
                            .map(Row)
                    })
                    .collect()
            }
        }
    }

    /// La ligne unique d'une table de compteurs : son absence est une base abîmée.
    pub(crate) fn query_single_row(
        &mut self,
        sql: &str,
        params: &[Value],
        table: &str,
    ) -> Result<Row> {
        let first = self.query(sql, params)?.into_iter().next();
        first.ok_or_else(|| corrupt(format!("{table} is empty")))
    }

    /// Script sans paramètres (transactions, DDL, réglages).
    pub(crate) fn execute_script(&mut self, sql: &str) -> Result<()> {
        match self {
            Self::Sqlite(c) => {
                c.start_statement_timer();
                Ok(c.db.execute_batch(sql)?)
            }
            Self::Postgres(c) => Ok(c.client.batch_execute(sql)?),
        }
    }

    /// À appeler après un changement de schéma : les requêtes préparées PostgreSQL sont périmées.
    pub(crate) fn forget_prepared_statements(&mut self) {
        if let Self::Postgres(c) = self {
            c.statements.clear();
        }
    }

    /// Exécute `f` dans une transaction : validée si `f` réussit, annulée sinon.
    pub(crate) fn transaction<T>(
        &mut self,
        mode: TransactionMode,
        f: impl FnOnce(&mut Connection) -> Result<T>,
    ) -> Result<T> {
        let begin = match (self.dialect(), mode) {
            (Dialect::Sqlite, TransactionMode::Read) => "BEGIN",
            // Prend le verrou d'écriture tout de suite : pas d'échec tardif « database is locked ».
            (Dialect::Sqlite, TransactionMode::Write) => "BEGIN IMMEDIATE",
            (Dialect::Postgres, TransactionMode::Read) => {
                "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY"
            }
            // Explicite : après l'attente du verrou, il faut voir ce que le précédent a écrit, quel
            // que soit le niveau par défaut du serveur.
            (Dialect::Postgres, TransactionMode::Write) => {
                "BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE"
            }
        };
        self.execute_script(begin)?;
        let result = f(self).and_then(|value| {
            self.execute_script("COMMIT")?;
            Ok(value)
        });
        if result.is_err() {
            // Même un COMMIT refusé (clé étrangère différée) laisse la transaction ouverte en SQLite.
            let _ = self.execute_script("ROLLBACK");
        }
        result
    }

    /// Vrai si la connexion PostgreSQL est coupée.
    pub(crate) fn is_lost(&self) -> bool {
        match self {
            Self::Sqlite(_) => false,
            Self::Postgres(c) => c.client.is_closed(),
        }
    }

    /// Une seule tentative de reconnexion (PostgreSQL) ; erreur renvoyée telle quelle.
    pub(crate) fn reconnect(&mut self) -> Result<()> {
        if let Self::Postgres(c) = self {
            c.client = connect_postgres(&c.config, c.read_only)?;
            c.statements.clear();
        }
        Ok(())
    }

    pub(crate) fn reconnect_if_lost(&mut self) -> Result<()> {
        if self.is_lost() {
            self.reconnect()?;
        }
        Ok(())
    }
}

impl StoreError {
    /// Verrou SQLite tenu par un autre processus.
    pub(crate) fn is_busy(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
        matches!(self, Self::Sqlite(rusqlite::Error::SqliteFailure(e, _))
            if matches!(e.code, DatabaseBusy | DatabaseLocked))
    }

    /// Un fichier qui n'est pas une base SQLite n'est pas un projet : c'est ce qu'il faut dire à
    /// l'utilisateur, plutôt que l'erreur de SQLite.
    pub(crate) fn or_not_a_project(self) -> Self {
        match self {
            Self::Sqlite(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::NotADatabase =>
            {
                Self::NotAProject
            }
            other => other,
        }
    }

    /// Violation d'une contrainte d'intégrité (clé étrangère, unicité, CHECK, NOT NULL).
    pub(crate) fn is_constraint_violation(&self) -> bool {
        match self {
            Self::Sqlite(rusqlite::Error::SqliteFailure(e, _)) => {
                e.code == rusqlite::ErrorCode::ConstraintViolation
            }
            // Classe SQLSTATE 23 : integrity_constraint_violation.
            Self::Postgres(e) => e
                .as_db_error()
                .is_some_and(|d| d.code().code().starts_with("23")),
            _ => false,
        }
    }
}
