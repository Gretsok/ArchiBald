//! Raconte une différence : de quoi montrer un projet se transformer sous les yeux de quelqu'un.
//!
//! [`story`] découpe ce qui sépare deux versions en étapes compréhensibles (un nœud avec son
//! contenu, une dépendance, un rangement) dans l'ordre où l'on aimerait les voir : graphe par
//! graphe, de haut en bas, chaque lien dès que ses deux bouts existent, les suppressions à la fin.
//! Entre deux étapes, le projet peut être parcouru sans risque : rien n'y vise une entité absente.

use crate::{
    Change, ChangeSet, DependencyId, Entity, EntityId, NodeId, Project, SystemId, TypeSpec,
    change::arrange,
};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StepKind {
    Added,
    Modified,
    /// Seules des places dans le graphe ont changé.
    Moved,
    Removed,
}

/// Une étape, à appliquer d'un coup.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Graphe où elle se voit.
    pub graph: SystemId,
    /// Ce dont elle parle : un système, une classe ou une dépendance. Pour [`StepKind::Moved`], le
    /// premier des nœuds déplacés.
    pub subject: EntityId,
    pub kind: StepKind,
    pub changes: ChangeSet,
}

/// Étapes qui mènent de `before` à `after`, dans l'ordre. Appliquées toutes, elles donnent
/// exactement `after`. Vide si rien ne change, ou si ce ne sont pas deux versions du même projet.
pub fn story(before: &Project, after: &Project) -> Vec<Step> {
    if before.root() != after.root() {
        return Vec::new();
    }
    let changes = difference(before, after);
    let mut teller = Teller {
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
                teller.remove(change);
            }
            (None, _) => removed.push(change),
        }
    }
    teller.build(built);
    removed.into_iter().for_each(|change| teller.remove(change));
    teller.steps
}

fn difference(before: &Project, after: &Project) -> Vec<Change> {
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
    arrange(changes, |id| after.ancestors_or_self(id).count(), false)
}

struct Teller<'a> {
    before: &'a Project,
    after: &'a Project,
    /// Entités en place à ce point du récit.
    present: HashSet<EntityId>,
    /// Changements retenus par une entité pas encore arrivée.
    waiting: HashMap<EntityId, Vec<Change>>,
    steps: Vec<Step>,
}

impl Teller<'_> {
    /// Créations et modifications, graphe par graphe.
    fn build(&mut self, changes: Vec<Change>) {
        let mut own: HashMap<NodeId, Vec<Change>> = HashMap::new();
        let mut links: Vec<Change> = Vec::new();
        for change in changes {
            let node = change.entity_id().and_then(|id| node_of(self.after, id));
            match node {
                Some(node) => own.entry(node).or_default().push(change),
                None => links.push(change),
            }
        }
        // Les liens attendent d'abord leurs deux bouts ; ceux qui n'attendent rien passent en tête.
        let ready: Vec<Change> = links.into_iter().filter_map(|c| self.hold(c)).collect();
        let root = self.after.root();
        if let Some(changes) = own.remove(&NodeId::System(root)) {
            self.tell(root, EntityId::System(root), changes);
        }
        ready.into_iter().for_each(|change| self.link(change));
        let mut graphs = vec![root];
        while let Some(graph) = graphs.pop() {
            let nodes = nodes_of(self.after, graph);
            self.tidy(graph, &nodes, &mut own);
            for node in &nodes {
                if let Some(changes) = own.remove(node) {
                    self.tell(graph, entity_of(*node), changes);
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
                self.push(self.after.root(), subject, StepKind::Modified, vec![change]);
            }
        }
    }

    /// Les nœuds seulement déplacés d'un graphe bougent ensemble, avant que d'autres n'arrivent.
    fn tidy(&mut self, graph: SystemId, nodes: &[NodeId], own: &mut HashMap<NodeId, Vec<Change>>) {
        let mut moves = Vec::new();
        for node in nodes {
            if (own.get(node)).is_some_and(|c| c.iter().all(only_moves)) {
                moves.extend(own.remove(node).unwrap_or_default());
            }
        }
        if let Some(subject) = moves.first().and_then(Change::entity_id) {
            self.push(graph, subject, StepKind::Moved, moves);
        }
    }

    /// Un nœud et tout ce qui peut déjà y prendre place.
    fn tell(&mut self, graph: SystemId, subject: EntityId, changes: Vec<Change>) {
        let kind = match self.present.contains(&subject) {
            true => StepKind::Modified,
            false => StepKind::Added,
        };
        let mut told = Vec::new();
        let mut links = Vec::new();
        // Pile à l'envers : l'ordre d'arrivée est gardé, et ce qu'un élément libère le suit.
        let mut pending: Vec<Change> = changes.into_iter().rev().collect();
        while let Some(change) = pending.pop() {
            let Some(change) = self.hold(change) else {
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
            told.push(change);
        }
        if !told.is_empty() {
            self.push(graph, subject, kind, told);
        }
        links.into_iter().for_each(|change| self.link(change));
    }

    fn link(&mut self, change: Change) {
        let Some(id @ EntityId::Dependency(link)) = change.entity_id() else {
            return;
        };
        let kind = match change.before {
            Some(_) => StepKind::Modified,
            None => StepKind::Added,
        };
        self.present.insert(id);
        self.push(link_graph(self.after, link), id, kind, vec![change]);
    }

    /// Rend le changement s'il peut avoir lieu ; sinon le met de côté jusqu'à l'arrivée de ce qui
    /// lui manque.
    fn hold(&mut self, change: Change) -> Option<Change> {
        let missing = (change.after.as_ref())
            .and_then(|e| needs(e).into_iter().find(|id| !self.present.contains(id)));
        match missing {
            Some(id) => {
                self.waiting.entry(id).or_default().push(change);
                None
            }
            None => Some(change),
        }
    }

    /// Le contenu supprimé part dans la même étape que ce qui le contenait.
    fn remove(&mut self, change: Change) {
        let Some(id) = change.entity_id() else {
            return;
        };
        self.present.remove(&id);
        let (graph, subject) = match id {
            EntityId::Dependency(link) => (link_graph(self.before, link), id),
            _ => match node_of(self.before, id) {
                Some(node) => (graph_of(self.before, node), entity_of(node)),
                None => (self.before.root(), id),
            },
        };
        let gone = self.after.get(subject).is_none();
        let kind = match gone {
            true => StepKind::Removed,
            false => StepKind::Modified,
        };
        if let Some(last) = self.steps.last_mut()
            && (last.subject, last.kind) == (subject, kind)
        {
            last.changes.0.push(change);
            return;
        }
        self.push(graph, subject, kind, vec![change]);
    }

    fn push(&mut self, graph: SystemId, subject: EntityId, kind: StepKind, changes: Vec<Change>) {
        self.steps.push(Step {
            graph,
            subject,
            kind,
            changes: ChangeSet(changes),
        });
    }
}

fn only_moves(change: &Change) -> bool {
    match (&change.before, &change.after) {
        (Some(Entity::System(a)), Some(Entity::System(b))) => {
            let mut there = a.clone();
            there.position = b.position;
            a.position != b.position && there == *b
        }
        (Some(Entity::Class(a)), Some(Entity::Class(b))) => {
            let mut there = a.clone();
            there.position = b.position;
            a.position != b.position && there == *b
        }
        _ => false,
    }
}

/// Ce qui doit exister pour que cette entité ait un sens.
fn needs(entity: &Entity) -> Vec<EntityId> {
    let mut out = match entity {
        Entity::System(e) => (e.parent.into_iter().chain(e.target))
            .map(EntityId::System)
            .collect(),
        Entity::MetadataField(e) => vec![EntityId::System(e.owner)],
        Entity::MetadataValue(e) => {
            vec![EntityId::System(e.system), EntityId::MetadataField(e.field)]
        }
        Entity::Dependency(e) => vec![EntityId::System(e.from), EntityId::System(e.to)],
        Entity::Class(e) => vec![EntityId::System(e.system)],
        Entity::Attribute(e) => vec![EntityId::Class(e.class)],
        Entity::Method(e) => vec![EntityId::Class(e.class)],
        Entity::Parameter(e) => vec![EntityId::Method(e.method)],
        Entity::ReturnValue(e) => vec![EntityId::Method(e.method)],
        Entity::IoValue(e) => vec![EntityId::System(e.owner)],
    };
    let classes = entity
        .type_spec()
        .map(TypeSpec::classes)
        .unwrap_or_default();
    out.extend(classes.into_iter().map(EntityId::Class));
    out
}

/// Nœud qui porte cette entité. `None` pour une dépendance, qui relie des nœuds.
fn node_of(project: &Project, id: EntityId) -> Option<NodeId> {
    Some(match id {
        EntityId::System(id) | EntityId::MetadataValue(id, _) => NodeId::System(id),
        EntityId::MetadataField(id) => NodeId::System(project.metadata_field(id)?.owner),
        EntityId::IoValue(id) => NodeId::System(project.io_value(id)?.owner),
        EntityId::Dependency(_) => return None,
        _ => NodeId::Class(project.owning_class(id)?),
    })
}

fn entity_of(node: NodeId) -> EntityId {
    match node {
        NodeId::System(id) => EntityId::System(id),
        NodeId::Class(id) => EntityId::Class(id),
    }
}

fn graph_of(project: &Project, node: NodeId) -> SystemId {
    let graph = match node {
        NodeId::System(id) => project.system(id).and_then(|s| s.parent),
        NodeId::Class(id) => project.class(id).map(|c| c.system),
    };
    graph.unwrap_or(project.root())
}

/// Le graphe le plus profond où l'on voit les deux bouts du lien.
fn link_graph(project: &Project, id: DependencyId) -> SystemId {
    let Some(link) = project.dependency(id) else {
        return project.root();
    };
    let above: HashSet<SystemId> = project.ancestors_or_self(link.to).map(|s| s.id).collect();
    let common = (project.ancestors_or_self(link.from)).find(|s| above.contains(&s.id));
    common.map_or(project.root(), |s| s.id)
}

/// Nœuds d'un graphe, comme on les lit : par rangées, puis de gauche à droite.
fn nodes_of(project: &Project, graph: SystemId) -> Vec<NodeId> {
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
