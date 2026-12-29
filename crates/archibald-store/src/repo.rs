//! Correspondance entre les entités du modèle et les tables. Une seule implémentation pour les deux
//! moteurs : tout passe par [`Connection`].
//!
//! Règles de robustesse (chaque commit est sérialisé par le verrou de `sync_state` et décrit l'état
//! réel de la base ; ce qui suit ne sert que si un appelant se trompe) :
//! - création (`before: None`) : upsert par clé ;
//! - mise à jour : `UPDATE` strict. Si la ligne a été supprimée entre-temps, c'est un
//!   [`StoreError::Conflict`] plutôt qu'une résurrection silencieuse ;
//! - suppression : idempotente (supprimer ce qui n'existe plus réussit) ; les clés étrangères en
//!   cascade emportent ce qui dépend de l'entité, la base reste cohérente ;
//! - parent ou cible disparu (clé étrangère) : [`StoreError::Conflict`], rien n'est écrit.

use crate::schema::{self, CURRENT_VERSION};
use crate::sql::{Connection, Dialect, Result, Row, Value, corrupt};
use crate::{Revision, StoreError};
use archibald_core::*;
use std::collections::{HashMap, HashSet};

// --- Écriture ---

type Column = (&'static str, Value);

/// Une ligne à écrire : colonnes clés (identité) puis autres colonnes.
struct Record {
    table: &'static str,
    keys: Vec<Column>,
    columns: Vec<Column>,
}

fn table_and_keys(id: EntityId) -> (&'static str, Vec<Column>) {
    let (table, key, id) = match id {
        EntityId::MetadataValue(system, field) => {
            let keys = vec![("system_id", system.0.into()), ("field_id", field.0.into())];
            return ("metadata_values", keys);
        }
        EntityId::System(id) => ("systems", "id", id.0),
        EntityId::MetadataField(id) => ("metadata_fields", "id", id.0),
        EntityId::Dependency(id) => ("dependencies", "id", id.0),
        EntityId::Class(id) => ("classes", "id", id.0),
        EntityId::Attribute(id) => ("attributes", "id", id.0),
        EntityId::Method(id) => ("methods", "id", id.0),
        EntityId::Parameter(id) => ("parameters", "id", id.0),
        EntityId::ReturnValue(method) => ("return_values", "method_id", method.0),
        EntityId::IoValue(id) => ("io_values", "id", id.0),
    };
    (table, vec![(key, id.into())])
}

/// Le type que porte une entité, et la colonne de `type_references` qui désigne cette entité.
fn type_spec_of(entity: &Entity) -> Option<(&'static str, &TypeSpec)> {
    match entity {
        Entity::Attribute(a) => Some(("attribute_id", &a.spec)),
        Entity::Parameter(p) => Some(("parameter_id", &p.spec)),
        Entity::ReturnValue(r) => Some(("return_method_id", &r.spec)),
        Entity::IoValue(v) => Some(("io_value_id", &v.spec)),
        _ => None,
    }
}

/// Les liens de contexte d'un nœud, et la colonne de `context_links` qui désigne ce nœud.
fn context_links_of(entity: &Entity) -> Option<(&'static str, &[ContextLink])> {
    match entity {
        Entity::System(s) => Some(("system_id", &s.links)),
        Entity::Class(c) => Some(("class_id", &c.links)),
        _ => None,
    }
}

/// Une liste courte, écrite en entier dans une colonne.
fn json_list<T: serde::Serialize>(list: &[T]) -> Result<Value> {
    let json = serde_json::to_string(list);
    Ok(json
        .map_err(|e| corrupt(format!("unwritable list: {e}")))?
        .into())
}

fn read_json_list<T: serde::de::DeserializeOwned>(row: &Row, column: usize) -> Result<Vec<T>> {
    let json = row.text(column)?;
    // La plupart sont vides.
    if json == "[]" {
        return Ok(Vec::new());
    }
    serde_json::from_str(&json).map_err(|e| corrupt(format!("unreadable list {json:?}: {e}")))
}

/// Colonnes d'un type : un type simple dans `type_external` (ou rien, la classe étant dans
/// `type_references`), un type imbriqué en JSON dans `type_shape`.
fn type_columns(spec: &TypeSpec) -> Result<[Column; 3]> {
    let (external, shape) = match &spec.ty {
        TypeRef::External(name) => (name.as_str().into(), Value::Null),
        TypeRef::List(_) | TypeRef::Map(..) => {
            let json = serde_json::to_string(&spec.ty)
                .map_err(|e| corrupt(format!("unwritable type: {e}")))?;
            (Value::Null, json.into())
        }
        TypeRef::Unspecified | TypeRef::Class(_) => (Value::Null, Value::Null),
    };
    Ok([
        ("type_external", external),
        ("type_shape", shape),
        ("passing", spec.passing.into()),
    ])
}

fn record_of(entity: &Entity) -> Result<Record> {
    let mut columns: Vec<Column> = match entity {
        Entity::System(s) => vec![
            ("parent_id", s.parent.map(|p| p.0).into()),
            ("is_root", s.parent.is_none().into()),
            ("name", s.name.as_str().into()),
            ("description", s.description.as_str().into()),
            ("strict_dependencies", s.strict_dependencies.into()),
            ("pos_x", s.position.x.into()),
            ("pos_y", s.position.y.into()),
            ("kind", s.kind.into()),
            ("comment", s.comment.as_str().into()),
            ("target_id", s.target.map(|t| t.0).into()),
            ("input", s.input.as_str().into()),
            ("output", s.output.as_str().into()),
            ("schedule", s.schedule.as_str().into()),
            ("recurrence", s.recurrence.as_str().into()),
            ("http_method", s.http_method.into()),
            ("route", s.route.as_str().into()),
            ("destination", s.destination.as_str().into()),
        ],
        Entity::MetadataField(f) => {
            let kind = match f.kind {
                MetadataKind::FreeText => "free_text",
                MetadataKind::Enumeration(_) => "enumeration",
            };
            vec![
                ("owner_id", f.owner.0.into()),
                ("name", f.name.as_str().into()),
                ("description", f.description.as_str().into()),
                ("kind", kind.into()),
                ("required", f.required.into()),
                ("sort_order", f.order.into()),
                ("scope", f.scope.into()),
            ]
        }
        Entity::MetadataValue(v) => {
            let (text, option) = match &v.content {
                MetadataContent::Text(text) => (text.as_str().into(), Value::Null),
                MetadataContent::Option(option) => (Value::Null, option.0.into()),
            };
            vec![("text_value", text), ("option_id", option)]
        }
        Entity::Dependency(d) => vec![
            ("from_system_id", d.from.0.into()),
            ("to_system_id", d.to.0.into()),
            ("description", d.description.as_str().into()),
            ("linked", json_list(&d.linked)?),
        ],
        Entity::Class(c) => vec![
            ("system_id", c.system.0.into()),
            ("name", c.name.as_str().into()),
            ("description", c.description.as_str().into()),
            ("attributes_exhaustive", c.attributes_exhaustive.into()),
            ("methods_exhaustive", c.methods_exhaustive.into()),
            ("pos_x", c.position.x.into()),
            ("pos_y", c.position.y.into()),
            ("kind", c.kind.into()),
            ("comment", c.comment.as_str().into()),
            ("implements", json_list(&c.implements)?),
        ],
        Entity::Attribute(a) => vec![
            ("class_id", a.class.0.into()),
            ("name", a.name.as_str().into()),
            ("description", a.description.as_str().into()),
            ("comment", a.comment.as_str().into()),
            ("sort_order", a.order.into()),
        ],
        Entity::Method(m) => vec![
            ("class_id", m.class.0.into()),
            ("name", m.name.as_str().into()),
            ("description", m.description.as_str().into()),
            ("comment", m.comment.as_str().into()),
            ("sort_order", m.order.into()),
        ],
        Entity::Parameter(p) => vec![
            ("method_id", p.method.0.into()),
            ("name", p.name.as_str().into()),
            ("description", p.description.as_str().into()),
            ("comment", p.comment.as_str().into()),
            ("sort_order", p.order.into()),
        ],
        Entity::ReturnValue(r) => vec![
            ("description", r.description.as_str().into()),
            ("comment", r.comment.as_str().into()),
        ],
        Entity::IoValue(v) => vec![
            ("owner_id", v.owner.0.into()),
            ("direction", v.direction.into()),
            ("name", v.name.as_str().into()),
            ("description", v.description.as_str().into()),
            ("comment", v.comment.as_str().into()),
            ("sort_order", v.order.into()),
        ],
    };
    if let Some((_, spec)) = type_spec_of(entity) {
        columns.extend(type_columns(spec)?);
    }
    let (table, keys) = table_and_keys(entity.id());
    Ok(Record {
        table,
        keys,
        columns,
    })
}

/// `a = ?, b = ?` : une affectation ou une condition par colonne.
fn equal_to_parameters(columns: &[Column], separator: &str) -> String {
    let terms: Vec<String> = columns.iter().map(|(n, _)| format!("{n} = ?")).collect();
    terms.join(separator)
}

fn insert_or_replace(conn: &mut Connection, record: &Record) -> Result<()> {
    let all = || record.keys.iter().chain(&record.columns);
    let names: Vec<&str> = all().map(|(n, _)| *n).collect();
    let keys: Vec<&str> = record.keys.iter().map(|(n, _)| *n).collect();
    let replaced: Vec<String> = record
        .columns
        .iter()
        .map(|(n, _)| format!("{n} = excluded.{n}"))
        .collect();
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({}) ON CONFLICT ({}) DO UPDATE SET {}",
        record.table,
        names.join(", "),
        vec!["?"; names.len()].join(", "),
        keys.join(", "),
        replaced.join(", ")
    );
    let values: Vec<Value> = all().map(|(_, v)| v.clone()).collect();
    conn.execute(&sql, &values)?;
    Ok(())
}

fn update_existing(conn: &mut Connection, record: &Record) -> Result<()> {
    let sql = format!(
        "UPDATE {} SET {} WHERE {}",
        record.table,
        equal_to_parameters(&record.columns, ", "),
        equal_to_parameters(&record.keys, " AND ")
    );
    let columns_then_keys = record.columns.iter().chain(&record.keys);
    let values: Vec<Value> = columns_then_keys.map(|(_, v)| v.clone()).collect();
    if conn.execute(&sql, &values)? == 0 {
        return Err(StoreError::Conflict(
            "the entity was deleted by another session".into(),
        ));
    }
    Ok(())
}

fn delete_entity(conn: &mut Connection, id: EntityId) -> Result<()> {
    let (table, keys) = table_and_keys(id);
    let condition = equal_to_parameters(&keys, " AND ");
    let values: Vec<Value> = keys.into_iter().map(|(_, v)| v).collect();
    conn.execute(&format!("DELETE FROM {table} WHERE {condition}"), &values)?;
    Ok(())
}

/// Remplace les dépendances de type (attribut, paramètre, retour ou entrée / sortie → classes
/// visées à toute profondeur) de `owner`.
fn replace_type_references(
    conn: &mut Connection,
    column: &str,
    owner: &Value,
    spec: &TypeSpec,
) -> Result<()> {
    conn.execute(
        &format!("DELETE FROM type_references WHERE {column} = ?"),
        std::slice::from_ref(owner),
    )?;
    for class in spec.classes() {
        conn.execute(
            &format!("INSERT INTO type_references ({column}, target_class_id) VALUES (?, ?)"),
            &[owner.clone(), class.0.into()],
        )?;
    }
    Ok(())
}

/// Remplace les liens de contexte de `owner` (système ou classe) : listes courtes, réécrites en
/// entier, dans leur ordre.
fn replace_context_links(
    conn: &mut Connection,
    column: &str,
    owner: &Value,
    links: &[ContextLink],
) -> Result<()> {
    conn.execute(
        &format!("DELETE FROM context_links WHERE {column} = ?"),
        std::slice::from_ref(owner),
    )?;
    for (i, link) in links.iter().enumerate() {
        conn.execute(
            &format!(
                "INSERT INTO context_links (id, {column}, kind, target, label, sort_order) \
                 VALUES (?, ?, ?, ?, ?, ?)"
            ),
            &[
                link.id.0.into(),
                owner.clone(),
                link.kind.into(),
                link.target.as_str().into(),
                link.label.as_str().into(),
                Value::Int(i as i64),
            ],
        )?;
    }
    Ok(())
}

/// Aligne les options d'un champ énumération sur la liste donnée (l'ordre est l'indice). Seules
/// celles qui manquent sont supprimées : des valeurs du projet citent les autres.
fn replace_options(conn: &mut Connection, field: &MetadataField) -> Result<()> {
    let options: &[MetadataOption] = match &field.kind {
        MetadataKind::Enumeration(options) => options,
        MetadataKind::FreeText => &[],
    };
    let existing = conn.query(
        "SELECT id FROM metadata_options WHERE field_id = ?",
        &[field.id.0.into()],
    )?;
    let wanted: HashSet<String> = options.iter().map(|o| o.id.to_string()).collect();
    for row in existing {
        let id = row.text(0)?;
        if !wanted.contains(&id) {
            conn.execute("DELETE FROM metadata_options WHERE id = ?", &[id.into()])?;
        }
    }
    for (i, option) in options.iter().enumerate() {
        let record = Record {
            table: "metadata_options",
            keys: vec![("id", option.id.0.into())],
            columns: vec![
                ("field_id", field.id.0.into()),
                ("label", option.label.as_str().into()),
                ("sort_order", Value::Int(i as i64)),
            ],
        };
        insert_or_replace(conn, &record)?;
    }
    Ok(())
}

/// Écrit une entité avec tout ce que d'autres tables disent d'elle. `write_record` est
/// [`insert_or_replace`] ou [`update_existing`].
///
/// `format` : n'écrire que les colonnes et les tables que ce format connaît. Ce qui n'y tient pas
/// est perdu ; [`write_initial_project`] le détecte.
fn write_entity(
    conn: &mut Connection,
    entity: &Entity,
    write_record: fn(&mut Connection, &Record) -> Result<()>,
    format: i64,
) -> Result<()> {
    let exists = |table: &str, column: &str| schema::column_since(table, column).0 <= format;
    let mut record = record_of(entity)?;
    let table = record.table;
    if !exists(table, record.keys[0].0) {
        return Ok(());
    }
    record.columns.retain(|(name, _)| exists(table, name));
    write_record(conn, &record)?;
    let owner = &record.keys[0].1;
    if let Some((column, links)) = context_links_of(entity)
        && exists("context_links", column)
    {
        replace_context_links(conn, column, owner, links)?;
    }
    if let Some((column, spec)) = type_spec_of(entity)
        && exists("type_references", column)
    {
        replace_type_references(conn, column, owner, spec)?;
    }
    if let Entity::MetadataField(field) = entity {
        replace_options(conn, field)?;
    }
    Ok(())
}

pub(crate) fn write_change(conn: &mut Connection, change: &Change) -> Result<()> {
    let result = match (&change.before, &change.after) {
        (None, None) => Ok(()),
        (Some(before), None) => delete_entity(conn, before.id()),
        (None, Some(after)) => write_entity(conn, after, insert_or_replace, CURRENT_VERSION),
        (Some(_), Some(after)) => write_entity(conn, after, update_existing, CURRENT_VERSION),
    };
    result.map_err(|err| {
        if err.is_constraint_violation() {
            let what = change.entity_id().map(|i| format!("{i:?}")).unwrap_or_default();
            StoreError::Conflict(format!(
                "{what}: a parent or referenced entity no longer exists, or a unique rule is violated ({err})"
            ))
        } else {
            err
        }
    })
}

// --- Révision ---

const SELECT_REVISION: &str = "SELECT revision, updated_at_ms FROM sync_state WHERE id = 1";

fn query_revision(conn: &mut Connection, sql: &str) -> Result<Revision> {
    let row = conn.query_single_row(sql, &[], "sync_state")?;
    Ok(Revision {
        number: row.int(0)?,
        updated_at_ms: row.int(1)?,
    })
}

pub(crate) fn read_revision(conn: &mut Connection) -> Result<Revision> {
    query_revision(conn, SELECT_REVISION)
}

/// Début d'une écriture : verrouille `sync_state` (les écrivains passent un par un) et renvoie la
/// révision courante. En SQLite le verrou d'écriture est déjà pris par `BEGIN IMMEDIATE`.
///
/// Refuse aussi une base qu'une version plus récente a mise à jour depuis l'ouverture : ce qu'on y
/// écrirait n'aurait plus le sens qu'elle lui donne.
pub(crate) fn lock_revision(conn: &mut Connection) -> Result<Revision> {
    let revision = match conn.dialect() {
        Dialect::Postgres => {
            // Un poste mis en veille en pleine écriture ne doit pas bloquer tous les autres.
            conn.execute_script(
                "SET LOCAL lock_timeout = '10s'; \
                 SET LOCAL idle_in_transaction_session_timeout = '30s'",
            )?;
            query_revision(conn, &format!("{SELECT_REVISION} FOR UPDATE"))?
        }
        Dialect::Sqlite => read_revision(conn)?,
    };
    schema::check_version(conn)?;
    Ok(revision)
}

pub(crate) fn increment_revision(
    conn: &mut Connection,
    before: Revision,
    now_ms: i64,
) -> Result<Revision> {
    let number = before.number.checked_add(1);
    let after = Revision {
        number: number.ok_or_else(|| corrupt("the revision number is exhausted"))?,
        // Jamais en arrière, même si les horloges des postes diffèrent.
        updated_at_ms: now_ms.max(before.updated_at_ms),
    };
    conn.execute(
        "UPDATE sync_state SET revision = ?, updated_at_ms = ? WHERE id = 1",
        &[after.number.into(), after.updated_at_ms.into()],
    )?;
    Ok(after)
}

/// Écrit le projet initial et la ligne de synchronisation (révision 0) dans une base au format
/// `format`, qui peut être plus ancien : on n'écrit alors que ce que ce format connaît, comme
/// l'aurait fait une version de l'époque. Refuse un projet que ce format ne peut pas exprimer (un
/// genre de nœud en format 4, par exemple) : il serait relu autrement qu'écrit.
pub(crate) fn write_initial_project(
    conn: &mut Connection,
    project: &Project,
    format: i64,
    now_ms: i64,
) -> Result<Revision> {
    conn.execute(
        "INSERT INTO sync_state (id, revision, updated_at_ms) VALUES (1, 0, ?)",
        &[now_ms.into()],
    )?;
    // `entities()` donne les parents avant les enfants.
    for entity in project.entities() {
        write_entity(conn, &entity, insert_or_replace, format)?;
    }
    if !project.is_valid() {
        return Err(corrupt("the project to create is not sound"));
    }
    if format < CURRENT_VERSION && read_project(conn)? != *project {
        return Err(corrupt(
            "this project cannot be written in this older format",
        ));
    }
    Ok(Revision {
        number: 0,
        updated_at_ms: now_ms,
    })
}

// --- Lecture ---

/// Classes visées par chaque entité typée, dans l'ordre de lecture.
type TypeTargets = HashMap<EntityId, Vec<ClassId>>;

/// Lit des colonnes de toute une table. Une base ouverte en lecture seule n'est pas migrée : une
/// colonne que son `format` n'a pas encore rend la valeur que la mise à jour lui donnerait.
fn select_all(conn: &mut Connection, format: i64, table: &str, columns: &str) -> Result<Vec<Row>> {
    let columns: Vec<&str> = columns
        .split(", ")
        .map(|column| match schema::column_since(table, column) {
            (since, default) if format < since => default,
            _ => column,
        })
        .collect();
    conn.query(&format!("SELECT {} FROM {table}", columns.join(", ")), &[])
}

fn read_position(row: &Row, x: usize, y: usize) -> Result<Position> {
    #[allow(clippy::cast_possible_truncation)]
    let position = Position::new(row.real(x)? as f32, row.real(y)? as f32);
    Ok(position.sanitized())
}

fn read_sort_order(row: &Row, column: usize) -> Result<i32> {
    let order = row.int(column)?;
    i32::try_from(order).map_err(|_| corrupt(format!("order {order} out of range")))
}

/// Reconstruit un type depuis ses colonnes et les classes visées en base.
///
/// Un type imbriqué venu d'un fichier hostile est refusé s'il est illisible ou trop profond ; une
/// classe qu'il cite et que la base n'a plus (supprimée en cascade par un autre poste) devient
/// `Unspecified`, comme le ferait un type simple.
fn rebuild_type(
    external: Option<String>,
    shape: Option<String>,
    classes: &[ClassId],
) -> Result<TypeRef> {
    if let Some(shape) = shape {
        // serde_json borne lui-même la récursion : un JSON très profond est une erreur, pas un
        // débordement de pile.
        let ty: TypeRef = serde_json::from_str(&shape)
            .map_err(|e| corrupt(format!("unreadable type {shape:?}: {e}")))?;
        if ty.depth() > MAX_TYPE_DEPTH {
            return Err(corrupt("a type is nested too deeply"));
        }
        return Ok(forget_missing_classes(ty, classes));
    }
    match classes {
        [] => Ok(external.map_or(TypeRef::Unspecified, TypeRef::External)),
        [class] => Ok(TypeRef::Class(*class)),
        _ => Err(corrupt("a simple type targets several classes")),
    }
}

/// Profondeur déjà bornée par [`MAX_TYPE_DEPTH`] : la récursion l'est aussi.
fn forget_missing_classes(ty: TypeRef, existing: &[ClassId]) -> TypeRef {
    let nested = |ty: Box<TypeRef>| Box::new(forget_missing_classes(*ty, existing));
    match ty {
        TypeRef::Class(id) if !existing.contains(&id) => TypeRef::Unspecified,
        TypeRef::List(element) => TypeRef::List(nested(element)),
        TypeRef::Map(key, value) => TypeRef::Map(nested(key), nested(value)),
        other => other,
    }
}

/// Le type de `owner` ; ses colonnes `type_external, type_shape, passing` commencent à `first`.
fn read_type_spec(
    targets: &TypeTargets,
    owner: EntityId,
    row: &Row,
    first: usize,
) -> Result<TypeSpec> {
    let classes = targets.get(&owner).map_or(&[][..], Vec::as_slice);
    Ok(TypeSpec {
        ty: rebuild_type(row.opt_text(first)?, row.opt_text(first + 1)?, classes)?,
        passing: row.named(first + 2)?,
    })
}

/// Liens de contexte de chaque système et de chaque classe, dans l'ordre.
fn read_context_links(
    conn: &mut Connection,
    format: i64,
) -> Result<HashMap<EntityId, Vec<ContextLink>>> {
    let mut links: HashMap<_, Vec<_>> = HashMap::new();
    if format < schema::NODE_KINDS_SINCE {
        return Ok(links);
    }
    for r in conn.query(
        "SELECT system_id, class_id, id, kind, target, label FROM context_links \
         ORDER BY sort_order",
        &[],
    )? {
        let owner = match (r.opt_uuid(0)?, r.opt_uuid(1)?) {
            (Some(system), None) => EntityId::System(SystemId(system)),
            (None, Some(class)) => EntityId::Class(ClassId(class)),
            _ => return Err(corrupt("a context link must belong to one node")),
        };
        links.entry(owner).or_default().push(ContextLink {
            id: ContextLinkId(r.uuid(2)?),
            kind: r.named(3)?,
            target: r.text(4)?,
            label: r.text(5)?,
        });
    }
    Ok(links)
}

fn read_type_targets(conn: &mut Connection, format: i64) -> Result<TypeTargets> {
    let mut targets = TypeTargets::new();
    for r in select_all(
        conn,
        format,
        "type_references",
        "target_class_id, attribute_id, parameter_id, return_method_id, io_value_id",
    )? {
        let class = ClassId(r.uuid(0)?);
        let owners = [
            r.opt_uuid(1)?
                .map(|id| EntityId::Attribute(AttributeId(id))),
            r.opt_uuid(2)?
                .map(|id| EntityId::Parameter(ParameterId(id))),
            r.opt_uuid(3)?.map(|id| EntityId::ReturnValue(MethodId(id))),
            r.opt_uuid(4)?.map(|id| EntityId::IoValue(IoValueId(id))),
        ];
        for owner in owners.into_iter().flatten() {
            targets.entry(owner).or_default().push(class);
        }
    }
    Ok(targets)
}

fn read_metadata(conn: &mut Connection, format: i64, entities: &mut Vec<Entity>) -> Result<()> {
    let mut options: HashMap<MetadataFieldId, Vec<MetadataOption>> = HashMap::new();
    for r in conn.query(
        "SELECT field_id, id, label FROM metadata_options ORDER BY field_id, sort_order, id",
        &[],
    )? {
        let field = MetadataFieldId(r.uuid(0)?);
        options.entry(field).or_default().push(MetadataOption {
            id: MetadataOptionId(r.uuid(1)?),
            label: r.text(2)?,
        });
    }
    let columns = "id, owner_id, name, description, kind, required, sort_order, scope";
    for r in select_all(conn, format, "metadata_fields", columns)? {
        let id = MetadataFieldId(r.uuid(0)?);
        let kind = match r.text(4)?.as_str() {
            "free_text" => MetadataKind::FreeText,
            "enumeration" => MetadataKind::Enumeration(options.remove(&id).unwrap_or_default()),
            other => return Err(corrupt(format!("unknown field kind {other:?}"))),
        };
        let field = MetadataField {
            id,
            owner: SystemId(r.uuid(1)?),
            name: r.text(2)?,
            description: r.text(3)?,
            kind,
            scope: r.named(7)?,
            required: r.boolean(5)?,
            order: read_sort_order(&r, 6)?,
        };
        entities.push(field.into());
    }
    let columns = "system_id, field_id, text_value, option_id";
    for r in select_all(conn, format, "metadata_values", columns)? {
        let content = match (r.opt_text(2)?, r.opt_uuid(3)?) {
            (Some(text), None) => MetadataContent::Text(text),
            (None, Some(option)) => MetadataContent::Option(MetadataOptionId(option)),
            _ => return Err(corrupt("metadata value must hold text xor an option")),
        };
        let value = MetadataValue {
            system: SystemId(r.uuid(0)?),
            field: MetadataFieldId(r.uuid(1)?),
            content,
        };
        entities.push(value.into());
    }
    Ok(())
}

/// Attributs, méthodes, paramètres, retours, et entrées et sorties des systèmes.
fn read_members(conn: &mut Connection, format: i64, entities: &mut Vec<Entity>) -> Result<()> {
    let targets = read_type_targets(conn, format)?;
    let columns = "id, class_id, name, description, comment, sort_order, \
                   type_external, type_shape, passing";
    for r in select_all(conn, format, "attributes", columns)? {
        let id = AttributeId(r.uuid(0)?);
        let attribute = Attribute {
            id,
            class: ClassId(r.uuid(1)?),
            name: r.text(2)?,
            description: r.text(3)?,
            comment: r.text(4)?,
            order: read_sort_order(&r, 5)?,
            spec: read_type_spec(&targets, EntityId::Attribute(id), &r, 6)?,
        };
        entities.push(attribute.into());
    }
    let columns = "id, class_id, name, description, comment, sort_order";
    for r in select_all(conn, format, "methods", columns)? {
        let method = Method {
            id: MethodId(r.uuid(0)?),
            class: ClassId(r.uuid(1)?),
            name: r.text(2)?,
            description: r.text(3)?,
            comment: r.text(4)?,
            order: read_sort_order(&r, 5)?,
        };
        entities.push(method.into());
    }
    let columns = "id, method_id, name, description, comment, sort_order, \
                   type_external, type_shape, passing";
    for r in select_all(conn, format, "parameters", columns)? {
        let id = ParameterId(r.uuid(0)?);
        let parameter = Parameter {
            id,
            method: MethodId(r.uuid(1)?),
            name: r.text(2)?,
            description: r.text(3)?,
            comment: r.text(4)?,
            order: read_sort_order(&r, 5)?,
            spec: read_type_spec(&targets, EntityId::Parameter(id), &r, 6)?,
        };
        entities.push(parameter.into());
    }
    let columns = "method_id, description, comment, type_external, type_shape, passing";
    for r in select_all(conn, format, "return_values", columns)? {
        let method = MethodId(r.uuid(0)?);
        let value = ReturnValue {
            method,
            description: r.text(1)?,
            comment: r.text(2)?,
            spec: read_type_spec(&targets, EntityId::ReturnValue(method), &r, 3)?,
        };
        entities.push(value.into());
    }
    if format < schema::NODE_KINDS_SINCE {
        return Ok(());
    }
    let columns = "id, owner_id, name, description, comment, sort_order, \
                   type_external, type_shape, passing, direction";
    for r in select_all(conn, format, "io_values", columns)? {
        let id = IoValueId(r.uuid(0)?);
        let value = IoValue {
            id,
            owner: SystemId(r.uuid(1)?),
            direction: r.named(9)?,
            name: r.text(2)?,
            description: r.text(3)?,
            comment: r.text(4)?,
            order: read_sort_order(&r, 5)?,
            spec: read_type_spec(&targets, EntityId::IoValue(id), &r, 6)?,
        };
        entities.push(value.into());
    }
    Ok(())
}

pub(crate) fn read_project(conn: &mut Connection) -> Result<Project> {
    let format = schema::read_version(conn)?;
    let mut links = read_context_links(conn, format)?;
    let mut entities: Vec<Entity> = Vec::new();
    let columns = "id, parent_id, name, description, strict_dependencies, pos_x, pos_y, kind, \
                   comment, target_id, input, output, schedule, recurrence, http_method, route, \
                   destination";
    for r in select_all(conn, format, "systems", columns)? {
        let id = SystemId(r.uuid(0)?);
        let system = System {
            id,
            parent: r.opt_uuid(1)?.map(SystemId),
            name: r.text(2)?,
            description: r.text(3)?,
            strict_dependencies: r.boolean(4)?,
            position: read_position(&r, 5, 6)?,
            kind: r.named(7)?,
            comment: r.text(8)?,
            links: links.remove(&EntityId::System(id)).unwrap_or_default(),
            target: r.opt_uuid(9)?.map(SystemId),
            input: r.text(10)?,
            output: r.text(11)?,
            schedule: r.text(12)?,
            recurrence: r.text(13)?,
            http_method: r.named(14)?,
            route: r.text(15)?,
            destination: r.text(16)?,
        };
        entities.push(system.into());
    }
    read_metadata(conn, format, &mut entities)?;
    let columns = "id, from_system_id, to_system_id, description, linked";
    for r in select_all(conn, format, "dependencies", columns)? {
        let dependency = Dependency {
            id: DependencyId(r.uuid(0)?),
            from: SystemId(r.uuid(1)?),
            to: SystemId(r.uuid(2)?),
            description: r.text(3)?,
            linked: read_json_list(&r, 4)?,
        };
        entities.push(dependency.into());
    }
    let columns = "id, system_id, name, description, attributes_exhaustive, methods_exhaustive, \
                   pos_x, pos_y, kind, comment, implements";
    for r in select_all(conn, format, "classes", columns)? {
        let id = ClassId(r.uuid(0)?);
        let class = Class {
            id,
            system: SystemId(r.uuid(1)?),
            name: r.text(2)?,
            description: r.text(3)?,
            attributes_exhaustive: r.boolean(4)?,
            methods_exhaustive: r.boolean(5)?,
            position: read_position(&r, 6, 7)?,
            kind: r.named(8)?,
            comment: r.text(9)?,
            links: links.remove(&EntityId::Class(id)).unwrap_or_default(),
            implements: read_json_list(&r, 10)?,
        };
        entities.push(class.into());
    }
    read_members(conn, format, &mut entities)?;
    forget_missing_elements(&mut entities);
    Project::from_entities(entities)
        .ok_or_else(|| corrupt("the project hierarchy or references are not sound"))
}

/// Aucune clé étrangère ne tient les listes en JSON : ce qu'un autre poste a supprimé en cascade
/// peut y être encore cité.
fn forget_missing_elements(entities: &mut [Entity]) {
    let lists = entities.iter().any(|entity| match entity {
        Entity::Class(class) => !class.implements.is_empty(),
        Entity::Dependency(dependency) => !dependency.linked.is_empty(),
        _ => false,
    });
    if !lists {
        return;
    }
    let existing: HashSet<EntityId> = entities.iter().map(Entity::id).collect();
    let exists = |class: &ClassId| existing.contains(&EntityId::Class(*class));
    for entity in entities {
        match entity {
            Entity::Class(class) => {
                (class.implements).retain(|ty| ty.classes().iter().all(exists));
            }
            Entity::Dependency(dependency) => {
                dependency.linked.retain(|id| existing.contains(id));
            }
            _ => {}
        }
    }
}
