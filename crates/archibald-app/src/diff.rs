//! Ce qui distingue deux versions d'un projet, pour annoncer une mise à jour venue d'ailleurs.

use archibald_core::{Entity, EntityId, NodeId, Project, SystemId};
use archibald_i18n::Lang;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectDiff {
    pub added: Vec<EntityId>,
    pub modified: Vec<EntityId>,
    pub removed: Vec<EntityId>,
}

/// Ce qu'il faut montrer : un graphe et les nœuds à y sélectionner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TouchedNodes {
    pub graph: SystemId,
    pub nodes: BTreeSet<NodeId>,
}

impl ProjectDiff {
    pub fn between(before: &Project, after: &Project) -> Self {
        let index = |project: &Project| -> BTreeMap<EntityId, Entity> {
            let entities = project.entities().into_iter();
            entities.map(|e| (e.id(), e)).collect()
        };
        let (old, new) = (index(before), index(after));
        let mut diff = Self::default();
        for (id, entity) in &new {
            match old.get(id) {
                None => diff.added.push(*id),
                Some(previous) if previous != entity => diff.modified.push(*id),
                Some(_) => {}
            }
        }
        let removed = old.into_keys().filter(|id| !new.contains_key(id));
        diff.removed = removed.collect();
        diff
    }

    /// Ajoute ce qui a changé ensuite : le tout dit ce qui sépare le premier projet du dernier, sans
    /// avoir à garder les projets eux-mêmes.
    pub fn extend_with(&mut self, next: &Self) {
        let take_set = |ids: &mut Vec<EntityId>| BTreeSet::from_iter(std::mem::take(ids));
        let mut added = take_set(&mut self.added);
        let mut modified = take_set(&mut self.modified);
        let mut removed = take_set(&mut self.removed);
        for id in &next.added {
            // Supprimé puis rétabli : au pire modifié.
            if removed.remove(id) {
                modified.insert(*id);
            } else {
                added.insert(*id);
            }
        }
        modified.extend(next.modified.iter().filter(|id| !added.contains(id)));
        for id in &next.removed {
            modified.remove(id);
            if !added.remove(id) {
                removed.insert(*id);
            }
        }
        self.added.extend(added);
        self.modified.extend(modified);
        self.removed.extend(removed);
    }

    /// « 2 ajoutés, 1 modifié ».
    pub fn summary(&self, lang: Lang) -> String {
        let parts = [
            (&self.added, "diff.added_one", "diff.added_many"),
            (&self.modified, "diff.modified_one", "diff.modified_many"),
            (&self.removed, "diff.removed_one", "diff.removed_many"),
        ];
        let parts: Vec<_> = parts
            .into_iter()
            .filter(|(ids, ..)| !ids.is_empty())
            .map(|(ids, one, many)| {
                let key = if ids.len() == 1 { one } else { many };
                lang.tr_with(key, &[("n", &ids.len().to_string())])
            })
            .collect();
        parts.join(lang.tr("diff.separator"))
    }

    /// Nœuds ajoutés ou modifiés à sélectionner : ceux du graphe ouvert s'il y en a, sinon ceux du
    /// graphe qui en compte le plus.
    pub fn touched_nodes(&self, project: &Project, open: SystemId) -> Option<TouchedNodes> {
        let mut by_graph: BTreeMap<SystemId, BTreeSet<NodeId>> = BTreeMap::new();
        for id in self.added.iter().chain(&self.modified) {
            if let Some((graph, node)) = node_containing(project, *id) {
                by_graph.entry(graph).or_default().insert(node);
            }
        }
        if let Some(nodes) = by_graph.remove(&open) {
            return Some(TouchedNodes { graph: open, nodes });
        }
        by_graph
            .into_iter()
            .max_by_key(|(_, nodes)| nodes.len())
            .map(|(graph, nodes)| TouchedNodes { graph, nodes })
    }
}

/// Nœud qui porte cette entité et graphe où il se trouve. `None` pour la racine, qui n'est nulle
/// part un nœud.
pub fn node_containing(project: &Project, id: EntityId) -> Option<(SystemId, NodeId)> {
    let system = match id {
        EntityId::System(system) | EntityId::MetadataValue(system, _) => system,
        EntityId::MetadataField(field) => project.metadata_field(field)?.owner,
        EntityId::Dependency(dependency) => project.dependency(dependency)?.from,
        EntityId::IoValue(value) => project.io_value(value)?.owner,
        EntityId::Class(_)
        | EntityId::Attribute(_)
        | EntityId::Method(_)
        | EntityId::Parameter(_)
        | EntityId::ReturnValue(_) => {
            let class = project.class(project.owning_class(id)?)?;
            return Some((class.system, NodeId::Class(class.id)));
        }
    };
    let parent = project.system(system)?.parent?;
    Some((parent, NodeId::System(system)))
}

/// Le système resté ouvert après une modification : le premier qui existe encore dans `path`, qui va
/// du système ouvert jusqu'à la racine.
pub fn nearest_surviving_graph(path: &[SystemId], after: &Project) -> SystemId {
    let survivor = path.iter().find(|id| after.system(**id).is_some());
    survivor.copied().unwrap_or_else(|| after.root())
}

/// Du système ouvert jusqu'à la racine.
pub fn path_to_root(project: &Project, open: SystemId) -> Vec<SystemId> {
    project.ancestors_or_self(open).map(|s| s.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{
        Attribute, AttributeId, Change, ChangeSet, Class, Position, System, TypeSpec,
    };

    fn add(project: &mut Project, entity: impl Into<Entity>) -> EntityId {
        let change = Change::created(entity);
        let id = change.entity_id().unwrap();
        project.apply(&ChangeSet(vec![change]));
        id
    }

    fn system(project: &mut Project, parent: SystemId, name: &str) -> SystemId {
        let system = System::new(Some(parent), name, Position::default());
        let id = system.id;
        add(project, system);
        id
    }

    #[test]
    fn two_differences_make_one() {
        let p = Project::new("P");
        let ids: Vec<_> = (0..4).map(|_| EntityId::System(SystemId::new())).collect();
        let [kept, brief, back, _] = ids[..] else {
            panic!("four")
        };
        let root = EntityId::System(p.root());
        let mut all = ProjectDiff {
            added: vec![kept, brief],
            modified: vec![root],
            removed: vec![back],
        };
        all.extend_with(&ProjectDiff {
            added: vec![back],
            modified: vec![kept, root],
            removed: vec![brief],
        });
        assert_eq!(all.added, [kept]);
        assert_eq!(all.removed, []);
        assert_eq!(BTreeSet::from_iter(all.modified), [root, back].into());
    }

    #[test]
    fn added_modified_and_removed_are_told_apart() {
        let mut before = Project::new("P");
        let root = before.root();
        let kept = system(&mut before, root, "Gardé");
        let lost = system(&mut before, root, "Perdu");
        let mut after = before.clone();
        let mut renamed = before.system(kept).unwrap().clone();
        renamed.name = "Renommé".into();
        after.apply(&ChangeSet(vec![
            Change::updated(before.system(kept).unwrap().clone(), renamed),
            Change::deleted(before.system(lost).unwrap().clone()),
        ]));
        let new = system(&mut after, root, "Neuf");

        let diff = ProjectDiff::between(&before, &after);
        assert_eq!(diff.added, [EntityId::System(new)]);
        assert_eq!(diff.modified, [EntityId::System(kept)]);
        assert_eq!(diff.removed, [EntityId::System(lost)]);
        assert_eq!(diff.summary(Lang::Fr), "1 ajouté, 1 modifié, 1 supprimé");
        assert_eq!(ProjectDiff::between(&after, &after), ProjectDiff::default());
    }

    #[test]
    fn touched_nodes_prefer_the_open_graph() {
        let before = Project::new("P");
        let mut after = before.clone();
        let root = after.root();
        let a = system(&mut after, root, "A");
        let class = Class::new(a, "C", Position::default());
        let class_id = class.id;
        add(&mut after, class);
        add(&mut after, Class::new(a, "D", Position::default()));
        add(
            &mut after,
            Attribute {
                id: AttributeId::new(),
                class: class_id,
                name: "x".into(),
                description: String::new(),
                spec: TypeSpec::default(),
                order: 0,
                comment: String::new(),
            },
        );
        let diff = ProjectDiff::between(&before, &after);
        let in_root = diff.touched_nodes(&after, root).unwrap();
        assert_eq!(in_root.nodes, BTreeSet::from([NodeId::System(a)]));
        let inside = diff.touched_nodes(&after, a).unwrap();
        assert_eq!(inside.graph, a);
        assert_eq!(inside.nodes.len(), 2, "the attribute points to its class");
    }

    #[test]
    fn changes_to_the_root_have_no_node() {
        let before = Project::new("P");
        let mut after = before.clone();
        let mut root = after.system(after.root()).unwrap().clone();
        let old = root.clone();
        root.name = "Q".into();
        after.apply(&ChangeSet(vec![Change::updated(old, root)]));
        let diff = ProjectDiff::between(&before, &after);
        assert_eq!(diff.modified.len(), 1);
        assert_eq!(diff.touched_nodes(&after, after.root()), None);
    }

    #[test]
    fn a_vanished_graph_falls_back_to_the_nearest_ancestor() {
        let mut before = Project::new("P");
        let root = before.root();
        let a = system(&mut before, root, "A");
        let after = before.clone();
        let b = system(&mut before, a, "B");
        let c = system(&mut before, b, "C");
        let path = path_to_root(&before, c);
        assert_eq!(nearest_surviving_graph(&path, &after), a);
        assert_eq!(nearest_surviving_graph(&path, &before), c);
        let other = Project::new("Autre");
        assert_eq!(nearest_surviving_graph(&path, &other), other.root());
    }
}
