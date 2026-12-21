//! Ce que l'IA lit du projet, hors specs : arborescence, recherche, différences, diagnostics.

use crate::{
    refs::{describe_entity, kind_label, path_of, system_of, uuid_of},
    text::{SHORT, fold, one_line},
};
use archibald_core::*;
use archibald_i18n::Lang;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt::Write};

/// L'arborescence sert à se repérer, pas à tout lire.
fn summary(text: &str) -> String {
    one_line(text, SHORT)
}

fn with_summary(text: &str) -> String {
    match summary(text) {
        s if s.is_empty() => s,
        s => format!(" — {s}"),
    }
}

pub fn shown(name: &str) -> String {
    match summary(name) {
        s if s.is_empty() => "(unnamed)".into(),
        s => s,
    }
}

/// Arborescence de `scope` ; `depth` limite les niveaux de systèmes ouverts sous lui.
pub fn overview(project: &Project, scope: SystemId, depth: Option<usize>) -> String {
    let mut out = format!(
        "Project \"{}\". Each line: name [kind id] — description.\n\n",
        shown(project.name())
    );
    let depth = depth.unwrap_or(usize::MAX);
    let mut visible = BTreeSet::new();
    // Une pile plutôt qu'une récursion : rien ne borne la profondeur d'une base ancienne.
    let mut waiting = vec![(scope, 0)];
    while let Some((id, level)) = waiting.pop() {
        visible.insert(id);
        write_system(&mut out, project, id, level, depth);
        if level < depth {
            let children: Vec<_> = project.child_systems(id).map(|s| s.id).collect();
            waiting.extend(children.into_iter().rev().map(|s| (s, level + 1)));
        }
    }
    out += "\nDependencies (from -> to):\n";
    let (mut any, mut hidden) = (false, 0);
    for d in project.dependencies() {
        let inside = |s| project.is_ancestor_or_self(scope, s);
        if visible.contains(&d.from) || visible.contains(&d.to) {
            any = true;
            let path = path_of(project, EntityId::Dependency(d.id));
            let _ = writeln!(
                out,
                "- {path} [dependency {}]{}",
                d.id,
                with_summary(&d.description)
            );
        } else if inside(d.from) || inside(d.to) {
            hidden += 1;
        }
    }
    if hidden > 0 {
        let _ = writeln!(out, "… {hidden} dependencies between systems not shown");
    } else if !any {
        out += "- none\n";
    }
    out
}

fn write_system(out: &mut String, project: &Project, id: SystemId, level: usize, depth: usize) {
    let Some(system) = project.system(id) else {
        return;
    };
    let indent = "  ".repeat(level);
    let strict = if system.strict_dependencies {
        " (strict dependencies)"
    } else {
        ""
    };
    let _ = writeln!(
        out,
        "{indent}- {} [system {id}]{strict}{}",
        shown(&system.name),
        with_summary(&system.description)
    );
    let classes: Vec<_> = project.classes_of(id).collect();
    if level >= depth {
        let children = project.child_systems(id).count();
        if !classes.is_empty() || children > 0 {
            let _ = writeln!(
                out,
                "{indent}  … {children} systems and {} classes not shown",
                classes.len()
            );
        }
        return;
    }
    let own = project.own_fields(id).into_iter().map(|f| (f, ", own"));
    let passed = project.fields_defined_by(id).into_iter();
    for (f, scope) in own.chain(passed.map(|f| (f, ""))) {
        let kind = match &f.kind {
            MetadataKind::FreeText => "text".into(),
            MetadataKind::Enumeration(options) => {
                let labels: Vec<_> = options.iter().map(|o| shown(&o.label)).collect();
                labels.join(" | ")
            }
        };
        let required = if f.required { ", required" } else { "" };
        let _ = writeln!(
            out,
            "{indent}  * {} [metadata field {}] ({kind}{required}{scope}){}",
            shown(&f.name),
            f.id,
            with_summary(&f.description)
        );
    }
    for c in classes {
        let _ = writeln!(
            out,
            "{indent}  - {} [class {}] ({} attributes, {} methods){}",
            shown(&c.name),
            c.id,
            project.attributes_of(c.id).len(),
            project.methods_of(c.id).len(),
            with_summary(&c.description)
        );
    }
}

/// « genre "chemin" », là où l'identifiant ne servirait à rien.
pub fn named(project: &Project, id: EntityId) -> String {
    format!("{} \"{}\"", kind_label(id), path_of(project, id))
}

pub fn entity_json(project: &Project, id: EntityId) -> Value {
    let mut value = json!({ "kind": kind_label(id), "path": path_of(project, id) });
    if let Some(uuid) = uuid_of(id) {
        value["id"] = uuid.to_string().into();
    }
    value
}

fn texts(entity: &Entity) -> Option<(&str, &str)> {
    Some(match entity {
        Entity::System(e) => (&e.name, &e.description),
        Entity::Class(e) => (&e.name, &e.description),
        Entity::Attribute(e) => (&e.name, &e.description),
        Entity::Method(e) => (&e.name, &e.description),
        Entity::Parameter(e) => (&e.name, &e.description),
        Entity::IoValue(e) => (&e.name, &e.description),
        Entity::MetadataField(e) => (&e.name, &e.description),
        Entity::Dependency(e) => ("", &e.description),
        Entity::ReturnValue(e) => ("", &e.description),
        Entity::MetadataValue(e) => match &e.content {
            MetadataContent::Text(t) => ("", t),
            MetadataContent::Option(_) => return None,
        },
    })
}

/// Entités dont le nom ou la description contient tous les mots, les noms d'abord.
pub fn search(project: &Project, query: &str, limit: usize) -> Value {
    let words: Vec<_> = query.split_whitespace().map(fold).collect();
    let mut hits = Vec::new();
    for entity in project.entities() {
        let Some((name, description)) = texts(&entity) else {
            continue;
        };
        let name = fold(name);
        let all = format!("{name} {}", fold(description));
        if !words.is_empty() && words.iter().all(|w| all.contains(w)) {
            let rank = if name == fold(query.trim()) {
                0
            } else if words.iter().all(|w| name.contains(w)) {
                1
            } else {
                2
            };
            hits.push((rank, entity.id(), summary(description)));
        }
    }
    hits.sort_by_key(|h| h.0);
    let total = hits.len();
    let results: Vec<_> = hits
        .into_iter()
        .take(limit)
        .map(|(_, id, description)| {
            let mut value = entity_json(project, id);
            value["description"] = description.into();
            value
        })
        .collect();
    json!({ "total": total, "results": results })
}

pub fn diagnostic_json(project: &Project, diagnostic: &Diagnostic, lang: Lang) -> Value {
    json!({
        "severity": match diagnostic.severity {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        },
        "message": one_line(&archibald_export::describe(project, diagnostic, lang), 300),
        "target": entity_json(project, diagnostic.target),
    })
}

pub fn diagnostics(project: &Project, scope: SystemId, lang: Lang) -> Value {
    let inside = |d: &Diagnostic| {
        system_of(project, d.target).is_some_and(|s| project.is_ancestor_or_self(scope, s))
    };
    let all = diagnose(project);
    let found: Vec<_> = all
        .iter()
        .filter(|d| inside(d))
        .map(|d| diagnostic_json(project, d, lang))
        .collect();
    json!({ "count": found.len(), "diagnostics": found })
}

/// La position n'intéresse pas l'IA : déplacer un nœud à l'écran n'est pas un changement de specs.
fn without_position(entity: Entity) -> Entity {
    match entity {
        Entity::System(mut e) => {
            e.position = Position::default();
            e.into()
        }
        Entity::Class(mut e) => {
            e.position = Position::default();
            e.into()
        }
        e => e,
    }
}

fn specs(project: &Project, id: EntityId) -> Option<Entity> {
    project.get(id).map(without_position)
}

/// Changements entre deux états, en phrases courtes.
pub fn changes(before: &Project, after: &Project) -> Vec<String> {
    let mut out = Vec::new();
    for entity in after.entities() {
        let id = entity.id();
        let verb = match specs(before, id) {
            None => "added",
            Some(old) if old != without_position(entity) => "modified",
            Some(_) => continue,
        };
        out.push(format!("{verb} {}", describe_entity(after, id)));
    }
    for id in before.entities().iter().map(Entity::id) {
        if after.get(id).is_none() {
            out.push(format!("deleted {}", describe_entity(before, id)));
        }
    }
    out
}

/// Ce qui contient un membre, une valeur ou un retour.
fn holder(entity: &Entity) -> Option<EntityId> {
    Some(match entity {
        Entity::Attribute(e) => EntityId::Class(e.class),
        Entity::Method(e) => EntityId::Class(e.class),
        Entity::Parameter(e) => EntityId::Method(e.method),
        Entity::ReturnValue(e) => EntityId::Method(e.method),
        Entity::MetadataValue(e) => EntityId::System(e.system),
        _ => return None,
    })
}

/// Une phrase par entité touchée par un commit. Elle peut avoir disparu depuis : le commit suffit
/// alors à la nommer. Le contenu créé ou supprimé avec sa classe ou son système va sans dire.
pub fn change_lines(changes: &ChangeSet, names: &[&Project]) -> Vec<String> {
    let whole = changes
        .0
        .iter()
        .filter(|c| c.before.is_none() || c.after.is_none());
    let whole: BTreeSet<_> = whole.filter_map(Change::entity_id).collect();
    let mut out = Vec::new();
    for change in &changes.0 {
        let (Some(entity), Some(id)) = (
            change.after.as_ref().or(change.before.as_ref()),
            change.entity_id(),
        ) else {
            continue;
        };
        if whole.contains(&id) && holder(entity).is_some_and(|h| whole.contains(&h)) {
            continue;
        }
        let verb = match (&change.before, &change.after) {
            (None, _) => "added",
            (_, None) => "deleted",
            (Some(a), Some(b)) if without_position(a.clone()) == without_position(b.clone()) => {
                "moved on screen"
            }
            _ => "modified",
        };
        let known = names.iter().find(|p| p.get(id).is_some());
        let what = match known {
            Some(project) => named(project, id),
            None => {
                let name = texts(entity).map_or("", |t| t.0);
                format!("{} \"{}\"", kind_label(id), summary(name))
            }
        };
        out.push(format!("{verb} {what}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refs::tests::shop;

    fn renamed(project: &Project, name: &str, edit: impl Fn(&mut Class)) -> Project {
        let mut entities = project.entities();
        for e in &mut entities {
            if let Entity::Class(c) = e
                && c.name == name
            {
                edit(c);
            }
        }
        Project::from_entities(entities).unwrap()
    }

    #[test]
    fn overview_lists_everything_once_and_respects_depth() {
        let p = shop();
        let text = overview(&p, p.root(), None);
        assert!(text.contains("\"Shop\""));
        for name in ["- Invoice [class", "- Price [class", "* Layer [metadata"] {
            assert_eq!(text.matches(name).count(), 1, "{name}\n{text}");
        }
        assert!(text.contains("Billing -> Catalog") && text.contains("Domain | Infra"));
        let short = overview(&p, p.root(), Some(1));
        assert!(!short.contains("Price"), "{short}");
        assert!(
            short.contains("1 systems and 1 classes not shown"),
            "{short}"
        );
    }

    #[test]
    fn a_shallow_overview_only_shows_the_dependencies_it_can_situate() {
        let p = shop();
        let text = overview(&p, p.root(), Some(0));
        assert!(!text.contains("Billing -> Catalog"), "{text}");
        assert!(
            text.contains("1 dependencies between systems not shown"),
            "{text}"
        );
        assert!(overview(&p, p.root(), Some(1)).contains("Billing -> Catalog"));
    }

    #[test]
    fn search_ignores_accents() {
        let p = renamed(&shop(), "Invoice", |c| c.name = "Équipe Œuvre".into());
        for query in ["equipe", "ÉQUIPE", "oeuvre"] {
            assert_eq!(search(&p, query, 10)["total"], 1, "{query}");
        }
    }

    #[test]
    fn search_ranks_names_first() {
        let p = shop();
        let found = search(&p, "invoice", 10);
        assert_eq!(found["results"][0]["path"], "Billing/Invoice");
        assert_eq!(search(&p, "PRICE", 10)["total"], 2);
        assert_eq!(
            search(&p, "PRICE", 1)["results"].as_array().unwrap().len(),
            1
        );
        assert_eq!(search(&p, "  ", 10)["total"], 0);
    }

    #[test]
    fn changes_ignore_positions() {
        let p = shop();
        let moved = renamed(&p, "Invoice", |c| c.position = Position::new(9.0, 9.0));
        assert!(changes(&p, &moved).is_empty());
        let edited = renamed(&p, "Invoice", |c| c.name = "Bill".into());
        let all = changes(&p, &edited);
        assert!(all.len() == 1 && all[0].starts_with("modified class \"Billing/Bill\""));
    }
}
