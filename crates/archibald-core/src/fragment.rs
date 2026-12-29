//! Copier, couper et coller des nœuds, d'un système à l'autre ou d'un projet à l'autre.
//!
//! Un [`Fragment`] garde les nœuds copiés avec tout ce qu'ils contiennent. Le coller ne force
//! rien : ce qui n'a plus de sens là où il arrive (une dépendance vers un ancêtre, la valeur d'un
//! champ qui ne s'y applique pas, un type vers une classe absente, une référence dont la cible
//! manque) est laissé de côté ou ramené à un nom. Une référence copiée garde sa cible. La commande
//! obtenue reste soumise aux règles habituelles de [`Workspace::execute`] : un collage qui les
//! enfreindrait (un système ordinaire dans un système externe, une référence au-dessus de sa
//! cible) est refusé en entier.

use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// Marque du texte placé dans le presse-papiers : aucun autre texte n'est pris pour des nœuds.
const CLIPBOARD_MARK: &str = "archibald-fragment";
const CLIPBOARD_VERSION: u32 = 1;
/// Au-delà, le texte n'est pas lu : un presse-papiers peut contenir n'importe quoi.
const MAX_CLIPBOARD_BYTES: usize = 64 << 20;

/// Des nœuds d'un graphe avec tout ce qu'ils contiennent : sous-systèmes, classes et leurs
/// membres, entrées et sorties, champs de métadonnées et valeurs, dépendances qui en partent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fragment {
    /// Racine du projet d'origine.
    pub origin: SystemId,
    /// Nœuds coupés : le premier collage dans le même projet déplace les originaux.
    pub cut: bool,
    /// Les nœuds copiés eux-mêmes, dans l'ordre du choix ; leur contenu suit dans `entities`.
    pub nodes: Vec<NodeId>,
    pub entities: Vec<Entity>,
    /// Nom des classes visées par un type sans être copiées : là où elles manquent, le type
    /// garde ce nom.
    pub outside: Vec<(ClassId, String)>,
}

/// Ce que donne un collage, avant exécution : la commande et ce qu'elle fera apparaître.
#[derive(Clone, Debug, PartialEq)]
pub struct PasteOutcome {
    /// Une seule étape d'annulation.
    pub command: Command,
    /// Les nœuds arrivés dans le graphe, à sélectionner.
    pub nodes: Vec<NodeId>,
    /// Vrai si les originaux ont été déplacés plutôt que copiés.
    pub moved: bool,
}

#[derive(Serialize)]
struct ClipboardText<'a> {
    archibald: &'a str,
    version: u32,
    fragment: &'a Fragment,
}

#[derive(Deserialize)]
struct ReceivedClipboardText {
    archibald: String,
    version: u32,
    fragment: Fragment,
}

impl Fragment {
    /// Copie ces nœuds. Ceux que contient déjà un autre système copié ne sont pas repris une
    /// seconde fois ; la racine, qui ne se copie pas, est ignorée.
    pub fn copy(project: &Project, nodes: &[NodeId]) -> Self {
        let nodes = outermost_nodes(project, nodes);
        let mut systems = Vec::new();
        let mut classes = Vec::new();
        for node in &nodes {
            match node {
                NodeId::System(id) => systems.extend(project.subtree(*id)),
                NodeId::Class(id) => classes.push(*id),
            }
        }
        for id in &systems {
            classes.extend(project.classes_of(*id).map(|c| c.id));
        }

        let mut entities: Vec<Entity> = Vec::new();
        for id in &systems {
            entities.extend(project.entity(EntityId::System(*id)));
            for scope in [MetadataScope::Descendants, MetadataScope::Own] {
                let fields = project.fields_with_scope(*id, scope).into_iter();
                entities.extend(fields.cloned().map(Entity::from));
            }
        }
        for id in &classes {
            entities.extend(project.entity(EntityId::Class(*id)));
            let attributes = project.attributes_of(*id).into_iter();
            entities.extend(attributes.cloned().map(Entity::from));
            for method in project.methods_of(*id) {
                entities.push(method.clone().into());
                let parameters = project.parameters_of(method.id).into_iter();
                entities.extend(parameters.cloned().map(Entity::from));
                entities.extend(project.entity(EntityId::ReturnValue(method.id)));
            }
        }
        for id in &systems {
            for direction in [IoDirection::Input, IoDirection::Output] {
                let values = project.io_values(*id, direction).into_iter();
                entities.extend(values.cloned().map(Entity::from));
            }
        }
        for id in &systems {
            let leaving = project.dependencies_touching(*id).filter(|d| d.from == *id);
            entities.extend(leaving.cloned().map(Entity::from));
            entities.extend(project.values_of_system(*id).cloned().map(Entity::from));
        }

        let copied: HashSet<_> = classes.into_iter().collect();
        let outside: BTreeMap<_, _> = entities
            .iter()
            .flat_map(Entity::typed_classes)
            .filter(|id| !copied.contains(id))
            .filter_map(|id| Some((id, project.class(id)?.name.clone())))
            .collect();
        Self {
            origin: project.root(),
            cut: false,
            nodes,
            entities,
            outside: outside.into_iter().collect(),
        }
    }

    /// Comme [`Fragment::copy`], pour des nœuds à déplacer au premier collage.
    pub fn cut(project: &Project, nodes: &[NodeId]) -> Self {
        Self {
            cut: true,
            ..Self::copy(project, nodes)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Commande qui place le fragment dans `graph`, le coin haut-gauche de l'ensemble en `at`.
    ///
    /// Des nœuds coupés dans ce projet y sont déplacés, s'il en reste ; sinon tout est recréé
    /// avec de nouveaux identifiants, et un nœud qui prendrait un nom déjà porté dans `graph` est
    /// numéroté. `None` si `graph` n'existe pas ou s'il n'y a rien à coller.
    pub fn paste(&self, project: &Project, graph: SystemId, at: Position) -> Option<PasteOutcome> {
        project.system(graph)?;
        if self.cut && self.origin == project.root() {
            let present: Vec<_> = (self.nodes.iter().copied())
                .filter(|n| *n != NodeId::System(project.root()))
                .filter(|n| project.entity((*n).into()).is_some())
                .collect();
            if !present.is_empty() {
                return Some(PasteOutcome {
                    command: move_nodes_command(project, &present, graph, at),
                    nodes: present,
                    moved: true,
                });
            }
        }
        FragmentDuplicator::new(self, project, graph).duplicate_at(at)
    }

    /// Texte à placer dans le presse-papiers.
    pub fn to_text(&self) -> String {
        let clipboard = ClipboardText {
            archibald: CLIPBOARD_MARK,
            version: CLIPBOARD_VERSION,
            fragment: self,
        };
        // Ne peut échouer : aucune table n'a de clé qui ne soit pas du texte. Un texte vide ne
        // serait de toute façon jamais relu comme un fragment.
        serde_json::to_string(&clipboard).unwrap_or_default()
    }

    /// Fragment écrit par [`Fragment::to_text`] ; `None` pour tout autre texte.
    pub fn from_text(text: &str) -> Option<Self> {
        if text.len() > MAX_CLIPBOARD_BYTES {
            return None;
        }
        // Un autre texte est écarté sans être lu en entier.
        let start = text.trim_start().strip_prefix('{')?.trim_start();
        if !start.starts_with("\"archibald\"") {
            return None;
        }
        let received: ReceivedClipboardText = serde_json::from_str(text).ok()?;
        (received.archibald == CLIPBOARD_MARK && received.version == CLIPBOARD_VERSION)
            .then_some(received.fragment)
    }
}

/// Déplace ces nœuds dans `graph` en une étape d'annulation, le coin haut-gauche de l'ensemble
/// en `at` : leurs écarts sont conservés.
pub fn move_nodes_command(
    project: &Project,
    nodes: &[NodeId],
    graph: SystemId,
    at: Position,
) -> Command {
    let mut entities: Vec<_> = (nodes.iter())
        .filter_map(|n| project.entity((*n).into()))
        .collect();
    let shift = Shift::new(entities.iter().filter_map(Entity::position), at);
    for entity in &mut entities {
        match entity {
            Entity::System(system) => system.parent = Some(graph),
            Entity::Class(class) => class.system = graph,
            _ => {}
        }
        if let Some(position) = entity.position_mut() {
            *position = shift.apply(*position);
        }
    }
    Command::Batch(entities.into_iter().map(Command::Update).collect())
}

/// Les nœuds choisis qui existent, sans doublon, sans la racine ni ce que contient un autre
/// système choisi.
fn outermost_nodes(project: &Project, nodes: &[NodeId]) -> Vec<NodeId> {
    let chosen: HashSet<_> = nodes.iter().copied().collect();
    let inside_chosen = |graph| {
        let mut containers = project.ancestors_or_self(graph);
        containers.any(|s| chosen.contains(&NodeId::System(s.id)))
    };
    let mut seen = HashSet::new();
    (nodes.iter().copied())
        .filter(|n| seen.insert(*n))
        .filter(|n| (project.graph_of_node(*n)).is_some_and(|graph| !inside_chosen(graph)))
        .collect()
}

/// Un lien copié est un nouveau lien : il garde sa cible, pas son identifiant.
fn renew_links(links: &mut [ContextLink]) {
    links.iter_mut().for_each(|l| l.id = ContextLinkId::new());
}

/// Translation qui amène le coin haut-gauche d'un ensemble de positions en `at`.
struct Shift {
    x: f32,
    y: f32,
}

impl Shift {
    fn new(positions: impl Iterator<Item = Position>, at: Position) -> Self {
        let corner = positions.fold(None, |corner: Option<Position>, p| {
            Some(corner.map_or(p, |c| Position::new(c.x.min(p.x), c.y.min(p.y))))
        });
        let corner = corner.unwrap_or(at);
        Self {
            x: at.x - corner.x,
            y: at.y - corner.y,
        }
    }

    fn apply(&self, p: Position) -> Position {
        Position::new(p.x + self.x, p.y + self.y)
    }
}

/// `name`, ou suivi du premier numéro libre (`A 2`, `A 3`…) s'il est déjà pris. Un nom déjà
/// numéroté repart de sa racine : la copie de `A 2` devient `A 3`, pas `A 2 2`.
fn free_name(name: &str, taken: &HashSet<String>) -> String {
    if name.trim().is_empty() || !taken.contains(name) {
        return name.to_owned();
    }
    let stem = match name.rsplit_once(' ') {
        Some((stem, n)) if !stem.trim().is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => stem,
        _ => name,
    };
    (2_u32..)
        .map(|n| format!("{stem} {n}"))
        .find(|candidate| !taken.contains(candidate))
        .unwrap_or_else(|| name.to_owned())
}

/// Recrée un fragment avec de nouveaux identifiants. Seul ce que l'on atteint depuis les nœuds
/// copiés est repris : un fragment abîmé (boucle, contenant manquant) ne peut rien ajouter
/// d'incohérent.
///
/// Les tables associent un identifiant d'origine à celui de sa copie. Chaque étape y lit ce que les
/// précédentes ont repris : ce dont le contenant n'y figure pas est laissé de côté.
struct FragmentDuplicator<'a> {
    fragment: &'a Fragment,
    project: &'a Project,
    graph: SystemId,
    /// Entités du fragment ; la première l'emporte si un identifiant y figure deux fois.
    originals: HashMap<EntityId, &'a Entity>,
    systems: HashMap<SystemId, SystemId>,
    classes: HashMap<ClassId, ClassId>,
    methods: HashMap<MethodId, MethodId>,
    attributes: HashMap<AttributeId, AttributeId>,
    fields: HashMap<MetadataFieldId, MetadataFieldId>,
    options: HashMap<MetadataOptionId, MetadataOptionId>,
    /// Dépendances recréées, avec les éléments liés à celles d'origine.
    dependencies: Vec<(Dependency, &'a [EntityId])>,
    commands: Vec<Command>,
}

impl<'a> FragmentDuplicator<'a> {
    fn new(fragment: &'a Fragment, project: &'a Project, graph: SystemId) -> Self {
        Self {
            fragment,
            project,
            graph,
            originals: HashMap::new(),
            systems: HashMap::new(),
            classes: HashMap::new(),
            methods: HashMap::new(),
            attributes: HashMap::new(),
            fields: HashMap::new(),
            options: HashMap::new(),
            dependencies: Vec::new(),
            commands: Vec::new(),
        }
    }

    fn duplicate_at(mut self, at: Position) -> Option<PasteOutcome> {
        let mut entities: Vec<&'a Entity> = Vec::new();
        for entity in &self.fragment.entities {
            if self.originals.insert(entity.id(), entity).is_none() {
                entities.push(entity);
            }
        }
        let mut seen = HashSet::new();
        let nodes: Vec<NodeId> = (self.fragment.nodes.iter().copied())
            .filter(|n| self.originals.contains_key(&(*n).into()) && seen.insert(*n))
            .collect();
        if nodes.is_empty() {
            return None;
        }

        let systems = self.reach_systems(&entities, &nodes);
        self.reach_classes(&entities, &nodes);
        let positions = nodes.iter().filter_map(|n| self.original(*n)?.position());
        let shift = Shift::new(positions, at);
        let names = self.free_names(&nodes);
        self.create_systems(&systems, &names, &shift);
        self.create_fields(&entities);
        self.create_classes(&entities, &names, &shift);
        // Avant les types : la dépendance copiée, et sa description, précède celle qu'un type
        // créerait de lui-même.
        self.create_dependencies(&entities);
        self.create_methods(&entities);
        self.create_typed_members(&entities);
        self.create_metadata_values(&entities);
        // En dernier : une classe peut implémenter une classe copiée après elle.
        self.commands.extend(self.implementations(&entities));
        self.commands.extend(self.linked_elements());

        let copies = nodes.iter().filter_map(|n| match n {
            NodeId::System(id) => self.systems.get(id).copied().map(NodeId::System),
            NodeId::Class(id) => self.classes.get(id).copied().map(NodeId::Class),
        });
        Some(PasteOutcome {
            nodes: copies.collect(),
            command: Command::Batch(self.commands),
            moved: false,
        })
    }

    fn original(&self, node: NodeId) -> Option<&'a Entity> {
        self.originals.get(&node.into()).copied()
    }

    fn create(&mut self, entity: impl Into<Entity>) {
        self.commands.push(Command::Create(entity.into()));
    }

    /// Donne un identifiant aux systèmes atteints, et les rend parents avant enfants.
    fn reach_systems(&mut self, entities: &[&Entity], nodes: &[NodeId]) -> Vec<&'a System> {
        let mut children: HashMap<SystemId, Vec<NodeId>> = HashMap::new();
        for entity in entities {
            if let Entity::System(s) = entity
                && let Some(parent) = s.parent
            {
                children
                    .entry(parent)
                    .or_default()
                    .push(NodeId::System(s.id));
            }
        }
        let mut reached = Vec::new();
        let mut queue: VecDeque<_> = nodes.iter().copied().collect();
        while let Some(node) = queue.pop_front() {
            let Some(Entity::System(system)) = self.original(node) else {
                continue;
            };
            // Une référence garde sa cible : là où celle-ci manque, elle n'a plus de sens.
            let target_missing = (system.target).is_some_and(|t| self.project.system(t).is_none());
            if self.systems.contains_key(&system.id) || target_missing {
                continue;
            }
            self.systems.insert(system.id, SystemId::new());
            reached.push(system);
            queue.extend(children.get(&system.id).into_iter().flatten());
        }
        reached
    }

    fn reach_classes(&mut self, entities: &[&Entity], nodes: &[NodeId]) {
        for entity in entities {
            if let Entity::Class(c) = entity
                && (nodes.contains(&NodeId::Class(c.id)) || self.systems.contains_key(&c.system))
            {
                self.classes.insert(c.id, ClassId::new());
            }
        }
    }

    /// Noms des nœuds copiés, libres dans le graphe d'arrivée. Leur contenu garde les siens.
    fn free_names(&self, nodes: &[NodeId]) -> HashMap<NodeId, String> {
        let systems = self.project.child_systems(self.graph);
        let classes = self.project.classes_of(self.graph);
        let mut taken: HashSet<String> = (systems.map(|s| s.name.clone()))
            .chain(classes.map(|c| c.name.clone()))
            .collect();
        let mut names = HashMap::new();
        for node in nodes {
            let name = self.original(*node).and_then(Entity::name);
            let name = free_name(name.unwrap_or_default(), &taken);
            taken.insert(name.clone());
            names.insert(*node, name);
        }
        names
    }

    fn create_systems(
        &mut self,
        systems: &[&System],
        names: &HashMap<NodeId, String>,
        shift: &Shift,
    ) {
        for original in systems {
            let mut system = (*original).clone();
            system.id = self.systems[&original.id];
            renew_links(&mut system.links);
            if let Some(name) = names.get(&NodeId::System(original.id)) {
                system.parent = Some(self.graph);
                system.name = name.clone();
                system.position = shift.apply(system.position);
            } else {
                system.parent = system.parent.and_then(|p| self.systems.get(&p).copied());
            }
            self.create(system);
        }
    }

    fn create_fields(&mut self, entities: &[&Entity]) {
        for entity in entities {
            if let Entity::MetadataField(original) = entity
                && let Some(owner) = self.systems.get(&original.owner).copied()
            {
                let mut field = original.clone();
                field.id = MetadataFieldId::new();
                field.owner = owner;
                if let MetadataKind::Enumeration(options) = &mut field.kind {
                    for option in options {
                        let fresh = MetadataOptionId::new();
                        self.options.insert(option.id, fresh);
                        option.id = fresh;
                    }
                }
                self.fields.insert(original.id, field.id);
                self.create(field);
            }
        }
    }

    /// Sans ce qu'elles implémentent : voir [`FragmentDuplicator::implementations`].
    fn create_classes(
        &mut self,
        entities: &[&Entity],
        names: &HashMap<NodeId, String>,
        shift: &Shift,
    ) {
        for entity in entities {
            if let Entity::Class(original) = entity
                && let Some(id) = self.classes.get(&original.id).copied()
            {
                let mut class = original.clone();
                class.id = id;
                class.implements.clear();
                renew_links(&mut class.links);
                if let Some(name) = names.get(&NodeId::Class(original.id)) {
                    class.system = self.graph;
                    class.name = name.clone();
                    class.position = shift.apply(class.position);
                } else if let Some(system) = self.systems.get(&original.system) {
                    class.system = *system;
                }
                self.create(class);
            }
        }
    }

    fn create_dependencies(&mut self, entities: &[&'a Entity]) {
        let mut pairs = HashSet::new();
        for entity in entities {
            if let Entity::Dependency(d) = entity
                && let Some(from) = self.systems.get(&d.from).copied()
                && let Some(to) = self.dependency_target(d.to)
                && from != to
                && pairs.insert((from, to))
            {
                let mut copy = Dependency::new(from, to);
                copy.description.clone_from(&d.description);
                self.create(copy.clone());
                self.dependencies.push((copy, &d.linked));
            }
        }
    }

    /// Ce que chaque classe recréée implémente, une fois toutes les classes en place.
    fn implementations(&self, entities: &[&Entity]) -> Vec<Command> {
        let originals = entities.iter().filter_map(|entity| match entity {
            Entity::Class(class) if !class.implements.is_empty() => Some(class),
            _ => None,
        });
        let created = self.commands.iter().filter_map(|command| match command {
            Command::Create(Entity::Class(class)) => Some((class.id, class)),
            _ => None,
        });
        let created: HashMap<ClassId, &Class> = created.collect();
        let implementation = |original: &Class| {
            let copy = self.classes.get(&original.id)?;
            let mut class = (*created.get(copy)?).clone();
            let implemented = original.implements.iter();
            class.implements = implemented.map(|ty| self.retargeted_type(ty)).collect();
            Some(Command::Update(class.into()))
        };
        originals.filter_map(implementation).collect()
    }

    /// Les éléments liés à chaque dépendance recréée : leur copie, ou l'original s'il est ici.
    fn linked_elements(&self) -> Vec<Command> {
        let copy_of = |element: &EntityId| {
            let copy = match element {
                EntityId::System(id) => self.systems.get(id).copied().map(EntityId::System),
                EntityId::Attribute(id) => {
                    self.attributes.get(id).copied().map(EntityId::Attribute)
                }
                EntityId::Method(id) => self.methods.get(id).copied().map(EntityId::Method),
                _ => None,
            };
            copy.or_else(|| self.project.contains(*element).then_some(*element))
        };
        let dependencies = self.dependencies.iter();
        let links = dependencies.filter_map(|(dependency, linked)| {
            let linked: Vec<_> = linked.iter().filter_map(copy_of).collect();
            let copy = Dependency {
                linked,
                ..dependency.clone()
            };
            (!copy.linked.is_empty()).then(|| Command::Update(copy.into()))
        });
        links.collect()
    }

    fn create_methods(&mut self, entities: &[&Entity]) {
        for entity in entities {
            if let Entity::Method(m) = entity
                && let Some(class) = self.classes.get(&m.class).copied()
            {
                let id = MethodId::new();
                self.methods.insert(m.id, id);
                self.create(Method {
                    id,
                    class,
                    ..m.clone()
                });
            }
        }
    }

    fn create_typed_members(&mut self, entities: &[&Entity]) {
        for entity in entities {
            let copy: Option<Entity> = match entity {
                Entity::IoValue(v) => self.systems.get(&v.owner).map(|owner| {
                    IoValue {
                        id: IoValueId::new(),
                        owner: *owner,
                        ..v.clone()
                    }
                    .into()
                }),
                Entity::Attribute(a) => self.classes.get(&a.class).map(|class| {
                    let id = AttributeId::new();
                    self.attributes.insert(a.id, id);
                    Attribute {
                        id,
                        class: *class,
                        ..a.clone()
                    }
                    .into()
                }),
                Entity::Parameter(p) => self.methods.get(&p.method).map(|method| {
                    Parameter {
                        id: ParameterId::new(),
                        method: *method,
                        ..p.clone()
                    }
                    .into()
                }),
                Entity::ReturnValue(r) => self.methods.get(&r.method).map(|method| {
                    ReturnValue {
                        method: *method,
                        ..r.clone()
                    }
                    .into()
                }),
                _ => None,
            };
            if let Some(mut copy) = copy {
                if let Some(spec) = copy.type_spec_mut() {
                    spec.ty = self.retargeted_type(&spec.ty);
                }
                self.create(copy);
            }
        }
    }

    fn create_metadata_values(&mut self, entities: &[&Entity]) {
        for entity in entities {
            if let Entity::MetadataValue(v) = entity
                && let Some(system) = self.systems.get(&v.system).copied()
                && let Some((field, content)) = self.field_and_content(v)
            {
                self.create(MetadataValue {
                    system,
                    field,
                    content,
                });
            }
        }
    }

    /// Cible d'une dépendance copiée : la copie si elle en fait partie, sinon l'original s'il
    /// existe et ne contient pas le graphe d'arrivée.
    fn dependency_target(&self, to: SystemId) -> Option<SystemId> {
        if let Some(copy) = self.systems.get(&to) {
            return Some(*copy);
        }
        let outside = self.project.system(to).is_some();
        (outside && !self.project.is_ancestor_or_self(to, self.graph)).then_some(to)
    }

    /// Chaque classe du type visera sa copie, l'original s'il est dans le projet, ou son nom.
    ///
    /// Récursif : la profondeur d'un type relu est bornée par celle que lit `serde_json`.
    fn retargeted_type(&self, ty: &TypeRef) -> TypeRef {
        match ty {
            TypeRef::Class(id) => match self.classes.get(id) {
                Some(copy) => TypeRef::Class(*copy),
                None if self.project.class(*id).is_some() => TypeRef::Class(*id),
                None => self
                    .class_name(*id)
                    .map_or(TypeRef::Unspecified, TypeRef::External),
            },
            TypeRef::List(item) => TypeRef::List(Box::new(self.retargeted_type(item))),
            TypeRef::Map(key, value) => TypeRef::Map(
                Box::new(self.retargeted_type(key)),
                Box::new(self.retargeted_type(value)),
            ),
            other => other.clone(),
        }
    }

    fn class_name(&self, class: ClassId) -> Option<String> {
        let outside = self.fragment.outside.iter().find(|(id, _)| *id == class);
        let inside = || {
            self.original(NodeId::Class(class))?
                .name()
                .map(str::to_owned)
        };
        outside.map(|(_, name)| name.clone()).or_else(inside)
    }

    /// Champ et contenu d'une valeur copiée, si elle a encore un sens à l'arrivée.
    fn field_and_content(
        &self,
        value: &MetadataValue,
    ) -> Option<(MetadataFieldId, MetadataContent)> {
        if let Some(field) = self.fields.get(&value.field) {
            let content = match &value.content {
                MetadataContent::Option(id) => MetadataContent::Option(*self.options.get(id)?),
                text => text.clone(),
            };
            return Some((*field, content));
        }
        // Un champ venu d'ailleurs : seulement s'il est transmis par un ancêtre du graphe.
        let field = self.project.metadata_field(value.field)?;
        let applies = field.scope == MetadataScope::Descendants
            && self.project.is_ancestor_or_self(field.owner, self.graph)
            && field.kind.accepts(&value.content);
        applies.then(|| (field.id, value.content.clone()))
    }
}
