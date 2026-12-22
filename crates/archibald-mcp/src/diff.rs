//! Changements et conflits, champ par champ, dans les termes que l'IA emploie elle-même.

use crate::{
    plan::explain,
    refs::{kind_label, owner_of, path_of, precise_label, uuid_of},
};
use archibald_core::*;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Projets où chercher le nom d'une entité citée, par ordre de préférence : elle peut n'exister
/// que d'un côté.
pub type Names<'a> = &'a [&'a Project];

fn path(names: Names, id: EntityId) -> String {
    let known = names.iter().find(|p| p.get(id).is_some());
    known.map_or_else(|| "(unknown)".into(), |p| path_of(p, id))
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
    }
}

/// Champs d'une entité, hormis ceux qui ne changent jamais.
fn fields(names: Names, entity: &Entity) -> Vec<(Field, Value)> {
    let system = |id: SystemId| json!(path(names, EntityId::System(id)));
    let position = |p: Position| json!({ "x": p.x, "y": p.y });
    // Toujours les mêmes champs pour un genre d'entité : avant et après se comparent rang à rang.
    let mut out = match entity {
        Entity::System(e) => vec![
            (Field::Name, json!(e.name)),
            (Field::Kind, json!(system_kind_input(e.kind))),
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
            (Field::HttpMethod, json!(http_method_input(e.http_method))),
            (Field::Route, json!(e.route)),
            (Field::Destination, json!(e.destination)),
            (Field::Position, position(e.position)),
        ],
        Entity::Class(e) => vec![
            (Field::Name, json!(e.name)),
            (Field::Kind, json!(class_kind_input(e.kind))),
            (Field::Description, json!(e.description)),
            (Field::Comment, json!(e.comment)),
            (Field::Links, links_json(&e.links)),
            (Field::Owner, system(e.system)),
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
        ],
        Entity::Method(e) => vec![
            (Field::Name, json!(e.name)),
            (Field::Description, json!(e.description)),
            (Field::Comment, json!(e.comment)),
            (Field::Order, json!(e.order)),
        ],
        Entity::Attribute(Attribute {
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
        }) => vec![
            (Field::Name, json!(name)),
            (Field::Description, json!(description)),
            (Field::Comment, json!(comment)),
            (Field::Order, json!(order)),
        ],
        Entity::IoValue(e) => vec![
            (Field::Name, json!(e.name)),
            (Field::Direction, json!(direction_input(e.direction))),
            (Field::Description, json!(e.description)),
            (Field::Comment, json!(e.comment)),
            (Field::Order, json!(e.order)),
        ],
        Entity::ReturnValue(e) => vec![
            (Field::Description, json!(e.description)),
            (Field::Comment, json!(e.comment)),
        ],
    };
    if let Some(spec) = entity.type_spec() {
        let ty = type_json(names, &spec.ty);
        let passing = match spec.passing {
            Passing::Unspecified => "unspecified",
            Passing::Copy => "copy",
            Passing::Reference => "reference",
        };
        out.extend([(Field::Type, ty), (Field::Passing, json!(passing))]);
    }
    out
}

/// Les valeurs que l'IA écrit elle-même dans `commit_changes`.
fn system_kind_input(kind: SystemKind) -> &'static str {
    match kind {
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
    }
}

fn class_kind_input(kind: ClassKind) -> &'static str {
    match kind {
        ClassKind::Class => "class",
        ClassKind::Struct => "struct",
        ClassKind::Enumeration => "enumeration",
    }
}

fn http_method_input(method: HttpMethod) -> &'static str {
    match method {
        HttpMethod::Unspecified => "unspecified",
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
        HttpMethod::Put => "PUT",
        HttpMethod::Patch => "PATCH",
        HttpMethod::Delete => "DELETE",
        HttpMethod::Head => "HEAD",
        HttpMethod::Options => "OPTIONS",
    }
}

fn direction_input(direction: IoDirection) -> &'static str {
    match direction {
        IoDirection::Input => "input",
        IoDirection::Output => "output",
    }
}

fn links_json(links: &[ContextLink]) -> Value {
    let all = links.iter().map(|l| {
        let kind = match l.kind {
            LinkKind::Url => "url",
            LinkKind::LocalPath => "local_path",
        };
        json!({ "target": l.target, "label": l.label, "kind": kind })
    });
    Value::Array(all.collect())
}

/// Récursif : la profondeur d'un type est bornée ([`archibald_core::MAX_TYPE_DEPTH`]).
fn type_json(names: Names, ty: &TypeRef) -> Value {
    match ty {
        TypeRef::Unspecified => json!(""),
        TypeRef::External(text) => json!(text),
        TypeRef::Class(id) => json!({ "class": path(names, EntityId::Class(*id)) }),
        TypeRef::List(item) => json!({ "list": type_json(names, item) }),
        TypeRef::Map(key, value) => {
            json!({ "map": { "key": type_json(names, key), "value": type_json(names, value) } })
        }
    }
}

fn option_label(names: Names, field: MetadataFieldId, option: MetadataOptionId) -> String {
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

fn element(names: Names, id: EntityId) -> Value {
    let known = names.iter().find(|p| p.get(id).is_some());
    let kind = known.map_or(kind_label(id), |p| precise_label(p, id));
    let mut value = json!({ "kind": kind, "path": path(names, id) });
    if let Some(uuid) = uuid_of(id) {
        value["id"] = uuid.to_string().into();
    }
    value
}

/// Un objet par entité touchée. Les simples déplacements à l'écran sont comptés, pas listés.
pub fn changes(names: Names, changes: &ChangeSet) -> Value {
    let mut lists: [Vec<Value>; 3] = Default::default();
    let mut moved = 0;
    let added = changes.0.iter().filter(|c| c.before.is_none());
    let added: BTreeSet<_> = added.filter_map(Change::entity_id).collect();
    let inside_added = |id| {
        let known = names.iter().find(|p| p.get(id).is_some());
        let owner = known.and_then(|p| owner_of(p, id));
        owner.is_some_and(|o| added.contains(&o))
    };
    for change in &changes.0 {
        let Some(id) = change.entity_id() else {
            continue;
        };
        let mut entry = element(names, id);
        match (&change.before, &change.after) {
            (Some(before), Some(after)) => {
                let before = fields(names, before);
                let after = fields(names, after);
                let mut modified = Map::new();
                for ((field, old), (_, new)) in before.into_iter().zip(after) {
                    if old != new && field != Field::Position {
                        let values = json!({ "before": old, "after": new });
                        modified.insert(field_name(id, field).into(), values);
                    }
                }
                if modified.is_empty() {
                    moved += 1;
                } else {
                    entry["fields"] = modified.into();
                    lists[1].push(entry);
                }
            }
            (None, Some(after)) => {
                let shown = fields(names, after).into_iter();
                let shown = shown.filter(|(f, v)| {
                    // Le genre le plus simple va sans dire.
                    let plain =
                        *f == Field::Kind && matches!(v.as_str(), Some("standard" | "class"));
                    // Le chemin dit déjà le nom, le propriétaire et les deux bouts d'un lien.
                    !plain
                        && !matches!(
                            f,
                            Field::Position
                                | Field::Order
                                | Field::Name
                                | Field::Owner
                                | Field::From
                                | Field::To
                        )
                        && !is_default(v)
                });
                let shown: Map<_, _> = shown
                    .map(|(f, v)| (field_name(id, f).to_owned(), v))
                    .collect();
                if !shown.is_empty() {
                    entry["fields"] = shown.into();
                }
                // Le chemin suffit à désigner le contenu d'un élément lui-même ajouté.
                if inside_added(id)
                    && let Some(entry) = entry.as_object_mut()
                {
                    entry.remove("id");
                }
                lists[0].push(entry);
            }
            _ => lists[2].push(entry),
        }
    }
    let [added, modified, deleted] = lists;
    json!({ "added": added, "modified": modified, "deleted": deleted, "moved_on_screen": moved })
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
fn key(id: EntityId) -> String {
    let kind = kind_label(id).replace(' ', "_");
    match id {
        EntityId::MetadataValue(system, field) => format!("{kind}:{system}:{field}"),
        EntityId::ReturnValue(method) => format!("{kind}:{method}"),
        _ => format!("{kind}:{}", uuid_of(id).unwrap_or_default()),
    }
}

pub fn parse_key(text: &str) -> Option<EntityId> {
    let mut parts = text.trim().split(':');
    let kind = parts.next()?;
    let ids: Vec<Uuid> = parts.map(Uuid::parse_str).collect::<Result<_, _>>().ok()?;
    Some(match (kind, &ids[..]) {
        ("system", &[id]) => EntityId::System(SystemId(id)),
        ("class", &[id]) => EntityId::Class(ClassId(id)),
        ("attribute", &[id]) => EntityId::Attribute(AttributeId(id)),
        ("method", &[id]) => EntityId::Method(MethodId(id)),
        ("parameter", &[id]) => EntityId::Parameter(ParameterId(id)),
        ("metadata_field", &[id]) => EntityId::MetadataField(MetadataFieldId(id)),
        ("dependency", &[id]) => EntityId::Dependency(DependencyId(id)),
        ("io_value", &[id]) => EntityId::IoValue(IoValueId(id)),
        ("return_value", &[id]) => EntityId::ReturnValue(MethodId(id)),
        ("metadata_value", &[system, field]) => {
            EntityId::MetadataValue(SystemId(system), MetadataFieldId(field))
        }
        _ => return None,
    })
}

pub fn conflicts(names: Names, conflicts: &[Conflict]) -> Value {
    conflicts
        .iter()
        .map(|conflict| {
            let id = conflict.entity;
            let side = |entity: &Option<Entity>| -> Map<String, Value> {
                let all = entity.as_ref().map(|e| fields(names, e));
                all.into_iter()
                    .flatten()
                    .filter(|(field, _)| match &conflict.kind {
                        ConflictKind::BothChanged(disputed) => disputed.contains(field),
                        _ => *field != Field::Position,
                    })
                    .map(|(field, value)| (field_name(id, field).to_owned(), value))
                    .collect()
            };
            let present = |entity: &Option<Entity>| match entity {
                Some(_) => Value::Object(side(entity)),
                None => Value::Null,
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
                    path(names, *missing)
                ),
                ConflictKind::Invalid(error) => {
                    let main = names.first();
                    let reason = main.map_or_else(|| error.to_string(), |p| explain(p, error));
                    format!("{reason} Only \"main\" can be kept.")
                }
            };
            let mut entry = element(names, id);
            entry["conflict"] = key(id).into();
            entry["problem"] = problem.into();
            entry["base"] = present(&conflict.base);
            entry["main"] = present(&conflict.target);
            entry["transaction"] = present(&conflict.incoming);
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
            assert_eq!(parse_key(&key(id)), Some(id));
        }
        for odd in ["", "class", "class:x", "what:1", "Invoice"] {
            assert_eq!(parse_key(odd), None, "{odd}");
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
        let json = changes(&[&p], &set);
        assert_eq!(
            json["modified"][0]["fields"],
            json!({"system": {"before": "Billing", "after": "Catalog/Common"}})
        );
        assert_eq!(json["moved_on_screen"], 1);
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
        let json = &conflicts(&[&p], &[conflict])[0];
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
                .filter(|e| before.get(e.id()).is_none())
                .map(Change::created)
                .collect(),
        );
        let json = changes(&[&after], &set);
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
        let json = changes(&[&plain], &ChangeSet(vec![Change::created(id.clone())]));
        assert!(json["added"][0].get("fields").is_none(), "{json}");
        let key = key(EntityId::IoValue(IoValueId::new()));
        assert!(
            matches!(parse_key(&key), Some(EntityId::IoValue(_))),
            "{key}"
        );
    }
}
