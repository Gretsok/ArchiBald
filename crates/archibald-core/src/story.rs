//! Raconte une différence : de quoi montrer un projet se transformer sous les yeux de quelqu'un.
//!
//! [`steps_between`] découpe ce qui sépare deux versions en étapes compréhensibles (un nœud avec son
//! contenu, une dépendance, un rangement) dans l'ordre où l'on aimerait les voir : graphe par
//! graphe, de haut en bas, chaque lien dès que ses deux bouts existent, les suppressions à la fin.
//! Entre deux étapes, le projet peut être parcouru sans risque : rien n'y vise une entité absente.

use crate::{
    Change, ChangeSet, DependencyId, Entity, EntityId, NodeId, Project, SystemId,
    change::in_applicable_order,
};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StoryStepKind {
    Added,
    Modified,
    /// Seules des places dans le graphe ont changé.
    Moved,
    Removed,
}

/// Une étape, à appliquer d'un coup.
#[derive(Clone, Debug, PartialEq)]
pub struct StoryStep {
    /// Graphe où elle se voit.
    pub graph: SystemId,
    /// Ce dont elle parle : un système, une classe ou une dépendance. Pour [`StoryStepKind::Moved`], le
    /// premier des nœuds déplacés.
    pub subject: EntityId,
    pub kind: StoryStepKind,
    pub changes: ChangeSet,
}

/// Étapes qui mènent de `before` à `after`, dans l'ordre. Appliquées toutes, elles donnent
/// exactement `after`. Vide si rien ne change, ou si ce ne sont pas deux versions du même projet.
pub fn steps_between(before: &Project, after: &Project) -> Vec<StoryStep> {
    if before.root() != after.root() {
        return Vec::new();
    }
    let changes = changes_between(before, after);
    let mut builder = StoryBuilder {
        before,
        after,
        present: (before.entities().iter()).map(Entity::id).collect(),
        waiting: HashMap::new(),
        steps: Vec::new(),
    };
    // Le retrait des liens et des valeurs libère ce que la suite peut reprendre ; celui des nœuds
    // attend que plus rien ne les vise.
    let mut built = Vec::new();
    let mut removed = Vec::new();
    for change in changes {
        match (&change.after, change.entity_id()) {
            (Some(_), _) => built.push(change),
            (None, Some(EntityId::Dependency(_) | EntityId::MetadataValue(..))) => {
                builder.add_removal(change);
            }
            (None, _) => removed.push(change),
        }
    }
    builder.add_creations_and_updates(built);
    removed
        .into_iter()
        .for_each(|change| builder.add_removal(change));
    builder.steps
}

fn changes_between(before: &Project, after: &Project) -> Vec<Change> {
    let mut old: BTreeMap<EntityId, Entity> =
        (before.entities().into_iter().map(|e| (e.id(), e))).collect();
    let mut changes = Vec::new();
    for entity in after.entities() {
        let previous = old.remove(&entity.id());
        if previous.as_ref() != Some(&entity) {
            changes.push(Change {
                before: previous,
                after: Some(entity),
            });
        }
    }
    changes.extend(old.into_values().map(Change::deleted));
    in_applicable_order(changes, |id| after.ancestors_or_self(id).count(), false)
}

/// Construit le récit en sachant à chaque instant ce qui est déjà en place : c'est ce qui permet de
/// retarder un changement jusqu'à ce que tout ce qu'il vise existe.
struct StoryBuilder<'a> {
    before: &'a Project,
    after: &'a Project,
    /// Entités en place à ce point du récit.
    present: HashSet<EntityId>,
    /// Changements retenus par une entité pas encore arrivée.
    waiting: HashMap<EntityId, Vec<Change>>,
    steps: Vec<StoryStep>,
}

impl StoryBuilder<'_> {
    /// Créations et modifications, graphe par graphe.
    fn add_creations_and_updates(&mut self, changes: Vec<Change>) {
        let mut own: HashMap<NodeId, Vec<Change>> = HashMap::new();
        let mut links: Vec<Change> = Vec::new();
        for change in changes {
            let node = change
                .entity_id()
                .and_then(|id| node_holding(self.after, id));
            match node {
                Some(node) => own.entry(node).or_default().push(change),
                None => links.push(change),
            }
        }
        // Les liens attendent d'abord leurs deux bouts ; ceux qui n'attendent rien passent en tête.
        let ready: Vec<Change> = links
            .into_iter()
            .filter_map(|c| self.ready_or_postponed(c))
            .collect();
        let root = self.after.root();
        if let Some(changes) = own.remove(&NodeId::System(root)) {
            self.add_node_step(root, EntityId::System(root), changes);
        }
        for change in ready {
            self.add_dependency_step(change);
        }
        let mut graphs = vec![root];
        while let Some(graph) = graphs.pop() {
            let nodes = nodes_in_reading_order(self.after, graph);
            self.add_moves_step(graph, &nodes, &mut own);
            for node in &nodes {
                if let Some(changes) = own.remove(node) {
                    self.add_node_step(graph, (*node).into(), changes);
                }
            }
            // Le premier nœud d'un graphe est raconté le premier.
            graphs.extend(nodes.iter().rev().filter_map(|node| match node {
                NodeId::System(id) => Some(*id),
                NodeId::Class(_) => None,
            }));
        }
        // Ne sert qu'à un projet incohérent, où une cible n'arrive jamais : le résultat doit
        // quand même être le bon.
        let left: Vec<Change> = self.waiting.drain().flat_map(|(_, held)| held).collect();
        for change in left {
            if let Some(subject) = change.entity_id() {
                self.add_step(
                    self.after.root(),
                    subject,
                    StoryStepKind::Modified,
                    vec![change],
                );
            }
        }
    }

    /// Les nœuds seulement déplacés d'un graphe bougent ensemble, avant que d'autres n'arrivent.
    fn add_moves_step(
        &mut self,
        graph: SystemId,
        nodes: &[NodeId],
        own: &mut HashMap<NodeId, Vec<Change>>,
    ) {
        let mut moves = Vec::new();
        for node in nodes {
            if (own.get(node)).is_some_and(|c| c.iter().all(only_moves_node)) {
                moves.extend(own.remove(node).unwrap_or_default());
            }
        }
        if let Some(subject) = moves.first().and_then(Change::entity_id) {
            self.add_step(graph, subject, StoryStepKind::Moved, moves);
        }
    }

    /// Un nœud et tout ce qui peut déjà y prendre place.
    fn add_node_step(&mut self, graph: SystemId, subject: EntityId, changes: Vec<Change>) {
        let kind = match self.present.contains(&subject) {
            true => StoryStepKind::Modified,
            false => StoryStepKind::Added,
        };
        let mut placed = Vec::new();
        let mut links = Vec::new();
        // Pile à l'envers : l'ordre d'arrivée est gardé, et ce qu'un élément libère le suit.
        let mut pending: Vec<Change> = changes.into_iter().rev().collect();
        while let Some(change) = pending.pop() {
            let Some(change) = self.ready_or_postponed(change) else {
                continue;
            };
            let Some(id) = change.entity_id() else {
                continue;
            };
            if matches!(id, EntityId::Dependency(_)) {
                links.push(change);
                continue;
            }
            self.present.insert(id);
            pending.extend(self.waiting.remove(&id).into_iter().flatten().rev());
            placed.push(change);
        }
        if !placed.is_empty() {
            self.add_step(graph, subject, kind, placed);
        }
        for change in links {
            self.add_dependency_step(change);
        }
    }

    fn add_dependency_step(&mut self, change: Change) {
        let Some(id @ EntityId::Dependency(link)) = change.entity_id() else {
            return;
        };
        let kind = match change.before {
            Some(_) => StoryStepKind::Modified,
            None => StoryStepKind::Added,
        };
        self.present.insert(id);
        self.add_step(
            graph_showing_dependency(self.after, link),
            id,
            kind,
            vec![change],
        );
    }

    /// Rend le changement s'il peut avoir lieu ; sinon le met de côté jusqu'à l'arrivée de ce qui
    /// lui manque.
    fn ready_or_postponed(&mut self, change: Change) -> Option<Change> {
        let missing = change.after.as_ref().and_then(|entity| {
            let classes = entity.typed_classes().into_iter().map(EntityId::Class);
            let mut needed = entity.required_entities().into_iter().chain(classes);
            needed.find(|id| !self.present.contains(id))
        });
        match missing {
            Some(id) => {
                self.waiting.entry(id).or_default().push(change);
                None
            }
            None => Some(change),
        }
    }

    /// Le contenu supprimé part dans la même étape que ce qui le contenait.
    fn add_removal(&mut self, change: Change) {
        let Some(id) = change.entity_id() else {
            return;
        };
        self.present.remove(&id);
        let (graph, subject) = match id {
            EntityId::Dependency(link) => (graph_showing_dependency(self.before, link), id),
            _ => match node_holding(self.before, id) {
                Some(node) => {
                    let graph = self.before.graph_of_node(node);
                    (graph.unwrap_or(self.before.root()), node.into())
                }
                None => (self.before.root(), id),
            },
        };
        let gone = self.after.entity(subject).is_none();
        let kind = match gone {
            true => StoryStepKind::Removed,
            false => StoryStepKind::Modified,
        };
        if let Some(last) = self.steps.last_mut()
            && (last.subject, last.kind) == (subject, kind)
        {
            last.changes.0.push(change);
            return;
        }
        self.add_step(graph, subject, kind, vec![change]);
    }

    fn add_step(
        &mut self,
        graph: SystemId,
        subject: EntityId,
        kind: StoryStepKind,
        changes: Vec<Change>,
    ) {
        self.steps.push(StoryStep {
            graph,
            subject,
            kind,
            changes: ChangeSet(changes),
        });
    }
}

fn only_moves_node(change: &Change) -> bool {
    let (Some(before), Some(after)) = (&change.before, &change.after) else {
        return false;
    };
    let (mut before, mut after) = (before.clone(), after.clone());
    match (before.position_mut(), after.position_mut()) {
        (Some(old), Some(new)) if old != new => *old = *new,
        _ => return false,
    }
    before == after
}

/// Nœud qui porte cette entité. `None` pour une dépendance, qui relie des nœuds.
fn node_holding(project: &Project, id: EntityId) -> Option<NodeId> {
    Some(match id {
        EntityId::System(id) | EntityId::MetadataValue(id, _) => NodeId::System(id),
        EntityId::MetadataField(id) => NodeId::System(project.metadata_field(id)?.owner),
        EntityId::IoValue(id) => NodeId::System(project.io_value(id)?.owner),
        EntityId::Dependency(_) => return None,
        _ => NodeId::Class(project.owning_class(id)?),
    })
}

/// Le graphe le plus profond où l'on voit les deux bouts du lien.
fn graph_showing_dependency(project: &Project, id: DependencyId) -> SystemId {
    let Some(link) = project.dependency(id) else {
        return project.root();
    };
    let above: HashSet<SystemId> = project.ancestors_or_self(link.to).map(|s| s.id).collect();
    let common = (project.ancestors_or_self(link.from)).find(|s| above.contains(&s.id));
    common.map_or(project.root(), |s| s.id)
}

/// Nœuds d'un graphe, comme on les lit : par rangées, puis de gauche à droite.
fn nodes_in_reading_order(project: &Project, graph: SystemId) -> Vec<NodeId> {
    /// Des nœuds à peine décalés sont de la même rangée.
    const ROW: f32 = 80.0;
    let systems = (project.child_systems(graph)).map(|s| (s.position, NodeId::System(s.id)));
    let classes = (project.classes_of(graph)).map(|c| (c.position, NodeId::Class(c.id)));
    let mut nodes: Vec<_> = systems.chain(classes).collect();
    nodes.sort_by(|(a, x), (b, y)| {
        let row = |y: f32| (y / ROW).floor();
        (row(a.y).total_cmp(&row(b.y)))
            .then(a.x.total_cmp(&b.x))
            .then(x.cmp(y))
    });
    nodes.into_iter().map(|(_, node)| node).collect()
}
