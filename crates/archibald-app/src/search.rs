//! Recherche dans le projet : systèmes, classes et membres.

use crate::rank::{fold, rank_folded};
use archibald_core::{Dependency, EntityId, NodeId, Project, SystemId};
use archibald_export::{display_name, path_label};
use archibald_i18n::Lang;

/// Une ligne de la palette : ce qu'elle désigne et de quoi la reconnaître.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub target: EntityId,
    /// Clé de traduction du genre : système, classe, attribut…
    pub kind: &'static str,
    pub name: String,
    /// Où se trouve l'élément.
    pub place: String,
}

pub fn all_entries(project: &Project, lang: Lang) -> Vec<Entry> {
    let mut out = Vec::new();
    for system in project.systems() {
        out.push(system_entry(project, system.id, lang));
    }
    for class in project.classes() {
        let place = path_label(project, class.system, lang);
        let class_name = display_name(lang, &class.name);
        let inside = format!("{place} / {class_name}");
        let mut push = |target, kind, name: &str, place: &str| {
            out.push(Entry {
                target,
                kind,
                name: display_name(lang, name),
                place: place.to_owned(),
            });
        };
        push(
            EntityId::Class(class.id),
            "common.class",
            &class.name,
            &place,
        );
        for a in project.attributes_of(class.id) {
            push(
                EntityId::Attribute(a.id),
                "common.attribute",
                &a.name,
                &inside,
            );
        }
        for m in project.methods_of(class.id) {
            push(EntityId::Method(m.id), "common.method", &m.name, &inside);
            for p in project.parameters_of(m.id) {
                let place = format!("{inside} / {}", display_name(lang, &m.name));
                push(
                    EntityId::Parameter(p.id),
                    "common.parameter",
                    &p.name,
                    &place,
                );
            }
        }
    }
    out
}

fn system_entry(project: &Project, id: SystemId, lang: Lang) -> Entry {
    let system = project.system(id);
    let place = system.and_then(|s| s.parent);
    Entry {
        target: EntityId::System(id),
        // Une tâche, un renvoi… se disent tels quels ; le système classique reste « système ».
        kind: match system.map(|s| s.kind) {
            None | Some(archibald_core::SystemKind::Standard) => "common.system",
            Some(kind) => crate::kinds::label_key(kind),
        },
        name: display_name(lang, system.map_or("", |s| &s.name)),
        place: place.map_or(String::new(), |p| path_label(project, p, lang)),
    }
}

/// Rangs des entrées qui correspondent, les meilleures d'abord. À égalité, l'ordre d'origine.
pub fn filter(entries: &[Entry], query: &str, limit: usize) -> Vec<usize> {
    let query = fold(query);
    let mut found: Vec<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let by_place = || {
                let full = format!("{} / {}", entry.place, entry.name);
                rank_folded(&query, &full).map(|r| r + 1000)
            };
            let found = rank_folded(&query, &entry.name).or_else(by_place)?;
            Some((found, index))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.truncate(limit);
    found.into_iter().map(|(_, index)| index).collect()
}

/// Systèmes vers lesquels `from` peut encore dépendre.
pub fn dependency_targets(project: &Project, from: SystemId, lang: Lang) -> Vec<Entry> {
    let linked = |to| {
        project
            .dependencies()
            .any(|d: &Dependency| d.from == from && d.to == to)
    };
    project
        .systems()
        // Un renvoi n'est jamais le bout d'une dépendance : on relie sa cible.
        .filter(|s| s.kind != archibald_core::SystemKind::Reference)
        .map(|s| s.id)
        .filter(|to| {
            !project.is_ancestor_or_self(*to, from)
                && !project.is_ancestor_or_self(from, *to)
                && !linked(*to)
        })
        .map(|id| system_entry(project, id, lang))
        .collect()
}

/// Systèmes qu'un renvoi créé dans `graph` peut viser.
pub fn reference_targets(project: &Project, graph: SystemId, lang: Lang) -> Vec<Entry> {
    crate::kinds::reference_targets(project, graph)
        .into_iter()
        .map(|id| system_entry(project, id, lang))
        .collect()
}

/// Systèmes qui peuvent recevoir tous ces nœuds, hors celui où ils sont déjà tous.
pub fn move_targets(project: &Project, nodes: &[NodeId], lang: Lang) -> Vec<Entry> {
    let place = |node: &NodeId| match node {
        NodeId::System(id) => project.system(*id).and_then(|s| s.parent),
        NodeId::Class(id) => project.class(*id).map(|c| c.system),
    };
    project
        .systems()
        .map(|s| s.id)
        .filter(|to| {
            let inside_moved = nodes
                .iter()
                .any(|n| matches!(n, NodeId::System(id) if project.is_ancestor_or_self(*id, *to)));
            !inside_moved && nodes.iter().any(|n| place(n) != Some(*to))
        })
        .map(|id| system_entry(project, id, lang))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, Class, DependencyId, Entity, Position, System};

    fn add(project: &mut Project, entity: impl Into<Entity>) {
        project.apply(&ChangeSet(vec![Change::created(entity)]));
    }

    /// P contient A (contient B) et C ; A dépend de C ; la classe K est dans B.
    fn fixture() -> (Project, [SystemId; 3], NodeId) {
        let mut p = Project::new("P");
        let a = System::new(Some(p.root()), "Alpha", Position::default());
        let b = System::new(Some(a.id), "Bêta", Position::default());
        let c = System::new(Some(p.root()), "Gamma", Position::default());
        let k = Class::new(b.id, "Kappa", Position::default());
        let ids = [a.id, b.id, c.id];
        let node = NodeId::Class(k.id);
        add(&mut p, a);
        add(&mut p, b);
        add(&mut p, c);
        add(&mut p, k);
        add(
            &mut p,
            Dependency {
                id: DependencyId::new(),
                from: ids[0],
                to: ids[2],
                description: String::new(),
            },
        );
        (p, ids, node)
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        let mut v: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn the_name_wins_over_the_place() {
        let (p, ..) = fixture();
        let entries = all_entries(&p, Lang::Fr);
        let found = filter(&entries, "beta", 10);
        let [first, second] = [&entries[found[0]], &entries[found[1]]];
        assert_eq!(first.name, "Bêta");
        assert_eq!(second.name, "Kappa", "found through its system");
        assert_eq!(second.place, "P / Alpha / Bêta");
        assert_eq!(filter(&entries, "", 2).len(), 2);
    }

    #[test]
    fn the_kind_of_a_node_is_named() {
        let (mut p, [a, ..], _) = fixture();
        let mut task = System::new(Some(a), "Purger", Position::default());
        task.kind = archibald_core::SystemKind::Task;
        add(&mut p, task);
        let entries = all_entries(&p, Lang::Fr);
        let kind = |name| entries.iter().find(|e| e.name == name).unwrap().kind;
        assert_eq!(kind("Purger"), "nodes.task");
        assert_eq!(kind("Alpha"), "common.system");
    }

    #[test]
    fn only_allowed_dependencies_are_offered() {
        let (p, [a, b, c], _) = fixture();
        assert!(dependency_targets(&p, a, Lang::Fr).is_empty());
        assert_eq!(names(&dependency_targets(&p, b, Lang::Fr)), ["Gamma"]);
        assert_eq!(
            names(&dependency_targets(&p, c, Lang::Fr)),
            ["Alpha", "Bêta"]
        );
    }

    #[test]
    fn a_system_cannot_move_into_itself() {
        let (p, [a, _, c], class) = fixture();
        let from_a = move_targets(&p, &[NodeId::System(a)], Lang::Fr);
        assert_eq!(names(&from_a), ["Gamma"]);
        let from_class = move_targets(&p, &[class], Lang::Fr);
        assert_eq!(names(&from_class), ["Alpha", "Gamma", "P"]);
        let mut workspace = archibald_core::Workspace::new(p);
        let nodes = [class, NodeId::System(a)];
        let command = archibald_canvas::move_into(workspace.project(), &nodes, c);
        workspace.execute(command).unwrap();
        assert_eq!(workspace.project().classes_of(c).count(), 1);
        assert!(workspace.undo().is_some());
        assert!(!workspace.can_undo(), "one undo step");
    }
}
