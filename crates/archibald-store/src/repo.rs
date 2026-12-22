//! Correspondance entre les entités du modèle et les tables. Une seule implémentation pour les deux
//! moteurs : tout passe par [`Conn`].
//!
//! Règles de robustesse (chaque commit est sérialisé par le verrou de `sync_state` et décrit l'état
//! réel de la base ; ce qui suit ne sert que si un appelant se trompe) :
//! - création (`before: None`) : upsert par clé ;
//! - mise à jour : `UPDATE` strict. Si la ligne a été supprimée entre-temps, c'est un
//!   [`StoreError::Conflict`] plutôt qu'une résurrection silencieuse ;
//! - suppression : idempotente (supprimer ce qui n'existe plus réussit) ; les clés étrangères en
//!   cascade emportent ce qui dépend de l'entité, la base reste cohérente ;
//! - parent ou cible disparu (clé étrangère) : [`StoreError::Conflict`], rien n'est écrit.

use crate::schema;
use crate::sql::{Conn, Dialect, Result, Row, Value};
use crate::{Revision, StoreError};
use archibald_core::*;
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use uuid::Uuid;

fn corrupt(msg: impl Into<String>) -> StoreError {
    StoreError::Corrupt(msg.into())
}

fn uuid(s: &str) -> Result<Uuid> {
    Uuid::parse_str(s).map_err(|e| corrupt(format!("invalid identifier {s:?}: {e}")))
}

fn text(id: impl Display) -> Value {
    Value::Text(id.to_string())
}

fn passing_text(p: Passing) -> &'static str {
    match p {
        Passing::Unspecified => "unspecified",
        Passing::Copy => "copy",
        Passing::Reference => "reference",
    }
}

fn passing_from(s: &str) -> Result<Passing> {
    match s {
        "unspecified" => Ok(Passing::Unspecified),
        "copy" => Ok(Passing::Copy),
        "reference" => Ok(Passing::Reference),
        other => Err(corrupt(format!("unknown passing mode {other:?}"))),
    }
}

/// Les genres et valeurs énumérées tels qu'ils sont écrits en base : un nom stable par valeur,
/// et une erreur propre pour un nom inconnu.
macro_rules! text_enum {
    ($to:ident, $from:ident, $ty:ty, $what:literal, { $($variant:path => $name:literal),+ $(,)? }) => {
        fn $to(v: $ty) -> &'static str {
            match v {
                $($variant => $name,)+
            }
        }

        fn $from(s: &str) -> Result<$ty> {
            match s {
                $($name => Ok($variant),)+
                other => Err(corrupt(format!(concat!("unknown ", $what, " {:?}"), other))),
            }
        }
    };
}

text_enum!(system_kind_text, system_kind_from, SystemKind, "system kind", {
    SystemKind::Standard => "standard",
    SystemKind::Application => "application",
    SystemKind::External => "external",
    SystemKind::Action => "action",
    SystemKind::Task => "task",
    SystemKind::HttpEndpoint => "http_endpoint",
    SystemKind::HttpCall => "http_call",
    SystemKind::File => "file",
    SystemKind::Message => "message",
    SystemKind::Notification => "notification",
    SystemKind::Reference => "reference",
});

text_enum!(http_method_text, http_method_from, HttpMethod, "HTTP method", {
    HttpMethod::Unspecified => "unspecified",
    HttpMethod::Get => "get",
    HttpMethod::Post => "post",
    HttpMethod::Put => "put",
    HttpMethod::Patch => "patch",
    HttpMethod::Delete => "delete",
    HttpMethod::Head => "head",
    HttpMethod::Options => "options",
});

text_enum!(class_kind_text, class_kind_from, ClassKind, "class kind", {
    ClassKind::Class => "class",
    ClassKind::Struct => "struct",
    ClassKind::Enumeration => "enumeration",
});

text_enum!(direction_text, direction_from, IoDirection, "direction", {
    IoDirection::Input => "input",
    IoDirection::Output => "output",
});

text_enum!(link_kind_text, link_kind_from, LinkKind, "link kind", {
    LinkKind::Url => "url",
    LinkKind::LocalPath => "local_path",
});

fn to_i32(n: i64) -> Result<i32> {
    i32::try_from(n).map_err(|_| corrupt(format!("order {n} out of range")))
}

#[allow(clippy::cast_possible_truncation)]
fn to_f32(r: f64) -> f32 {
    r as f32
}

// --- Écriture ---

/// Une ligne à écrire : colonnes clés (identité) puis autres colonnes.
struct Record {
    table: &'static str,
    keys: Vec<(&'static str, Value)>,
    cols: Vec<(&'static str, Value)>,
}

/// Colonnes d'un type : un type simple dans `type_external` (ou rien, la classe étant dans
/// `type_references`), un type imbriqué en JSON dans `type_shape`.
fn type_cols(spec: &TypeSpec) -> Result<[(&'static str, Value); 3]> {
    let (external, shape) = match &spec.ty {
        TypeRef::External(s) => (Value::Text(s.clone()), Value::Null),
        TypeRef::List(_) | TypeRef::Map(..) => {
            let json = serde_json::to_string(&spec.ty)
                .map_err(|e| corrupt(format!("unwritable type: {e}")))?;
            (Value::Null, Value::Text(json))
        }
        TypeRef::Unspecified | TypeRef::Class(_) => (Value::Null, Value::Null),
    };
    Ok([
        ("type_external", external),
        ("type_shape", shape),
        ("passing", passing_text(spec.passing).into()),
    ])
}

fn record(entity: &Entity) -> Result<Record> {
    Ok(match entity {
        Entity::System(s) => Record {
            table: "systems",
            keys: vec![("id", text(s.id))],
            cols: vec![
                ("parent_id", s.parent.map(|p| p.to_string()).into()),
                ("is_root", s.parent.is_none().into()),
                ("name", s.name.as_str().into()),
                ("description", s.description.as_str().into()),
                ("strict_dependencies", s.strict_dependencies.into()),
                ("pos_x", s.position.x.into()),
                ("pos_y", s.position.y.into()),
                ("kind", system_kind_text(s.kind).into()),
                ("comment", s.comment.as_str().into()),
                ("target_id", s.target.map(|t| t.to_string()).into()),
                ("input", s.input.as_str().into()),
                ("output", s.output.as_str().into()),
                ("schedule", s.schedule.as_str().into()),
                ("recurrence", s.recurrence.as_str().into()),
                ("http_method", http_method_text(s.http_method).into()),
                ("route", s.route.as_str().into()),
                ("destination", s.destination.as_str().into()),
            ],
        },
        Entity::MetadataField(f) => Record {
            table: "metadata_fields",
            keys: vec![("id", text(f.id))],
            cols: vec![
                ("owner_id", text(f.owner)),
                ("name", f.name.as_str().into()),
                ("description", f.description.as_str().into()),
                (
                    "kind",
                    match f.kind {
                        MetadataKind::FreeText => "free_text",
                        MetadataKind::Enumeration(_) => "enumeration",
                    }
                    .into(),
                ),
                ("required", f.required.into()),
                ("sort_order", f.order.into()),
                (
                    "scope",
                    match f.scope {
                        MetadataScope::Descendants => "descendants",
                        MetadataScope::Own => "own",
                    }
                    .into(),
                ),
            ],
        },
        Entity::MetadataValue(v) => Record {
            table: "metadata_values",
            keys: vec![("system_id", text(v.system)), ("field_id", text(v.field))],
            cols: match &v.content {
                MetadataContent::Text(t) => vec![
                    ("text_value", t.as_str().into()),
                    ("option_id", Value::Null),
                ],
                MetadataContent::Option(o) => {
                    vec![("text_value", Value::Null), ("option_id", text(o))]
                }
            },
        },
        Entity::Dependency(d) => Record {
            table: "dependencies",
            keys: vec![("id", text(d.id))],
            cols: vec![
                ("from_system_id", text(d.from)),
                ("to_system_id", text(d.to)),
                ("description", d.description.as_str().into()),
            ],
        },
        Entity::Class(c) => Record {
            table: "classes",
            keys: vec![("id", text(c.id))],
            cols: vec![
                ("system_id", text(c.system)),
                ("name", c.name.as_str().into()),
                ("description", c.description.as_str().into()),
                ("attributes_exhaustive", c.attributes_exhaustive.into()),
                ("methods_exhaustive", c.methods_exhaustive.into()),
                ("pos_x", c.position.x.into()),
                ("pos_y", c.position.y.into()),
                ("kind", class_kind_text(c.kind).into()),
                ("comment", c.comment.as_str().into()),
            ],
        },
        Entity::Attribute(a) => {
            let mut cols: Vec<(&'static str, Value)> = vec![
                ("class_id", text(a.class)),
                ("name", a.name.as_str().into()),
                ("description", a.description.as_str().into()),
                ("comment", a.comment.as_str().into()),
                ("sort_order", a.order.into()),
            ];
            cols.extend(type_cols(&a.spec)?);
            Record {
                table: "attributes",
                keys: vec![("id", text(a.id))],
                cols,
            }
        }
        Entity::Method(m) => Record {
            table: "methods",
            keys: vec![("id", text(m.id))],
            cols: vec![
                ("class_id", text(m.class)),
                ("name", m.name.as_str().into()),
                ("description", m.description.as_str().into()),
                ("comment", m.comment.as_str().into()),
                ("sort_order", m.order.into()),
            ],
        },
        Entity::Parameter(p) => {
            let mut cols: Vec<(&'static str, Value)> = vec![
                ("method_id", text(p.method)),
                ("name", p.name.as_str().into()),
                ("description", p.description.as_str().into()),
                ("comment", p.comment.as_str().into()),
                ("sort_order", p.order.into()),
            ];
            cols.extend(type_cols(&p.spec)?);
            Record {
                table: "parameters",
                keys: vec![("id", text(p.id))],
                cols,
            }
        }
        Entity::ReturnValue(r) => {
            let mut cols: Vec<(&'static str, Value)> = vec![
                ("description", r.description.as_str().into()),
                ("comment", r.comment.as_str().into()),
            ];
            cols.extend(type_cols(&r.spec)?);
            Record {
                table: "return_values",
                keys: vec![("method_id", text(r.method))],
                cols,
            }
        }
        Entity::IoValue(v) => {
            let mut cols: Vec<(&'static str, Value)> = vec![
                ("owner_id", text(v.owner)),
                ("direction", direction_text(v.direction).into()),
                ("name", v.name.as_str().into()),
                ("description", v.description.as_str().into()),
                ("comment", v.comment.as_str().into()),
                ("sort_order", v.order.into()),
            ];
            cols.extend(type_cols(&v.spec)?);
            Record {
                table: "io_values",
                keys: vec![("id", text(v.id))],
                cols,
            }
        }
    })
}

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

fn upsert(conn: &mut Conn, rec: &Record) -> Result<()> {
    let names: Vec<&str> = rec.keys.iter().chain(&rec.cols).map(|(n, _)| *n).collect();
    let keys: Vec<&str> = rec.keys.iter().map(|(n, _)| *n).collect();
    let set: Vec<String> = rec
        .cols
        .iter()
        .map(|(n, _)| format!("{n} = excluded.{n}"))
        .collect();
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({}) ON CONFLICT ({}) DO UPDATE SET {}",
        rec.table,
        names.join(", "),
        placeholders(names.len()),
        keys.join(", "),
        set.join(", ")
    );
    let params: Vec<Value> = rec
        .keys
        .iter()
        .chain(&rec.cols)
        .map(|(_, v)| v.clone())
        .collect();
    conn.execute(&sql, &params)?;
    Ok(())
}

fn update_row(conn: &mut Conn, rec: &Record) -> Result<()> {
    let set: Vec<String> = rec.cols.iter().map(|(n, _)| format!("{n} = ?")).collect();
    let cond: Vec<String> = rec.keys.iter().map(|(n, _)| format!("{n} = ?")).collect();
    let sql = format!(
        "UPDATE {} SET {} WHERE {}",
        rec.table,
        set.join(", "),
        cond.join(" AND ")
    );
    let params: Vec<Value> = rec
        .cols
        .iter()
        .chain(&rec.keys)
        .map(|(_, v)| v.clone())
        .collect();
    if conn.execute(&sql, &params)? == 0 {
        return Err(StoreError::Conflict(
            "the entity was deleted by another session".into(),
        ));
    }
    Ok(())
}

fn delete(conn: &mut Conn, id: EntityId) -> Result<()> {
    let (table, keys): (&str, Vec<(&str, Value)>) = match id {
        EntityId::System(i) => ("systems", vec![("id", text(i))]),
        EntityId::MetadataField(i) => ("metadata_fields", vec![("id", text(i))]),
        EntityId::MetadataValue(s, f) => (
            "metadata_values",
            vec![("system_id", text(s)), ("field_id", text(f))],
        ),
        EntityId::Dependency(i) => ("dependencies", vec![("id", text(i))]),
        EntityId::Class(i) => ("classes", vec![("id", text(i))]),
        EntityId::Attribute(i) => ("attributes", vec![("id", text(i))]),
        EntityId::Method(i) => ("methods", vec![("id", text(i))]),
        EntityId::Parameter(i) => ("parameters", vec![("id", text(i))]),
        EntityId::ReturnValue(m) => ("return_values", vec![("method_id", text(m))]),
        EntityId::IoValue(i) => ("io_values", vec![("id", text(i))]),
    };
    let cond: Vec<String> = keys.iter().map(|(n, _)| format!("{n} = ?")).collect();
    let params: Vec<Value> = keys.into_iter().map(|(_, v)| v).collect();
    conn.execute(
        &format!("DELETE FROM {table} WHERE {}", cond.join(" AND ")),
        &params,
    )?;
    Ok(())
}

/// Remplace les dépendances de type (attribut, paramètre, retour ou entrée / sortie → classes
/// visées à toute profondeur) de `owner`.
fn set_type_refs(conn: &mut Conn, column: &str, owner: Value, spec: &TypeSpec) -> Result<()> {
    conn.execute(
        &format!("DELETE FROM type_references WHERE {column} = ?"),
        std::slice::from_ref(&owner),
    )?;
    for class in spec.classes() {
        conn.execute(
            &format!("INSERT INTO type_references ({column}, target_class_id) VALUES (?, ?)"),
            &[owner.clone(), text(class)],
        )?;
    }
    Ok(())
}

/// Remplace les liens de contexte de `owner` (système ou classe) : listes courtes, réécrites en
/// entier, dans leur ordre.
fn set_links(conn: &mut Conn, column: &str, owner: Value, links: &[ContextLink]) -> Result<()> {
    conn.execute(
        &format!("DELETE FROM context_links WHERE {column} = ?"),
        std::slice::from_ref(&owner),
    )?;
    for (i, link) in links.iter().enumerate() {
        conn.execute(
            &format!(
                "INSERT INTO context_links (id, {column}, kind, target, label, sort_order) \
                 VALUES (?, ?, ?, ?, ?, ?)"
            ),
            &[
                text(link.id),
                owner.clone(),
                link_kind_text(link.kind).into(),
                link.target.as_str().into(),
                link.label.as_str().into(),
                Value::Int(i as i64),
            ],
        )?;
    }
    Ok(())
}

/// Aligne les options d'un champ énumération sur la liste donnée (l'ordre est l'indice).
fn sync_options(conn: &mut Conn, field: &MetadataField) -> Result<()> {
    let options: &[MetadataOption] = match &field.kind {
        MetadataKind::Enumeration(o) => o,
        MetadataKind::FreeText => &[],
    };
    let existing = conn.query(
        "SELECT id FROM metadata_options WHERE field_id = ?",
        &[text(field.id)],
    )?;
    let wanted: HashSet<String> = options.iter().map(|o| o.id.to_string()).collect();
    for row in existing {
        let id = row.text(0)?;
        if !wanted.contains(&id) {
            conn.execute(
                "DELETE FROM metadata_options WHERE id = ?",
                &[Value::Text(id)],
            )?;
        }
    }
    for (i, option) in options.iter().enumerate() {
        upsert(
            conn,
            &Record {
                table: "metadata_options",
                keys: vec![("id", text(option.id))],
                cols: vec![
                    ("field_id", text(field.id)),
                    ("label", option.label.as_str().into()),
                    ("sort_order", Value::Int(i as i64)),
                ],
            },
        )?;
    }
    Ok(())
}

/// Colonnes de chaque table d'une base SQLite d'un format plus ancien : de quoi n'y écrire que ce
/// qu'elle connaît ([`initialize_legacy`]).
pub(crate) struct Columns(HashMap<String, HashSet<String>>);

impl Columns {
    pub(crate) fn of_sqlite(conn: &mut Conn) -> Result<Self> {
        let mut all = HashMap::new();
        for table in conn.query("SELECT name FROM sqlite_master WHERE type = 'table'", &[])? {
            let table = table.text(0)?;
            let columns = conn
                .query(&format!("PRAGMA table_info({table})"), &[])?
                .iter()
                .map(|r| r.text(1))
                .collect::<Result<HashSet<_>>>()?;
            all.insert(table, columns);
        }
        Ok(Self(all))
    }

    fn has(&self, table: &str, column: &str) -> bool {
        self.0.get(table).is_some_and(|c| c.contains(column))
    }
}

fn write(conn: &mut Conn, entity: &Entity, update: bool) -> Result<()> {
    write_with(conn, entity, update, None)
}

/// `columns` : n'écrire que les colonnes et les tables qui existent (ancien format). Ce qui n'y
/// tient pas est perdu ; [`initialize_legacy`] le détecte.
fn write_with(
    conn: &mut Conn,
    entity: &Entity,
    update: bool,
    columns: Option<&Columns>,
) -> Result<()> {
    let mut rec = record(entity)?;
    let known = |table: &str, column: &str| columns.is_none_or(|c| c.has(table, column));
    if let Some(columns) = columns {
        if !columns.0.contains_key(rec.table) {
            return Ok(());
        }
        rec.cols.retain(|(name, _)| columns.has(rec.table, name));
    }
    if update {
        update_row(conn, &rec)?;
    } else {
        upsert(conn, &rec)?;
    }
    let (links, refs) = ("context_links", "type_references");
    match entity {
        Entity::System(s) if known(links, "system_id") => {
            set_links(conn, "system_id", text(s.id), &s.links)?;
        }
        Entity::Class(c) if known(links, "class_id") => {
            set_links(conn, "class_id", text(c.id), &c.links)?;
        }
        Entity::MetadataField(f) => sync_options(conn, f)?,
        Entity::Attribute(a) if known(refs, "attribute_id") => {
            set_type_refs(conn, "attribute_id", text(a.id), &a.spec)?;
        }
        Entity::Parameter(p) if known(refs, "parameter_id") => {
            set_type_refs(conn, "parameter_id", text(p.id), &p.spec)?;
        }
        Entity::ReturnValue(r) if known(refs, "return_method_id") => {
            set_type_refs(conn, "return_method_id", text(r.method), &r.spec)?;
        }
        Entity::IoValue(v) if known(refs, "io_value_id") => {
            set_type_refs(conn, "io_value_id", text(v.id), &v.spec)?;
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn apply_change(conn: &mut Conn, change: &Change) -> Result<()> {
    let result = match (&change.before, &change.after) {
        (before, None) => before.as_ref().map_or(Ok(()), |e| delete(conn, e.id())),
        (None, Some(e)) => write(conn, e, false),
        (Some(_), Some(e)) => write(conn, e, true),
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

fn revision_from(rows: &[Row]) -> Result<Revision> {
    let row = rows.first().ok_or_else(|| corrupt("sync_state is empty"))?;
    Ok(Revision {
        number: row.int(0)?,
        updated_at_ms: row.int(1)?,
    })
}

pub(crate) fn read_revision(conn: &mut Conn) -> Result<Revision> {
    let rows = conn.query(
        "SELECT revision, updated_at_ms FROM sync_state WHERE id = ?",
        &[Value::Int(1)],
    )?;
    revision_from(&rows)
}

/// Début d'une écriture : verrouille `sync_state` (les écrivains passent un par un) et renvoie la
/// révision courante. En SQLite le verrou d'écriture est déjà pris par `BEGIN IMMEDIATE`.
pub(crate) fn lock_revision(conn: &mut Conn) -> Result<Revision> {
    let sql = match conn.dialect() {
        Dialect::Postgres => {
            // Un poste mis en veille en pleine écriture ne doit pas bloquer tous les autres.
            conn.batch(
                "SET LOCAL lock_timeout = '10s'; \
                 SET LOCAL idle_in_transaction_session_timeout = '30s'",
            )?;
            "SELECT revision, updated_at_ms FROM sync_state WHERE id = ? FOR UPDATE"
        }
        Dialect::Sqlite => "SELECT revision, updated_at_ms FROM sync_state WHERE id = ?",
    };
    let rows = conn.query(sql, &[Value::Int(1)])?;
    schema::check_version(conn)?;
    revision_from(&rows)
}

pub(crate) fn bump_revision(conn: &mut Conn, before: Revision, now_ms: i64) -> Result<Revision> {
    let number = before.number.checked_add(1);
    let after = Revision {
        number: number.ok_or_else(|| corrupt("the revision number is exhausted"))?,
        // Jamais en arrière, même si les horloges des postes diffèrent.
        updated_at_ms: now_ms.max(before.updated_at_ms),
    };
    conn.execute(
        "UPDATE sync_state SET revision = ?, updated_at_ms = ? WHERE id = ?",
        &[
            Value::Int(after.number),
            Value::Int(after.updated_at_ms),
            Value::Int(1),
        ],
    )?;
    Ok(after)
}

/// Écrit le projet initial et la ligne de synchronisation (révision 0).
pub(crate) fn initialize(conn: &mut Conn, project: &Project, now_ms: i64) -> Result<Revision> {
    conn.execute(
        "INSERT INTO sync_state (id, revision, updated_at_ms) VALUES (?, ?, ?)",
        &[Value::Int(1), Value::Int(0), Value::Int(now_ms)],
    )?;
    // `entities()` donne les parents avant les enfants.
    for entity in project.entities() {
        write(conn, &entity, false)?;
    }
    if !project.is_valid() {
        return Err(corrupt("the project to create is not sound"));
    }
    Ok(Revision {
        number: 0,
        updated_at_ms: now_ms,
    })
}

/// Comme [`initialize`], dans une base d'un format plus ancien (ses migrations seulement) : écrit
/// ce que ce format connaît, comme l'aurait fait une version de l'époque. Refuse un projet que ce
/// format ne peut pas exprimer (un genre de nœud en format 4, par exemple) : il serait relu
/// autrement qu'écrit.
pub(crate) fn initialize_legacy(conn: &mut Conn, project: &Project, now_ms: i64) -> Result<()> {
    let columns = Columns::of_sqlite(conn)?;
    conn.execute(
        "INSERT INTO sync_state (id, revision, updated_at_ms) VALUES (?, ?, ?)",
        &[Value::Int(1), Value::Int(0), Value::Int(now_ms)],
    )?;
    for entity in project.entities() {
        write_with(conn, &entity, false, Some(&columns))?;
    }
    if read_project(conn)? != *project {
        return Err(corrupt(
            "this project cannot be written in this older format",
        ));
    }
    Ok(())
}

// --- Lecture ---

/// Propriétaire d'un type : la table d'où vient la ligne de `type_references`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Typed {
    Attribute,
    Parameter,
    Return,
    Io,
}

/// Classes visées par chaque propriétaire de type, dans l'ordre de lecture.
type Targets = HashMap<(Typed, String), Vec<ClassId>>;

/// Reconstruit un type depuis ses colonnes et les classes visées en base.
///
/// Un type imbriqué venu d'un fichier hostile est refusé s'il est illisible ou trop profond ; une
/// classe qu'il cite et que la base n'a plus (supprimée en cascade par un autre poste) devient
/// `Unspecified`, comme le ferait un type simple.
fn type_from(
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
        return Ok(keep_known(ty, classes));
    }
    match classes {
        [] => Ok(external.map_or(TypeRef::Unspecified, TypeRef::External)),
        [class] => Ok(TypeRef::Class(*class)),
        _ => Err(corrupt("a simple type targets several classes")),
    }
}

/// Profondeur déjà bornée par [`MAX_TYPE_DEPTH`] : la récursion l'est aussi.
fn keep_known(ty: TypeRef, classes: &[ClassId]) -> TypeRef {
    match ty {
        TypeRef::Class(id) if !classes.contains(&id) => TypeRef::Unspecified,
        TypeRef::List(item) => TypeRef::List(Box::new(keep_known(*item, classes))),
        TypeRef::Map(key, value) => TypeRef::Map(
            Box::new(keep_known(*key, classes)),
            Box::new(keep_known(*value, classes)),
        ),
        other => other,
    }
}

/// Liens de contexte de chaque système (`.0`) et de chaque classe (`.1`), dans l'ordre.
type Links = (
    HashMap<String, Vec<ContextLink>>,
    HashMap<String, Vec<ContextLink>>,
);

fn read_links(conn: &mut Conn) -> Result<Links> {
    let mut links: Links = Default::default();
    for r in conn.query(
        "SELECT system_id, class_id, id, kind, target, label FROM context_links \
         ORDER BY sort_order",
        &[],
    )? {
        let link = ContextLink {
            id: ContextLinkId(uuid(&r.text(2)?)?),
            kind: link_kind_from(&r.text(3)?)?,
            target: r.text(4)?,
            label: r.text(5)?,
        };
        match (r.opt_text(0)?, r.opt_text(1)?) {
            (Some(system), None) => links.0.entry(system).or_default().push(link),
            (None, Some(class)) => links.1.entry(class).or_default().push(link),
            _ => return Err(corrupt("a context link must belong to one node")),
        }
    }
    Ok(links)
}

pub(crate) fn read_project(conn: &mut Conn) -> Result<Project> {
    let mut entities: Vec<Entity> = Vec::new();
    // Une base ouverte en lecture seule n'est pas migrée : on y lit les valeurs par défaut des
    // colonnes qu'elle n'a pas encore.
    let version = schema::read_version(conn)?;
    let kinds = version >= schema::WITH_KINDS;
    let (mut system_links, mut class_links) = match kinds {
        true => read_links(conn)?,
        false => Links::default(),
    };

    let systems = match (kinds, version >= schema::WITH_EXITS) {
        (true, true) => {
            "SELECT id, parent_id, name, description, strict_dependencies, pos_x, pos_y, kind, \
             comment, target_id, input, output, schedule, recurrence, http_method, route, \
             destination FROM systems"
        }
        (true, false) => {
            "SELECT id, parent_id, name, description, strict_dependencies, pos_x, pos_y, kind, \
             comment, target_id, input, output, schedule, recurrence, http_method, route, '' \
             FROM systems"
        }
        (false, _) => {
            "SELECT id, parent_id, name, description, strict_dependencies, pos_x, pos_y, \
             'standard', '', CAST(NULL AS TEXT), '', '', '', '', 'unspecified', '', '' FROM systems"
        }
    };
    for r in conn.query(systems, &[])? {
        let id = r.text(0)?;
        entities.push(
            System {
                id: SystemId(uuid(&id)?),
                parent: r.opt_text(1)?.map(|s| uuid(&s).map(SystemId)).transpose()?,
                name: r.text(2)?,
                description: r.text(3)?,
                strict_dependencies: r.flag(4)?,
                position: Position::new(to_f32(r.real(5)?), to_f32(r.real(6)?)).sanitized(),
                kind: system_kind_from(&r.text(7)?)?,
                comment: r.text(8)?,
                links: system_links.remove(&id).unwrap_or_default(),
                target: r.opt_text(9)?.map(|s| uuid(&s).map(SystemId)).transpose()?,
                input: r.text(10)?,
                output: r.text(11)?,
                schedule: r.text(12)?,
                recurrence: r.text(13)?,
                http_method: http_method_from(&r.text(14)?)?,
                route: r.text(15)?,
                destination: r.text(16)?,
            }
            .into(),
        );
    }
    let mut options: HashMap<String, Vec<MetadataOption>> = HashMap::new();
    for r in conn.query(
        "SELECT field_id, id, label FROM metadata_options ORDER BY field_id, sort_order, id",
        &[],
    )? {
        options.entry(r.text(0)?).or_default().push(MetadataOption {
            id: MetadataOptionId(uuid(&r.text(1)?)?),
            label: r.text(2)?,
        });
    }
    // Avant V3, tout se transmettait.
    let fields = match version >= schema::WITH_SCOPE {
        true => {
            "SELECT id, owner_id, name, description, kind, required, sort_order, scope \
             FROM metadata_fields"
        }
        false => {
            "SELECT id, owner_id, name, description, kind, required, sort_order, 'descendants' \
             FROM metadata_fields"
        }
    };
    for r in conn.query(fields, &[])? {
        let id = r.text(0)?;
        let kind = match r.text(4)?.as_str() {
            "free_text" => MetadataKind::FreeText,
            "enumeration" => MetadataKind::Enumeration(options.remove(&id).unwrap_or_default()),
            other => return Err(corrupt(format!("unknown field kind {other:?}"))),
        };
        entities.push(
            MetadataField {
                id: MetadataFieldId(uuid(&id)?),
                owner: SystemId(uuid(&r.text(1)?)?),
                name: r.text(2)?,
                description: r.text(3)?,
                kind,
                scope: match r.text(7)?.as_str() {
                    "descendants" => MetadataScope::Descendants,
                    "own" => MetadataScope::Own,
                    other => return Err(corrupt(format!("unknown field scope {other:?}"))),
                },
                required: r.flag(5)?,
                order: to_i32(r.int(6)?)?,
            }
            .into(),
        );
    }

    for r in conn.query(
        "SELECT system_id, field_id, text_value, option_id FROM metadata_values",
        &[],
    )? {
        let content = match (r.opt_text(2)?, r.opt_text(3)?) {
            (Some(t), None) => MetadataContent::Text(t),
            (None, Some(o)) => MetadataContent::Option(MetadataOptionId(uuid(&o)?)),
            _ => return Err(corrupt("metadata value must hold text xor an option")),
        };
        entities.push(
            MetadataValue {
                system: SystemId(uuid(&r.text(0)?)?),
                field: MetadataFieldId(uuid(&r.text(1)?)?),
                content,
            }
            .into(),
        );
    }

    for r in conn.query(
        "SELECT id, from_system_id, to_system_id, description FROM dependencies",
        &[],
    )? {
        entities.push(
            Dependency {
                id: DependencyId(uuid(&r.text(0)?)?),
                from: SystemId(uuid(&r.text(1)?)?),
                to: SystemId(uuid(&r.text(2)?)?),
                description: r.text(3)?,
            }
            .into(),
        );
    }

    let classes = match kinds {
        true => {
            "SELECT id, system_id, name, description, attributes_exhaustive, methods_exhaustive, \
             pos_x, pos_y, kind, comment FROM classes"
        }
        false => {
            "SELECT id, system_id, name, description, attributes_exhaustive, methods_exhaustive, \
             pos_x, pos_y, 'class', '' FROM classes"
        }
    };
    for r in conn.query(classes, &[])? {
        let id = r.text(0)?;
        entities.push(
            Class {
                id: ClassId(uuid(&id)?),
                system: SystemId(uuid(&r.text(1)?)?),
                name: r.text(2)?,
                description: r.text(3)?,
                attributes_exhaustive: r.flag(4)?,
                methods_exhaustive: r.flag(5)?,
                position: Position::new(to_f32(r.real(6)?), to_f32(r.real(7)?)).sanitized(),
                kind: class_kind_from(&r.text(8)?)?,
                comment: r.text(9)?,
                links: class_links.remove(&id).unwrap_or_default(),
            }
            .into(),
        );
    }

    // Dépendances de type : propriétaire (attribut, paramètre, retour, entrée / sortie) → classes.
    let references = match kinds {
        true => {
            "SELECT attribute_id, parameter_id, return_method_id, io_value_id, target_class_id \
             FROM type_references"
        }
        false => {
            "SELECT attribute_id, parameter_id, return_method_id, CAST(NULL AS TEXT), \
             target_class_id FROM type_references"
        }
    };
    let mut targets: Targets = HashMap::new();
    for r in conn.query(references, &[])? {
        let class = ClassId(uuid(&r.text(4)?)?);
        let owners = [Typed::Attribute, Typed::Parameter, Typed::Return, Typed::Io];
        for (col, typed) in owners.into_iter().enumerate() {
            if let Some(owner) = r.opt_text(col)? {
                targets.entry((typed, owner)).or_default().push(class);
            }
        }
    }
    // Colonnes à partir de `at` : type_shape, type_external, passing.
    let spec = |typed: Typed, id: &str, r: &Row, at: usize| -> Result<TypeSpec> {
        let classes = targets
            .get(&(typed, id.to_owned()))
            .map_or(&[][..], Vec::as_slice);
        Ok(TypeSpec {
            ty: type_from(r.opt_text(at + 1)?, r.opt_text(at)?, classes)?,
            passing: passing_from(&r.text(at + 2)?)?,
        })
    };
    // Colonnes absentes avant V5 : commentaire vide, pas de type imbriqué.
    let extra = match kinds {
        true => "comment, type_shape",
        false => "'', CAST(NULL AS TEXT)",
    };

    for r in conn.query(
        &format!(
            "SELECT id, class_id, name, description, sort_order, {extra}, type_external, passing \
             FROM attributes"
        ),
        &[],
    )? {
        let id = r.text(0)?;
        entities.push(
            Attribute {
                id: AttributeId(uuid(&id)?),
                class: ClassId(uuid(&r.text(1)?)?),
                name: r.text(2)?,
                description: r.text(3)?,
                comment: r.text(5)?,
                spec: spec(Typed::Attribute, &id, &r, 6)?,
                order: to_i32(r.int(4)?)?,
            }
            .into(),
        );
    }

    let methods = match kinds {
        true => "SELECT id, class_id, name, description, sort_order, comment FROM methods",
        false => "SELECT id, class_id, name, description, sort_order, '' FROM methods",
    };
    for r in conn.query(methods, &[])? {
        entities.push(
            Method {
                id: MethodId(uuid(&r.text(0)?)?),
                class: ClassId(uuid(&r.text(1)?)?),
                name: r.text(2)?,
                description: r.text(3)?,
                comment: r.text(5)?,
                order: to_i32(r.int(4)?)?,
            }
            .into(),
        );
    }

    for r in conn.query(
        &format!(
            "SELECT id, method_id, name, description, sort_order, {extra}, type_external, passing \
             FROM parameters"
        ),
        &[],
    )? {
        let id = r.text(0)?;
        entities.push(
            Parameter {
                id: ParameterId(uuid(&id)?),
                method: MethodId(uuid(&r.text(1)?)?),
                name: r.text(2)?,
                description: r.text(3)?,
                comment: r.text(5)?,
                spec: spec(Typed::Parameter, &id, &r, 6)?,
                order: to_i32(r.int(4)?)?,
            }
            .into(),
        );
    }

    for r in conn.query(
        &format!(
            "SELECT method_id, description, '', 0, 0, {extra}, type_external, passing \
             FROM return_values"
        ),
        &[],
    )? {
        let id = r.text(0)?;
        entities.push(
            ReturnValue {
                method: MethodId(uuid(&id)?),
                description: r.text(1)?,
                comment: r.text(5)?,
                spec: spec(Typed::Return, &id, &r, 6)?,
            }
            .into(),
        );
    }

    if kinds {
        for r in conn.query(
            "SELECT id, owner_id, name, description, sort_order, comment, type_shape, \
             type_external, passing, direction FROM io_values",
            &[],
        )? {
            let id = r.text(0)?;
            entities.push(
                IoValue {
                    id: IoValueId(uuid(&id)?),
                    owner: SystemId(uuid(&r.text(1)?)?),
                    direction: direction_from(&r.text(9)?)?,
                    name: r.text(2)?,
                    description: r.text(3)?,
                    comment: r.text(5)?,
                    spec: spec(Typed::Io, &id, &r, 6)?,
                    order: to_i32(r.int(4)?)?,
                }
                .into(),
            );
        }
    }

    Project::from_entities(entities)
        .ok_or_else(|| corrupt("the project hierarchy or references are not sound"))
}
