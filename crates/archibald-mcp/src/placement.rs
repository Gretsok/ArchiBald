//! Où poser les nœuds créés ou déplacés : du projet à la géométrie de [`layout`].

use crate::layout;
use archibald_core::*;
use std::collections::{BTreeMap, BTreeSet};

/// Taille maximale d'un nœud, d'après la mise en page d'`archibald-canvas`. La taille exacte
/// dépend des polices, que seule l'interface connaît ; un majorant suffit à éviter tout
/// chevauchement.
fn node_size(project: &Project, node: NodeId) -> (f32, f32) {
    const SYSTEM_WIDTH: f32 = 280.0;
    const CLASS_WIDTH: f32 = 352.0;
    const CLASS_FRAME: f32 = 128.0;
    const CLASS_ROW: f32 = 17.0;
    // Pas de la trame du graphe : les nœuds rangés ici y restent alignés.
    const GRID: f32 = 8.0;
    let (width, height) = match node {
        NodeId::System(id) => {
            let mut height = 108.0;
            if project
                .system(id)
                .is_some_and(|s| !s.description.is_empty())
            {
                height += 54.0;
            }
            match project.fields_applicable_to(id).len() {
                0 => {}
                // Trois champs au plus sont affichés, puis leur nombre.
                fields => height += 7.0 + 16.0 * fields.min(4) as f32,
            }
            (SYSTEM_WIDTH, height)
        }
        NodeId::Class(id) => {
            // Une signature trop longue prend une ligne par paramètre, plus deux.
            let method_rows = |m: &Method| match project.parameters_of(m.id).len() {
                0 => 1,
                parameters => parameters + 2,
            };
            let methods = project.methods_of(id);
            let rows = methods.into_iter().map(method_rows).sum::<usize>()
                + project.attributes_of(id).len();
            (CLASS_WIDTH, CLASS_FRAME + CLASS_ROW * rows as f32)
        }
    };
    (width, (height / GRID).ceil() * GRID)
}

/// Position de chaque nœud de `new`, graphe par graphe, sans toucher aux autres.
pub fn positions(project: &Project, new: &BTreeSet<NodeId>) -> Vec<(NodeId, Position)> {
    let graph_of = |node: NodeId| match node {
        NodeId::System(id) => project.system(id).and_then(|s| s.parent),
        NodeId::Class(id) => project.class(id).map(|c| c.system),
    };
    let mut graphs: BTreeMap<SystemId, Vec<NodeId>> = BTreeMap::new();
    for &node in new {
        if let Some(graph) = graph_of(node) {
            graphs.entry(graph).or_default().push(node);
        }
    }
    let mut out = Vec::new();
    for (graph, mut fresh) in graphs {
        // Ordre de création (UUID v7), systèmes et classes confondus.
        fresh.sort_by_key(|node| match node {
            NodeId::System(id) => id.0,
            NodeId::Class(id) => id.0,
        });
        let systems = project
            .child_systems(graph)
            .map(|s| (NodeId::System(s.id), s.position));
        let classes = project
            .classes_of(graph)
            .map(|c| (NodeId::Class(c.id), c.position));
        let fixed: Vec<_> = systems
            .chain(classes)
            .filter(|(node, _)| !new.contains(node))
            .collect();
        let rects: Vec<_> = fixed
            .iter()
            .map(|&(node, at)| {
                let (w, h) = node_size(project, node);
                layout::Rect {
                    x: at.x,
                    y: at.y,
                    w,
                    h,
                }
            })
            .collect();
        let sizes: Vec<_> = fresh.iter().map(|&n| node_size(project, n)).collect();
        let nodes = fixed.iter().map(|f| f.0).chain(fresh.iter().copied());
        let rank: BTreeMap<_, _> = nodes.zip(0..).collect();
        let edges: Vec<_> = visible_links(project, graph)
            .into_iter()
            .filter_map(|(user, used)| Some((*rank.get(&user)?, *rank.get(&used)?)))
            .collect();
        let placed = layout::place(&rects, &sizes, &edges);
        let placed = placed.iter().map(|r| Position::new(r.x, r.y));
        out.extend(fresh.into_iter().zip(placed));
    }
    out
}

/// Liens entre les nœuds d'un graphe : dépendances ramenées aux systèmes visibles, et types.
fn visible_links(project: &Project, graph: SystemId) -> BTreeSet<(NodeId, NodeId)> {
    let visible = |system| project.visible_in(graph, system).map(NodeId::System);
    let class_node = |class: ClassId| {
        let system = project.class(class)?.system;
        if system == graph {
            Some(NodeId::Class(class))
        } else {
            visible(system)
        }
    };
    let dependencies = project
        .dependencies()
        .map(|d| (visible(d.from), visible(d.to)));
    let types = project
        .type_references()
        .map(|(_, user, used)| (class_node(user), class_node(used)));
    dependencies
        .chain(types)
        .filter_map(|(user, used)| Some((user?, used?)))
        .filter(|(user, used)| user != used)
        .collect()
}
