//! Ce que l'IA lit du projet, hors specs : arborescence, recherche, différences, diagnostics.

use crate::{
    refs::{
        class_kind_label, describe_entity, kind_label, path_of, precise_label, system_kind_label,
        system_of, uuid_of,
    },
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

/// Ce qui distingue un nœud de son genre, sur sa ligne : cible, déclenchement, route,
/// destination, entrées.
fn particulars(project: &Project, system: &System) -> String {
    let mut parts = Vec::new();
    match system.kind {
        SystemKind::Reference => {
            let target = system.target.map(|t| {
                let kind = precise_label(project, EntityId::System(t));
                format!(
                    "to {kind} \"{}\" ({t})",
                    path_of(project, EntityId::System(t))
                )
            });
            parts.push(target.unwrap_or_else(|| "without target".into()));
        }
        SystemKind::Task => {
            for (label, text) in [
                ("starts", &system.schedule),
                ("repeats", &system.recurrence),
            ] {
                if !text.trim().is_empty() {
                    parts.push(format!("{label}: {}", summary(text)));
                }
            }
        }
        SystemKind::HttpEndpoint | SystemKind::HttpCall => {
            let method = match system.http_method {
                HttpMethod::Unspecified => "",
                HttpMethod::Get => "GET ",
                HttpMethod::Post => "POST ",
                HttpMethod::Put => "PUT ",
                HttpMethod::Patch => "PATCH ",
                HttpMethod::Delete => "DELETE ",
                HttpMethod::Head => "HEAD ",
                HttpMethod::Options => "OPTIONS ",
            };
            let route = summary(&system.route);
            let route = match (route.is_empty(), system.kind) {
                (true, SystemKind::HttpCall) => "no address",
                (true, _) => "no route",
                _ => &route,
            };
            parts.push(format!("{method}{route}"));
        }
        kind if kind.has_destination() => {
            let destination = summary(&system.destination);
            parts.push(match destination.is_empty() {
                true => "no destination".into(),
                false => format!("destination: {destination}"),
            });
        }
        _ => {}
    }
    if system.kind.has_io() {
        let count = |d| project.io_values(system.id, d).len();
        let (inputs, outputs) = (count(IoDirection::Input), count(IoDirection::Output));
        if inputs + outputs > 0 {
            parts.push(match system.kind.accepts_io(IoDirection::Output) {
                true => format!("{inputs} inputs, {outputs} outputs"),
                false => format!("{inputs} inputs"),
            });
        }
    }
    if system.strict_dependencies {
        parts.push("strict dependencies".into());
    }
    let references = project.references_to(system.id).len();
    if references > 0 {
        parts.push(format!("referenced {references} times"));
    }
    match parts.is_empty() {
        true => String::new(),
        false => format!(" ({})", parts.join("; ")),
    }
}

fn write_system(out: &mut String, project: &Project, id: SystemId, level: usize, depth: usize) {
    let Some(system) = project.system(id) else {
        return;
    };
    let indent = "  ".repeat(level);
    let _ = writeln!(
        out,
        "{indent}- {} [{} {id}]{}{}",
        shown(&system.name),
        system_kind_label(system.kind),
        particulars(project, system),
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
        let attributes = project.attributes_of(c.id).len();
        let methods = project.methods_of(c.id).len();
        let content = match c.kind {
            ClassKind::Enumeration if methods == 0 => format!("{attributes} variants"),
            ClassKind::Enumeration => format!("{attributes} variants, {methods} methods"),
            _ => format!("{attributes} attributes, {methods} methods"),
        };
        let _ = writeln!(
            out,
            "{indent}  - {} [{} {}] ({content}){}",
            shown(&c.name),
            class_kind_label(c.kind),
            c.id,
            with_summary(&c.description)
        );
    }
}

/// « genre "chemin" », là où l'identifiant ne servirait à rien.
pub fn named(project: &Project, id: EntityId) -> String {
    format!(
        "{} \"{}\"",
        precise_label(project, id),
        path_of(project, id)
    )
}

pub fn entity_json(project: &Project, id: EntityId) -> Value {
    let kind = precise_label(project, id);
    let mut value = json!({ "kind": kind, "path": path_of(project, id) });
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

/// Textes où l'on cherche aussi, sans qu'ils fassent un nom : commentaire, route, destination.
fn more_texts(entity: &Entity) -> String {
    match entity {
        Entity::System(e) => format!("{} {} {}", e.comment, e.route, e.destination),
        Entity::Class(e) => e.comment.clone(),
        Entity::Attribute(e) => e.comment.clone(),
        Entity::Method(e) => e.comment.clone(),
        Entity::Parameter(e) => e.comment.clone(),
        Entity::IoValue(e) => e.comment.clone(),
        Entity::ReturnValue(e) => e.comment.clone(),
        _ => String::new(),
    }
}

/// Entités dont le nom, la description, le commentaire, la route ou la destination contient tous
/// les mots, les noms d'abord.
pub fn search(project: &Project, query: &str, limit: usize) -> Value {
    let words: Vec<_> = query.split_whitespace().map(fold).collect();
    let mut hits = Vec::new();
    for entity in project.entities() {
        let Some((name, description)) = texts(&entity) else {
            continue;
        };
        let name = fold(name);
        let all = format!(
            "{name} {} {}",
            fold(description),
            fold(&more_texts(&entity))
        );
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
        Entity::IoValue(e) => EntityId::System(e.owner),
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

pub fn entry_points(project: &Project, scope: SystemId) -> String {
    let title = "Entry points (tasks and HTTP endpoints)";
    points(project, scope, title, project.entry_points())
}

pub fn exit_points(project: &Project, scope: SystemId) -> String {
    let title = "Exit points (HTTP calls, files, messages and notifications)";
    points(project, scope, title, project.exit_points())
}

/// Ceux de `all` que contient `scope`, sous leurs systèmes : l'arbre est élagué de ce qui n'en mène
/// à aucun. `all` suit l'ordre de la hiérarchie.
fn points(project: &Project, scope: SystemId, title: &str, all: Vec<SystemId>) -> String {
    let mut out = format!(
        "{title} of {}, under the systems that contain them. Each \
         line: name [kind id] (details) — description.\n\n",
        named(project, EntityId::System(scope))
    );
    // Systèmes déjà écrits sur le chemin courant, du plus haut au plus bas.
    let mut written: Vec<SystemId> = Vec::new();
    let mut count = 0;
    for point in all {
        if point == scope || !project.is_ancestor_or_self(scope, point) {
            continue;
        }
        count += 1;
        let mut chain: Vec<_> = project
            .ancestors_or_self(point)
            .map(|s| s.id)
            .take_while(|&s| s != scope)
            .collect();
        chain.reverse();
        let shared = written
            .iter()
            .zip(&chain)
            .take_while(|(a, b)| a == b)
            .count();
        written.truncate(shared);
        for (level, &id) in chain.iter().enumerate().skip(shared) {
            write_point(&mut out, project, id, level);
            written.push(id);
        }
    }
    if count == 0 {
        out += "- none\n";
    }
    out
}

fn write_point(out: &mut String, project: &Project, id: SystemId, level: usize) {
    let Some(system) = project.system(id) else {
        return;
    };
    let _ = writeln!(
        out,
        "{}- {} [{} {id}]{}{}",
        "  ".repeat(level),
        shown(&system.name),
        system_kind_label(system.kind),
        particulars(project, system),
        with_summary(&system.description)
    );
}

/// Les références d'un système ; pour une référence, sa cible et les autres renvois vers elle.
pub fn references(project: &Project, system: SystemId) -> Value {
    let target = project.resolve(system);
    let place = |id: SystemId| {
        let mut entry = entity_json(project, EntityId::System(id));
        let parent = project.system(id).and_then(|s| s.parent);
        if let Some(parent) = parent {
            entry["in_graph_of"] = path_of(project, EntityId::System(parent)).into();
        }
        entry
    };
    let all: Vec<_> = project
        .references_to(target)
        .into_iter()
        .map(place)
        .collect();
    let mut out = json!({ "system": entity_json(project, EntityId::System(target)) });
    if target != system {
        out["asked"] = entity_json(project, EntityId::System(system));
    }
    out["count"] = all.len().into();
    out["references"] = all.into();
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

    #[test]
    fn overview_shows_kinds_and_what_sets_them_apart() {
        let p = crate::plan::tests::with_kinds();
        let text = overview(&p, p.root(), None);
        for expected in [
            "- Backend [application ",
            "- Get invoice [HTTP endpoint ",
            "(GET /invoices/{id}; 1 inputs, 1 outputs)",
            "- Purge [task ",
            "starts: every night at 3 am; repeats: every 5 minutes",
            "- Stripe [external system ",
            "- Charge [action ",
            "- Billing [reference ",
            "to system \"Billing\"",
            "referenced 1 times",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    #[test]
    fn entry_points_are_listed_under_their_systems() {
        let p = crate::plan::tests::after(
            &crate::plan::tests::with_kinds(),
            serde_json::json!([{"op": "create_system", "parent": "Billing/Common",
                                "name": "Remind", "kind": "task"}]),
        );
        let text = entry_points(&p, p.root());
        let lines: Vec<_> = text.lines().skip(2).collect();
        let starts = |line: &str, start: &str| line.trim_start().starts_with(start);
        assert!(starts(lines[0], "- Backend [application"), "{text}");
        assert!(
            lines[1].starts_with("  - Get invoice [HTTP endpoint"),
            "{text}"
        );
        assert!(lines[2].starts_with("  - Purge [task"), "{text}");
        assert!(lines[3].starts_with("- Billing [system"), "{text}");
        assert!(lines[4].starts_with("  - Common [system"), "{text}");
        assert!(lines[5].starts_with("    - Remind [task"), "{text}");
        assert_eq!(lines.len(), 6, "{text}");
        let EntityId::System(stripe) = find(&p, "Stripe") else {
            panic!()
        };
        assert!(entry_points(&p, stripe).contains("- none"));
    }

    #[test]
    fn exit_points_are_listed_with_where_they_go() {
        let p = crate::plan::tests::with_exits();
        let text = exit_points(&p, p.root());
        assert!(text.starts_with("Exit points (HTTP calls, files"), "{text}");
        let lines: Vec<_> = text.lines().skip(2).collect();
        for (line, (start, details)) in lines.iter().zip([
            ("- Backend [application ", ""),
            (
                "  - Charge card [HTTP call ",
                "(POST https://api.stripe.com/v1/charges; 1 inputs, 1 outputs)",
            ),
            (
                "  - Invoice PDF [file ",
                "(destination: invoices/{month}.pdf; 1 inputs)",
            ),
            ("  - Order paid [message ", "(destination: orders.paid)"),
            ("  - Receipt [notification ", "(no destination)"),
        ]) {
            assert!(line.starts_with(start) && line.contains(details), "{text}");
        }
        assert_eq!(lines.len(), 5, "{text}");
        assert!(entry_points(&p, p.root()).contains("- none"));
        let kinds = crate::plan::tests::with_kinds();
        assert!(exit_points(&kinds, kinds.root()).contains("- none"));
    }

    #[test]
    fn search_reads_destinations() {
        let p = crate::plan::tests::with_exits();
        let found = search(&p, "orders.paid", 10);
        assert_eq!(found["results"][0]["path"], "Backend/Order paid");
        assert_eq!(found["results"][0]["kind"], "message");
    }

    fn find(p: &Project, path: &str) -> EntityId {
        crate::refs::resolve(p, &Default::default(), path, &crate::refs::Kind::ALL).unwrap()
    }

    #[test]
    fn references_of_a_system_or_of_its_reference() {
        let p = crate::plan::tests::with_kinds();
        let EntityId::System(billing) = find(&p, "/Billing") else {
            panic!()
        };
        let found = references(&p, billing);
        assert_eq!(found["count"], 1);
        assert_eq!(found["references"][0]["path"], "Catalog/Billing");
        assert_eq!(found["references"][0]["kind"], "reference");
        assert_eq!(found["references"][0]["in_graph_of"], "Catalog");
        let EntityId::System(reference) = find(&p, "Catalog/Billing") else {
            panic!()
        };
        let same = references(&p, reference);
        assert_eq!(same["system"]["path"], "Billing");
        assert_eq!(same["asked"]["path"], "Catalog/Billing");
        assert_eq!(same["count"], 1);
    }

    #[test]
    fn search_reads_comments_and_routes() {
        let p = crate::plan::tests::with_kinds();
        assert_eq!(search(&p, "cluster", 10)["results"][0]["path"], "Backend");
        assert_eq!(
            search(&p, "/invoices", 10)["results"][0]["kind"],
            "HTTP endpoint"
        );
    }
}
