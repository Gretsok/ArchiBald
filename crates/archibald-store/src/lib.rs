//! Persistance d'un projet : une base par projet, SQLite (par défaut) ou PostgreSQL.
//!
//! Un seul code de dépôt (`repo.rs`) sert les deux moteurs au-dessus d'une petite couche SQL
//! (`sql.rs`). Chaque écriture est une transaction qui verrouille la ligne `sync_state`, applique
//! les changements et incrémente la révision : les écrivains (postes, IA) passent un par un.
//!
//! Comportement face aux écritures concurrentes : voir `rebase.rs` pour [`Store::commit_to_main`], qui
//! n'exige pas d'être à jour ; les autres écritures refusent une version périmée.

mod history;
mod meta;
mod open_projects;
mod packed;
mod rebase;
mod repo;
mod schema;
mod sql;
mod stored_names;

pub use meta::{InvalidPinnedVersion, PinnedVersion, ProjectInfo, member_grants};

pub use open_projects::{OpenMark, OpenProjects};

/// Format des données que cette version lit et écrit. Un projet d'un format plus ancien s'ouvre
/// en lecture seule, ou en écriture après [`Store::upgrade_format`] ; d'un format plus récent, il ne
/// s'ouvre pas, mais [`Store::read_info_without_opening`] le lit quand même.
pub const FORMAT: i64 = schema::CURRENT_VERSION;

pub use history::{
    ChangeCounters, CommitId, LoggedCommit, Signature, Transaction, TransactionId,
    TransactionSnapshot, TransactionStatus,
};

use archibald_core::{ChangeSet, Project};
use sql::{Connection, Dialect, FileAccess, TransactionMode, corrupt};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Variable d'environnement qui fournit le mot de passe PostgreSQL quand l'adresse n'en contient
/// pas : il n'apparaît alors ni dans l'historique du shell ni dans la liste des processus.
pub const PASSWORD_VARIABLE: &str = "ARCHIBALD_PGPASSWORD";

/// Où vit la base d'un projet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Sqlite(PathBuf),
    Postgres(PostgresConfig),
}

impl Location {
    /// Ce que désigne l'argument `<projet>` d'une commande : un fichier SQLite, ou une adresse
    /// `postgres://…` que `password` complète si elle n'a pas de mot de passe.
    pub fn from_argument(argument: &str, password: Option<&str>) -> Result<Self, StoreError> {
        if !argument.starts_with("postgres://") && !argument.starts_with("postgresql://") {
            return Ok(Self::Sqlite(argument.into()));
        }
        let mut config = PostgresConfig::from_url(argument)?;
        if config.password.is_empty() {
            config.password = password.unwrap_or_default().to_owned();
        }
        Ok(Self::Postgres(config))
    }

    /// L'argument qui désigne ce projet pour un autre programme d'ArchiBald, l'inverse de
    /// [`Location::from_argument`] : un chemin complet, car il peut partir d'un autre dossier, ou
    /// l'adresse de la base. Jamais le mot de passe : la liste des processus le montrerait.
    pub fn to_argument(&self) -> String {
        match self {
            Self::Sqlite(path) => std::path::absolute(path)
                .unwrap_or_else(|_| path.clone())
                .display()
                .to_string(),
            Self::Postgres(config) => config.to_url_without_password(),
        }
    }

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

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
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

    fn to_url_without_password(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            percent_encode(&self.host)
        };
        format!(
            "postgres://{}@{host}:{}/{}?sslmode={}",
            percent_encode(&self.user),
            self.port,
            percent_encode(&self.database),
            if self.tls { "require" } else { "disable" },
        )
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
pub struct ProjectAtRevision {
    pub project: Project,
    pub revision: Revision,
}

/// Résultat d'une écriture. Si `before` n'est pas la dernière révision connue de l'appelant, un
/// autre poste a écrit entre-temps : il faut recharger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevisionChange {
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
    /// Le projet est d'un format plus ancien : il faut le mettre à jour ([`Store::upgrade_format`]) avant
    /// d'y écrire, ce que l'utilisateur doit accepter.
    #[error(
        "this project was created by an older version of ArchiBald and must be updated (schema {found})"
    )]
    OutdatedSchema { found: i64 },
    /// Une écriture visait une entité supprimée entre-temps par un autre poste (ou dont le parent
    /// l'a été), ou violait une règle d'unicité : rien n'a été écrit, il faut recharger.
    #[error("conflict with a concurrent change: {0}")]
    Conflict(String),
    /// `commit_at_revision` : la base a avancé depuis la révision attendue ; rien n'a été écrit.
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
    #[error("{}", readable_postgres_message(.0))]
    Postgres(#[from] postgres::Error),
    #[error(transparent)]
    Tls(#[from] native_tls::Error),
}

/// `postgres::Error` n'affiche que son enveloppe (« db error », « error connecting to server ») :
/// le motif utile, celui que l'utilisateur peut corriger, est dans sa cause.
fn readable_postgres_message(error: &postgres::Error) -> String {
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
    conn: Connection,
    /// Version principale après la dernière écriture de ce poste : la relire à chaque modification
    /// serait lent sur un gros projet. Ne vaut que tant que la base en est à cette révision.
    last_written: Option<(Revision, Project)>,
    read_only: bool,
    /// Ouvert en lecture seule, donc sans mise à jour, dans un format qui n'avait pas d'historique.
    opened_without_history: bool,
}

/// La version principale telle qu'elle est sous le verrou d'écriture, sans relire la base si l'on a
/// gardé cette révision.
fn read_main_version(
    c: &mut Connection,
    cached: Option<(Revision, Project)>,
    current: Revision,
) -> Result<Project, StoreError> {
    match cached {
        Some((revision, project)) if revision.number == current.number => Ok(project),
        _ => repo::read_project(c),
    }
}

/// Écrit `changes` sur `project`, la version principale actuelle, et les note dans l'historique.
/// Rend la révision et le projet obtenus. Vide : rien n'est écrit.
fn write_to_main_version(
    c: &mut Connection,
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
        repo::write_change(c, change)?;
    }
    let after = repo::increment_revision(c, before, now_ms())?;
    let (revision, now) = (Some(after.number), after.updated_at_ms);
    history::insert_commit(c, signature, changes, transaction, revision, None, now)?;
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
                let mut conn = Connection::connect_postgres(cfg, false)?;
                let revision = Self::initialize_database(&mut conn, project)?;
                Ok((Self::from_connection(conn), revision))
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
            let mut conn = Connection::open_sqlite(path, FileAccess::Create)?;
            conn.execute_script("PRAGMA foreign_keys = ON")?;
            let revision = Self::initialize_database(&mut conn, project)?;
            // Après seulement : passer en WAL écrit dans le fichier, et un arrêt entre les deux
            // laisserait un fichier ni vide ni projet, refusé partout. Sans WAL, tout marche aussi.
            let _ = conn.configure_sqlite();
            Ok((Self::from_connection(conn), revision))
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

    fn initialize_database(
        conn: &mut Connection,
        project: &Project,
    ) -> Result<Revision, StoreError> {
        conn.transaction(TransactionMode::Write, |c| {
            if c.dialect() == Dialect::Postgres {
                c.execute(
                    "SELECT pg_advisory_xact_lock(?)",
                    &[sql::Value::Int(CREATE_LOCK_KEY)],
                )?;
            }
            if schema::project_exists(c)? {
                return Err(StoreError::AlreadyExists);
            }
            schema::migrate_to(c, FORMAT)?;
            repo::write_initial_project(c, project, FORMAT, now_ms())
        })
    }

    /// Ouvre un projet existant pour y écrire. Ne crée jamais de fichier et ne migre jamais : un
    /// projet d'un format plus ancien est refusé ([`StoreError::OutdatedSchema`]).
    pub fn open(location: &Location) -> Result<(Self, ProjectAtRevision), StoreError> {
        let (mut conn, version) = Self::connect(location, false)?;
        if version < schema::CURRENT_VERSION {
            return Err(StoreError::OutdatedSchema { found: version });
        }
        // Après le contrôle : un fichier étranger ne doit pas être modifié.
        if conn.dialect() == Dialect::Sqlite {
            conn.configure_sqlite()?;
        }
        let mut store = Self::from_connection(conn);
        let snapshot = store.read_project()?;
        Ok((store, snapshot))
    }

    /// Met le projet au format de cette version ; ne fait rien s'il y est déjà. Après, les versions
    /// plus anciennes ne peuvent plus l'ouvrir : à ne faire qu'avec l'accord de l'utilisateur, et
    /// après lui avoir proposé [`Store::backup`].
    ///
    /// Deux postes qui mettent à jour en même temps passent l'un après l'autre (verrou de
    /// `sync_state`) ; le second n'a plus rien à faire. PostgreSQL : il faut être propriétaire des
    /// tables ([`Store::is_maintainer`]), sinon le serveur refuse.
    pub fn upgrade_format(location: &Location) -> Result<(), StoreError> {
        let (mut conn, version) = Self::connect(location, false)?;
        if version >= schema::CURRENT_VERSION {
            return Ok(());
        }
        if conn.dialect() == Dialect::Sqlite {
            conn.configure_sqlite()?;
        }
        conn.transaction(TransactionMode::Write, |c| {
            repo::lock_revision(c)?;
            // Relu sous le verrou : un autre poste a pu finir la mise à jour pendant l'attente.
            schema::migrate_to(c, FORMAT)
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
    pub fn open_read_only(location: &Location) -> Result<(Self, ProjectAtRevision), StoreError> {
        let (conn, version) = Self::connect(location, true)?;
        let mut store = Self::from_connection(conn);
        store.read_only = true;
        store.opened_without_history = version < schema::HISTORY_SINCE;
        let snapshot = store.read_project()?;
        Ok((store, snapshot))
    }

    fn from_connection(conn: Connection) -> Self {
        Self {
            conn,
            last_written: None,
            read_only: false,
            opened_without_history: false,
        }
    }

    /// Connexion à un projet existant et contrôlé, et version de son schéma.
    fn connect(location: &Location, read_only: bool) -> Result<(Connection, i64), StoreError> {
        let mut conn = Connection::open_existing(location, read_only)?;
        let version = match conn.dialect() {
            Dialect::Sqlite => conn.transaction(TransactionMode::Read, schema::verify_sqlite)?,
            Dialect::Postgres if !schema::project_exists(&mut conn)? => {
                return Err(StoreError::NotAProject);
            }
            Dialect::Postgres => schema::check_version(&mut conn)?,
        };
        Ok((conn, version))
    }

    /// Lit avec une reconnexion automatique (une seule) si la connexion PostgreSQL est coupée.
    fn read<T>(
        &mut self,
        mut f: impl FnMut(&mut Connection) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        self.conn.reconnect_if_lost()?;
        match f(&mut self.conn) {
            Err(_) if self.conn.is_lost() => {
                self.conn.reconnect()?;
                f(&mut self.conn)
            }
            other => other,
        }
    }

    /// Projet et révision lus dans la même transaction : toujours cohérents entre eux.
    pub fn read_project(&mut self) -> Result<ProjectAtRevision, StoreError> {
        self.read(|conn| {
            conn.transaction(TransactionMode::Read, |c| {
                schema::check_version(c)?;
                let revision = repo::read_revision(c)?;
                let project = repo::read_project(c)?;
                Ok(ProjectAtRevision { project, revision })
            })
        })
    }

    /// Comme [`Location::supports_local_paths`], pour le projet ouvert.
    pub fn supports_local_paths(&self) -> bool {
        self.conn.dialect() == Dialect::Sqlite
    }

    /// Lecture légère, appelée régulièrement pour savoir si la version locale est périmée.
    /// [`StoreError::NewerSchema`] si une version plus récente a mis le projet à jour entre-temps.
    pub fn read_revision(&mut self) -> Result<Revision, StoreError> {
        self.read(|c| {
            schema::check_version(c)?;
            repo::read_revision(c)
        })
    }

    /// Comme [`Store::commit_to_main`], mais refuse (`StoreError::Stale`) sans rien écrire si la révision
    /// en base n'est plus `expected.number`. La comparaison a lieu dans la transaction d'écriture,
    /// après la prise du verrou. Un `ChangeSet` vide ne fait qu'un contrôle : `Stale` si périmé,
    /// sinon `before == after`.
    pub fn commit_at_revision(
        &mut self,
        expected: Revision,
        changes: &ChangeSet,
    ) -> Result<RevisionChange, StoreError> {
        self.commit_to_main_version(Some(expected.number), changes, &Signature::default())
    }

    /// Écrit tous les changements et incrémente la révision, dans une seule transaction. Tout ou
    /// rien : en cas d'erreur (dont [`StoreError::Conflict`]) rien n'est écrit. Si la connexion
    /// tombe pendant l'écriture, on ne sait pas si elle a abouti : recharger. Laisse une entrée
    /// d'historique à signature vide.
    ///
    /// L'appelant peut ne pas être à jour : ses changements sont fusionnés avec la version
    /// principale et l'historique garde ce qui a vraiment changé. Sur un même champ, le dernier
    /// gagne. Si tout est déjà en place, rien n'est écrit : `before == after`.
    pub fn commit_to_main(&mut self, changes: &ChangeSet) -> Result<RevisionChange, StoreError> {
        self.commit_to_main_version(None, changes, &Signature::default())
    }

    /// Transaction d'écriture : verrou de `sync_state` pris, puis `f` avec la révision courante.
    /// Les violations de contraintes (dont les clés étrangères différées, vérifiées au COMMIT)
    /// deviennent des `Conflict`.
    fn in_write_transaction<T>(
        &mut self,
        f: impl FnOnce(&mut Connection, Revision) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        if self.read_only {
            return Err(StoreError::ReadOnly);
        }
        self.conn.reconnect_if_lost()?;
        self.conn
            .transaction(TransactionMode::Write, |c| {
                let current = repo::lock_revision(c)?;
                f(c, current)
            })
            .map_err(constraint_violation_to_conflict)
    }

    /// Transaction d'écriture dans la version principale. `write` reçoit la révision courante et la
    /// dernière version écrite par ce poste, et rend la révision et le projet obtenus : gardés pour
    /// la prochaine écriture, oubliés en cas d'échec.
    fn write_main_version(
        &mut self,
        write: impl FnOnce(
            &mut Connection,
            Revision,
            Option<(Revision, Project)>,
        ) -> Result<(Revision, Project), StoreError>,
    ) -> Result<RevisionChange, StoreError> {
        let cached = self.last_written.take();
        let (before, written) =
            self.in_write_transaction(|c, before| Ok((before, write(c, before, cached)?)))?;
        let after = written.0;
        self.last_written = Some(written);
        Ok(RevisionChange { before, after })
    }

    fn commit_to_main_version(
        &mut self,
        expected: Option<i64>,
        changes: &ChangeSet,
        signature: &Signature,
    ) -> Result<RevisionChange, StoreError> {
        if self.read_only {
            return Err(StoreError::ReadOnly);
        }
        if changes.is_empty() {
            let current = self.read_revision()?;
            if expected.is_some_and(|n| n != current.number) {
                return Err(StoreError::Stale { current });
            }
            return Ok(RevisionChange {
                before: current,
                after: current,
            });
        }
        self.write_main_version(|c, before, cached| {
            if expected.is_some_and(|n| n != before.number) {
                return Err(StoreError::Stale { current: before });
            }
            let project = read_main_version(c, cached, before)?;
            let rebased = match expected {
                Some(_) => None,
                None => rebase::rebase_changes(&project, changes)?,
            };
            let changes = rebased.as_ref().unwrap_or(changes);
            write_to_main_version(c, before, project, changes, signature, None)
        })
    }
}

/// Pour les tests des autres crates : crée en `path` (absent ou vide) un vrai projet SQLite au
/// format `format`, tel qu'une version de l'époque l'aurait écrit (ses migrations, ses colonnes).
/// Reste juste à chaque nouvelle migration. Refuse un projet que ce format ne sait pas exprimer.
#[doc(hidden)]
pub fn create_sqlite_at_format(
    path: &Path,
    project: &Project,
    format: i64,
) -> Result<(), StoreError> {
    if !(1..=FORMAT).contains(&format) {
        return Err(corrupt(format!("unknown format {format}")));
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > 0) {
        return Err(StoreError::AlreadyExists);
    }
    let mut conn = Connection::open_sqlite(path, FileAccess::Create)?;
    conn.execute_script("PRAGMA foreign_keys = ON")?;
    conn.transaction(TransactionMode::Write, |c| {
        schema::migrate_to(c, format)?;
        repo::write_initial_project(c, project, format, now_ms())
    })?;
    Ok(())
}

/// Pour les tests des autres crates : réécrit le projet SQLite de `path` au format `format`
/// ([`create_sqlite_at_format`]). L'historique et les transactions ne sont pas gardés.
#[doc(hidden)]
pub fn rewrite_sqlite_at_format(path: &Path, format: i64) -> Result<(), StoreError> {
    let (store, snapshot) = Store::open_read_only(&Location::Sqlite(path.to_owned()))?;
    drop(store);
    for suffix in ["", "-wal", "-shm"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(StoreError::InvalidLocation(e.to_string()));
            }
            _ => {}
        }
    }
    create_sqlite_at_format(path, &snapshot.project, format)
}

/// Recrée dans `dest` le schéma de `version`, puis y copie chaque table, d'un seul instantané.
/// Sert pour PostgreSQL ; marche depuis n'importe quel moteur.
fn copy_to_sqlite(source: &mut Connection, version: i64, dest: &Path) -> Result<(), StoreError> {
    let mut options = std::fs::OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|_| StoreError::AlreadyExists)?;
    let attempt = (|| -> Result<(), StoreError> {
        let mut target = Connection::open_sqlite(dest, FileAccess::Create)?;
        // Clés étrangères coupées pendant la copie (elles sont actives par défaut dans notre
        // SQLite) : l'ordre des tables n'importe plus, et la source les respecte déjà. Hors de
        // toute transaction, sans quoi SQLite ignore ce réglage.
        target.execute_script("PRAGMA foreign_keys = OFF")?;
        source.transaction(TransactionMode::Read, |from| {
            target.transaction(TransactionMode::Write, |to| {
                schema::migrate_to(to, version)?;
                let tables = to.query(
                    "SELECT name FROM sqlite_master \
                     WHERE type = 'table' AND name <> 'schema_version' ORDER BY name",
                    &[],
                )?;
                for table in tables {
                    copy_table(from, to, &table.text(0)?)?;
                }
                Ok(())
            })
        })?;
        target.configure_sqlite()
    })();
    if attempt.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    attempt
}

fn copy_table(from: &mut Connection, to: &mut Connection, table: &str) -> Result<(), StoreError> {
    // Noms tirés de notre propre schéma, jamais de la source.
    let columns = to
        .query(&format!("PRAGMA table_info({table})"), &[])?
        .iter()
        .map(|r| r.text(1))
        .collect::<Result<Vec<_>, _>>()?;
    let list = columns.join(", ");
    let marks = vec!["?"; columns.len()].join(", ");
    let insert = format!("INSERT INTO {table} ({list}) VALUES ({marks})");
    for row in from.query(&format!("SELECT {list} FROM {table}"), &[])? {
        to.execute(&insert, row.values())?;
    }
    Ok(())
}

fn constraint_violation_to_conflict(e: StoreError) -> StoreError {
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
    fn an_argument_reads_back_as_the_same_project_without_its_password() {
        for url in [
            "postgres://alice%40%C3%A9quipe:s%2Fecret@db.exemple.fr:5433/ma%20boutique",
            "postgres://bob:secret@localhost/b?sslmode=require",
            "postgres://bob:secret@[fe80::1]:6000/b?sslmode=disable",
        ] {
            let remote = PostgresConfig::from_url(url).unwrap();
            let argument = Location::Postgres(remote.clone()).to_argument();
            assert!(!argument.contains("ecret"), "{argument}");
            let expected = PostgresConfig {
                password: "autre".into(),
                ..remote
            };
            let read = Location::from_argument(&argument, Some("autre")).unwrap();
            assert!(read == Location::Postgres(expected), "{argument}");
        }
        let file = Location::Sqlite("été 1.archibald".into()).to_argument();
        assert!(Path::new(&file).is_absolute() && file.ends_with("été 1.archibald"));
    }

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

    /// Un projet tel que l'écrivait une version au format `format`, en mode WAL comme elle.
    fn create_at_format(path: &Path, project: &Project, format: i64) -> Connection {
        let mut conn = Connection::open_sqlite(path, FileAccess::Create).unwrap();
        conn.configure_sqlite().unwrap();
        conn.transaction(TransactionMode::Write, |c| {
            schema::migrate_to(c, format)?;
            repo::write_initial_project(c, project, format, 42)
        })
        .unwrap();
        assert_eq!(schema::read_version(&mut conn).unwrap(), format);
        conn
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
            linked: Vec::new(),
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
        drop(create_at_format(&path, &project, 4));
        let location = Location::Sqlite(path.clone());
        let bytes = std::fs::read(&path).unwrap();
        let (_, snapshot) = Store::open_read_only(&location).unwrap();
        assert_eq!(snapshot.project, project);
        assert!(std::fs::read(&path).unwrap() == bytes);
        assert!(matches!(
            Store::open(&location),
            Err(StoreError::OutdatedSchema { found: 4 })
        ));
        Store::upgrade_format(&location).unwrap();
        let (mut store, snapshot) = Store::open(&location).unwrap();
        assert_eq!(snapshot.project, project);
        assert_eq!(store.read_info().unwrap().format, crate::FORMAT);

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
        store.commit_to_main(&cs).unwrap();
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
        drop(create_at_format(&path, &project, 1));
        let location = Location::Sqlite(path.clone());
        // En lecture seule, la base reste en V1, au bit près.
        let bytes = std::fs::read(&path).unwrap();
        let (mut old, snapshot) = Store::open_read_only(&location).unwrap();
        assert_eq!(snapshot.project, project);
        assert_eq!(old.read_change_counters().unwrap().transactions, 0);
        assert!(old.history(None, 10).unwrap().is_empty());
        assert!(old.list_transactions(true).unwrap().is_empty());
        let unknown = old.read_transaction(TransactionId(uuid::Uuid::now_v7()));
        assert!(matches!(unknown, Err(StoreError::TransactionNotFound)));
        assert!(std::fs::read(&path).unwrap() == bytes);

        // En écriture, jamais sans mise à jour acceptée.
        assert!(matches!(
            Store::open(&location),
            Err(StoreError::OutdatedSchema { found: 1 })
        ));
        assert!(std::fs::read(&path).unwrap() == bytes);
        let info = Store::read_info_without_opening(&location).unwrap();
        assert_eq!((info.format, info.pin, info.pin_offered), (1, None, false));
        // La sauvegarde garde l'ancien format, et la mise à jour ne touche pas à la sauvegarde.
        let backup = dir.path().join("v1-copie.archibald");
        Store::backup(&location, &backup).unwrap();
        Store::upgrade_format(&location).unwrap();
        Store::upgrade_format(&location).unwrap();
        let backup = Location::Sqlite(backup);
        assert_eq!(Store::read_info_without_opening(&backup).unwrap().format, 1);
        assert_eq!(Store::open_read_only(&backup).unwrap().1.project, project);

        let (mut store, snapshot) = Store::open(&location).unwrap();
        assert_eq!(snapshot.project, project);
        assert_eq!(snapshot.revision.number, 0);
        assert_eq!(store.read_info().unwrap().format, crate::FORMAT);
        let pulse = store.read_change_counters().unwrap();
        assert_eq!(pulse.transactions, 0);
        assert!(store.history(None, 10).unwrap().is_empty());
        // Les nouvelles fonctions marchent sur la base migrée.
        let mut renamed = sys.clone();
        renamed.name = "S2".into();
        let cs = ChangeSet(vec![Change::updated(sys, renamed)]);
        store.commit_to_main(&cs).unwrap();
        assert_eq!(store.history(None, 10).unwrap().len(), 1);
        let tx = store.begin_transaction(&Signature::default()).unwrap();
        assert_eq!(tx.base.name(), "ancien");
        // Le lecteur resté ouvert suit la migration.
        assert_eq!(old.history(None, 10).unwrap().len(), 1);
        assert_eq!(old.list_transactions(false).unwrap().len(), 1);
        drop(store);
        let conn = rusqlite::Connection::open(&path).unwrap();
        let version: i64 = conn
            .query_row("SELECT version FROM schema_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, schema::CURRENT_VERSION);
    }

    /// Un projet au format 5 garde le genre de chaque nœud, puis reçoit des points de sortie.
    #[test]
    fn v5_project_keeps_its_kinds_and_takes_exit_points() {
        use archibald_core::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v5.archibald");
        let mut project = Project::new("format 5");
        let root = project.root();
        let node = |kind, name: &str| {
            let mut system = System::new(Some(root), name, Position::default());
            system.kind = kind;
            system
        };
        let mut endpoint = node(SystemKind::HttpEndpoint, "Commander");
        endpoint.http_method = HttpMethod::Post;
        endpoint.route = "/commandes".into();
        let plain = node(SystemKind::Standard, "Simple");
        let mut reference = node(SystemKind::Reference, "");
        let app = node(SystemKind::Application, "Serveur");
        reference.parent = Some(app.id);
        reference.target = Some(plain.id);
        let systems = [endpoint, plain, app.clone(), reference];
        project.apply(&ChangeSet(systems.map(Change::created).into()));
        drop(create_at_format(&path, &project, 5));
        let location = Location::Sqlite(path);
        let (_, snapshot) = Store::open_read_only(&location).unwrap();
        assert_eq!(snapshot.project, project);
        Store::upgrade_format(&location).unwrap();
        let (mut store, snapshot) = Store::open(&location).unwrap();
        assert_eq!(snapshot.project, project);

        let mut file = System::new(Some(app.id), "Facture", Position::default());
        file.kind = SystemKind::File;
        file.destination = "factures/{mois}.pdf".into();
        let changes = ChangeSet(vec![Change::created(file)]);
        store.commit_to_main(&changes).unwrap();
        project.apply(&changes);
        assert_eq!(store.read_project().unwrap().project, project);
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
        // Le champ tel qu'une version 2 l'écrivait, sans portée.
        create_at_format(&path, &project, 2)
            .execute_script(&format!(
                "INSERT INTO metadata_fields \
                 (id, owner_id, name, description, kind, required, sort_order) \
                 VALUES ('{}', '{}', 'Langage', '', 'free_text', 0, 0);",
                field.id.0,
                project.root().0
            ))
            .unwrap();
        let mut expected = project.clone();
        expected.apply(&ChangeSet(vec![Change::created(field)]));
        let location = Location::Sqlite(path.clone());
        let bytes = std::fs::read(&path).unwrap();
        let (_, snapshot) = Store::open_read_only(&location).unwrap();
        assert_eq!(snapshot.project, expected);
        assert!(std::fs::read(&path).unwrap() == bytes);
        Store::upgrade_format(&location).unwrap();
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
