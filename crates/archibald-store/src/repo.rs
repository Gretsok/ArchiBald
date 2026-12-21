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

fn type_cols(spec: &TypeSpec) -> [(&'static str, Value); 2] {
    let external = match &spec.ty {
        TypeRef::External(s) => Value::Text(s.clone()),
        _ => Value::Null,
    };
    [
        ("type_external", external),
        ("passing", passing_text(spec.passing).into()),
    ]
}

fn target(spec: &TypeSpec) -> Option<ClassId> {
    match spec.ty {
        TypeRef::Class(id) => Some(id),
        _ => None,
    }
}

/// `None` : entité que ce schéma ne stocke pas encore (entrées et sorties, migration à venir).
fn record(entity: &Entity) -> Option<Record> {
    Some(match entity {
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
            ],
        },
        Entity::Attribute(a) => {
            let mut cols: Vec<(&'static str, Value)> = vec![
                ("class_id", text(a.class)),
                ("name", a.name.as_str().into()),
                ("description", a.description.as_str().into()),
                ("sort_order", a.order.into()),
            ];
            cols.extend(type_cols(&a.spec));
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
                ("sort_order", m.order.into()),
            ],
        },
        Entity::Parameter(p) => {
            let mut cols: Vec<(&'static str, Value)> = vec![
                ("method_id", text(p.method)),
                ("name", p.name.as_str().into()),
                ("description", p.description.as_str().into()),
                ("sort_order", p.order.into()),
            ];
            cols.extend(type_cols(&p.spec));
            Record {
                table: "parameters",
                keys: vec![("id", text(p.id))],
                cols,
            }
        }
        Entity::ReturnValue(r) => {
            let mut cols: Vec<(&'static str, Value)> =
                vec![("description", r.description.as_str().into())];
            cols.extend(type_cols(&r.spec));
            Record {
                table: "return_values",
                keys: vec![("method_id", text(r.method))],
                cols,
            }
        }
        Entity::IoValue(_) => return None,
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
        EntityId::IoValue(_) => return Ok(()),
    };
    let cond: Vec<String> = keys.iter().map(|(n, _)| format!("{n} = ?")).collect();
    let params: Vec<Value> = keys.into_iter().map(|(_, v)| v).collect();
    conn.execute(
        &format!("DELETE FROM {table} WHERE {}", cond.join(" AND ")),
        &params,
    )?;
    Ok(())
}

/// Remplace la dépendance de type (attribut, paramètre ou retour → classe) de `owner`.
fn set_type_ref(
    conn: &mut Conn,
    column: &str,
    owner: Value,
    target: Option<ClassId>,
) -> Result<()> {
    conn.execute(
        &format!("DELETE FROM type_references WHERE {column} = ?"),
        std::slice::from_ref(&owner),
    )?;
    if let Some(class) = target {
        conn.execute(
            &format!("INSERT INTO type_references ({column}, target_class_id) VALUES (?, ?)"),
            &[owner, text(class)],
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

fn write(conn: &mut Conn, entity: &Entity, update: bool) -> Result<()> {
    let Some(rec) = record(entity) else {
        return Ok(());
    };
    if update {
        update_row(conn, &rec)?;
    } else {
        upsert(conn, &rec)?;
    }
    match entity {
        Entity::MetadataField(f) => sync_options(conn, f)?,
        Entity::Attribute(a) => set_type_ref(conn, "attribute_id", text(a.id), target(&a.spec))?,
        Entity::Parameter(p) => set_type_ref(conn, "parameter_id", text(p.id), target(&p.spec))?,
        Entity::ReturnValue(r) => {
            set_type_ref(conn, "return_method_id", text(r.method), target(&r.spec))?;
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

// --- Lecture ---

pub(crate) fn read_project(conn: &mut Conn) -> Result<Project> {
    let mut entities: Vec<Entity> = Vec::new();

    for r in conn.query(
        "SELECT id, parent_id, name, description, strict_dependencies, pos_x, pos_y FROM systems",
        &[],
    )? {
        entities.push(
            System {
                id: SystemId(uuid(&r.text(0)?)?),
                parent: r.opt_text(1)?.map(|s| uuid(&s).map(SystemId)).transpose()?,
                name: r.text(2)?,
                description: r.text(3)?,
                strict_dependencies: r.flag(4)?,
                position: Position::new(to_f32(r.real(5)?), to_f32(r.real(6)?)).sanitized(),
                ..System::new(None, "", Position::default())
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
    // Une base ouverte en lecture seule n'est pas migrée : avant V3, tout se transmettait.
    let fields = match schema::read_version(conn)? >= schema::WITH_SCOPE {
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

    for r in conn.query(
        "SELECT id, system_id, name, description, attributes_exhaustive, methods_exhaustive, \
         pos_x, pos_y FROM classes",
        &[],
    )? {
        entities.push(
            Class {
                id: ClassId(uuid(&r.text(0)?)?),
                system: SystemId(uuid(&r.text(1)?)?),
                name: r.text(2)?,
                description: r.text(3)?,
                attributes_exhaustive: r.flag(4)?,
                methods_exhaustive: r.flag(5)?,
                position: Position::new(to_f32(r.real(6)?), to_f32(r.real(7)?)).sanitized(),
                kind: ClassKind::Class,
                comment: String::new(),
                links: Vec::new(),
            }
            .into(),
        );
    }

    // Dépendances de type : propriétaire (attribut, paramètre ou retour) → classe visée.
    let mut targets: HashMap<(u8, String), ClassId> = HashMap::new();
    for r in conn.query(
        "SELECT attribute_id, parameter_id, return_method_id, target_class_id FROM type_references",
        &[],
    )? {
        let class = ClassId(uuid(&r.text(3)?)?);
        for (kind, col) in [(0u8, 0usize), (1, 1), (2, 2)] {
            if let Some(owner) = r.opt_text(col)? {
                targets.insert((kind, owner), class);
            }
        }
    }
    let spec = |kind: u8, id: &str, external: Option<String>, passing: &str| -> Result<TypeSpec> {
        let ty = match (targets.get(&(kind, id.to_owned())), external) {
            (Some(class), _) => TypeRef::Class(*class),
            (None, Some(s)) => TypeRef::External(s),
            (None, None) => TypeRef::Unspecified,
        };
        Ok(TypeSpec {
            ty,
            passing: passing_from(passing)?,
        })
    };

    for r in conn.query(
        "SELECT id, class_id, name, description, type_external, passing, sort_order FROM attributes",
        &[],
    )? {
        let id = r.text(0)?;
        entities.push(
            Attribute {
                id: AttributeId(uuid(&id)?),
                class: ClassId(uuid(&r.text(1)?)?),
                name: r.text(2)?,
                description: r.text(3)?,
                comment: String::new(),
                spec: spec(0, &id, r.opt_text(4)?, &r.text(5)?)?,
                order: to_i32(r.int(6)?)?,
            }
            .into(),
        );
    }

    for r in conn.query(
        "SELECT id, class_id, name, description, sort_order FROM methods",
        &[],
    )? {
        entities.push(
            Method {
                id: MethodId(uuid(&r.text(0)?)?),
                class: ClassId(uuid(&r.text(1)?)?),
                name: r.text(2)?,
                description: r.text(3)?,
                comment: String::new(),
                order: to_i32(r.int(4)?)?,
            }
            .into(),
        );
    }

    for r in conn.query(
        "SELECT id, method_id, name, description, type_external, passing, sort_order FROM parameters",
        &[],
    )? {
        let id = r.text(0)?;
        entities.push(
            Parameter {
                id: ParameterId(uuid(&id)?),
                method: MethodId(uuid(&r.text(1)?)?),
                name: r.text(2)?,
                description: r.text(3)?,
                comment: String::new(),
                spec: spec(1, &id, r.opt_text(4)?, &r.text(5)?)?,
                order: to_i32(r.int(6)?)?,
            }
            .into(),
        );
    }

    for r in conn.query(
        "SELECT method_id, description, type_external, passing FROM return_values",
        &[],
    )? {
        let id = r.text(0)?;
        entities.push(
            ReturnValue {
                method: MethodId(uuid(&id)?),
                description: r.text(1)?,
                comment: String::new(),
                spec: spec(2, &id, r.opt_text(2)?, &r.text(3)?)?,
            }
            .into(),
        );
    }

    Project::from_entities(entities)
        .ok_or_else(|| corrupt("the project hierarchy or references are not sound"))
}
