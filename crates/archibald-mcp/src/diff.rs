//! Changements et conflits, champ par champ, dans les termes que l'IA emploie elle-même.

use crate::{
    ops::{
        ClassKindInput, DirectionInput, HttpMethodInput, LinkKindInput, PassingInput,
        SystemKindInput,
    },
    plan::explain_command_error,
    refs::{Kind, kind_label, owner_of, path_of, uuid_of},
    view::{MOST_LISTED, entity_json},
};
use archibald_core::*;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Projets où chercher le nom d'une entité citée, par ordre de préférence : elle peut n'exister
/// que d'un côté.
pub type NameSources<'a> = &'a [&'a Project];

fn project_with<'a>(names: NameSources<'a>, id: EntityId) -> Option<&'a Project> {
    names.iter().copied().find(|p| p.entity(id).is_some())
}

fn path_in(names: NameSources, id: EntityId) -> String {
    project_with(names, id).map_or_else(|| "(unknown)".into(), |p| path_of(p, id))
}

fn field_name(id: EntityId, field: Field) -> &'static str {
    match field {
        Field::Name => "name",
        Field::Description => "description",
        Field::Owner if matches!(id, EntityId::Class(_)) => "system",
        Field::Owner => "parent",
        Field::Position => "position",
        Field::StrictDependencies => "strict_dependencies",
        Field::Kind if matches!(id, EntityId::MetadataField(_)) => "options",
        Field::Kind => "kind",
        Field::Required => "required",
        Field::Scope => "own",
        Field::Order => "order",
        Field::Content => "value",
        Field::From => "from",
        Field::To => "to",
        Field::AttributesExhaustive => "attributes_exhaustive",
        Field::MethodsExhaustive => "methods_exhaustive",
        Field::Type => "type",
        Field::Passing => "passing",
        Field::Comment => "comment",
        Field::Links => "links",
        Field::Target => "reference_target",
        Field::Input => "input",
        Field::Output => "output",
        Field::Schedule => "schedule",
        Field::Recurrence => "recurrence",
        Field::HttpMethod => "http_method",
        Field::Route => "route",
        Field::Destination => "destination",
        Field::Direction => "direction",
        Field::Implements => "implements",
        Field::Linked => "linked",
    }
}

/// Champs d'une entité, hormis ceux qui ne changent jamais.
fn field_values(names: NameSources, entity: &Entity) -> Vec<(Field, Value)> {
    let system = |id: SystemId| json!(path_in(names, EntityId::System(id)));
    let position = |p: Position| json!({ "x": p.x, "y": p.y });
    // Toujours les mêmes champs pour un genre d'entité : avant et après se comparent rang à rang.
    let mut out = match entity {
        Entity::System(e) => vec![
            (Field::Name, json!(e.name)),
            (Field::Kind, json!(SystemKindInput::from(e.kind))),
            (Field::Description, json!(e.description)),
            (Field::Comment, json!(e.comment)),
            (Field::Links, links_json(&e.links)),
            (Field::Owner, e.parent.map_or(Value::Null, system)),
            (Field::StrictDependencies, json!(e.strict_dependencies)),
            (Field::Target, e.target.map_or(Value::Null, system)),
            (Field::Input, json!(e.input)),
            (Field::Output, json!(e.output)),
            (Field::Schedule, json!(e.schedule)),
            (Field::Recurrence, json!(e.recurrence)),
            (
                Field::HttpMethod,
                json!(HttpMethodInput::from(e.http_method)),
            ),
            (Field::Route, json!(e.route)),
            (Field::Destination, json!(e.destination)),
            (Field::Position, position(e.position)),
        ],
        Entity::Class(e) => vec![
            (Field::Name, json!(e.name)),
            (Field::Kind, json!(ClassKindInput::from(e.kind))),
            (Field::Description, json!(e.description)),
            (Field::Comment, json!(e.comment)),
            (Field::Links, links_json(&e.links)),
            (Field::Owner, system(e.system)),
            (
                Field::Implements,
                e.implements.iter().map(|ty| type_json(names, ty)).collect(),
            ),
            (Field::AttributesExhaustive, json!(e.attributes_exhaustive)),
            (Field::MethodsExhaustive, json!(e.methods_exhaustive)),
            (Field::Position, position(e.position)),
        ],
        Entity::MetadataField(e) => {
            let options = match &e.kind {
                MetadataKind::FreeText => Vec::new(),
                MetadataKind::Enumeration(options) => options.iter().map(|o| &o.label).collect(),
            };
            vec![
                (Field::Name, json!(e.name)),
                (Field::Description, json!(e.description)),
                (Field::Kind, json!(options)),
                (Field::Required, json!(e.required)),
                (Field::Scope, json!(e.scope == MetadataScope::Own)),
                (Field::Order, json!(e.order)),
            ]
        }
        Entity::MetadataValue(e) => {
            let content = match &e.content {
                MetadataContent::Text(text) => text.clone(),
                MetadataContent::Option(id) => option_label(names, e.field, *id),
            };
            vec![(Field::Content, json!(content))]
        }
        Entity::Dependency(e) => vec![
            (Field::From, system(e.from)),
            (Field::To, system(e.to)),
            (Field::Description, json!(e.description)),
            (
                Field::Linked,
                e.linked
                    .iter()
                    .map(|id| json!(path_in(names, *id)))
                    .collect(),
            ),
        ],
        Entity::Attribute(Attribute {
            name,
            description,
            comment,
            order,
            ..
        })
        | Entity::Method(Method {
            name,
            description,
            comment,
            order,
            ..
        })
        | Entity::Parameter(Parameter {
            name,
            description,
            comment,
            order,
            ..
        })
        | Entity::IoValue(IoValue {
            name,
            description,
            comment,
            order,
            ..
        }) => vec![
            (Field::Name, json!(name)),
            (Field::Description, json!(description)),
            (Field::Comment, json!(comment)),
            (Field::Order, json!(order)),
        ],
        Entity::ReturnValue(e) => vec![
            (Field::Description, json!(e.description)),
            (Field::Comment, json!(e.comment)),
        ],
    };
    if let Entity::IoValue(value) = entity {
        let direction = DirectionInput::from(value.direction);
        out.push((Field::Direction, json!(direction)));
    }
    if let Some(spec) = entity.type_spec() {
        out.push((Field::Type, type_json(names, &spec.ty)));
        out.push((Field::Passing, json!(PassingInput::from(spec.passing))));
    }
    out
}

fn links_json(links: &[ContextLink]) -> Value {
    let all = links.iter().map(|l| {
        let kind = LinkKindInput::from(l.kind);
        json!({ "target": l.target, "label": l.label, "kind": kind })
    });
    Value::Array(all.collect())
}

/// Récursif : la profondeur d'un type est bornée ([`archibald_core::MAX_TYPE_DEPTH`]).
fn type_json(names: NameSources, ty: &TypeRef) -> Value {
    match ty {
        TypeRef::Unspecified => json!(""),
        TypeRef::External(text) => json!(text),
        TypeRef::Class(id) => json!({ "class": path_in(names, EntityId::Class(*id)) }),
        TypeRef::List(item) => json!({ "list": type_json(names, item) }),
        TypeRef::Map(key, value) => {
            json!({ "map": { "key": type_json(names, key), "value": type_json(names, value) } })
        }
    }
}

fn option_label(names: NameSources, field: MetadataFieldId, option: MetadataOptionId) -> String {
    let label = names
        .iter()
        .find_map(|p| match &p.metadata_field(field)?.kind {
            MetadataKind::Enumeration(all) => {
                all.iter().find(|o| o.id == option).map(|o| o.label.clone())
            }
            MetadataKind::FreeText => None,
        });
    label.unwrap_or_else(|| "(unknown choice)".into())
}

fn element_json(names: NameSources, id: EntityId) -> Value {
    if let Some(project) = project_with(names, id) {
        return entity_json(project, id);
    }
    let mut value = json!({ "kind": kind_label(id), "path": path_in(names, id) });
    if let Some(uuid) = uuid_of(id) {
        value["id"] = uuid.to_string().into();
    }
    value
}

/// Un objet par entité touchée. Les simples déplacements à l'écran sont comptés, pas listés.
pub fn changes_json(names: NameSources, changes: &ChangeSet) -> Value {
    let (mut added, mut modified, mut deleted) = (Vec::new(), Vec::new(), Vec::new());
    let mut moved = 0;
    let created = changes.0.iter().filter(|c| c.before.is_none());
    let created: BTreeSet<_> = created.filter_map(Change::entity_id).collect();
    let is_inside_created = |id| {
        let owner = project_with(names, id).and_then(|p| owner_of(p, id));
        owner.is_some_and(|o| created.contains(&o))
    };
    for change in &changes.0 {
        let Some(id) = change.entity_id() else {
            continue;
        };
        let mut entry = element_json(names, id);
        match (&change.before, &change.after) {
            (Some(before), Some(after)) => {
                let fields = modified_fields(names, before, after);
                if fields.is_empty() {
                    moved += 1;
                } else {
                    entry["fields"] = fields.into();
                    modified.push(entry);
                }
            }
            (None, Some(after)) => {
                let fields = fields_worth_showing(names, after);
                if !fields.is_empty() {
                    entry["fields"] = fields.into();
                }
                // Le chemin suffit à désigner le contenu d'un élément lui-même ajouté.
                if is_inside_created(id)
                    && let Some(entry) = entry.as_object_mut()
                {
                    entry.remove("id");
                }
                added.push(entry);
            }
            _ => deleted.push(entry),
        }
    }
    let mut hidden = 0;
    for list in [&mut added, &mut modified, &mut deleted] {
        hidden += list.len().saturating_sub(MOST_LISTED);
        list.truncate(MOST_LISTED);
    }
    let mut report = json!({
        "added": added, "modified": modified, "deleted": deleted, "moved_on_screen": moved
    });
    if hidden > 0 {
        report["not_shown"] = hidden.into();
    }
    report
}

/// Champs dont la valeur a changé, avant et après, sans la position à l'écran.
fn modified_fields(names: NameSources, before: &Entity, after: &Entity) -> Map<String, Value> {
    let id = after.id();
    let before = field_values(names, before).into_iter();
    before
        .zip(field_values(names, after))
        .filter(|((field, old), (_, new))| old != new && *field != Field::Position)
        .map(|((field, old), (_, new))| {
            let values = json!({ "before": old, "after": new });
            (field_name(id, field).to_owned(), values)
        })
        .collect()
}

/// Champs d'un élément ajouté qui apprennent quelque chose à l'IA.
fn fields_worth_showing(names: NameSources, added: &Entity) -> Map<String, Value> {
    let id = added.id();
    let is_worth_showing = |field: Field, value: &Value| match field {
        // Le chemin dit déjà le nom, le propriétaire et les deux bouts d'un lien.
        Field::Position | Field::Order | Field::Name | Field::Owner | Field::From | Field::To => {
            false
        }
        // Le genre le plus simple va sans dire.
        Field::Kind if matches!(value.as_str(), Some("standard" | "class")) => false,
        _ => !is_default(value),
    };
    field_values(names, added)
        .into_iter()
        .filter(|(field, value)| is_worth_showing(*field, value))
        .map(|(field, value)| (field_name(id, field).to_owned(), value))
        .collect()
}

fn is_default(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(s) => s.is_empty() || s == "unspecified",
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

// --- Conflits ---

/// Désigne l'entité d'un conflit, même sans identifiant propre (valeur, retour).
fn conflict_key(id: EntityId) -> String {
    let kind = kind_label(id).replace(' ', "_");
    match id {
        EntityId::MetadataValue(system, field) => format!("{kind}:{system}:{field}"),
        EntityId::ReturnValue(method) => format!("{kind}:{method}"),
        _ => format!("{kind}:{}", uuid_of(id).unwrap_or_default()),
    }
}

pub fn parse_conflict_key(text: &str) -> Option<EntityId> {
    let mut parts = text.trim().split(':');
    let label = parts.next()?;
    let ids: Vec<Uuid> = parts.map(Uuid::parse_str).collect::<Result<_, _>>().ok()?;
    match (label, &ids[..]) {
        ("return_value", &[id]) => Some(EntityId::ReturnValue(MethodId(id))),
        ("metadata_value", &[system, field]) => Some(EntityId::MetadataValue(
            SystemId(system),
            MetadataFieldId(field),
        )),
        (label, &[id]) => {
            let mut kinds = Kind::ALL.into_iter();
            let kind = kinds.find(|k| k.label().replace(' ', "_") == label)?;
            Some(kind.entity_id(id))
        }
        _ => None,
    }
}

pub fn conflicts_json(names: NameSources, conflicts: &[Conflict]) -> Value {
    conflicts
        .iter()
        .map(|conflict| {
            let id = conflict.entity;
            let side = |entity: &Option<Entity>| -> Value {
                let Some(entity) = entity else {
                    return Value::Null;
                };
                let shown = field_values(names, entity).into_iter();
                let shown = shown.filter(|(field, _)| match &conflict.kind {
                    ConflictKind::BothChanged(disputed) => disputed.contains(field),
                    _ => *field != Field::Position,
                });
                let shown = shown.map(|(field, value)| (field_name(id, field).to_owned(), value));
                Value::Object(shown.collect())
            };
            let problem = match &conflict.kind {
                ConflictKind::BothChanged(_) => {
                    "the same fields were changed differently on both sides".into()
                }
                ConflictKind::DeletedInTarget => {
                    "deleted in the main version, modified in the transaction".into()
                }
                ConflictKind::DeletedInChanges => {
                    "modified in the main version, deleted in the transaction".into()
                }
                // Souvent supprimé d'un côté : son nom se trouve de l'autre.
                ConflictKind::Invalid(CommandError::NotFound(missing)) => format!(
                    "it needs the {} \"{}\", which no longer exists in the main version. Only \
                     \"main\" can be kept.",
                    kind_label(*missing),
                    path_in(names, *missing)
                ),
                ConflictKind::Invalid(error) => {
                    let main = names.first();
                    let reason =
                        main.map_or_else(|| error.to_string(), |p| explain_command_error(p, error));
                    format!("{reason} Only \"main\" can be kept.")
                }
            };
            let mut entry = element_json(names, id);
            entry["conflict"] = conflict_key(id).into();
            entry["problem"] = problem.into();
            entry["base"] = side(&conflict.base);
            entry["main"] = side(&conflict.target);
            entry["transaction"] = side(&conflict.incoming);
            entry
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refs::tests::shop;

    fn class(project: &Project, name: &str) -> Class {
        project.classes().find(|c| c.name == name).unwrap().clone()
    }

    #[test]
    fn every_key_can_be_read_back() {
        let p = shop();
        let mut ids: Vec<_> = p.entities().iter().map(Entity::id).collect();
        ids.push(EntityId::ReturnValue(MethodId::new()));
        ids.push(EntityId::MetadataValue(p.root(), MetadataFieldId::new()));
        for id in ids {
            assert_eq!(parse_conflict_key(&conflict_key(id)), Some(id));
        }
        for odd in ["", "class", "class:x", "what:1", "Invoice"] {
            assert_eq!(parse_conflict_key(odd), None, "{odd}");
        }
    }

    #[test]
    fn changes_show_fields_with_readable_values() {
        let p = shop();
        let before = class(&p, "Invoice");
        let after = Class {
            system: class(&p, "Price").system,
            position: Position::new(5.0, 5.0),
            ..before.clone()
        };
        let moved = Class {
            position: Position::new(1.0, 1.0),
            ..class(&p, "Price")
        };
        let set = ChangeSet(vec![
            Change::updated(before, after),
            Change::updated(class(&p, "Price"), moved),
        ]);
        let json = changes_json(&[&p], &set);
        assert_eq!(
            json["modified"][0]["fields"],
            json!({"system": {"before": "Billing", "after": "Catalog/Common"}})
        );
        assert_eq!(json["moved_on_screen"], 1);
    }

    #[test]
    fn a_huge_change_is_counted_rather_than_listed() {
        let p = shop();
        let new = |i| {
            Change::created(System::new(
                Some(p.root()),
                format!("S{i}"),
                Position::default(),
            ))
        };
        let set = ChangeSet((0..MOST_LISTED + 7).map(new).collect());
        let json = changes_json(&[&p], &set);
        assert_eq!(json["added"].as_array().unwrap().len(), MOST_LISTED);
        assert_eq!(json["not_shown"], 7);
        assert!(
            changes_json(&[&p], &ChangeSet::default())
                .get("not_shown")
                .is_none()
        );
    }

    #[test]
    fn a_conflict_shows_the_disputed_fields_of_both_sides() {
        let p = shop();
        let base = class(&p, "Invoice");
        let named = |name: &str| {
            let name = name.to_owned();
            Some(Entity::from(Class {
                name,
                ..base.clone()
            }))
        };
        let conflict = Conflict {
            entity: EntityId::Class(base.id),
            kind: ConflictKind::BothChanged(vec![Field::Name]),
            base: Some(base.clone().into()),
            target: named("Bill"),
            incoming: named("Receipt"),
        };
        let json = &conflicts_json(&[&p], &[conflict])[0];
        assert_eq!(json["path"], "Billing/Invoice");
        assert_eq!(json["main"], json!({"name": "Bill"}));
        assert_eq!(json["transaction"], json!({"name": "Receipt"}));
    }

    #[test]
    fn new_fields_are_shown_in_the_words_of_the_operations() {
        let before = shop();
        let after = crate::plan::tests::with_kinds();
        let set = ChangeSet(
            after
                .entities()
                .into_iter()
                .filter(|e| before.entity(e.id()).is_none())
                .map(Change::created)
                .collect(),
        );
        let json = changes_json(&[&after], &set);
        let added = json["added"].as_array().unwrap();
        let at = |path: &str| added.iter().find(|e| e["path"] == path).unwrap().clone();
        let endpoint = at("Backend/Get invoice");
        assert_eq!(endpoint["kind"], "HTTP endpoint");
        assert_eq!(endpoint["fields"]["kind"], "http_endpoint");
        assert_eq!(endpoint["fields"]["http_method"], "GET");
        assert_eq!(endpoint["fields"]["route"], "/invoices/{id}");
        assert_eq!(
            at("Catalog/Billing")["fields"]["reference_target"],
            "Billing"
        );
        assert_eq!(at("Backend")["fields"]["links"][1]["kind"], "local_path");
        let output = at("Backend/Get invoice/invoice");
        assert_eq!(output["kind"], "output");
        assert_eq!(output["fields"]["direction"], "output");
        assert_eq!(
            output["fields"]["type"],
            json!({"class": "Billing/Invoice"})
        );
        // Le genre le plus simple va sans dire.
        let plain =
            crate::plan::tests::after(&before, json!([{"op": "create_system", "name": "Plain"}]));
        let id = plain.systems().find(|s| s.name == "Plain").unwrap().clone();
        let json = changes_json(&[&plain], &ChangeSet(vec![Change::created(id.clone())]));
        assert!(json["added"][0].get("fields").is_none(), "{json}");
        let key = conflict_key(EntityId::IoValue(IoValueId::new()));
        assert!(
            matches!(parse_conflict_key(&key), Some(EntityId::IoValue(_))),
            "{key}"
        );
    }
}
