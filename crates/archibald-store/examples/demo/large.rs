//! Projet volumineux pour mesurer la performance : 2 000 systèmes dont un graphe de 500 nœuds et
//! des chaînes profondes, 5 000 classes. Graine fixe : le même fichier à chaque exécution (aux
//! identifiants près, qui dépendent de l'heure).

use crate::build::Res;
use archibald_core::{
    Attribute, AttributeId, Class, Command, Dependency, DependencyId, Entity, MetadataContent,
    MetadataField, MetadataFieldId, MetadataKind, MetadataOption, MetadataOptionId, MetadataScope,
    Method, MethodId, NodeId, Parameter, ParameterId, Passing, Position, Project, ReturnValue,
    System, SystemId, TypeRef, TypeSpec, Workspace,
};
use archibald_store::{Location, Store};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const SYSTEMS: usize = 2000;
const HUB_CHILDREN: usize = 500;
const CLASSES: usize = 5000;
const SEED: u64 = 0x4152_4348_4942_414C;
const MAX_DEPTH: usize = 16;

const TOPICS: &[&str] = &[
    "Facturation",
    "Catalogue",
    "Commande",
    "Livraison",
    "Stock",
    "Paiement",
    "Client",
    "Fournisseur",
    "Notification",
    "Recherche",
    "Compte",
    "Tarif",
    "Retour",
    "Analyse",
    "Audit",
    "Planning",
];
const PARTS: &[&str] = &[
    "Passerelle",
    "Moteur",
    "Registre",
    "Service",
    "Adaptateur",
    "Fabrique",
    "Cache",
    "File",
    "Contrôleur",
    "Validateur",
    "Synchroniseur",
    "Journal",
];
const FIELDS: &[&str] = &[
    "identifiant",
    "libelle",
    "montant",
    "quantite",
    "statut",
    "creation",
    "reference",
    "priorite",
    "echeance",
    "etiquette",
];
const EXTERNAL: &[&str] = &[
    "String",
    "u64",
    "bool",
    "f64",
    "Vec<u8>",
    "Option<String>",
    "Uuid",
    "i32",
];
const ACTIONS: &[&str] = &[
    "calculer",
    "valider",
    "publier",
    "annuler",
    "rechercher",
    "archiver",
    "relancer",
];

/// Générateur xorshift : suffisant ici, et sans dépendance.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap_or(0)
    }

    fn range(&mut self, low: usize, high: usize) -> usize {
        low + self.below(high - low + 1)
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

struct Node {
    id: SystemId,
    depth: usize,
}

pub fn create(path: &Path) -> Res<()> {
    let mut ws = Workspace::new(Project::new("Plateforme de démonstration (volumineuse)"));
    let root = ws.project().root();
    let mut rng = Rng(SEED);

    // Champ de métadonnées défini à la racine : renseigné sur une partie du graphe central.
    let options: Vec<MetadataOption> = ["Domaine", "Persistance", "Présentation", "Outillage"]
        .iter()
        .map(|label| MetadataOption {
            id: MetadataOptionId::new(),
            label: (*label).into(),
        })
        .collect();
    let layer = MetadataField {
        id: MetadataFieldId::new(),
        owner: root,
        name: "Couche".into(),
        description: "Rôle du système.".into(),
        kind: MetadataKind::Enumeration(options.clone()),
        scope: MetadataScope::Descendants,
        required: false,
        order: 0,
    };
    let layer_id = layer.id;
    ws.execute(Command::Create(layer.into()))?;

    // --- Systèmes ---
    let mut made = 0usize;
    let mut nodes: Vec<Node> = Vec::new();
    let mut graph_nodes: HashMap<SystemId, Vec<NodeId>> = HashMap::new();
    let mut siblings: HashMap<SystemId, Vec<SystemId>> = HashMap::new();
    let mut add_system = |ws: &mut Workspace,
                          rng: &mut Rng,
                          parent: SystemId,
                          _depth: usize,
                          made: &mut usize|
     -> Res<SystemId> {
        let topic = TOPICS[rng.below(TOPICS.len())];
        let part = PARTS[rng.below(PARTS.len())];
        *made += 1;
        let mut system = System::new(
            Some(parent),
            format!("{part} {topic} {made}"),
            Position::default(),
        );
        system.description = format!(
            "Responsable des {} : {}.",
            topic.to_lowercase(),
            part.to_lowercase()
        );
        system.strict_dependencies = rng.chance(5);
        let id = system.id;
        ws.execute(Command::Create(system.into()))?;
        siblings.entry(parent).or_default().push(id);
        graph_nodes
            .entry(parent)
            .or_default()
            .push(NodeId::System(id));
        Ok(id)
    };

    let hub = add_system(&mut ws, &mut rng, root, 1, &mut made)?;
    nodes.push(Node { id: hub, depth: 1 });
    let mut others: Vec<usize> = Vec::new();
    for _ in 0..11 {
        let id = add_system(&mut ws, &mut rng, root, 1, &mut made)?;
        others.push(nodes.len());
        nodes.push(Node { id, depth: 1 });
    }
    let mut hub_children = Vec::new();
    for _ in 0..HUB_CHILDREN {
        let id = add_system(&mut ws, &mut rng, hub, 2, &mut made)?;
        hub_children.push(nodes.len());
        nodes.push(Node { id, depth: 2 });
    }
    let mut last = others[0];
    while made < SYSTEMS {
        // Une fois sur trois on prolonge la dernière branche : des chaînes très profondes.
        let pick = if rng.chance(35) && nodes[last].depth < MAX_DEPTH {
            last
        } else {
            others[rng.below(others.len())]
        };
        if nodes[pick].depth >= MAX_DEPTH {
            continue;
        }
        let (parent, depth) = (nodes[pick].id, nodes[pick].depth + 1);
        let id = add_system(&mut ws, &mut rng, parent, depth, &mut made)?;
        nodes.push(Node { id, depth });
        last = nodes.len() - 1;
        others.push(last);
    }

    // Quelques systèmes du graphe central portent une couche.
    for index in hub_children.iter().step_by(5) {
        let option = &options[rng.below(options.len())];
        ws.execute(Command::SetMetadata {
            system: nodes[*index].id,
            field: layer_id,
            content: Some(MetadataContent::Option(option.id)),
        })?;
    }

    // --- Dépendances entre frères, toujours de l'indice le plus petit au plus grand : aucun cycle ---
    let mut parents: Vec<SystemId> = siblings.keys().copied().collect();
    parents.sort();
    for parent in parents {
        let group = siblings[&parent].clone();
        if group.len() < 2 {
            continue;
        }
        let wanted = if parent == hub { 700 } else { group.len() };
        let mut seen = HashSet::new();
        for _ in 0..wanted {
            let (a, b) = (rng.below(group.len()), rng.below(group.len()));
            if a == b || !seen.insert((a.min(b), a.max(b))) {
                continue;
            }
            let (from, to) = (group[a.min(b)], group[a.max(b)]);
            let description = if rng.chance(70) {
                format!(
                    "Utilise {} pour {}.",
                    FIELDS[rng.below(FIELDS.len())],
                    ACTIONS[rng.below(ACTIONS.len())]
                )
            } else {
                String::new()
            };
            ws.execute(Command::Create(
                Dependency {
                    id: DependencyId::new(),
                    from,
                    to,
                    description,
                }
                .into(),
            ))?;
        }
    }

    // --- Classes ---
    let mut by_system: HashMap<SystemId, Vec<archibald_core::ClassId>> = HashMap::new();
    for number in 0..CLASSES {
        let system = nodes[rng.below(nodes.len())].id;
        let name = format!("{}{}", PARTS[rng.below(PARTS.len())], number + 1);
        let mut class = Class::new(system, name, Position::default());
        class.description = format!(
            "Structure de {}.",
            TOPICS[rng.below(TOPICS.len())].to_lowercase()
        );
        class.attributes_exhaustive = rng.chance(30);
        class.methods_exhaustive = rng.chance(30);
        let class_id = class.id;
        ws.execute(Command::Create(class.into()))?;
        graph_nodes
            .entry(system)
            .or_default()
            .push(NodeId::Class(class_id));
        let known = by_system.entry(system).or_default();
        let spec = |rng: &mut Rng, known: &[archibald_core::ClassId]| TypeSpec {
            ty: if !known.is_empty() && rng.chance(25) {
                TypeRef::Class(known[rng.below(known.len())])
            } else {
                TypeRef::External(EXTERNAL[rng.below(EXTERNAL.len())].into())
            },
            passing: match rng.below(3) {
                0 => Passing::Unspecified,
                1 => Passing::Copy,
                _ => Passing::Reference,
            },
        };
        for order in 0..rng.range(3, 6) {
            let attribute = Attribute {
                id: AttributeId::new(),
                class: class_id,
                name: format!("{}_{}", FIELDS[rng.below(FIELDS.len())], order),
                description: String::new(),
                spec: spec(&mut rng, known),
                order: i32::try_from(order)?,
                comment: String::new(),
            };
            ws.execute(Command::Create(attribute.into()))?;
        }
        for order in 0..rng.range(2, 4) {
            let method = Method {
                id: MethodId::new(),
                class: class_id,
                name: format!("{}_{}", ACTIONS[rng.below(ACTIONS.len())], order),
                description: String::new(),
                order: i32::try_from(order)?,
                comment: String::new(),
            };
            let method_id = method.id;
            ws.execute(Command::Create(method.into()))?;
            for p in 0..rng.below(4) {
                let parameter = Parameter {
                    id: ParameterId::new(),
                    method: method_id,
                    name: format!("{}{}", FIELDS[rng.below(FIELDS.len())], p),
                    description: String::new(),
                    spec: spec(&mut rng, known),
                    order: i32::try_from(p)?,
                    comment: String::new(),
                };
                ws.execute(Command::Create(parameter.into()))?;
            }
            if rng.chance(70) {
                let value = ReturnValue {
                    method: method_id,
                    description: String::new(),
                    spec: spec(&mut rng, known),
                    comment: String::new(),
                };
                ws.execute(Command::Create(Entity::ReturnValue(value)))?;
            }
        }
        known.push(class_id);
    }

    // --- Positions : une grille par graphe, cases assez grandes pour le plus gros nœud ---
    let mut graphs: Vec<_> = graph_nodes.into_iter().collect();
    graphs.sort_by_key(|(id, _)| *id);
    for (_, members) in graphs {
        let columns = ((members.len() as f64 * 1.4).sqrt().ceil() as usize).max(1);
        let moves = members
            .iter()
            .enumerate()
            .map(|(i, node)| {
                let (col, row) = (i % columns, i / columns);
                (
                    *node,
                    Position::new(80.0 + col as f32 * 480.0, 80.0 + row as f32 * 400.0),
                )
            })
            .collect();
        ws.execute(Command::MoveNodes(moves))?;
    }

    Store::create(&Location::Sqlite(path.into()), ws.project())?;
    let deepest = nodes.iter().map(|n| n.depth).max().unwrap_or(0);
    println!("Profondeur maximale : {deepest}");
    Ok(())
}
