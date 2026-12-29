//! Où poser les nœuds créés ou déplacés : du projet à la géométrie de [`layout`].

use crate::layout::{self, Timeline};
use archibald_core::*;
use std::collections::{BTreeMap, BTreeSet};

/// Taille maximale d'un nœud, d'après la mise en page d'`archibald-canvas`. La taille exacte
/// dépend des polices, que seule l'interface connaît ; un majorant suffit à éviter tout
/// chevauchement.
fn node_size(project: &Project, node: NodeId) -> (f32, f32) {
    // Pas de la trame du graphe : les nœuds rangés ici y restent alignés.
    const GRID: f32 = 8.0;
    let (width, height) = match node {
        NodeId::System(id) => project.system(id).map_or((280.0, 0.0), |s| {
            match s.kind.is_leaf() && s.kind != SystemKind::Reference {
                true => (320.0, leaf_height(project, s)),
                false => (280.0, system_height(project, s)),
            }
        }),
        NodeId::Class(id) => (352.0, class_height(project, id)),
    };
    (width, (height / GRID).ceil() * GRID)
}

/// Une ligne si le texte y tient à coup sûr, deux sinon : la carte coupe au-delà.
fn line_count(text: &str, sure: usize) -> f32 {
    match text.chars().count() <= sure {
        true => 1.0,
        false => 2.0,
    }
}

/// Action, point d'entrée ou de sortie.
fn leaf_height(project: &Project, system: &System) -> f32 {
    const FRAME: f32 = 26.0;
    const PILL: f32 = 32.0;
    const LINE: f32 = 18.0;
    let room = |height: f32, shown: bool| if shown { height } else { 0.0 };
    let row = |shown: bool| room(LINE, shown);
    // Une ligne pour les valeurs, une pour le texte.
    let io = |direction, text: &str| {
        row(!project.io_values(system.id, direction).is_empty()) + row(!text.is_empty())
    };
    let sent = io(IoDirection::Input, &system.input);
    let received = io(IoDirection::Output, &system.output);
    let inside = match system.kind {
        SystemKind::Task => {
            PILL + 2.0 + row(!system.schedule.is_empty()) + row(!system.recurrence.is_empty())
        }
        SystemKind::HttpEndpoint => PILL + 26.0,
        kind if kind.is_exit_point() => {
            let place = match kind.has_destination() {
                true => &system.destination,
                false => &system.route,
            };
            PILL + 10.0 + 20.0 * line_count(place, 20) + sent + received
        }
        // Une action montre toujours ses deux lignes, vides comprises.
        _ => 15.0 + sent.max(LINE) + received.max(LINE),
    };
    let description = room(36.0, !system.description.is_empty());
    let notes = row(!system.comment.is_empty() || !system.links.is_empty());
    FRAME + 20.0 * line_count(&system.name, 16) + inside + description + notes
}

/// Système, application, système externe ou renvoi.
fn system_height(project: &Project, system: &System) -> f32 {
    let mut height = 92.0 + 23.0 * line_count(&system.name, 12);
    if !system.description.is_empty() {
        height += 61.0;
    }
    match project.fields_applicable_to(system.id).len() {
        0 => {}
        // Trois champs au plus sont affichés, puis leur nombre.
        fields => height += 8.0 + 18.0 * fields.min(4) as f32,
    }
    let children = || project.child_systems(system.id).map(|s| s.kind);
    match children().filter(|k| *k == SystemKind::Action).count() {
        0 => {}
        // De même pour les actions.
        actions => height += 16.0 + 18.0 * actions.min(4) as f32,
    }
    // Points d'entrée et de sortie, chacun sur sa ligne si la place manque. Une application
    // compte aussi ceux de ses descendants : on ne les cherche pas, on garde la place.
    if system.kind == SystemKind::Application || children().any(|k| k.is_leaf()) {
        height += 36.0;
    }
    height
}

fn class_height(project: &Project, id: ClassId) -> f32 {
    const FRAME: f32 = 128.0;
    const ROW: f32 = 17.0;
    // Une signature trop longue prend une ligne par paramètre, plus deux.
    let method_rows = |m: &Method| match project.parameters_of(m.id).len() {
        0 => 1,
        parameters => parameters + 2,
    };
    let methods = project.methods_of(id);
    let rows =
        methods.into_iter().map(method_rows).sum::<usize>() + project.attributes_of(id).len();
    FRAME + ROW * rows as f32
}

/// Une étape du déroulé : ce que le système fait, et ce qui sort du programme.
fn is_step(project: &Project, node: NodeId) -> bool {
    let NodeId::System(id) = node else {
        return false;
    };
    let kind = project.system(id).map(|s| s.kind);
    kind.is_some_and(|k| k == SystemKind::Action || k.is_exit_point())
}

/// Position de chaque nœud de `new`, graphe par graphe, sans toucher aux autres. `order` : couples
/// (avant, après) demandés, entre nœuds d'un même graphe.
pub fn place_nodes(
    project: &Project,
    new: &BTreeSet<NodeId>,
    order: &[(NodeId, NodeId)],
) -> Vec<(NodeId, Position)> {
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
                let (width, height) = node_size(project, node);
                layout::Rect {
                    x: at.x,
                    y: at.y,
                    width,
                    height,
                }
            })
            .collect();
        let sizes: Vec<_> = fresh.iter().map(|&n| node_size(project, n)).collect();
        let nodes = fixed.iter().map(|f| f.0).chain(fresh.iter().copied());
        let rank: BTreeMap<_, _> = nodes.zip(0..).collect();
        let ranked = |(a, b): (NodeId, NodeId)| Some((*rank.get(&a)?, *rank.get(&b)?));
        let edges: Vec<_> = visible_links(project, graph)
            .into_iter()
            .filter_map(ranked)
            .collect();
        let steps = rank.iter().filter(|(node, _)| is_step(project, **node));
        let timeline = Timeline {
            steps: steps.map(|(_, rank)| *rank).collect(),
            order: order.iter().copied().filter_map(ranked).collect(),
        };
        let placed = layout::place_beside_existing(&rects, &sizes, &edges, &timeline);
        let placed = placed.iter().map(|r| Position::new(r.x, r.y));
        out.extend(fresh.into_iter().zip(placed));
    }
    out
}

/// Liens entre les nœuds d'un graphe : dépendances ramenées aux systèmes visibles, et types.
fn visible_links(project: &Project, graph: SystemId) -> BTreeSet<(NodeId, NodeId)> {
    let visible = |system| project.node_representing(graph, system).map(NodeId::System);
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
        .class_member_type_uses()
        .map(|(_, user, used)| (class_node(user), class_node(used)));
    dependencies
        .chain(types)
        .filter_map(|(user, used)| Some((user?, used?)))
        .filter(|(user, used)| user != used)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hauteurs réelles relevées sur les captures d'`archibald-canvas` (cartes à 100 %).
    #[test]
    fn a_leaf_gets_the_room_its_card_takes() {
        let mut project = Project::new("p");
        let mut add = |kind, fill: fn(&mut System)| {
            let mut system = System::new(
                Some(project.root()),
                "Débiter la carte",
                Position::default(),
            );
            system.kind = kind;
            fill(&mut system);
            let node = NodeId::System(system.id);
            project.apply(&ChangeSet(vec![Change::created(system)]));
            node
        };
        let call = add(SystemKind::HttpCall, |s| {
            s.route = "https://api.paiement.exemple/v1/debits".into();
            s.input = "Le montant et la carte.".into();
            s.output = "Payé, ou refusé.".into();
        });
        let file = add(SystemKind::File, |s| {
            s.destination = "factures/{mois}.pdf".into();
            s.input = "La facture.".into();
        });
        let bare = add(SystemKind::Message, |_| {});
        let (_, call) = node_size(&project, call);
        let (_, file) = node_size(&project, file);
        let (width, bare) = node_size(&project, bare);
        assert!(call >= 168.0 && file >= 120.0, "{call} {file}");
        assert!(call > file && file > bare, "{call} {file} {bare}");
        assert_eq!(width, 320.0);
    }
}
