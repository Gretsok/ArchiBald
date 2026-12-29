//! Projet volumineux pour mesurer la performance : 2 000 systèmes dont un graphe de 500 nœuds et
//! des chaînes profondes, 5 000 classes, ou un multiple. Graine fixe : le même fichier à chaque exécution (aux
//! identifiants près, qui dépendent de l'heure).

use crate::builder::{DemoResult, metadata_option};
use archibald_core::{
    Attribute, AttributeId, Class, ClassId, Command, Dependency, DependencyId, MetadataContent,
    MetadataField, MetadataFieldId, MetadataKind, MetadataScope, Method, MethodId, NodeId,
    Parameter, ParameterId, Passing, Position, Project, ReturnValue, System, SystemId, TypeRef,
    TypeSpec, Workspace,
};
use archibald_store::{Location, Store};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

const SYSTEMS: usize = 2000;
const HUB_CHILDREN: usize = 500;
const CLASSES: usize = 5000;
const SEED: u64 = 0x4152_4348_4942_414C;
const MAX_DEPTH: usize = 16;

// Un mot par valeur.
const TOPICS: &str = "Facturation Catalogue Commande Livraison Stock Paiement Client Fournisseur \
                      Notification Recherche Compte Tarif Retour Analyse Audit Planning";
const PARTS: &str = "Passerelle Moteur Registre Service Adaptateur Fabrique Cache File Contrôleur \
                     Validateur Synchroniseur Journal";
const MEMBERS: &str = "identifiant libelle montant quantite statut creation reference priorite \
                       echeance etiquette";
const EXTERNAL_TYPES: &str = "String u64 bool f64 Vec<u8> Option<String> Uuid i32";
const ACTIONS: &str = "calculer valider publier annuler rechercher archiver relancer";

/// Générateur xorshift : suffisant ici, et sans dépendance.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap_or(0)
    }

    fn between(&mut self, low: usize, high: usize) -> usize {
        low + self.below(high - low + 1)
    }

    fn is_drawn(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a, T>(&mut self, values: &'a [T]) -> &'a T {
        &values[self.below(values.len())]
    }

    fn word(&mut self, words: &'static str) -> &'static str {
        let words: Vec<&str> = words.split(' ').collect();
        self.pick(&words)
    }
}

struct PlacedSystem {
    id: SystemId,
    depth: usize,
}

struct Generator {
    /// Multiple des tailles ci-dessus.
    factor: usize,
    workspace: Workspace,
    random: Random,
    systems: Vec<PlacedSystem>,
    /// Contenu de chaque graphe, dans l'ordre de création.
    graphs: BTreeMap<SystemId, Vec<NodeId>>,
}

pub fn create(path: &Path, factor: usize) -> DemoResult<()> {
    let project = Project::new("Plateforme de démonstration (volumineuse)");
    let mut generator = Generator {
        factor,
        workspace: Workspace::new(project),
        random: Random(SEED),
        systems: Vec::new(),
        graphs: BTreeMap::new(),
    };
    generator.create_systems()?;
    generator.create_dependencies()?;
    generator.create_classes()?;
    generator.arrange_in_grids()?;
    Store::create(
        &Location::Sqlite(path.into()),
        generator.workspace.project(),
    )?;
    let deepest = generator.systems.iter().map(|s| s.depth).max();
    println!("Profondeur maximale : {}", deepest.unwrap_or(0));
    Ok(())
}

impl Generator {
    fn execute(&mut self, command: Command) -> DemoResult<()> {
        self.workspace.execute(command)?;
        Ok(())
    }

    /// Rend l'indice du système dans `systems`.
    fn create_system(&mut self, parent: SystemId, depth: usize) -> DemoResult<usize> {
        let topic = self.random.word(TOPICS);
        let part = self.random.word(PARTS);
        let number = self.systems.len() + 1;
        let name = format!("{part} {topic} {number}");
        let mut system = System::new(Some(parent), name, Position::default());
        system.description = format!(
            "Responsable des {} : {}.",
            topic.to_lowercase(),
            part.to_lowercase()
        );
        system.strict_dependencies = self.random.is_drawn(5);
        let id = system.id;
        self.execute(Command::Create(system.into()))?;
        let graph = self.graphs.entry(parent).or_default();
        graph.push(NodeId::System(id));
        self.systems.push(PlacedSystem { id, depth });
        Ok(number - 1)
    }

    /// Un graphe central très large (le premier système), puis des branches de profondeur inégale.
    fn create_systems(&mut self) -> DemoResult<()> {
        let root = self.workspace.project().root();
        // Champ défini à la racine : renseigné sur une partie du graphe central.
        let layers = ["Domaine", "Persistance", "Présentation", "Outillage"].map(metadata_option);
        let layer = MetadataField {
            id: MetadataFieldId::new(),
            owner: root,
            name: "Couche".into(),
            description: "Rôle du système.".into(),
            kind: MetadataKind::Enumeration(layers.to_vec()),
            scope: MetadataScope::Descendants,
            required: false,
            order: 0,
        };
        let layer_id = layer.id;
        self.execute(Command::Create(layer.into()))?;

        let hub = self.create_system(root, 1)?;
        let mut branches = Vec::new();
        for _ in 0..11 {
            branches.push(self.create_system(root, 1)?);
        }
        let mut hub_children = Vec::new();
        for _ in 0..HUB_CHILDREN * self.factor {
            hub_children.push(self.create_system(self.systems[hub].id, 2)?);
        }
        let mut last = branches[0];
        while self.systems.len() < SYSTEMS * self.factor {
            // Une fois sur trois on prolonge la dernière branche : des chaînes très profondes.
            let parent = if self.random.is_drawn(35) && self.systems[last].depth < MAX_DEPTH {
                last
            } else {
                *self.random.pick(&branches)
            };
            let PlacedSystem { id, depth } = self.systems[parent];
            if depth < MAX_DEPTH {
                last = self.create_system(id, depth + 1)?;
                branches.push(last);
            }
        }
        for child in hub_children.into_iter().step_by(5) {
            let option = self.random.pick(&layers).id;
            self.execute(Command::SetMetadata {
                system: self.systems[child].id,
                field: layer_id,
                content: Some(MetadataContent::Option(option)),
            })?;
        }
        Ok(())
    }

    /// Entre frères, toujours de l'indice le plus petit au plus grand : aucun cycle.
    fn create_dependencies(&mut self) -> DemoResult<()> {
        let hub = self.systems[0].id;
        for (parent, siblings) in self.graphs.clone() {
            if siblings.len() < 2 {
                continue;
            }
            let attempts = if parent == hub {
                700 * self.factor
            } else {
                siblings.len()
            };
            let mut linked = HashSet::new();
            for _ in 0..attempts {
                let a = self.random.below(siblings.len());
                let b = self.random.below(siblings.len());
                let (from, to) = (a.min(b), a.max(b));
                if from == to || !linked.insert((from, to)) {
                    continue;
                }
                // Aucune classe n'existe encore : les graphes ne contiennent que des systèmes.
                let (NodeId::System(from), NodeId::System(to)) = (siblings[from], siblings[to])
                else {
                    continue;
                };
                let description = if self.random.is_drawn(70) {
                    let member = self.random.word(MEMBERS);
                    format!("Utilise {member} pour {}.", self.random.word(ACTIONS))
                } else {
                    String::new()
                };
                let dependency = Dependency {
                    id: DependencyId::new(),
                    from,
                    to,
                    description,
                    linked: Vec::new(),
                };
                self.execute(Command::Create(dependency.into()))?;
            }
        }
        Ok(())
    }

    fn create_classes(&mut self) -> DemoResult<()> {
        for number in 1..=CLASSES * self.factor {
            let index = self.random.below(self.systems.len());
            let system = self.systems[index].id;
            let name = format!("{}{number}", self.random.word(PARTS));
            let mut class = Class::new(system, name, Position::default());
            let topic = self.random.word(TOPICS).to_lowercase();
            class.description = format!("Structure de {topic}.");
            class.attributes_exhaustive = self.random.is_drawn(30);
            class.methods_exhaustive = self.random.is_drawn(30);
            let id = class.id;
            self.execute(Command::Create(class.into()))?;
            let graph = self.graphs.entry(system).or_default();
            // Un type ne vise que les classes déjà complètes du même graphe.
            let neighbors: Vec<ClassId> = graph
                .iter()
                .filter_map(|node| match node {
                    NodeId::Class(id) => Some(*id),
                    NodeId::System(_) => None,
                })
                .collect();
            graph.push(NodeId::Class(id));
            self.create_members(id, &neighbors)?;
        }
        Ok(())
    }

    fn create_members(&mut self, class: ClassId, neighbors: &[ClassId]) -> DemoResult<()> {
        for order in 0..self.random.between(3, 6) {
            let attribute = Attribute {
                id: AttributeId::new(),
                class,
                name: format!("{}_{order}", self.random.word(MEMBERS)),
                description: String::new(),
                spec: self.random_type_spec(neighbors),
                order: i32::try_from(order)?,
                comment: String::new(),
            };
            self.execute(Command::Create(attribute.into()))?;
        }
        for order in 0..self.random.between(2, 4) {
            let method = Method {
                id: MethodId::new(),
                class,
                name: format!("{}_{order}", self.random.word(ACTIONS)),
                description: String::new(),
                order: i32::try_from(order)?,
                comment: String::new(),
            };
            let method_id = method.id;
            self.execute(Command::Create(method.into()))?;
            for order in 0..self.random.below(4) {
                let parameter = Parameter {
                    id: ParameterId::new(),
                    method: method_id,
                    name: format!("{}{order}", self.random.word(MEMBERS)),
                    description: String::new(),
                    spec: self.random_type_spec(neighbors),
                    order: i32::try_from(order)?,
                    comment: String::new(),
                };
                self.execute(Command::Create(parameter.into()))?;
            }
            if self.random.is_drawn(70) {
                let value = ReturnValue {
                    method: method_id,
                    description: String::new(),
                    spec: self.random_type_spec(neighbors),
                    comment: String::new(),
                };
                self.execute(Command::Create(value.into()))?;
            }
        }
        Ok(())
    }

    fn random_type_spec(&mut self, neighbors: &[ClassId]) -> TypeSpec {
        let ty = if !neighbors.is_empty() && self.random.is_drawn(25) {
            TypeRef::Class(*self.random.pick(neighbors))
        } else {
            TypeRef::External(self.random.word(EXTERNAL_TYPES).into())
        };
        let passings = [Passing::Unspecified, Passing::Copy, Passing::Reference];
        TypeSpec {
            ty,
            passing: *self.random.pick(&passings),
        }
    }

    /// Une grille par graphe, aux cases assez grandes pour le plus gros nœud.
    fn arrange_in_grids(&mut self) -> DemoResult<()> {
        for nodes in self.graphs.clone().into_values() {
            let columns = ((nodes.len() as f64 * 1.4).sqrt().ceil() as usize).max(1);
            let moves = (0..).zip(nodes).map(|(i, node): (usize, _)| {
                let (column, row) = (i % columns, i / columns);
                let x = 80.0 + column as f32 * 480.0;
                (node, Position::new(x, 80.0 + row as f32 * 400.0))
            });
            self.execute(Command::MoveNodes(moves.collect()))?;
        }
        Ok(())
    }
}
