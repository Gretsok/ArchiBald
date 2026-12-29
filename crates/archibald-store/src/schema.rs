//! Schéma et migrations versionnées. Le même DDL sert aux deux moteurs : `TEXT`, `BIGINT` et
//! `DOUBLE PRECISION` ont la même signification (affinités) dans SQLite et PostgreSQL ; les
//! booléens sont des `BIGINT` 0/1.

use crate::StoreError;
use crate::meta::meta_table;
use crate::sql::{Connection, Dialect, Result, corrupt};

/// Migrations dans l'ordre : l'indice + 1 est le numéro de version. Chaque script doit laisser
/// `schema_version.version` égal à son numéro (le premier crée la table et la ligne).
///
/// Ce numéro est le **format** des données ([`crate::FORMAT`]) : tout changement que des versions
/// plus anciennes comprendraient mal ajoute une migration, même s'il ne touche à aucune table (une
/// nouvelle valeur dans une colonne `TEXT`, une règle qui change le sens d'un champ) ; elle ne fait
/// alors que monter le numéro. Un correctif n'en ajoute jamais.
pub(crate) const MIGRATIONS: &[&str] = &[V1, V2, V3, V4, V5, V6, V7];

pub(crate) const CURRENT_VERSION: i64 = MIGRATIONS.len() as i64;

/// Premier format qui a un historique et des transactions.
pub(crate) const HISTORY_SINCE: i64 = 2;

/// Premier format avec les genres de nœuds, les commentaires, les liens de contexte, les entrées
/// et sorties et les types imbriqués.
pub(crate) const NODE_KINDS_SINCE: i64 = 5;

/// Le premier format qui a cette colonne et, pour une base plus ancienne, l'expression SQL qui en
/// tient lieu : la même valeur que le `DEFAULT` de sa migration.
///
/// Un projet ouvert en lecture seule n'est pas migré ; cette table évite d'écrire une requête par
/// format. Toute migration qui ajoute une colonne lue par `repo.rs` ajoute sa ligne ici.
pub(crate) fn column_since(table: &str, column: &str) -> (i64, &'static str) {
    match (table, column) {
        ("classes", "implements") | ("dependencies", "linked") => (7, "'[]'"),
        ("systems", "destination") => (6, "''"),
        ("systems", "kind") => (5, "'standard'"),
        ("systems", "http_method") => (5, "'unspecified'"),
        ("systems", "input" | "output" | "schedule" | "recurrence" | "route") => (5, "''"),
        ("classes", "kind") => (5, "'class'"),
        ("systems", "target_id") | (_, "type_shape" | "io_value_id") => (5, "CAST(NULL AS TEXT)"),
        ("io_values" | "context_links", _) | (_, "comment") => (5, "''"),
        ("metadata_fields", "scope") => (3, "'descendants'"),
        _ => (1, "NULL"),
    }
}

const V1: &str = "
CREATE TABLE schema_version (
    id BIGINT NOT NULL PRIMARY KEY CHECK (id = 1),
    version BIGINT NOT NULL
);
INSERT INTO schema_version (id, version) VALUES (1, 1);

CREATE TABLE sync_state (
    id BIGINT NOT NULL PRIMARY KEY CHECK (id = 1),
    revision BIGINT NOT NULL CHECK (revision >= 0),
    updated_at_ms BIGINT NOT NULL
);

CREATE TABLE systems (
    id TEXT NOT NULL PRIMARY KEY,
    parent_id TEXT REFERENCES systems (id) ON DELETE CASCADE,
    is_root BIGINT NOT NULL CHECK (is_root IN (0, 1)),
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    strict_dependencies BIGINT NOT NULL CHECK (strict_dependencies IN (0, 1)),
    pos_x DOUBLE PRECISION NOT NULL,
    pos_y DOUBLE PRECISION NOT NULL,
    CHECK ((parent_id IS NULL) = (is_root = 1)),
    CHECK (parent_id IS NULL OR parent_id <> id)
);
CREATE UNIQUE INDEX systems_single_root ON systems (is_root) WHERE is_root = 1;
CREATE INDEX systems_parent ON systems (parent_id);

CREATE TABLE metadata_fields (
    id TEXT NOT NULL PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES systems (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('free_text', 'enumeration')),
    required BIGINT NOT NULL CHECK (required IN (0, 1)),
    sort_order BIGINT NOT NULL
);
CREATE INDEX metadata_fields_owner ON metadata_fields (owner_id);

CREATE TABLE metadata_options (
    id TEXT NOT NULL PRIMARY KEY,
    field_id TEXT NOT NULL REFERENCES metadata_fields (id) ON DELETE CASCADE,
    label TEXT NOT NULL,
    sort_order BIGINT NOT NULL,
    UNIQUE (field_id, id)
);

CREATE TABLE metadata_values (
    system_id TEXT NOT NULL REFERENCES systems (id) ON DELETE CASCADE,
    field_id TEXT NOT NULL REFERENCES metadata_fields (id) ON DELETE CASCADE,
    text_value TEXT,
    option_id TEXT,
    PRIMARY KEY (system_id, field_id),
    CHECK ((text_value IS NOT NULL AND option_id IS NULL)
        OR (text_value IS NULL AND option_id IS NOT NULL)),
    FOREIGN KEY (field_id, option_id) REFERENCES metadata_options (field_id, id)
        DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX metadata_values_field ON metadata_values (field_id);

CREATE TABLE dependencies (
    id TEXT NOT NULL PRIMARY KEY,
    from_system_id TEXT NOT NULL REFERENCES systems (id) ON DELETE CASCADE,
    to_system_id TEXT NOT NULL REFERENCES systems (id) ON DELETE CASCADE,
    description TEXT NOT NULL,
    UNIQUE (from_system_id, to_system_id),
    CHECK (from_system_id <> to_system_id)
);
CREATE INDEX dependencies_to ON dependencies (to_system_id);

CREATE TABLE classes (
    id TEXT NOT NULL PRIMARY KEY,
    system_id TEXT NOT NULL REFERENCES systems (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    attributes_exhaustive BIGINT NOT NULL CHECK (attributes_exhaustive IN (0, 1)),
    methods_exhaustive BIGINT NOT NULL CHECK (methods_exhaustive IN (0, 1)),
    pos_x DOUBLE PRECISION NOT NULL,
    pos_y DOUBLE PRECISION NOT NULL
);
CREATE INDEX classes_system ON classes (system_id);

CREATE TABLE attributes (
    id TEXT NOT NULL PRIMARY KEY,
    class_id TEXT NOT NULL REFERENCES classes (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    type_external TEXT,
    passing TEXT NOT NULL CHECK (passing IN ('unspecified', 'copy', 'reference')),
    sort_order BIGINT NOT NULL
);
CREATE INDEX attributes_class ON attributes (class_id);

CREATE TABLE methods (
    id TEXT NOT NULL PRIMARY KEY,
    class_id TEXT NOT NULL REFERENCES classes (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    sort_order BIGINT NOT NULL
);
CREATE INDEX methods_class ON methods (class_id);

CREATE TABLE parameters (
    id TEXT NOT NULL PRIMARY KEY,
    method_id TEXT NOT NULL REFERENCES methods (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    type_external TEXT,
    passing TEXT NOT NULL CHECK (passing IN ('unspecified', 'copy', 'reference')),
    sort_order BIGINT NOT NULL
);
CREATE INDEX parameters_method ON parameters (method_id);

CREATE TABLE return_values (
    method_id TEXT NOT NULL PRIMARY KEY REFERENCES methods (id) ON DELETE CASCADE,
    description TEXT NOT NULL,
    type_external TEXT,
    passing TEXT NOT NULL CHECK (passing IN ('unspecified', 'copy', 'reference'))
);

CREATE TABLE type_references (
    attribute_id TEXT REFERENCES attributes (id) ON DELETE CASCADE,
    parameter_id TEXT REFERENCES parameters (id) ON DELETE CASCADE,
    return_method_id TEXT REFERENCES return_values (method_id) ON DELETE CASCADE,
    target_class_id TEXT NOT NULL REFERENCES classes (id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED,
    CHECK ((CASE WHEN attribute_id IS NULL THEN 0 ELSE 1 END
          + CASE WHEN parameter_id IS NULL THEN 0 ELSE 1 END
          + CASE WHEN return_method_id IS NULL THEN 0 ELSE 1 END) = 1)
);
CREATE UNIQUE INDEX type_references_attribute ON type_references (attribute_id)
    WHERE attribute_id IS NOT NULL;
CREATE UNIQUE INDEX type_references_parameter ON type_references (parameter_id)
    WHERE parameter_id IS NOT NULL;
CREATE UNIQUE INDEX type_references_return ON type_references (return_method_id)
    WHERE return_method_id IS NOT NULL;
CREATE INDEX type_references_target ON type_references (target_class_id);
";

/// Historique et transactions. Les instantanés de départ (JSON des entités) sont dans une table à
/// part pour que les listes de transactions et de commits restent légères.
const V2: &str = "
ALTER TABLE sync_state ADD COLUMN transactions BIGINT NOT NULL DEFAULT 0;

CREATE TABLE transactions (
    id TEXT NOT NULL PRIMARY KEY,
    author TEXT NOT NULL,
    by_ai BIGINT NOT NULL CHECK (by_ai IN (0, 1)),
    message TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('open', 'submitted', 'applied', 'discarded')),
    base_revision BIGINT NOT NULL,
    base_updated_at_ms BIGINT NOT NULL,
    commit_count BIGINT NOT NULL CHECK (commit_count >= 0),
    created_at_ms BIGINT NOT NULL,
    updated_at_ms BIGINT NOT NULL,
    touched BIGINT NOT NULL
);
CREATE INDEX transactions_touched ON transactions (touched);

CREATE TABLE transaction_snapshots (
    transaction_id TEXT NOT NULL PRIMARY KEY REFERENCES transactions (id) ON DELETE CASCADE,
    entities TEXT NOT NULL
);

CREATE TABLE commits (
    id TEXT NOT NULL PRIMARY KEY,
    transaction_id TEXT REFERENCES transactions (id) ON DELETE CASCADE,
    revision BIGINT,
    seq BIGINT,
    author TEXT NOT NULL,
    by_ai BIGINT NOT NULL CHECK (by_ai IN (0, 1)),
    message TEXT NOT NULL,
    created_at_ms BIGINT NOT NULL,
    changes TEXT NOT NULL,
    CHECK (revision IS NOT NULL OR seq IS NOT NULL),
    CHECK (seq IS NULL OR transaction_id IS NOT NULL)
);
CREATE UNIQUE INDEX commits_revision ON commits (revision) WHERE revision IS NOT NULL;
CREATE UNIQUE INDEX commits_seq ON commits (transaction_id, seq) WHERE seq IS NOT NULL;

UPDATE schema_version SET version = 2;
";

/// Portée des champs de métadonnées. Les champs existants se transmettaient tous au contenu.
const V3: &str = "
ALTER TABLE metadata_fields ADD COLUMN scope TEXT NOT NULL DEFAULT 'descendants'
    CHECK (scope IN ('descendants', 'own'));

UPDATE schema_version SET version = 3;
";

/// Paramètres du projet (`meta.rs`) : une table dont la définition ne changera plus jamais.
const V4: &str = concat!(
    meta_table!(),
    ";

UPDATE schema_version SET version = 4;
"
);

/// Genres de nœuds, commentaires, liens de contexte, entrées et sorties, collections.
///
/// - Les champs propres à un genre sont des colonnes de `systems` : vides (ou `NULL` pour la
///   cible) pour les autres genres, comme dans le modèle.
/// - La cible d'une référence est différée (une référence peut être écrite avant sa cible dans un
///   même commit) et emporte la référence quand elle disparaît.
/// - Un type imbriqué (`List`, `Map`) est rangé en JSON dans `type_shape`, `type_external` restant
///   `NULL` ; un type simple garde les colonnes d'avant. `type_references` garde toutes les classes
///   visées, à toute profondeur : elle est recréée pour perdre l'unicité par propriétaire et gagner
///   les entrées et sorties.
/// - Les liens de contexte ont leur table, dans l'ordre de la liste (`sort_order`). Leur
///   identifiant n'est pas une clé : le modèle n'en exige pas l'unicité.
const V5: &str = "
ALTER TABLE systems ADD COLUMN kind TEXT NOT NULL DEFAULT 'standard'
    CHECK (kind IN ('standard', 'application', 'external', 'action', 'task', 'http_endpoint',
                    'reference'));
ALTER TABLE systems ADD COLUMN comment TEXT NOT NULL DEFAULT '';
ALTER TABLE systems ADD COLUMN target_id TEXT REFERENCES systems (id) ON DELETE CASCADE
    DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE systems ADD COLUMN input TEXT NOT NULL DEFAULT '';
ALTER TABLE systems ADD COLUMN output TEXT NOT NULL DEFAULT '';
ALTER TABLE systems ADD COLUMN schedule TEXT NOT NULL DEFAULT '';
ALTER TABLE systems ADD COLUMN recurrence TEXT NOT NULL DEFAULT '';
ALTER TABLE systems ADD COLUMN http_method TEXT NOT NULL DEFAULT 'unspecified'
    CHECK (http_method IN ('unspecified', 'get', 'post', 'put', 'patch', 'delete', 'head',
                           'options'));
ALTER TABLE systems ADD COLUMN route TEXT NOT NULL DEFAULT '';
CREATE INDEX systems_target ON systems (target_id);

ALTER TABLE classes ADD COLUMN kind TEXT NOT NULL DEFAULT 'class'
    CHECK (kind IN ('class', 'struct', 'enumeration'));
ALTER TABLE classes ADD COLUMN comment TEXT NOT NULL DEFAULT '';

ALTER TABLE attributes ADD COLUMN comment TEXT NOT NULL DEFAULT '';
ALTER TABLE attributes ADD COLUMN type_shape TEXT CHECK (type_shape <> '');
ALTER TABLE methods ADD COLUMN comment TEXT NOT NULL DEFAULT '';
ALTER TABLE parameters ADD COLUMN comment TEXT NOT NULL DEFAULT '';
ALTER TABLE parameters ADD COLUMN type_shape TEXT CHECK (type_shape <> '');
ALTER TABLE return_values ADD COLUMN comment TEXT NOT NULL DEFAULT '';
ALTER TABLE return_values ADD COLUMN type_shape TEXT CHECK (type_shape <> '');

CREATE TABLE io_values (
    id TEXT NOT NULL PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES systems (id) ON DELETE CASCADE,
    direction TEXT NOT NULL CHECK (direction IN ('input', 'output')),
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    comment TEXT NOT NULL,
    type_external TEXT,
    type_shape TEXT CHECK (type_shape <> ''),
    passing TEXT NOT NULL CHECK (passing IN ('unspecified', 'copy', 'reference')),
    sort_order BIGINT NOT NULL,
    CHECK (type_external IS NULL OR type_shape IS NULL)
);
CREATE INDEX io_values_owner ON io_values (owner_id);

CREATE TABLE context_links (
    id TEXT NOT NULL,
    system_id TEXT REFERENCES systems (id) ON DELETE CASCADE,
    class_id TEXT REFERENCES classes (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('url', 'local_path')),
    target TEXT NOT NULL,
    label TEXT NOT NULL,
    sort_order BIGINT NOT NULL,
    CHECK ((CASE WHEN system_id IS NULL THEN 0 ELSE 1 END
          + CASE WHEN class_id IS NULL THEN 0 ELSE 1 END) = 1)
);
CREATE UNIQUE INDEX context_links_system ON context_links (system_id, sort_order)
    WHERE system_id IS NOT NULL;
CREATE UNIQUE INDEX context_links_class ON context_links (class_id, sort_order)
    WHERE class_id IS NOT NULL;

CREATE TABLE type_references_v4 AS
    SELECT attribute_id, parameter_id, return_method_id, target_class_id FROM type_references;
DROP TABLE type_references;
CREATE TABLE type_references (
    attribute_id TEXT REFERENCES attributes (id) ON DELETE CASCADE,
    parameter_id TEXT REFERENCES parameters (id) ON DELETE CASCADE,
    return_method_id TEXT REFERENCES return_values (method_id) ON DELETE CASCADE,
    io_value_id TEXT REFERENCES io_values (id) ON DELETE CASCADE,
    target_class_id TEXT NOT NULL REFERENCES classes (id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED,
    CHECK ((CASE WHEN attribute_id IS NULL THEN 0 ELSE 1 END
          + CASE WHEN parameter_id IS NULL THEN 0 ELSE 1 END
          + CASE WHEN return_method_id IS NULL THEN 0 ELSE 1 END
          + CASE WHEN io_value_id IS NULL THEN 0 ELSE 1 END) = 1)
);
INSERT INTO type_references (attribute_id, parameter_id, return_method_id, target_class_id)
    SELECT attribute_id, parameter_id, return_method_id, target_class_id FROM type_references_v4;
DROP TABLE type_references_v4;
CREATE UNIQUE INDEX type_references_attribute ON type_references (attribute_id, target_class_id)
    WHERE attribute_id IS NOT NULL;
CREATE UNIQUE INDEX type_references_parameter ON type_references (parameter_id, target_class_id)
    WHERE parameter_id IS NOT NULL;
CREATE UNIQUE INDEX type_references_return ON type_references (return_method_id, target_class_id)
    WHERE return_method_id IS NOT NULL;
CREATE UNIQUE INDEX type_references_io ON type_references (io_value_id, target_class_id)
    WHERE io_value_id IS NOT NULL;
CREATE INDEX type_references_target ON type_references (target_class_id);

UPDATE schema_version SET version = 5;
";

/// Points de sortie : quatre genres de plus, et où va ce qui sort.
///
/// SQLite ne sait pas modifier une contrainte : la colonne `kind` est remplacée par une autre, de
/// même nom, qui admet les nouveaux genres.
const V6: &str = "
ALTER TABLE systems RENAME COLUMN kind TO kind_v5;
ALTER TABLE systems ADD COLUMN kind TEXT NOT NULL DEFAULT 'standard'
    CHECK (kind IN ('standard', 'application', 'external', 'action', 'task', 'http_endpoint',
                    'http_call', 'file', 'message', 'notification', 'reference'));
UPDATE systems SET kind = kind_v5;
ALTER TABLE systems DROP COLUMN kind_v5;
ALTER TABLE systems ADD COLUMN destination TEXT NOT NULL DEFAULT '';

UPDATE schema_version SET version = 6;
";

/// Interfaces et traits, ce qu'une classe implémente, et les éléments liés à la main à une
/// dépendance. Ces deux listes sont en JSON : courtes, toujours lues et écrites en entier. Rien n'y
/// garantit qu'un élément cité existe encore : `repo.rs` oublie les absents à la lecture.
///
/// Depuis ce format aussi, la copie du projet au départ d'une transaction est compressée
/// (`packed.rs`), ce que les versions précédentes ne savent pas lire.
const V7: &str = "
ALTER TABLE classes RENAME COLUMN kind TO kind_v6;
ALTER TABLE classes ADD COLUMN kind TEXT NOT NULL DEFAULT 'class'
    CHECK (kind IN ('class', 'struct', 'enumeration', 'interface', 'trait'));
UPDATE classes SET kind = kind_v6;
ALTER TABLE classes DROP COLUMN kind_v6;
ALTER TABLE classes ADD COLUMN implements TEXT NOT NULL DEFAULT '[]';
ALTER TABLE dependencies ADD COLUMN linked TEXT NOT NULL DEFAULT '[]';

UPDATE schema_version SET version = 7;
";

/// La base contient-elle un projet ArchiBald (table `schema_version`) ?
pub(crate) fn project_exists(conn: &mut Connection) -> Result<bool> {
    let sql = match conn.dialect() {
        Dialect::Sqlite => {
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_version'"
        }
        Dialect::Postgres => {
            "SELECT count(*) FROM information_schema.tables \
             WHERE table_schema = current_schema() AND table_name = 'schema_version'"
        }
    };
    Ok(conn.query_single_row(sql, &[], "count")?.int(0)? > 0)
}

/// Contrôle un fichier SQLite avant d'en lire le contenu, et rend la version de son schéma.
///
/// Le schéma doit être exactement celui d'une version connue : une vue à la place d'une table, une
/// colonne calculée ou un déclencheur pourrait mentir, boucler ou réécrire les données. Sans table
/// `schema_version` à nous, le fichier n'est pas un projet ([`StoreError::NotAProject`]) ; avec elle
/// mais un schéma inattendu, il est [`StoreError::Corrupt`].
pub(crate) fn verify_sqlite(conn: &mut Connection) -> Result<i64> {
    let found = schema_objects(conn).map_err(StoreError::or_not_a_project)?;
    let mut reference = Connection::sqlite_in_memory()?;
    let mut matching = None;
    for (script, version) in MIGRATIONS.iter().zip(1..) {
        reference.execute_script(script)?;
        let expected = schema_objects(&mut reference)?;
        let marker = expected.iter().find(|o| o[1] == "schema_version");
        if marker.is_none_or(|marker| !found.contains(marker)) {
            return Err(StoreError::NotAProject);
        }
        if found == expected {
            matching = Some(version);
        }
    }
    let version = check_version(conn)?;
    if matching != Some(version) {
        return Err(corrupt("unexpected database schema"));
    }
    Ok(version)
}

/// Contenu de `sqlite_master` : type, nom, table, définition (aux espaces près).
fn schema_objects(conn: &mut Connection) -> Result<Vec<[String; 4]>> {
    // Statistiques que SQLite ajoute lui-même (`ANALYZE`, `PRAGMA optimize`).
    let rows = conn.query(
        "SELECT type, name, tbl_name, coalesce(sql, '') FROM sqlite_master \
         WHERE NOT (type = 'table' AND name IN ('sqlite_stat1', 'sqlite_stat4'))",
        &[],
    )?;
    let mut all = rows
        .iter()
        .map(|r| {
            let sql = r.text(3)?;
            let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
            Ok([r.text(0)?, r.text(1)?, r.text(2)?, sql])
        })
        .collect::<Result<Vec<_>>>()?;
    all.sort();
    Ok(all)
}

pub(crate) fn read_version(conn: &mut Connection) -> Result<i64> {
    conn.query_single_row(
        "SELECT version FROM schema_version WHERE id = 1",
        &[],
        "schema_version",
    )?
    .int(0)
}

/// Refuse une base écrite par une version plus récente.
pub(crate) fn check_version(conn: &mut Connection) -> Result<i64> {
    let found = read_version(conn)?;
    if found > CURRENT_VERSION {
        return Err(StoreError::NewerSchema { found });
    }
    Ok(found)
}

/// Amène le schéma au format `target`. À appeler dans une transaction d'écriture ; sur une base
/// vide (sans `schema_version`) applique toutes les migrations depuis la première.
pub(crate) fn migrate_to(conn: &mut Connection, target: i64) -> Result<()> {
    let from = if project_exists(conn)? {
        check_version(conn)?
    } else {
        0
    };
    for (script, version) in MIGRATIONS.iter().zip(1..=target).skip(from as usize) {
        conn.execute_script(script)?;
        if read_version(conn)? != version {
            return Err(corrupt(format!(
                "migration {version} left the wrong schema version"
            )));
        }
    }
    conn.forget_prepared_statements();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `column_since` doit dire vrai pour chaque colonne, à chaque format : une ligne oubliée
    /// rendrait illisibles les projets plus anciens.
    #[test]
    fn column_since_matches_every_migration() {
        let columns_at = |format| {
            let mut conn = Connection::sqlite_in_memory().unwrap();
            migrate_to(&mut conn, format).unwrap();
            let sql = "SELECT m.name, c.name FROM sqlite_master m, pragma_table_info(m.name) c \
                       WHERE m.type = 'table'";
            let rows = conn.query(sql, &[]).unwrap();
            let pair = |r: &crate::sql::Row| (r.text(0).unwrap(), r.text(1).unwrap());
            rows.iter().map(pair).collect::<Vec<_>>()
        };
        // Les tables que `repo.rs` n'écrit pas ne passent pas par cette fonction.
        let ignored = [
            "archibald_meta",
            "transactions",
            "transaction_snapshots",
            "commits",
        ];
        let latest = columns_at(CURRENT_VERSION);
        for format in 1..=CURRENT_VERSION {
            let present = columns_at(format);
            for (table, column) in &latest {
                if ignored.contains(&table.as_str()) || column == "transactions" {
                    continue;
                }
                let expected = present.contains(&(table.clone(), column.clone()));
                let actual = column_since(table, column).0 <= format;
                assert_eq!(actual, expected, "{table}.{column} au format {format}");
            }
        }
    }
}
