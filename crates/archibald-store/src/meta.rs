//! Paramètres du projet (`archibald_meta`) et format des données : ce que toute version
//! d'ArchiBald, passée ou future, et le lanceur lisent avant d'ouvrir un projet.
//!
//! **Contrat figé.** La table `archibald_meta`, sa définition et la manière de la lire ne changent
//! plus jamais : une version plus ancienne doit pouvoir lire les paramètres d'un projet qu'elle ne
//! sait plus ouvrir, pour dire quelle version l'ouvrira. On ajoute des clés ; on n'en retire, n'en
//! renomme, ni n'en change le format d'aucune. Voir `docs/lanceur-et-versions.md`.

use crate::sql::{Connection, Dialect, Result, TransactionMode, corrupt};
use crate::{Location, Store, StoreError, schema};
use std::fmt;
use std::str::FromStr;

/// Définition de la table, telle que `schema.rs` la crée et que la lecture la contrôle.
macro_rules! meta_table {
    () => {
        "CREATE TABLE archibald_meta (key TEXT NOT NULL PRIMARY KEY, value TEXT NOT NULL)"
    };
}
pub(crate) use meta_table;

/// Version figée de l'application (majeure et mineure) ; `None` : non figé.
const KEY_PIN: &str = "pin";
/// `1` une fois qu'on a proposé de figer le projet.
const KEY_PIN_OFFERED: &str = "pin_offered";

/// Ce qu'on sait d'un projet sans l'ouvrir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInfo {
    /// Format des données (voir [`crate::FORMAT`]).
    pub format: i64,
    /// Version de l'application sur laquelle le projet est figé.
    pub pin: Option<PinnedVersion>,
    /// La proposition de figer le projet a déjà été faite.
    pub pin_offered: bool,
}

/// Version figée : majeure et mineure seulement, car les correctifs restent toujours libres (ils ne
/// changent jamais le format). S'écrit `0.3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PinnedVersion {
    pub major: u64,
    pub minor: u64,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid version: expected MAJOR.MINOR, such as 0.3")]
pub struct InvalidPinnedVersion;

impl FromStr for PinnedVersion {
    type Err = InvalidPinnedVersion;

    fn from_str(s: &str) -> std::result::Result<Self, InvalidPinnedVersion> {
        // Strict, comme le contrat : un zéro de tête ou une espace rendraient deux écritures
        // différentes de la même version.
        let number = |part: &str| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            if !digits || (part.len() > 1 && part.starts_with('0')) {
                return Err(InvalidPinnedVersion);
            }
            part.parse().map_err(|_| InvalidPinnedVersion)
        };
        let (major, minor) = s.split_once('.').ok_or(InvalidPinnedVersion)?;
        Ok(Self {
            major: number(major)?,
            minor: number(minor)?,
        })
    }
}

impl fmt::Display for PinnedVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Tables de données d'un projet, que les membres d'une équipe lisent et écrivent.
const DATA_TABLES: &[&str] = &[
    "sync_state",
    "systems",
    "metadata_fields",
    "metadata_options",
    "metadata_values",
    "dependencies",
    "classes",
    "attributes",
    "methods",
    "parameters",
    "return_values",
    "type_references",
    "io_values",
    "context_links",
    "transactions",
    "transaction_snapshots",
    "commits",
];

/// Tables que les membres lisent seulement : le format et les paramètres appartiennent au
/// responsable du projet (propriétaire des tables).
const OWNER_TABLES: &[&str] = &["schema_version", "archibald_meta"];

/// Les `GRANT` PostgreSQL qui font de `role` un membre de l'équipe : il lit et écrit le projet,
/// mais ne peut ni le mettre à jour ni changer ses paramètres. Les tables doivent appartenir au
/// responsable (celui qui a créé le projet).
pub fn member_grants(role: &str) -> String {
    let role = format!("\"{}\"", role.replace('"', "\"\""));
    format!(
        "GRANT SELECT, INSERT, UPDATE, DELETE ON {} TO {role};\nGRANT SELECT ON {} TO {role};\n",
        DATA_TABLES.join(", "),
        OWNER_TABLES.join(", "),
    )
}

/// Lit le format et les paramètres, sans rien supposer du reste du schéma.
pub(crate) fn read_project_info(c: &mut Connection) -> Result<ProjectInfo> {
    if !schema::project_exists(c)? {
        return Err(StoreError::NotAProject);
    }
    let format = schema::read_version(c)?;
    let mut info = ProjectInfo {
        format,
        pin: None,
        pin_offered: false,
    };
    if !has_settings_table(c)? {
        // Projet d'avant les paramètres : ni figé, ni proposé.
        return Ok(info);
    }
    for row in c.query("SELECT key, value FROM archibald_meta", &[])? {
        let (key, value) = (row.text(0)?, row.text(1)?);
        match key.as_str() {
            KEY_PIN => {
                let pin = value
                    .parse()
                    .map_err(|_| corrupt("invalid pinned version"))?;
                info.pin = Some(pin);
            }
            KEY_PIN_OFFERED => info.pin_offered = value == "1",
            // Clé d'une version plus récente : sans effet ici.
            _ => {}
        }
    }
    Ok(info)
}

/// La table existe-t-elle, exactement telle que le contrat la définit ? Une table déguisée
/// (colonnes en plus, autre nature) est refusée plutôt que lue.
fn has_settings_table(c: &mut Connection) -> Result<bool> {
    let disguised = || corrupt("unexpected archibald_meta table");
    match c.dialect() {
        Dialect::Sqlite => {
            let rows = c.query(
                "SELECT type, coalesce(sql, '') FROM sqlite_master WHERE name = 'archibald_meta'",
                &[],
            )?;
            let Some(row) = rows.first() else {
                return Ok(false);
            };
            let normalize = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
            if rows.len() > 1
                || row.text(0)? != "table"
                || normalize(&row.text(1)?) != meta_table!()
            {
                return Err(disguised());
            }
            Ok(true)
        }
        Dialect::Postgres => {
            let rows = c.query(
                "SELECT column_name::text, data_type::text FROM information_schema.columns \
                 WHERE table_schema = current_schema() AND table_name = 'archibald_meta' \
                 ORDER BY ordinal_position",
                &[],
            )?;
            if rows.is_empty() {
                return Ok(false);
            }
            let columns = rows
                .iter()
                .map(|r| Ok(format!("{} {}", r.text(0)?, r.text(1)?)))
                .collect::<Result<Vec<_>>>()?;
            if columns != ["key text", "value text"] {
                return Err(disguised());
            }
            Ok(true)
        }
    }
}

fn write_setting(c: &mut Connection, key: &str, value: Option<&str>) -> Result<()> {
    c.execute("DELETE FROM archibald_meta WHERE key = ?", &[key.into()])?;
    if let Some(value) = value {
        c.execute(
            "INSERT INTO archibald_meta (key, value) VALUES (?, ?)",
            &[key.into(), value.into()],
        )?;
    }
    Ok(())
}

impl Store {
    /// Format et paramètres d'un projet, sans l'ouvrir ni le modifier, quelle que soit la version
    /// qui l'a écrit (plus ancienne ou plus récente).
    pub fn read_info_without_opening(location: &Location) -> Result<ProjectInfo> {
        Connection::open_existing(location, true)?
            .transaction(TransactionMode::Read, read_project_info)
            .map_err(StoreError::or_not_a_project)
    }

    /// Une base d'équipe (PostgreSQL), plutôt qu'un fichier à soi.
    pub fn is_shared(&self) -> bool {
        self.conn.dialect() != Dialect::Sqlite
    }

    /// Format et paramètres du projet ouvert.
    pub fn read_info(&mut self) -> Result<ProjectInfo> {
        self.read(|conn| conn.transaction(TransactionMode::Read, read_project_info))
    }

    /// Fige le projet sur une version (majeure et mineure) de l'application, ou le défige.
    /// PostgreSQL : réservé au responsable ; un membre reçoit le refus du serveur.
    pub fn set_pinned_version(&mut self, pin: Option<PinnedVersion>) -> Result<()> {
        let value = pin.map(|p| p.to_string());
        self.in_write_transaction(|c, _| write_setting(c, KEY_PIN, value.as_deref()))
    }

    /// Note que la proposition de figer le projet a été faite, pour ne pas la refaire.
    pub fn mark_pin_offered(&mut self) -> Result<()> {
        self.in_write_transaction(|c, _| write_setting(c, KEY_PIN_OFFERED, Some("1")))
    }

    /// Peut-on mettre ce projet à jour et changer ses paramètres ? SQLite : oui dès qu'on l'a
    /// ouvert en écriture. PostgreSQL : seulement le propriétaire des tables (ou un rôle qui en
    /// hérite), car lui seul peut les modifier.
    pub fn is_maintainer(&mut self) -> Result<bool> {
        if self.read_only {
            return Ok(false);
        }
        if self.conn.dialect() == Dialect::Sqlite {
            return Ok(true);
        }
        self.owns_tables()
    }

    /// Ce projet, quel que soit son format, peut-il être mis à jour par qui l'ouvre ? À demander
    /// avant de proposer la mise à jour. SQLite : si le fichier n'est pas en lecture seule.
    pub fn can_upgrade_format(location: &Location) -> Result<bool> {
        match location {
            Location::Sqlite(path) => {
                let metadata = std::fs::metadata(path).map_err(|_| StoreError::NotAProject)?;
                Ok(!metadata.permissions().readonly())
            }
            Location::Postgres(cfg) => {
                let mut store = Self::from_connection(Connection::connect_postgres(cfg, true)?);
                store.owns_tables()
            }
        }
    }

    fn owns_tables(&mut self) -> Result<bool> {
        self.read(|c| {
            // `pg_has_role` rend un booléen : converti en entier, seul type numérique lu ici.
            let rows = c.query(
                "SELECT CASE WHEN pg_has_role(current_user, c.relowner, 'USAGE') THEN 1 ELSE 0 END \
                 FROM pg_class c WHERE c.oid = to_regclass(?)",
                &["schema_version".into()],
            )?;
            Ok(rows.first().map(|r| r.int(0)).transpose()?.unwrap_or(0) == 1)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La liste des droits doit couvrir chaque table d'un projet, sans en oublier ni en inventer.
    #[test]
    fn grants_cover_every_table() {
        let mut conn = Connection::sqlite_in_memory().unwrap();
        schema::migrate_to(&mut conn, crate::FORMAT).unwrap();
        let rows = conn
            .query(
                "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
                &[],
            )
            .unwrap();
        let mut actual: Vec<String> = rows.iter().map(|r| r.text(0).unwrap()).collect();
        let mut listed: Vec<String> = DATA_TABLES
            .iter()
            .chain(OWNER_TABLES)
            .map(|t| (*t).to_owned())
            .collect();
        actual.sort();
        listed.sort();
        assert_eq!(actual, listed);
    }

    #[test]
    fn grants_quote_the_role() {
        let sql = member_grants("a\"b");
        assert!(sql.contains("TO \"a\"\"b\";"), "{sql}");
    }
}
