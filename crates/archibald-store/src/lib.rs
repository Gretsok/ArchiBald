//! Persistance d'un projet : une base par projet, SQLite (par défaut) ou PostgreSQL.
//!
//! Un seul code de dépôt (`repo.rs`) sert les deux moteurs au-dessus d'une petite couche SQL
//! (`sql.rs`). Chaque écriture est une transaction qui verrouille la ligne `sync_state`, applique
//! les changements et incrémente la révision : les écrivains (postes, IA) passent un par un.
//!
//! Comportement face aux écritures concurrentes : voir `rebase.rs` pour [`Store::commit`], qui
//! n'exige pas d'être à jour ; les autres écritures refusent une version périmée.

mod log;
mod meta;
mod rebase;
mod repo;
mod schema;
mod sql;

pub use meta::{InvalidPin, Pin, ProjectInfo, member_grants};

/// Format des données que cette version lit et écrit. Un projet d'un format plus ancien s'ouvre
/// en lecture seule, ou en écriture après [`Store::upgrade`] ; d'un format plus récent, il ne
/// s'ouvre pas, mais [`Store::inspect`] le lit quand même.
pub const FORMAT: i64 = schema::CURRENT_VERSION;

pub use log::{
    CommitId, LoggedCommit, Pulse, Signature, Transaction, TransactionId, TransactionSnapshot,
    TransactionStatus,
};

use archibald_core::{ChangeSet, Project};
use sql::{Conn, Dialect, FileAccess, TxMode};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Où vit la base d'un projet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Sqlite(PathBuf),
    Postgres(PostgresConfig),
}

impl Location {
    /// Nom lisible de l'emplacement, sans le mot de passe : chemin du fichier, ou
    /// `utilisateur@hôte:port/base`.
    pub fn display_name(&self) -> String {
        match self {
            Self::Sqlite(path) => path.display().to_string(),
            Self::Postgres(c) => format!("{}@{}:{}/{}", c.user, c.host, c.port, c.database),
        }
    }

    /// Le moteur accepte-t-il les liens de contexte vers un chemin local ([`LinkKind::LocalPath`]) ?
    /// Seulement SQLite : le chemin est relatif au dossier du fichier de projet, qu'une base
    /// partagée n'a pas. L'interface ne les propose qu'ici ; la base ne les refuse jamais.
    ///
    /// [`LinkKind::LocalPath`]: archibald_core::LinkKind::LocalPath
    pub fn supports_local_paths(&self) -> bool {
        matches!(self, Self::Sqlite(_))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct PostgresConfig {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    pub password: String,
    /// Exige une connexion chiffrée.
    pub tls: bool,
}

// Écrit à la main pour ne jamais afficher le mot de passe dans un journal.
impl fmt::Debug for PostgresConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PostgresConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("database", &self.database)
            .field("user", &self.user)
            .field("password", &"***")
            .field("tls", &self.tls)
            .finish()
    }
}

fn percent_decode(s: &str) -> Result<String, StoreError> {
    let bad = || StoreError::InvalidLocation("invalid percent-encoding in URL".into());
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3).ok_or_else(bad)?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| bad())?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| bad())
}

impl PostgresConfig {
    /// Lit `postgres://utilisateur:motdepasse@hôte:port/base?sslmode=require`. Le port vaut 5432
    /// par défaut. La connexion est chiffrée, avec contrôle du certificat, sauf si l'hôte est cette
    /// machine (`localhost`, `127.0.0.1`, `::1`) ; `sslmode=require`, `verify-ca` ou `verify-full`
    /// l'exige même là, `sslmode=disable` y renonce partout. `prefer` et `allow` ne changent rien :
    /// on ne passe jamais en clair vers une autre machine sans que ce soit écrit.
    ///
    /// Les messages d'erreur ne répètent jamais l'URL (elle contient le mot de passe).
    pub fn from_url(url: &str) -> Result<Self, StoreError> {
        let err = |m: &str| StoreError::InvalidLocation(m.to_owned());
        let rest = url
            .strip_prefix("postgresql://")
            .or_else(|| url.strip_prefix("postgres://"))
            .ok_or_else(|| err("URL must start with postgres:// or postgresql://"))?;
        let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (authority, database) = rest
            .split_once('/')
            .ok_or_else(|| err("URL has no database name"))?;
        let database = percent_decode(database)?;
        if database.is_empty() {
            return Err(err("URL has no database name"));
        }
        let (userinfo, hostport) = authority.rsplit_once('@').unwrap_or(("", authority));
        let (user, password) = userinfo.split_once(':').unwrap_or((userinfo, ""));
        let user = percent_decode(user)?;
        if user.is_empty() {
            return Err(err("URL has no user"));
        }
        let (host, port) = if let Some(v6) = hostport.strip_prefix('[') {
            let (host, after) = v6.split_once(']').ok_or_else(|| err("invalid IPv6 host"))?;
            (host, after.strip_prefix(':'))
        } else {
            match hostport.rsplit_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (hostport, None),
            }
        };
        if host.is_empty() {
            return Err(err("URL has no host"));
        }
        let port = match port {
            None | Some("") => 5432,
            Some(p) => p.parse().map_err(|_| err("invalid port"))?,
        };
        let host = percent_decode(host)?;
        let local = ["localhost", "127.0.0.1", "::1"];
        let distant = !local.iter().any(|name| host.eq_ignore_ascii_case(name));
        let mut tls = distant;
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            if let Some(("sslmode", mode)) = pair.split_once('=') {
                tls = match mode {
                    "disable" => false,
                    "allow" | "prefer" => distant,
                    "require" | "verify-ca" | "verify-full" => true,
                    _ => return Err(err("unknown sslmode")),
                };
            }
        }
        Ok(Self {
            host,
            port,
            database,
            user,
            password: percent_decode(password)?,
            tls,
        })
    }
}

/// État de la table de synchronisation. Compare `number` ; `updated_at_ms` sert à l'affichage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    /// Augmente de 1 à chaque écriture validée, tous postes confondus.
    pub number: i64,
    /// Heure de dernière mise à jour, en millisecondes Unix.
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub project: Project,
    pub revision: Revision,
}

/// Résultat d'une écriture. Si `before` n'est pas la dernière révision connue de l'appelant, un
/// autre poste a écrit entre-temps : il faut recharger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Commit {
    pub before: Revision,
    pub after: Revision,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("a project already exists at this location")]
    AlreadyExists,
    #[error("no ArchiBald project at this location")]
    NotAProject,
    #[error("this project was created by a newer version of ArchiBald (schema {found})")]
    NewerSchema { found: i64 },
    /// Le projet est d'un format plus ancien : il faut le mettre à jour ([`Store::upgrade`]) avant
    /// d'y écrire, ce que l'utilisateur doit accepter.
    #[error(
        "this project was created by an older version of ArchiBald and must be updated (schema {found})"
    )]
    OutdatedSchema { found: i64 },
    /// Une écriture visait une entité supprimée entre-temps par un autre poste (ou dont le parent
    /// l'a été), ou violait une règle d'unicité : rien n'a été écrit, il faut recharger.
    #[error("conflict with a concurrent change: {0}")]
    Conflict(String),
    /// `commit_expecting` : la base a avancé depuis la révision attendue ; rien n'a été écrit.
    #[error("the project changed in the meantime (now at revision {})", .current.number)]
    Stale { current: Revision },
    /// Écriture demandée à un [`Store::open_read_only`] : rien n'a été fait.
    #[error("this project is open for reading only")]
    ReadOnly,
    #[error("no such transaction")]
    TransactionNotFound,
    /// La transaction est déjà appliquée ou abandonnée.
    #[error("this transaction is closed")]
    TransactionClosed,
    /// Un autre auteur a écrit dans la transaction depuis la version attendue.
    #[error("the transaction changed in the meantime (now at commit {})", .current.commits)]
    TransactionStale { current: Box<Transaction> },
    #[error("invalid database location: {0}")]
    InvalidLocation(String),
    #[error("invalid data in database: {0}")]
    Corrupt(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("{}", postgres_message(.0))]
    Postgres(#[from] postgres::Error),
    #[error(transparent)]
    Tls(#[from] native_tls::Error),
}

/// `postgres::Error` n'affiche que son enveloppe (« db error », « error connecting to server ») :
/// le motif utile, celui que l'utilisateur peut corriger, est dans sa cause.
fn postgres_message(error: &postgres::Error) -> String {
    if let Some(db) = error.as_db_error() {
        return match db.hint() {
            Some(hint) => format!("{} ({hint})", db.message()),
            None => db.message().to_owned(),
        };
    }
    let mut message = error.to_string();
    let mut cause = std::error::Error::source(error);
    while let Some(c) = cause {
        message.push_str(": ");
        message.push_str(&c.to_string());
        cause = c.source();
    }
    message
}

/// Connexion à la base d'un projet. `Send` : l'application l'utilise depuis un fil dédié.
pub struct Store {
    conn: Conn,
    /// Version principale après la dernière écriture de [`Store::commit`] : la relire à chaque
    /// modification serait lent sur un gros projet. Ne vaut que pour cette révision.
    main: Option<(i64, Project)>,
    read_only: bool,
    /// Ouverte sans migration dans une version qui n'avait pas d'historique.
    legacy: bool,
}

/// La version principale telle qu'elle est sous le verrou d'écriture, sans relire la base si l'on a
/// gardé cette révision.
fn main_version(
    c: &mut Conn,
    cached: Option<(i64, Project)>,
    current: Revision,
) -> Result<Project, StoreError> {
    match cached {
        Some((number, project)) if number == current.number => Ok(project),
        _ => repo::read_project(c),
    }
}

/// Écrit `changes` sur `project`, la version principale actuelle, et les note dans l'historique.
/// Rend la révision et le projet obtenus. Vide : rien n'est écrit.
fn write_main(
    c: &mut Conn,
    before: Revision,
    mut project: Project,
    changes: &ChangeSet,
    signature: &Signature,
    transaction: Option<TransactionId>,
) -> Result<(Revision, Project), StoreError> {
    if changes.is_empty() {
        return Ok((before, project));
    }
    for change in &changes.0 {
        repo::apply_change(c, change)?;
    }
    let after = repo::bump_revision(c, before, now_ms())?;
    log::record_main(c, signature, changes, after, transaction)?;
    project.apply(changes);
    // Un projet invalide ne se rouvrirait plus jamais.
    if !project.is_valid() {
        return Err(StoreError::Conflict(
            "the resulting project would break a rule of the model".into(),
        ));
    }
    Ok((after, project))
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.conn.dialect() {
            Dialect::Sqlite => "sqlite",
            Dialect::Postgres => "postgres",
        };
        f.debug_struct("Store").field("backend", &kind).finish()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Clé du verrou consultatif PostgreSQL qui sérialise les créations concurrentes (« ARCHIBAL »).
const CREATE_LOCK_KEY: i64 = 0x4152_4348_4942_414C;

impl Store {
    /// Crée les tables et y écrit `project`. Échoue si un projet y est déjà.
    ///
    /// SQLite : un fichier non vide, projet ou non, n'est jamais touché (`AlreadyExists`) ; un
    /// fichier vide ou absent est accepté. PostgreSQL : la base doit exister (vide ou non).
    pub fn create(location: &Location, project: &Project) -> Result<(Self, Revision), StoreError> {
        match location {
            Location::Sqlite(path) => Self::create_sqlite(path, project),
            Location::Postgres(cfg) => {
                let mut conn = Conn::connect_postgres(cfg, false)?;
                let revision = Self::initialize(&mut conn, project)?;
                Ok((Self::over(conn), revision))
            }
        }
    }

    fn create_sqlite(path: &Path, project: &Project) -> Result<(Self, Revision), StoreError> {
        let size = || std::fs::metadata(path).ok().map(|m| (m.is_file(), m.len()));
        if size().is_some_and(|(file, len)| file && len > 0) {
            return Err(StoreError::AlreadyExists);
        }
        // Un seul processus peut se dire créateur du fichier, donc avoir le droit de le retirer.
        let mut options = std::fs::OpenOptions::new();
        let fresh = options.write(true).create_new(true).open(path).is_ok();
        let attempt = (|| -> Result<_, StoreError> {
            let mut conn = Conn::open_sqlite(path, FileAccess::Create)?;
            conn.batch("PRAGMA foreign_keys = ON")?;
            let revision = Self::initialize(&mut conn, project)?;
            // Après seulement : passer en WAL écrit dans le fichier, et un arrêt entre les deux
            // laisserait un fichier ni vide ni projet, refusé partout. Sans WAL, tout marche aussi.
            let _ = conn.tune_sqlite();
            Ok((Self::over(conn), revision))
        })();
        // Un échec laisse le fichier vide. S'il ne l'est plus, ou s'il est verrouillé, un autre
        // processus y crée son projet : ne pas y toucher.
        if let Err(error) = &attempt
            && fresh
            && !error.is_busy()
            && size() == Some((true, 0))
        {
            let _ = std::fs::remove_file(path);
        }
        attempt
    }

    fn initialize(conn: &mut Conn, project: &Project) -> Result<Revision, StoreError> {
        conn.transaction(TxMode::Write, |c| {
            if c.dialect() == Dialect::Postgres {
                c.execute(
                    "SELECT pg_advisory_xact_lock(?)",
                    &[sql::Value::Int(CREATE_LOCK_KEY)],
                )?;
            }
            if schema::project_exists(c)? {
                return Err(StoreError::AlreadyExists);
            }
            schema::migrate(c)?;
            repo::initialize(c, project, now_ms())
        })
    }

    /// Ouvre un projet existant pour y écrire. Ne crée jamais de fichier et ne migre jamais : un
    /// projet d'un format plus ancien est refusé ([`StoreError::OutdatedSchema`]).
    pub fn open(location: &Location) -> Result<(Self, Snapshot), StoreError> {
        let (mut conn, version) = Self::connect(location, false)?;
        if version < schema::CURRENT_VERSION {
            return Err(StoreError::OutdatedSchema { found: version });
        }
        // Après le contrôle : un fichier étranger ne doit pas être modifié.
        if conn.dialect() == Dialect::Sqlite {
            conn.tune_sqlite()?;
        }
        let mut store = Self::over(conn);
        let snapshot = store.load()?;
        Ok((store, snapshot))
    }

    /// Met le projet au format de cette version ; ne fait rien s'il y est déjà. Après, les versions
    /// plus anciennes ne peuvent plus l'ouvrir : à ne faire qu'avec l'accord de l'utilisateur, et
    /// après lui avoir proposé [`Store::backup`].
    ///
    /// Deux postes qui mettent à jour en même temps passent l'un après l'autre (verrou de
    /// `sync_state`) ; le second n'a plus rien à faire. PostgreSQL : il faut être propriétaire des
    /// tables ([`Store::is_maintainer`]), sinon le serveur refuse.
    pub fn upgrade(location: &Location) -> Result<(), StoreError> {
        let (mut conn, version) = Self::connect(location, false)?;
        if version >= schema::CURRENT_VERSION {
            return Ok(());
        }
        if conn.dialect() == Dialect::Sqlite {
            conn.tune_sqlite()?;
        }
        conn.transaction(TxMode::Write, |c| {
            repo::lock_revision(c)?;
            // Relu sous le verrou : un autre poste a pu finir la mise à jour pendant l'attente.
            schema::migrate(c)
        })
    }

    /// Copie le projet, à son format actuel, dans un nouveau fichier SQLite `dest` : la sauvegarde
    /// à garder avant une mise à jour. Le projet n'est pas modifié. `dest` ne doit pas exister.
    pub fn backup(location: &Location, dest: &Path) -> Result<(), StoreError> {
        if dest.exists() {
            return Err(StoreError::AlreadyExists);
        }
        let (mut source, version) = Self::connect(location, true)?;
        match source.dialect() {
            Dialect::Sqlite => {
                let target = dest.to_str().ok_or_else(|| {
                    StoreError::InvalidLocation("backup path is not valid UTF-8".into())
                })?;
                source.execute("VACUUM INTO ?", &[target.into()])?;
                Ok(())
            }
            Dialect::Postgres => copy_to_sqlite(&mut source, version, dest),
        }
    }

    /// Ouvre un projet existant pour le lire seulement : ni migration, ni changement de mode du
    /// fichier, ni écriture ([`StoreError::ReadOnly`]). Un projet d'avant l'historique s'ouvre
    /// aussi, avec un historique et des transactions vides. Voit ce que d'autres écrivent ensuite.
    ///
    /// SQLite : si le projet est en mode WAL, SQLite peut créer à côté les fichiers de travail
    /// `-wal` et `-shm` ; le projet lui-même n'est jamais modifié.
    pub fn open_read_only(location: &Location) -> Result<(Self, Snapshot), StoreError> {
        let (conn, version) = Self::connect(location, true)?;
        let mut store = Self::over(conn);
        store.read_only = true;
        store.legacy = version < schema::WITH_LOG;
        let snapshot = store.load()?;
        Ok((store, snapshot))
    }

    fn over(conn: Conn) -> Self {
        Self {
            conn,
            main: None,
            read_only: false,
            legacy: false,
        }
    }

    /// Connexion à un projet existant et contrôlé, et version de son schéma.
    fn connect(location: &Location, read_only: bool) -> Result<(Conn, i64), StoreError> {
        match location {
            Location::Sqlite(path) => {
                if !path.is_file() {
                    return Err(StoreError::NotAProject);
                }
                let access = match read_only {
                    true => FileAccess::Read,
                    false => FileAccess::Write,
                };
                let mut conn = Conn::open_sqlite(path, access)?;
                let version = conn.transaction(TxMode::Read, schema::verify_sqlite)?;
                Ok((conn, version))
            }
            Location::Postgres(cfg) => {
                let mut conn = Conn::connect_postgres(cfg, read_only)?;
                if !schema::project_exists(&mut conn)? {
                    return Err(StoreError::NotAProject);
                }
                let version = schema::check_version(&mut conn)?;
                Ok((conn, version))
            }
        }
    }

    /// Lit avec une reconnexion automatique (une seule) si la connexion PostgreSQL est coupée.
    fn read<T>(
        &mut self,
        mut f: impl FnMut(&mut Conn) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        self.conn.ensure_alive()?;
        match f(&mut self.conn) {
            Err(_) if self.conn.is_lost() => {
                self.conn.reconnect()?;
                f(&mut self.conn)
            }
            other => other,
        }
    }

    /// Projet et révision lus dans la même transaction : toujours cohérents entre eux.
    pub fn load(&mut self) -> Result<Snapshot, StoreError> {
        self.read(|conn| {
            conn.transaction(TxMode::Read, |c| {
                schema::check_version(c)?;
                let revision = repo::read_revision(c)?;
                let project = repo::read_project(c)?;
                Ok(Snapshot { project, revision })
            })
        })
    }

    /// Comme [`Location::supports_local_paths`], pour le projet ouvert.
    pub fn supports_local_paths(&self) -> bool {
        self.conn.dialect() == Dialect::Sqlite
    }

    /// Lecture légère, appelée régulièrement pour savoir si la version locale est périmée.
    /// [`StoreError::NewerSchema`] si une version plus récente a mis le projet à jour entre-temps.
    pub fn revision(&mut self) -> Result<Revision, StoreError> {
        self.read(|c| {
            schema::check_version(c)?;
            repo::read_revision(c)
        })
    }

    /// Comme [`Store::commit`], mais refuse (`StoreError::Stale`) sans rien écrire si la révision
    /// en base n'est plus `expected.number`. La comparaison a lieu dans la transaction d'écriture,
    /// après la prise du verrou. Un `ChangeSet` vide ne fait qu'un contrôle : `Stale` si périmé,
    /// sinon `before == after`.
    pub fn commit_expecting(
        &mut self,
        expected: Revision,
        changes: &ChangeSet,
    ) -> Result<Commit, StoreError> {
        self.write(Some(expected.number), changes, &Signature::default())
    }

    /// Écrit tous les changements et incrémente la révision, dans une seule transaction. Tout ou
    /// rien : en cas d'erreur (dont [`StoreError::Conflict`]) rien n'est écrit. Si la connexion
    /// tombe pendant l'écriture, on ne sait pas si elle a abouti : recharger. Laisse une entrée
    /// d'historique à signature vide.
    ///
    /// L'appelant peut ne pas être à jour : ses changements sont fusionnés avec la version
    /// principale et l'historique garde ce qui a vraiment changé. Sur un même champ, le dernier
    /// gagne. Si tout est déjà en place, rien n'est écrit : `before == after`.
    pub fn commit(&mut self, changes: &ChangeSet) -> Result<Commit, StoreError> {
        self.write(None, changes, &Signature::default())
    }

    /// Transaction d'écriture : verrou de `sync_state` pris, puis `f` avec la révision courante.
    /// Les violations de contraintes (dont les clés étrangères différées, vérifiées au COMMIT)
    /// deviennent des `Conflict`.
    fn in_write<T>(
        &mut self,
        f: impl FnOnce(&mut Conn, Revision) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        if self.read_only {
            return Err(StoreError::ReadOnly);
        }
        self.conn.ensure_alive()?;
        self.conn
            .transaction(TxMode::Write, |c| {
                let current = repo::lock_revision(c)?;
                // Une version plus récente a pu mettre le projet à jour depuis l'ouverture : ce
                // qu'on écrirait n'aurait plus le sens qu'elle lui donne.
                schema::check_version(c)?;
                f(c, current)
            })
            .map_err(into_conflict)
    }

    fn write(
        &mut self,
        expected: Option<i64>,
        changes: &ChangeSet,
        signature: &Signature,
    ) -> Result<Commit, StoreError> {
        if self.read_only {
            return Err(StoreError::ReadOnly);
        }
        if changes.is_empty() {
            let current = self.revision()?;
            if expected.is_some_and(|n| n != current.number) {
                return Err(StoreError::Stale { current });
            }
            return Ok(Commit {
                before: current,
                after: current,
            });
        }
        let cached = self.main.take();
        let (commit, main) = self.in_write(|c, before| {
            if expected.is_some_and(|n| n != before.number) {
                return Err(StoreError::Stale { current: before });
            }
            let project = main_version(c, cached, before)?;
            let merged = match expected {
                Some(_) => None,
                None => rebase::onto(&project, changes)?,
            };
            let changes = merged.as_ref().unwrap_or(changes);
            let (after, project) = write_main(c, before, project, changes, signature, None)?;
            Ok((Commit { before, after }, (after.number, project)))
        })?;
        self.main = Some(main);
        Ok(commit)
    }
}

/// Recrée dans `dest` le schéma de `version`, puis y copie chaque table, d'un seul instantané.
/// Sert pour PostgreSQL ; marche depuis n'importe quel moteur.
fn copy_to_sqlite(source: &mut Conn, version: i64, dest: &Path) -> Result<(), StoreError> {
    let mut options = std::fs::OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|_| StoreError::AlreadyExists)?;
    let attempt = (|| -> Result<(), StoreError> {
        let mut target = Conn::open_sqlite(dest, FileAccess::Create)?;
        // Clés étrangères coupées pendant la copie (elles sont actives par défaut dans notre
        // SQLite) : l'ordre des tables n'importe plus, et la source les respecte déjà. Hors de
        // toute transaction, sans quoi SQLite ignore ce réglage.
        target.batch("PRAGMA foreign_keys = OFF")?;
        source.transaction(TxMode::Read, |src| {
            target.transaction(TxMode::Write, |dst| {
                let count = usize::try_from(version).unwrap_or(0);
                for script in &schema::MIGRATIONS[..count] {
                    dst.batch(script)?;
                }
                let tables = dst.query(
                    "SELECT name FROM sqlite_master                      WHERE type = 'table' AND name <> 'schema_version' ORDER BY name",
                    &[],
                )?;
                for table in tables {
                    copy_table(src, dst, &table.text(0)?)?;
                }
                Ok(())
            })
        })?;
        target.tune_sqlite()
    })();
    if attempt.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    attempt
}

fn copy_table(src: &mut Conn, dst: &mut Conn, table: &str) -> Result<(), StoreError> {
    // Noms tirés de notre propre schéma, jamais de la source.
    let columns = dst
        .query(&format!("PRAGMA table_info({table})"), &[])?
        .iter()
        .map(|r| r.text(1))
        .collect::<Result<Vec<_>, _>>()?;
    let list = columns.join(", ");
    let marks = vec!["?"; columns.len()].join(", ");
    let insert = format!("INSERT INTO {table} ({list}) VALUES ({marks})");
    for row in src.query(&format!("SELECT {list} FROM {table}"), &[])? {
        dst.execute(&insert, row.values())?;
    }
    Ok(())
}

fn into_conflict(e: StoreError) -> StoreError {
    if e.is_constraint_violation() {
        StoreError::Conflict(format!(
            "a referenced entity no longer exists or a reference is invalid ({e})"
        ))
    } else {
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_url_full() {
        let c = PostgresConfig::from_url(
            "postgres://bob:p%40ss%3Aw@db.example.com:6543/my%20base?sslmode=require&x=1",
        )
        .unwrap();
        assert_eq!(c.user, "bob");
        assert_eq!(c.password, "p@ss:w");
        assert_eq!(c.host, "db.example.com");
        assert_eq!(c.port, 6543);
        assert_eq!(c.database, "my base");
        assert!(c.tls);
    }

    #[test]
    fn from_url_defaults_and_ipv6() {
        let c = PostgresConfig::from_url("postgresql://u@[::1]/d").unwrap();
        assert_eq!((c.host.as_str(), c.port, c.tls), ("::1", 5432, false));
        assert!(c.password.is_empty());
    }

    #[test]
    fn from_url_encrypts_unless_local_or_refused() {
        for (url, tls) in [
            ("postgres://u@db.example.com/d", true),
            ("postgres://u@db.example.com/d?sslmode=prefer", true),
            ("postgres://u@db.example.com/d?sslmode=allow", true),
            ("postgres://u@db.example.com/d?sslmode=disable", false),
            ("postgres://u@localhost.example.com/d", true),
            ("postgres://u@LocalHost/d", false),
            ("postgres://u@127.0.0.1/d?sslmode=prefer", false),
            ("postgres://u@[::1]/d", false),
            ("postgres://u@localhost/d?sslmode=require", true),
        ] {
            assert_eq!(PostgresConfig::from_url(url).unwrap().tls, tls, "{url}");
        }
    }

    #[test]
    fn from_url_rejects_garbage_without_leaking() {
        for bad in [
            "mysql://u:secret@h/d",
            "postgres://u:secret@h",
            "postgres://:secret@h/d",
        ] {
            let e = PostgresConfig::from_url(bad).unwrap_err().to_string();
            assert!(!e.contains("secret"), "{e}");
        }
    }

    #[test]
    fn debug_and_display_hide_password() {
        let loc = Location::Postgres(PostgresConfig {
            host: "h".into(),
            port: 1,
            database: "d".into(),
            user: "u".into(),
            password: "topsecret".into(),
            tls: false,
        });
        assert!(!format!("{loc:?}").contains("topsecret"));
        assert!(!loc.display_name().contains("topsecret"));
        assert_eq!(loc.display_name(), "u@h:1/d");
    }

    /// Écrit `project` comme le faisaient les versions 1 à 4 : seulement les colonnes qu'elles
    /// connaissaient. Pas de champ de métadonnées (sa portée n'existe qu'à partir de V3).
    fn write_legacy(c: &mut Conn, project: &Project) -> Result<(), StoreError> {
        use archibald_core::{Entity, Passing, TypeRef, TypeSpec};
        use sql::Value;
        let t = |id: &dyn std::fmt::Display| Value::Text(id.to_string());
        let ty = |spec: &TypeSpec| -> (Value, Option<archibald_core::ClassId>) {
            match &spec.ty {
                TypeRef::External(s) => (Value::Text(s.clone()), None),
                TypeRef::Class(id) => (Value::Null, Some(*id)),
                _ => (Value::Null, None),
            }
        };
        let passing = |p: Passing| {
            Value::from(match p {
                Passing::Unspecified => "unspecified",
                Passing::Copy => "copy",
                Passing::Reference => "reference",
            })
        };
        c.execute(
            "INSERT INTO sync_state (id, revision, updated_at_ms) VALUES (1, 0, 42)",
            &[],
        )?;
        for entity in project.entities() {
            match entity {
                Entity::System(s) => c.execute(
                    "INSERT INTO systems (id, parent_id, is_root, name, description, \
                     strict_dependencies, pos_x, pos_y) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    &[
                        t(&s.id),
                        s.parent.map(|p| p.to_string()).into(),
                        s.parent.is_none().into(),
                        s.name.as_str().into(),
                        s.description.as_str().into(),
                        s.strict_dependencies.into(),
                        s.position.x.into(),
                        s.position.y.into(),
                    ],
                )?,
                Entity::Dependency(d) => c.execute(
                    "INSERT INTO dependencies VALUES (?, ?, ?, ?)",
                    &[
                        t(&d.id),
                        t(&d.from),
                        t(&d.to),
                        d.description.as_str().into(),
                    ],
                )?,
                Entity::Class(k) => c.execute(
                    "INSERT INTO classes VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    &[
                        t(&k.id),
                        t(&k.system),
                        k.name.as_str().into(),
                        k.description.as_str().into(),
                        k.attributes_exhaustive.into(),
                        k.methods_exhaustive.into(),
                        k.position.x.into(),
                        k.position.y.into(),
                    ],
                )?,
                Entity::Attribute(a) => {
                    let (external, class) = ty(&a.spec);
                    c.execute(
                        "INSERT INTO attributes VALUES (?, ?, ?, ?, ?, ?, ?)",
                        &[
                            t(&a.id),
                            t(&a.class),
                            a.name.as_str().into(),
                            a.description.as_str().into(),
                            external,
                            passing(a.spec.passing),
                            a.order.into(),
                        ],
                    )?;
                    if let Some(class) = class {
                        c.execute(
                            "INSERT INTO type_references (attribute_id, target_class_id) \
                             VALUES (?, ?)",
                            &[t(&a.id), t(&class)],
                        )?;
                    }
                    0
                }
                Entity::Method(m) => c.execute(
                    "INSERT INTO methods VALUES (?, ?, ?, ?, ?)",
                    &[
                        t(&m.id),
                        t(&m.class),
                        m.name.as_str().into(),
                        m.description.as_str().into(),
                        m.order.into(),
                    ],
                )?,
                Entity::Parameter(p) => {
                    let (external, class) = ty(&p.spec);
                    c.execute(
                        "INSERT INTO parameters VALUES (?, ?, ?, ?, ?, ?, ?)",
                        &[
                            t(&p.id),
                            t(&p.method),
                            p.name.as_str().into(),
                            p.description.as_str().into(),
                            external,
                            passing(p.spec.passing),
                            p.order.into(),
                        ],
                    )?;
                    if let Some(class) = class {
                        c.execute(
                            "INSERT INTO type_references (parameter_id, target_class_id) \
                             VALUES (?, ?)",
                            &[t(&p.id), t(&class)],
                        )?;
                    }
                    0
                }
                Entity::ReturnValue(r) => {
                    let (external, class) = ty(&r.spec);
                    c.execute(
                        "INSERT INTO return_values VALUES (?, ?, ?, ?)",
                        &[
                            t(&r.method),
                            r.description.as_str().into(),
                            external,
                            passing(r.spec.passing),
                        ],
                    )?;
                    if let Some(class) = class {
                        c.execute(
                            "INSERT INTO type_references (return_method_id, target_class_id) \
                             VALUES (?, ?)",
                            &[t(&r.method), t(&class)],
                        )?;
                    }
                    0
                }
                other => panic!("absent des anciens formats : {other:?}"),
            };
        }
        Ok(())
    }

    /// Un projet écrit par une version au format 4 (genres, commentaires, liens, entrées et
    /// sorties encore inconnus) se relit à l'identique, avant et après la mise à jour, puis reçoit
    /// les nouveaux champs.
    #[test]
    fn v4_project_reads_identically_and_takes_the_new_fields() {
        use archibald_core::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v4.archibald");
        let mut project = Project::new("format 4");
        let a = System::new(Some(project.root()), "A", Position::new(1.0, 2.0));
        let b = System::new(Some(project.root()), "B", Position::default());
        let c1 = Class::new(a.id, "C1", Position::default());
        let c2 = Class::new(b.id, "C2", Position::default());
        let att = Attribute {
            id: AttributeId::new(),
            class: c1.id,
            name: "c2".into(),
            description: "vers C2".into(),
            comment: String::new(),
            spec: TypeSpec {
                ty: TypeRef::Class(c2.id),
                passing: Passing::Reference,
            },
            order: 0,
        };
        let method = Method {
            id: MethodId::new(),
            class: c1.id,
            name: "run".into(),
            description: String::new(),
            comment: String::new(),
            order: 0,
        };
        let param = Parameter {
            id: ParameterId::new(),
            method: method.id,
            name: "n".into(),
            description: String::new(),
            comment: String::new(),
            spec: TypeSpec {
                ty: TypeRef::External("u32".into()),
                passing: Passing::Copy,
            },
            order: 0,
        };
        let ret = ReturnValue {
            method: method.id,
            description: "le résultat".into(),
            comment: String::new(),
            spec: TypeSpec {
                ty: TypeRef::Class(c2.id),
                passing: Passing::Unspecified,
            },
        };
        let dep = Dependency {
            id: DependencyId::new(),
            from: a.id,
            to: b.id,
            description: "A utilise B".into(),
        };
        let entities: Vec<Entity> = vec![
            a.clone().into(),
            b.into(),
            c1.into(),
            c2.clone().into(),
            att.into(),
            method.into(),
            param.into(),
            Entity::ReturnValue(ret),
            dep.into(),
        ];
        project.apply(&ChangeSet(
            entities.into_iter().map(Change::created).collect(),
        ));
        {
            let mut conn = Conn::open_sqlite(&path, FileAccess::Create).unwrap();
            conn.tune_sqlite().unwrap();
            conn.transaction(TxMode::Write, |c| {
                for script in &schema::MIGRATIONS[..4] {
                    c.batch(script)?;
                }
                write_legacy(c, &project)
            })
            .unwrap();
            assert_eq!(schema::read_version(&mut conn).unwrap(), 4);
        }
        let location = Location::Sqlite(path.clone());
        let bytes = std::fs::read(&path).unwrap();
        let (_, snapshot) = Store::open_read_only(&location).unwrap();
        assert_eq!(snapshot.project, project);
        assert!(std::fs::read(&path).unwrap() == bytes);
        assert!(matches!(
            Store::open(&location),
            Err(StoreError::OutdatedSchema { found: 4 })
        ));
        Store::upgrade(&location).unwrap();
        let (mut store, snapshot) = Store::open(&location).unwrap();
        assert_eq!(snapshot.project, project);
        assert_eq!(store.info().unwrap().format, crate::FORMAT);

        // Les nouveaux champs s'écrivent sur le projet monté de version.
        let mut app = a.clone();
        app.kind = SystemKind::Application;
        app.comment = "désormais une application".into();
        app.links = vec![ContextLink {
            id: ContextLinkId::new(),
            kind: LinkKind::LocalPath,
            target: "notes.md".into(),
            label: String::new(),
        }];
        let mut action = System::new(Some(a.id), "Agir", Position::default());
        action.kind = SystemKind::Action;
        action.input = "un ordre".into();
        let io = IoValue {
            id: IoValueId::new(),
            owner: action.id,
            direction: IoDirection::Output,
            name: "résultats".into(),
            description: String::new(),
            comment: "en vrac".into(),
            spec: TypeSpec {
                ty: TypeRef::List(Box::new(TypeRef::Class(c2.id))),
                passing: Passing::Unspecified,
            },
            order: 0,
        };
        let mut record = c2.clone();
        record.kind = ClassKind::Struct;
        let cs = ChangeSet(vec![
            Change::updated(a, app),
            Change::created(action),
            Change::created(io),
            Change::updated(c2, record),
        ]);
        store.commit(&cs).unwrap();
        project.apply(&cs);
        drop(store);
        assert_eq!(Store::open(&location).unwrap().1.project, project);
    }

    /// Base réellement créée en V1 (sans historique), puis ouverte par le code courant.
    #[test]
    fn v1_database_is_upgraded_on_request() {
        use archibald_core::{Change, Position, System};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v1.archibald");
        let mut project = Project::new("ancien");
        let sys = System::new(Some(project.root()), "S", Position::default());
        project.apply(&ChangeSet(vec![Change::created(sys.clone())]));
        {
            let mut conn = Conn::open_sqlite(&path, FileAccess::Create).unwrap();
            conn.tune_sqlite().unwrap();
            conn.transaction(TxMode::Write, |c| {
                c.batch(schema::MIGRATIONS[0])?;
                write_legacy(c, &project)
            })
            .unwrap();
            assert_eq!(schema::read_version(&mut conn).unwrap(), 1);
        }
        let location = Location::Sqlite(path.clone());
        // En lecture seule, la base reste en V1, au bit près.
        let bytes = std::fs::read(&path).unwrap();
        let (mut old, snapshot) = Store::open_read_only(&location).unwrap();
        assert_eq!(snapshot.project, project);
        assert_eq!(old.pulse().unwrap().transactions, 0);
        assert!(old.history(None, 10).unwrap().is_empty());
        assert!(old.transactions(true).unwrap().is_empty());
        let unknown = old.transaction(TransactionId(uuid::Uuid::now_v7()));
        assert!(matches!(unknown, Err(StoreError::TransactionNotFound)));
        assert!(std::fs::read(&path).unwrap() == bytes);

        // En écriture, jamais sans mise à jour acceptée.
        assert!(matches!(
            Store::open(&location),
            Err(StoreError::OutdatedSchema { found: 1 })
        ));
        assert!(std::fs::read(&path).unwrap() == bytes);
        let info = Store::inspect(&location).unwrap();
        assert_eq!((info.format, info.pin, info.pin_offered), (1, None, false));
        // La sauvegarde garde l'ancien format, et la mise à jour ne touche pas à la sauvegarde.
        let backup = dir.path().join("v1-copie.archibald");
        Store::backup(&location, &backup).unwrap();
        Store::upgrade(&location).unwrap();
        Store::upgrade(&location).unwrap();
        let backup = Location::Sqlite(backup);
        assert_eq!(Store::inspect(&backup).unwrap().format, 1);
        assert_eq!(Store::open_read_only(&backup).unwrap().1.project, project);

        let (mut store, snapshot) = Store::open(&location).unwrap();
        assert_eq!(snapshot.project, project);
        assert_eq!(snapshot.revision.number, 0);
        assert_eq!(store.info().unwrap().format, crate::FORMAT);
        let pulse = store.pulse().unwrap();
        assert_eq!(pulse.transactions, 0);
        assert!(store.history(None, 10).unwrap().is_empty());
        // Les nouvelles fonctions marchent sur la base migrée.
        let mut renamed = sys.clone();
        renamed.name = "S2".into();
        let cs = ChangeSet(vec![Change::updated(sys, renamed)]);
        store.commit(&cs).unwrap();
        assert_eq!(store.history(None, 10).unwrap().len(), 1);
        let tx = store.begin(&Signature::default()).unwrap();
        assert_eq!(tx.base.name(), "ancien");
        // Le lecteur resté ouvert suit la migration.
        assert_eq!(old.history(None, 10).unwrap().len(), 1);
        assert_eq!(old.transactions(false).unwrap().len(), 1);
        drop(store);
        let conn = rusqlite::Connection::open(&path).unwrap();
        let version: i64 = conn
            .query_row("SELECT version FROM schema_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, schema::CURRENT_VERSION);
    }

    #[test]
    fn v2_fields_are_passed_down_after_migration() {
        use archibald_core::{Change, MetadataField, MetadataFieldId, MetadataKind, MetadataScope};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v2.archibald");
        let project = Project::new("ancien");
        let field = MetadataField {
            id: MetadataFieldId::new(),
            owner: project.root(),
            name: "Langage".into(),
            description: String::new(),
            kind: MetadataKind::FreeText,
            scope: MetadataScope::Descendants,
            required: false,
            order: 0,
        };
        {
            let mut conn = Conn::open_sqlite(&path, FileAccess::Create).unwrap();
            conn.tune_sqlite().unwrap();
            conn.transaction(TxMode::Write, |c| {
                c.batch(schema::MIGRATIONS[0])?;
                c.batch(schema::MIGRATIONS[1])?;
                write_legacy(c, &project)?;
                // Le champ tel qu'une version 2 l'écrivait, sans portée.
                c.batch(&format!(
                    "INSERT INTO metadata_fields \
                     (id, owner_id, name, description, kind, required, sort_order) \
                     VALUES ('{}', '{}', 'Langage', '', 'free_text', 0, 0);",
                    field.id.0,
                    project.root().0
                ))
            })
            .unwrap();
            assert_eq!(schema::read_version(&mut conn).unwrap(), 2);
        }
        let mut expected = project.clone();
        expected.apply(&ChangeSet(vec![Change::created(field)]));
        let location = Location::Sqlite(path.clone());
        let bytes = std::fs::read(&path).unwrap();
        let (_, snapshot) = Store::open_read_only(&location).unwrap();
        assert_eq!(snapshot.project, expected);
        assert!(std::fs::read(&path).unwrap() == bytes);
        Store::upgrade(&location).unwrap();
        let (_, snapshot) = Store::open(&location).unwrap();
        assert_eq!(snapshot.project, expected);
    }

    /// La copie table par table (sauvegarde d'un projet PostgreSQL), essayée depuis SQLite : les
    /// tables arrivent par ordre alphabétique, les classes avant les systèmes qu'elles citent.
    #[test]
    fn table_copy_ignores_the_order_of_tables() {
        use archibald_core::{Change, Class, Position, System};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.archibald");
        let mut project = Project::new("source");
        let sys = System::new(Some(project.root()), "S", Position::default());
        let class = Class::new(sys.id, "C", Position::default());
        project.apply(&ChangeSet(vec![
            Change::created(sys),
            Change::created(class),
        ]));
        let location = Location::Sqlite(path);
        Store::create(&location, &project).unwrap();
        let (mut source, version) = Store::connect(&location, true).unwrap();
        let copy = dir.path().join("copie.archibald");
        copy_to_sqlite(&mut source, version, &copy).unwrap();
        let (_, snapshot) = Store::open_read_only(&Location::Sqlite(copy)).unwrap();
        assert_eq!(snapshot.project, project);
    }

    #[test]
    fn store_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Store>();
    }
}
