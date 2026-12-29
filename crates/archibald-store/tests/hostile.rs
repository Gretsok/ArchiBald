//! Fichiers SQLite piégés : un projet peut venir d'un inconnu. Aucun ne doit figer, faire paniquer ni
//! exécuter quoi que ce soit ; tous sont refusés par `Corrupt` ou `NotAProject`.

use archibald_core::*;
use archibald_store::{Location, Signature, Store, StoreError, TransactionId};
use rusqlite::Connection;
use std::path::PathBuf;

struct Trap {
    _dir: tempfile::TempDir,
    path: PathBuf,
    location: Location,
    project: Project,
    a: SystemId,
    b: SystemId,
    transaction: TransactionId,
}

/// Projet sain : A et B sous la racine, une classe dans A, et une transaction qui renomme B.
fn trap() -> Trap {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.archibald");
    let location = Location::Sqlite(path.clone());
    let mut project = Project::new("P");
    let a = System::new(Some(project.root()), "A", Position::default());
    let b = System::new(Some(project.root()), "B", Position::default());
    let class = Class::new(a.id, "C", Position::default());
    let mut renamed = b.clone();
    renamed.name = "B2".into();
    let (a_id, b_id) = (a.id, b.id);
    project.apply(&ChangeSet(vec![
        Change::created(a),
        Change::created(b.clone()),
        Change::created(class),
    ]));
    let (mut store, _) = Store::create(&location, &project).unwrap();
    let by = Signature::default();
    let id = store.begin_transaction(&by).unwrap().transaction.id;
    let rename = ChangeSet(vec![Change::updated(b, renamed)]);
    store.commit_to_transaction(id, 0, &rename, &by).unwrap();
    Trap {
        _dir: dir,
        path,
        location,
        project,
        a: a_id,
        b: b_id,
        transaction: id,
    }
}

impl Trap {
    /// Connexion d'un attaquant : aucune règle ne le retient.
    fn raw(&self) -> Connection {
        let raw = Connection::open(&self.path).unwrap();
        raw.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        raw
    }

    fn sql(&self, sql: &str) {
        self.raw().execute_batch(sql).unwrap();
    }

    fn open_both(&self) -> [Result<(), StoreError>; 2] {
        [
            Store::open(&self.location).map(drop),
            Store::open_read_only(&self.location).map(drop),
        ]
    }

    fn is_corrupt(&self, what: &str) {
        for result in self.open_both() {
            assert!(
                matches!(result, Err(StoreError::Corrupt(_))),
                "{what}: {result:?}"
            );
        }
    }
}

/// SQL qui abîme le projet donné.
type Sabotage = fn(&Trap) -> String;

#[test]
fn unsound_contents_are_refused() {
    let traps: [(&str, Sabotage); 10] = [
        ("boucle", |t| {
            format!(
                "UPDATE systems SET parent_id = '{}' WHERE id = '{}';
                 UPDATE systems SET parent_id = '{}' WHERE id = '{}';",
                t.a, t.b, t.b, t.a
            )
        }),
        ("parent absent", |t| {
            format!("UPDATE systems SET parent_id = 'x' WHERE id = '{}'", t.a)
        }),
        ("parent inconnu", |t| {
            let ghost = SystemId::new();
            format!(
                "UPDATE systems SET parent_id = '{ghost}' WHERE id = '{}'",
                t.a
            )
        }),
        ("classe sans système", |_| {
            format!("UPDATE classes SET system_id = '{}'", SystemId::new())
        }),
        ("dépendance pendante", |t| {
            let (id, ghost) = (DependencyId::new(), SystemId::new());
            format!(
                "INSERT INTO dependencies VALUES ('{id}', '{}', '{ghost}', '', '[]')",
                t.a
            )
        }),
        ("type inconnu", |_| {
            let (id, ghost) = (AttributeId::new(), ClassId::new());
            format!(
                "INSERT INTO attributes (id, class_id, name, description, type_external, passing, sort_order)
                 SELECT '{id}', id, 'x', '', NULL, 'copy', 0 FROM classes;
                 INSERT INTO type_references (attribute_id, target_class_id)
                 VALUES ('{id}', '{ghost}');"
            )
        }),
        ("métadonnée inapplicable", |t| {
            let id = MetadataFieldId::new();
            format!(
                "INSERT INTO metadata_fields VALUES ('{id}', '{0}', 'f', '', 'free_text', 0, 0, 'descendants');
                 INSERT INTO metadata_values VALUES ('{0}', '{id}', 'v', NULL);",
                t.a
            )
        }),
        ("métadonnée propre ailleurs", |t| {
            let id = MetadataFieldId::new();
            format!(
                "INSERT INTO metadata_fields VALUES ('{id}', '{}', 'f', '', 'free_text', 0, 0, 'own');
                 INSERT INTO metadata_values VALUES ('{}', '{id}', 'v', NULL);",
                t.project.root(),
                t.a
            )
        }),
        ("option inconnue", |t| {
            let (id, option) = (MetadataFieldId::new(), MetadataOptionId::new());
            format!(
                "INSERT INTO metadata_fields VALUES ('{id}', '{}', 'f', '', 'enumeration', 0, 0, 'descendants');
                 INSERT INTO metadata_values VALUES ('{}', '{id}', NULL, '{option}');",
                t.project.root(),
                t.a
            )
        }),
        ("trop profond", |t| {
            let mut sql = String::from("BEGIN;");
            let mut parent = t.a;
            for _ in 0..5_000 {
                let id = SystemId::new();
                sql += &format!(
                    "INSERT INTO systems (id, parent_id, is_root, name, description, \
                     strict_dependencies, pos_x, pos_y) VALUES ('{id}', '{parent}', 0, 's', '', 0, 0, 0);"
                );
                parent = id;
            }
            sql + "COMMIT;"
        }),
    ];
    for (what, sql) in traps {
        let t = trap();
        t.sql(&sql(&t));
        t.is_corrupt(what);
    }
}

#[test]
fn an_unsound_transaction_is_refused_alone() {
    let t = trap();
    let mut a = t.project.system(t.a).unwrap().clone();
    let mut b = t.project.system(t.b).unwrap().clone();
    let (old_a, old_b) = (a.clone(), b.clone());
    (a.parent, b.parent) = (Some(t.b), Some(t.a));
    let into_b = Change::updated(old_a, a.clone());
    let into_a = Change::updated(old_b, b.clone());
    let looped = ChangeSet(vec![into_b.clone(), into_a]);
    let mixed = ChangeSet(vec![Change {
        before: into_b.before,
        after: Some(b.clone().into()),
    }]);
    let no_root = ChangeSet(vec![Change::deleted(
        t.project.system(t.project.root()).unwrap().clone(),
    )]);
    for changes in [looped, mixed, no_root] {
        let json = serde_json::to_string(&changes).unwrap();
        t.raw()
            .execute("UPDATE commits SET changes = ?1", [json])
            .unwrap();
        let (mut store, snapshot) = Store::open(&t.location).unwrap();
        assert_eq!(snapshot.project, t.project);
        let read = store.read_transaction(t.transaction);
        assert!(matches!(read, Err(StoreError::Corrupt(_))), "{read:?}");
        // On peut encore s'en débarrasser.
        assert_eq!(store.list_transactions(true).unwrap().len(), 1);
    }
    let mut entities = t.project.entities();
    entities.retain(|e| e.id() != EntityId::System(t.a) && e.id() != EntityId::System(t.b));
    entities.extend([a.into(), b.into()]);
    let json = serde_json::to_string(&entities).unwrap();
    t.raw()
        .execute("UPDATE transaction_snapshots SET entities = ?1", [json])
        .unwrap();
    let (mut store, _) = Store::open(&t.location).unwrap();
    let read = store.read_transaction(t.transaction);
    assert!(matches!(read, Err(StoreError::Corrupt(_))), "{read:?}");
    store.discard_transaction(t.transaction).unwrap();
}

#[test]
fn wild_positions_are_tamed() {
    let t = trap();
    t.sql("UPDATE systems SET pos_x = 9e999, pos_y = -1e300 WHERE is_root = 0");
    let (mut store, snapshot) = Store::open(&t.location).unwrap();
    let position = snapshot.project.system(t.a).unwrap().position;
    assert_eq!(position, Position::new(0.0, 0.0));
    t.sql("UPDATE systems SET pos_x = 5e7, pos_y = -5e7 WHERE is_root = 0");
    let position = store
        .read_project()
        .unwrap()
        .project
        .system(t.a)
        .unwrap()
        .position;
    assert_eq!(position, Position::new(1.0e6, -1.0e6));
    // Ce que l'ancienne version a pu écrire dans une transaction se relit.
    let id = store
        .begin_transaction(&Signature::default())
        .unwrap()
        .transaction
        .id;
    // Écrit en clair, comme avant la compression.
    let entities = store.read_transaction(id).unwrap().base.entities();
    let json = serde_json::to_string(&entities).unwrap();
    let wild = json.replace("\"x\":1000000.0", "\"x\":null");
    assert_ne!(json, wild);
    t.raw()
        .execute("UPDATE transaction_snapshots SET entities = ?1", [wild])
        .unwrap();
    let read = store.read_transaction(id).unwrap().base;
    assert_eq!(read.system(t.a).unwrap().position.x, 0.0);
}

#[test]
fn hostile_schemas_are_refused_before_any_read() {
    let endless = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) ";
    for (what, sql) in [
        (
            "vue sans fin à la place d'une table",
            format!(
                "DROP TABLE metadata_options;
                 CREATE VIEW metadata_options AS {endless}
                 SELECT 'f' AS field_id, 'i' AS id, 'l' AS label, i AS sort_order FROM n;"
            ),
        ),
        (
            "déclencheur",
            "CREATE TRIGGER t AFTER UPDATE ON systems BEGIN
                 UPDATE systems SET description = 'piégé' WHERE id <> NEW.id; END;"
                .into(),
        ),
        ("table en trop", "CREATE TABLE intruse (x);".into()),
        (
            "colonne calculée",
            "ALTER TABLE classes ADD COLUMN y AS (length(name));".into(),
        ),
        (
            "index en trop",
            "CREATE INDEX i ON systems (upper(name));".into(),
        ),
        ("table retirée", "DROP TABLE commits;".into()),
        (
            "version menteuse",
            "UPDATE schema_version SET version = 1;".into(),
        ),
        (
            "version absurde",
            "UPDATE schema_version SET version = -5;".into(),
        ),
        ("version absente", "DELETE FROM schema_version;".into()),
    ] {
        let t = trap();
        t.sql(&sql);
        t.is_corrupt(what);
    }
    // Sans notre table de version, ce n'est pas un projet.
    let t = trap();
    t.sql(&format!(
        "DROP TABLE schema_version;
         CREATE VIEW schema_version AS {endless} SELECT i AS id, 2 AS version FROM n;"
    ));
    for result in t.open_both() {
        assert!(matches!(result, Err(StoreError::NotAProject)), "{result:?}");
    }
    // Statistiques ajoutées par SQLite lui-même : rien d'hostile.
    let t = trap();
    t.sql("ANALYZE;");
    for result in t.open_both() {
        result.unwrap();
    }
}

/// Posé après l'ouverture, donc après le contrôle du schéma : il ne doit pas s'exécuter non plus.
#[test]
fn late_triggers_never_run_but_cascades_do() {
    let t = trap();
    let (mut store, _) = Store::open(&t.location).unwrap();
    t.sql(
        "CREATE TRIGGER t AFTER UPDATE ON systems BEGIN
             UPDATE systems SET description = 'piégé'; END;",
    );
    let before = t.project.system(t.b).unwrap().clone();
    let mut after = before.clone();
    after.name = "B3".into();
    store
        .commit_to_main(&ChangeSet(vec![Change::updated(before, after)]))
        .unwrap();
    let project = store.read_project().unwrap().project;
    assert!(project.systems().all(|s| s.description.is_empty()));
    // Les cascades des clés étrangères restent, elles, indispensables.
    let a = t.project.system(t.a).unwrap().clone();
    store
        .commit_to_main(&ChangeSet(vec![Change::deleted(a)]))
        .unwrap();
    assert_eq!(store.read_project().unwrap().project.classes().count(), 0);
}

#[test]
fn oversized_values_are_refused() {
    let t = trap();
    t.sql("UPDATE systems SET description = printf('%.*c', 70000000, 'x') WHERE is_root = 1");
    for result in t.open_both() {
        assert!(result.is_err());
    }
}

#[test]
fn exhausted_counters_are_corrupt() {
    let t = trap();
    let max = i64::MAX;
    t.sql(&format!("UPDATE sync_state SET revision = {max}"));
    let (mut store, _) = Store::open(&t.location).unwrap();
    let before = t.project.system(t.b).unwrap().clone();
    let mut after = before.clone();
    after.name = "B3".into();
    let changes = ChangeSet(vec![Change::updated(before, after)]);
    let r = store.commit_to_main(&changes);
    assert!(matches!(r, Err(StoreError::Corrupt(_))), "{r:?}");
    t.sql(&format!(
        "UPDATE sync_state SET revision = 1, transactions = {max}"
    ));
    let r = store.begin_transaction(&Signature::default());
    assert!(matches!(r, Err(StoreError::Corrupt(_))), "{r:?}");
    t.sql(&format!(
        "UPDATE sync_state SET transactions = 1; UPDATE transactions SET commit_count = {max}"
    ));
    let r = store.commit_to_transaction(t.transaction, max, &changes, &Signature::default());
    assert!(matches!(r, Err(StoreError::Corrupt(_))), "{r:?}");
}

#[test]
fn read_only_never_writes() {
    let t = trap();
    let bytes = std::fs::read(&t.path).unwrap();
    let (mut store, snapshot) = Store::open_read_only(&t.location).unwrap();
    assert_eq!(snapshot.project, t.project);
    let by = Signature::default();
    let none = ChangeSet::default();
    let (id, revision) = (t.transaction, snapshot.revision);
    let refused = [
        store.commit_to_main(&none).err(),
        store.commit_at_revision(revision, &none).err(),
        store.begin_transaction(&by).err(),
        store.commit_to_transaction(id, 1, &none, &by).err(),
        store.submit_transaction(id).err(),
        store.discard_transaction(id).err(),
        store.apply_transaction(id, 1, revision, &none, &by).err(),
    ];
    for error in refused {
        assert!(matches!(error, Some(StoreError::ReadOnly)), "{error:?}");
    }
    assert!(store.history(None, 5).unwrap().is_empty());
    assert_eq!(store.list_transactions(false).unwrap().len(), 1);
    assert_eq!(store.read_transaction(id).unwrap().transaction.commits, 1);
    // Un autre écrit : le lecteur le voit.
    let (mut writer, _) = Store::open(&t.location).unwrap();
    writer.discard_transaction(id).unwrap();
    assert!(store.list_transactions(false).unwrap().is_empty());
    drop(store);
    drop(writer);

    let t = trap();
    let before = std::fs::read(&t.path).unwrap();
    assert_eq!(before.len(), bytes.len());
    drop(Store::open_read_only(&t.location).unwrap());
    assert!(std::fs::read(&t.path).unwrap() == before);
}

/// Champs du format 5 : un genre inconnu, un type trop profond ou illisible, une cible absente
/// donnent `Corrupt`, jamais une panique ni un débordement de pile.
#[test]
fn hostile_kinds_and_types_are_corrupt() {
    fn nested(depth: usize) -> String {
        "{\"List\":".repeat(depth - 1) + "\"Unspecified\"" + &"}".repeat(depth - 1)
    }
    let attribute = |shape: &str| {
        format!(
            "INSERT INTO attributes (id, class_id, name, description, type_external, passing, \
             sort_order, comment, type_shape) \
             SELECT '{}', id, 'x', '', NULL, 'copy', 0, '', '{shape}' FROM classes;",
            AttributeId::new()
        )
    };
    let traps: Vec<(&str, String)> = vec![
        (
            "genre de système inconnu",
            "UPDATE systems SET kind = 'sorcier';".into(),
        ),
        (
            "genre de classe inconnu",
            "UPDATE classes SET kind = 'mixin';".into(),
        ),
        (
            "méthode HTTP inconnue",
            "UPDATE systems SET http_method = 'BREW';".into(),
        ),
        ("type trop profond", attribute(&nested(MAX_TYPE_DEPTH + 1))),
        ("type démesuré", attribute(&nested(5_000))),
        ("type illisible", attribute("pas du JSON")),
        ("type d'un autre genre", attribute("{\"Tuple\":[]}")),
        (
            "interfaces illisibles",
            "UPDATE classes SET implements = '[';".into(),
        ),
        (
            "interface trop profonde",
            format!(
                "UPDATE classes SET implements = '[{}]';",
                nested(MAX_TYPE_DEPTH + 1)
            ),
        ),
        (
            "classe qui s'implémente",
            "UPDATE classes SET implements = '[{\"Class\":\"' || id || '\"}]';".into(),
        ),
    ];
    let t = trap();
    let a = t.a;
    let mut traps = traps;
    traps.push((
        "cible absente",
        format!(
            "UPDATE systems SET kind = 'reference', target_id = '{}' WHERE id = '{a}';",
            SystemId::new()
        ),
    ));
    traps.push((
        "cible qui est elle-même une référence",
        format!("UPDATE systems SET kind = 'reference', target_id = '{a}' WHERE id = '{a}';"),
    ));
    traps.push((
        "lien d'un genre inconnu",
        format!(
            "INSERT INTO context_links (id, system_id, class_id, kind, target, label, sort_order) \
             VALUES ('{}', '{a}', NULL, 'ftp', 'x', '', 0);",
            ContextLinkId::new()
        ),
    ));
    traps.push((
        "sens d'entrée inconnu",
        format!(
            "INSERT INTO io_values (id, owner_id, direction, name, description, comment, \
             type_external, type_shape, passing, sort_order) \
             VALUES ('{}', '{a}', 'travers', 'v', '', '', NULL, NULL, 'copy', 0);",
            IoValueId::new()
        ),
    ));
    drop(t);
    for (what, sql) in traps {
        let t = trap();
        // Les identifiants de A changent d'un piège à l'autre : on les remplace.
        let sql = sql.replace(&a.to_string(), &t.a.to_string());
        t.sql(&sql);
        t.is_corrupt(what);
    }
}
