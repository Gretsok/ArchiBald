//! Petite couche SQL commune aux deux moteurs : valeurs simples, `execute` / `query`, transactions.
//!
//! Le SQL est écrit une seule fois avec des `?` ; les différences de dialecte (numérotation des
//! paramètres, verrous, existence d'une table) sont toutes traitées ici ou dans `schema.rs` via
//! [`Dialect`]. Toutes les valeurs passent en paramètres, jamais dans le texte SQL.

use crate::{PostgresConfig, StoreError};
use postgres::NoTls;
use postgres::types::{ToSql, Type};
use rusqlite::types::ValueRef;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub(crate) type Result<T> = std::result::Result<T, StoreError>;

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
    pub(crate) fn opt_int(v: Option<i64>) -> Self {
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

    fn bad(i: usize, expected: &str) -> StoreError {
        StoreError::Corrupt(format!("column {i}: expected {expected}"))
    }
    pub(crate) fn text(&self, i: usize) -> Result<String> {
        match self.0.get(i) {
            Some(Value::Text(s)) => Ok(s.clone()),
            _ => Err(Self::bad(i, "text")),
        }
    }
    pub(crate) fn opt_text(&self, i: usize) -> Result<Option<String>> {
        match self.0.get(i) {
            Some(Value::Text(s)) => Ok(Some(s.clone())),
            Some(Value::Null) => Ok(None),
            _ => Err(Self::bad(i, "text or null")),
        }
    }
    pub(crate) fn int(&self, i: usize) -> Result<i64> {
        match self.0.get(i) {
            Some(Value::Int(n)) => Ok(*n),
            _ => Err(Self::bad(i, "integer")),
        }
    }
    pub(crate) fn opt_int(&self, i: usize) -> Result<Option<i64>> {
        match self.0.get(i) {
            Some(Value::Int(n)) => Ok(Some(*n)),
            Some(Value::Null) => Ok(None),
            _ => Err(Self::bad(i, "integer or null")),
        }
    }
    pub(crate) fn real(&self, i: usize) -> Result<f64> {
        match self.0.get(i) {
            Some(Value::Real(r)) => Ok(*r),
            // Un réel entier peut revenir comme entier selon le moteur.
            #[allow(clippy::cast_precision_loss)]
            Some(Value::Int(n)) => Ok(*n as f64),
            _ => Err(Self::bad(i, "real")),
        }
    }
    pub(crate) fn flag(&self, i: usize) -> Result<bool> {
        Ok(self.int(i)? != 0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TxMode {
    Read,
    Write,
}

/// Au-delà, une requête de quelques millisecondes n'est plus honnête : on l'interrompt.
const SQLITE_STATEMENT_TIMEOUT: Duration = Duration::from_secs(30);
/// Taille maximale d'une valeur ou d'une ligne SQLite.
const SQLITE_MAX_LENGTH: i32 = 64 * 1024 * 1024;

pub(crate) struct SqliteConn {
    db: rusqlite::Connection,
    /// Fin autorisée de la requête en cours, en millisecondes depuis `opened`.
    deadline: Arc<AtomicU64>,
    opened: Instant,
}

impl SqliteConn {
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
        let late = move || elapsed_ms(opened) > limit.load(Ordering::Relaxed);
        db.progress_handler(10_000, Some(late))?;
        Ok(Self {
            db,
            deadline,
            opened,
        })
    }

    fn start_timer(&self) {
        let limit = u64::try_from(SQLITE_STATEMENT_TIMEOUT.as_millis()).unwrap_or(u64::MAX);
        let end = elapsed_ms(self.opened).saturating_add(limit);
        self.deadline.store(end, Ordering::Relaxed);
    }
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(crate) struct PgConn {
    client: postgres::Client,
    config: PostgresConfig,
    read_only: bool,
    /// Requêtes préparées, par texte SQL : évite un aller-retour réseau par écriture.
    statements: HashMap<String, postgres::Statement>,
}

impl PgConn {
    fn statement(&mut self, sql: &str) -> Result<postgres::Statement> {
        if let Some(s) = self.statements.get(sql) {
            return Ok(s.clone());
        }
        let stmt = self.client.prepare(&numbered(sql))?;
        self.statements.insert(sql.to_owned(), stmt.clone());
        Ok(stmt)
    }
}

/// `?` → `$1`, `$2`… (PostgreSQL). Aucun `?` littéral n'apparaît dans nos requêtes.
fn numbered(sql: &str) -> String {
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

pub(crate) enum Conn {
    Sqlite(SqliteConn),
    Postgres(Box<PgConn>),
}

static NULL_TEXT: Option<String> = None;
static NULL_INT: Option<i64> = None;

fn pg_params(params: &[Value]) -> Vec<&(dyn ToSql + Sync)> {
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

fn pg_value(row: &postgres::Row, i: usize) -> Result<Value> {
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
            return Err(StoreError::Corrupt(format!("unsupported column type {ty}")));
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

impl Conn {
    pub(crate) fn connect_postgres(cfg: &PostgresConfig, read_only: bool) -> Result<Self> {
        Ok(Self::Postgres(Box::new(PgConn {
            client: connect_postgres(cfg, read_only)?,
            read_only,
            config: cfg.clone(),
            statements: HashMap::new(),
        })))
    }

    /// Ouvre un fichier SQLite ; seul [`FileAccess::Create`] peut le créer. Les réglages qui
    /// modifient le fichier (WAL) sont appliqués plus tard par [`Conn::tune_sqlite`].
    pub(crate) fn open_sqlite(path: &Path, access: FileAccess) -> Result<Self> {
        use rusqlite::OpenFlags;
        let flags = match access {
            FileAccess::Read => OpenFlags::SQLITE_OPEN_READ_ONLY,
            FileAccess::Write => OpenFlags::SQLITE_OPEN_READ_WRITE,
            FileAccess::Create => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        };
        let flags = flags | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = rusqlite::Connection::open_with_flags(path, flags)?;
        Ok(Self::Sqlite(SqliteConn::new(db)?))
    }

    /// Base vide en mémoire, pour connaître le schéma attendu.
    pub(crate) fn sqlite_in_memory() -> Result<Self> {
        let db = rusqlite::Connection::open_in_memory()?;
        Ok(Self::Sqlite(SqliteConn::new(db)?))
    }

    /// WAL (lecteurs et écrivain ne se bloquent pas), `synchronous = NORMAL`, clés étrangères.
    pub(crate) fn tune_sqlite(&mut self) -> Result<()> {
        self.batch(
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
                c.start_timer();
                let mut stmt = c.db.prepare_cached(sql)?;
                Ok(stmt.execute(rusqlite::params_from_iter(sqlite_params(params)))? as u64)
            }
            Self::Postgres(pg) => {
                let stmt = pg.statement(sql)?;
                Ok(pg.client.execute(&stmt, &pg_params(params))?)
            }
        }
    }

    pub(crate) fn query(&mut self, sql: &str, params: &[Value]) -> Result<Vec<Row>> {
        match self {
            Self::Sqlite(c) => {
                c.start_timer();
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
                                    .map_err(|_| StoreError::Corrupt("text is not UTF-8".into()))?,
                            ),
                            ValueRef::Blob(_) => {
                                return Err(StoreError::Corrupt("unexpected blob".into()));
                            }
                        });
                    }
                    out.push(Row(vals));
                }
                Ok(out)
            }
            Self::Postgres(pg) => {
                let stmt = pg.statement(sql)?;
                let rows = pg.client.query(&stmt, &pg_params(params))?;
                rows.iter()
                    .map(|r| {
                        (0..r.len())
                            .map(|i| pg_value(r, i))
                            .collect::<Result<Vec<_>>>()
                            .map(Row)
                    })
                    .collect()
            }
        }
    }

    /// Script sans paramètres (transactions, DDL, réglages).
    pub(crate) fn batch(&mut self, sql: &str) -> Result<()> {
        match self {
            Self::Sqlite(c) => {
                c.start_timer();
                Ok(c.db.execute_batch(sql)?)
            }
            Self::Postgres(pg) => Ok(pg.client.batch_execute(sql)?),
        }
    }

    /// À appeler après un changement de schéma : les requêtes préparées PostgreSQL sont périmées.
    pub(crate) fn schema_changed(&mut self) {
        if let Self::Postgres(pg) = self {
            pg.statements.clear();
        }
    }

    /// Exécute `f` dans une transaction : validée si `f` réussit, annulée sinon.
    pub(crate) fn transaction<T>(
        &mut self,
        mode: TxMode,
        f: impl FnOnce(&mut Conn) -> Result<T>,
    ) -> Result<T> {
        let begin = match (self.dialect(), mode) {
            (Dialect::Sqlite, TxMode::Read) => "BEGIN",
            // Prend le verrou d'écriture tout de suite : pas d'échec tardif « database is locked ».
            (Dialect::Sqlite, TxMode::Write) => "BEGIN IMMEDIATE",
            (Dialect::Postgres, TxMode::Read) => "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY",
            // Explicite : après l'attente du verrou, il faut voir ce que le précédent a écrit, quel
            // que soit le niveau par défaut du serveur.
            (Dialect::Postgres, TxMode::Write) => "BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE",
        };
        self.batch(begin)?;
        match f(self) {
            Ok(v) => match self.batch("COMMIT") {
                Ok(()) => Ok(v),
                Err(e) => {
                    // Un COMMIT refusé (clé étrangère différée) laisse la transaction ouverte en SQLite.
                    let _ = self.batch("ROLLBACK");
                    Err(e)
                }
            },
            Err(e) => {
                let _ = self.batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Vrai si la connexion PostgreSQL est coupée.
    pub(crate) fn is_lost(&self) -> bool {
        match self {
            Self::Sqlite(_) => false,
            Self::Postgres(pg) => pg.client.is_closed(),
        }
    }

    /// Une seule tentative de reconnexion (PostgreSQL) ; erreur renvoyée telle quelle.
    pub(crate) fn reconnect(&mut self) -> Result<()> {
        if let Self::Postgres(pg) = self {
            pg.client = connect_postgres(&pg.config, pg.read_only)?;
            pg.statements.clear();
        }
        Ok(())
    }

    pub(crate) fn ensure_alive(&mut self) -> Result<()> {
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

    /// Le fichier SQLite n'est pas une base.
    pub(crate) fn is_not_a_database(&self) -> bool {
        matches!(self, Self::Sqlite(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::NotADatabase)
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
