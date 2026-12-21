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
const MARK: &str = "archibald-fragment";
const VERSION: u32 = 1;
/// Au-delà, le texte n'est pas lu : un presse-papiers peut contenir n'importe quoi.
const MAX_TEXT: usize = 64 << 20;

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

/// Ce que donne un collage.
#[derive(Clone, Debug, PartialEq)]
pub struct Pasted {
    /// Une seule étape d'annulation.
    pub command: Command,
    /// Les nœuds arrivés dans le graphe, à sélectionner.
    pub nodes: Vec<NodeId>,
    /// Vrai si les originaux ont été déplacés plutôt que copiés.
    pub moved: bool,
}

#[derive(Serialize)]
struct Envelope<'a> {
    archibald: &'a str,
    version: u32,
    fragment: &'a Fragment,
}

#[derive(Deserialize)]
struct Received {
    archibald: String,
    version: u32,
    fragment: Fragment,
}

impl Fragment {
    /// Copie ces nœuds. Ceux que contient déjà un autre système copié ne sont pas repris une
    /// seconde fois ; la racine, qui ne se copie pas, est ignorée.
    pub fn copy(project: &Project, nodes: &[NodeId]) -> Self {
        let nodes = tops(project, nodes);
        let mut systems = Vec::new();
        let mut classes = Vec::new();
        for node in &nodes {
            match node {
                NodeId::System(id) => systems.extend(project.subtree(*id)),
                NodeId::Class(id) => classes.push(*id),
            }
        }
        let held = systems.iter().flat_map(|s| project.classes_of(*s));
        classes.extend(held.map(|c| c.id).collect::<Vec<_>>());

        let mut entities: Vec<Entity> = Vec::new();
        let mut add = |entity: Option<Entity>| entities.extend(entity);
        for id in &systems {
            add(project.system(*id).cloned().map(Entity::from));
            for scope in [MetadataScope::Descendants, MetadataScope::Own] {
                let fields = project.fields_of(*id, scope).into_iter();
                fields.for_each(|f| add(Some(f.clone().into())));
            }
        }
        for id in &classes {
            add(project.class(*id).cloned().map(Entity::from));
            let attributes = project.attributes_of(*id).into_iter();
            attributes.for_each(|a| add(Some(a.clone().into())));
            for method in project.methods_of(*id) {
                add(Some(method.clone().into()));
                let parameters = project.parameters_of(method.id).into_iter();
                parameters.for_each(|p| add(Some(p.clone().into())));
                add(project.return_value(method.id).cloned().map(Entity::from));
            }
        }
        for id in &systems {
            for direction in [IoDirection::Input, IoDirection::Output] {
                let values = project.io_values(*id, direction).into_iter();
                values.for_each(|v| add(Some(v.clone().into())));
            }
        }
        for id in &systems {
            let leaving = project.dependencies_touching(*id).filter(|d| d.from == *id);
            leaving.for_each(|d| add(Some(d.clone().into())));
            let values = project.values_of_system(*id);
            values.for_each(|v| add(Some(v.clone().into())));
        }

        let copied: HashSet<_> = classes.into_iter().collect();
        let outside: BTreeMap<_, _> = entities
            .iter()
            .flat_map(|e| e.type_spec().map(TypeSpec::classes).unwrap_or_default())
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
    pub fn paste(&self, project: &Project, graph: SystemId, at: Position) -> Option<Pasted> {
        project.system(graph)?;
        if self.cut && self.origin == project.root() {
            let present: Vec<_> = (self.nodes.iter().copied())
                .filter(|n| *n != NodeId::System(project.root()))
                .filter(|n| project.get((*n).into()).is_some())
                .collect();
            if !present.is_empty() {
                return Some(Pasted {
                    command: relocate(project, &present, graph, at),
                    nodes: present,
                    moved: true,
                });
            }
        }
        Copier::new(self, project, graph).paste(at)
    }

    /// Texte à placer dans le presse-papiers.
    pub fn to_text(&self) -> String {
        let envelope = Envelope {
            archibald: MARK,
            version: VERSION,
            fragment: self,
        };
        // Ne peut échouer : aucune table n'a de clé qui ne soit pas du texte. Un texte vide ne
        // serait de toute façon jamais relu comme un fragment.
        serde_json::to_string(&envelope).unwrap_or_default()
    }

    /// Fragment écrit par [`Fragment::to_text`] ; `None` pour tout autre texte.
    pub fn from_text(text: &str) -> Option<Self> {
        if text.len() > MAX_TEXT {
            return None;
        }
        // Un autre texte est écarté sans être lu en entier.
        let start = text.trim_start().strip_prefix('{')?.trim_start();
        if !start.starts_with("\"archibald\"") {
            return None;
        }
        let received: Received = serde_json::from_str(text).ok()?;
        (received.archibald == MARK && received.version == VERSION).then_some(received.fragment)
    }
}

/// Déplace ces nœuds dans `graph` en une étape d'annulation, le coin haut-gauche de l'ensemble
/// en `at` : leurs écarts sont conservés.
pub fn relocate(project: &Project, nodes: &[NodeId], graph: SystemId, at: Position) -> Command {
    let placed: Vec<_> = nodes
        .iter()
        .filter_map(|n| Some((*n, position_of(project, *n)?)))
        .collect();
    let shift = Shift::new(placed.iter().map(|(_, p)| *p), at);
    let updates = placed.into_iter().filter_map(|(node, position)| {
        let position = shift.apply(position);
        let entity: Entity = match node {
            NodeId::System(id) => System {
                parent: Some(graph),
                position,
                ..project.system(id)?.clone()
            }
            .into(),
            NodeId::Class(id) => Class {
                system: graph,
                position,
                ..project.class(id)?.clone()
            }
            .into(),
        };
        Some(Command::Update(entity))
    });
    Command::Batch(updates.collect())
}

fn position_of(project: &Project, node: NodeId) -> Option<Position> {
    match node {
        NodeId::System(id) => project.system(id).map(|s| s.position),
        NodeId::Class(id) => project.class(id).map(|c| c.position),
    }
}

/// Les nœuds choisis qui existent, sans doublon, sans la racine ni ce que contient un autre
/// système choisi.
fn tops(project: &Project, nodes: &[NodeId]) -> Vec<NodeId> {
    let chosen: HashSet<_> = nodes
        .iter()
        .filter_map(|n| match n {
            NodeId::System(id) => Some(*id),
            NodeId::Class(_) => None,
        })
        .collect();
    let mut seen = HashSet::new();
    let place = |node: &NodeId| match node {
        NodeId::System(id) => project.system(*id).and_then(|s| s.parent),
        NodeId::Class(id) => project.class(*id).map(|c| c.system),
    };
    (nodes.iter().copied())
        .filter(|n| seen.insert(*n))
        .filter(|n| {
            place(n).is_some_and(|place| {
                !project
                    .ancestors_or_self(place)
                    .any(|s| chosen.contains(&s.id))
            })
        })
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
struct Copier<'a> {
    fragment: &'a Fragment,
    project: &'a Project,
    graph: SystemId,
    systems: HashMap<SystemId, SystemId>,
    classes: HashMap<ClassId, ClassId>,
    methods: HashMap<MethodId, MethodId>,
    fields: HashMap<MetadataFieldId, MetadataFieldId>,
    options: HashMap<MetadataOptionId, MetadataOptionId>,
}

impl<'a> Copier<'a> {
    fn new(fragment: &'a Fragment, project: &'a Project, graph: SystemId) -> Self {
        Self {
            fragment,
            project,
            graph,
            systems: HashMap::new(),
            classes: HashMap::new(),
            methods: HashMap::new(),
            fields: HashMap::new(),
            options: HashMap::new(),
        }
    }

    fn paste(mut self, at: Position) -> Option<Pasted> {
        let entities = &self.fragment.entities;
        let systems: HashMap<_, _> = entities
            .iter()
            .rev()
            .filter_map(|e| match e {
                Entity::System(s) => Some((s.id, s)),
                _ => None,
            })
            .collect();
        let classes: HashMap<_, _> = entities
            .iter()
            .rev()
            .filter_map(|e| match e {
                Entity::Class(c) => Some((c.id, c)),
                _ => None,
            })
            .collect();
        let mut seen = HashSet::new();
        let tops: Vec<NodeId> = (self.fragment.nodes.iter().copied())
            .filter(|n| match n {
                NodeId::System(id) => systems.contains_key(id),
                NodeId::Class(id) => classes.contains_key(id),
            })
            .filter(|n| seen.insert(*n))
            .collect();
        if tops.is_empty() {
            return None;
        }

        // Les systèmes atteints, parents avant enfants.
        let mut children: HashMap<SystemId, Vec<SystemId>> = HashMap::new();
        for e in entities {
            if let Entity::System(s) = e
                && let Some(parent) = s.parent
            {
                children.entry(parent).or_default().push(s.id);
            }
        }
        let mut order = Vec::new();
        let mut queue: VecDeque<_> = (tops.iter())
            .filter_map(|n| match n {
                NodeId::System(id) => Some(*id),
                NodeId::Class(_) => None,
            })
            .collect();
        while let Some(id) = queue.pop_front() {
            if self.systems.contains_key(&id) {
                continue;
            }
            // Une référence garde sa cible : là où celle-ci manque, elle n'a plus de sens.
            let target = systems.get(&id).and_then(|s| s.target);
            if target.is_some_and(|t| self.project.system(t).is_none()) {
                continue;
            }
            self.systems.insert(id, SystemId::new());
            order.push(id);
            queue.extend(children.get(&id).into_iter().flatten().copied());
        }
        for e in entities {
            if let Entity::Class(c) = e {
                let top = tops.contains(&NodeId::Class(c.id));
                if (top || self.systems.contains_key(&c.system))
                    && !self.classes.contains_key(&c.id)
                {
                    self.classes.insert(c.id, ClassId::new());
                }
            }
        }

        // Les nœuds copiés arrivent ensemble à `at`, sous des noms libres dans le graphe.
        let mut taken: HashSet<String> = (self.project.child_systems(self.graph))
            .map(|s| s.name.clone())
            .chain(self.project.classes_of(self.graph).map(|c| c.name.clone()))
            .collect();
        let positions = tops.iter().filter_map(|n| match n {
            NodeId::System(id) => systems.get(id).map(|s| s.position),
            NodeId::Class(id) => classes.get(id).map(|c| c.position),
        });
        let shift = Shift::new(positions, at);
        let mut arrivals = HashMap::new();
        for node in &tops {
            let name = match node {
                NodeId::System(id) => systems.get(id).map(|s| &s.name),
                NodeId::Class(id) => classes.get(id).map(|c| &c.name),
            };
            let name = free_name(name.map_or("", |n| n.as_str()), &taken);
            taken.insert(name.clone());
            arrivals.insert(*node, name);
        }

        let mut commands = Vec::new();
        let mut create = |entity: Entity| commands.push(Command::Create(entity));
        for id in &order {
            let Some(original) = systems.get(id) else {
                continue;
            };
            let mut system = (*original).clone();
            system.id = self.systems[id];
            renew_links(&mut system.links);
            match arrivals.get(&NodeId::System(*id)) {
                Some(name) => {
                    system.parent = Some(self.graph);
                    system.name = name.clone();
                    system.position = shift.apply(system.position);
                }
                None => system.parent = system.parent.and_then(|p| self.systems.get(&p).copied()),
            }
            create(system.into());
        }
        for e in entities {
            if let Entity::MetadataField(f) = e
                && let Some(owner) = self.systems.get(&f.owner).copied()
                && !self.fields.contains_key(&f.id)
            {
                let mut field = f.clone();
                field.id = MetadataFieldId::new();
                field.owner = owner;
                if let MetadataKind::Enumeration(options) = &mut field.kind {
                    for option in options {
                        let fresh = MetadataOptionId::new();
                        self.options.insert(option.id, fresh);
                        option.id = fresh;
                    }
                }
                self.fields.insert(f.id, field.id);
                create(field.into());
            }
        }
        let mut created = HashSet::new();
        for e in entities {
            if let Entity::Class(c) = e
                && let Some(id) = self.classes.get(&c.id).copied()
                && created.insert(id)
            {
                let mut class = c.clone();
                class.id = id;
                renew_links(&mut class.links);
                match arrivals.get(&NodeId::Class(c.id)) {
                    Some(name) => {
                        class.system = self.graph;
                        class.name = name.clone();
                        class.position = shift.apply(class.position);
                    }
                    None => match self.systems.get(&c.system) {
                        Some(system) => class.system = *system,
                        None => continue,
                    },
                }
                create(class.into());
            }
        }
        // Avant les types : la dépendance copiée, et sa description, précède celle qu'un type
        // créerait de lui-même.
        let mut pairs = HashSet::new();
        for e in entities {
            if let Entity::Dependency(d) = e
                && let Some(from) = self.systems.get(&d.from).copied()
                && let Some(to) = self.target(d.to)
                && from != to
                && pairs.insert((from, to))
            {
                create(
                    Dependency {
                        id: DependencyId::new(),
                        from,
                        to,
                        description: d.description.clone(),
                    }
                    .into(),
                );
            }
        }
        for e in entities {
            if let Entity::Method(m) = e
                && let Some(class) = self.classes.get(&m.class).copied()
                && !self.methods.contains_key(&m.id)
            {
                let id = MethodId::new();
                self.methods.insert(m.id, id);
                create(
                    Method {
                        id,
                        class,
                        ..m.clone()
                    }
                    .into(),
                );
            }
        }
        let mut members = HashSet::new();
        let mut values = HashSet::new();
        for e in entities {
            match e {
                Entity::IoValue(v) => {
                    if let Some(owner) = self.systems.get(&v.owner).copied()
                        && members.insert(EntityId::IoValue(v.id))
                    {
                        create(
                            IoValue {
                                id: IoValueId::new(),
                                owner,
                                spec: self.retype(&v.spec),
                                ..v.clone()
                            }
                            .into(),
                        );
                    }
                }
                Entity::Attribute(a) => {
                    if let Some(class) = self.classes.get(&a.class).copied()
                        && members.insert(EntityId::Attribute(a.id))
                    {
                        create(
                            Attribute {
                                id: AttributeId::new(),
                                class,
                                spec: self.retype(&a.spec),
                                ..a.clone()
                            }
                            .into(),
                        );
                    }
                }
                Entity::Parameter(p) => {
                    if let Some(method) = self.methods.get(&p.method).copied()
                        && members.insert(EntityId::Parameter(p.id))
                    {
                        create(
                            Parameter {
                                id: ParameterId::new(),
                                method,
                                spec: self.retype(&p.spec),
                                ..p.clone()
                            }
                            .into(),
                        );
                    }
                }
                Entity::ReturnValue(r) => {
                    if let Some(method) = self.methods.get(&r.method).copied()
                        && members.insert(EntityId::ReturnValue(method))
                    {
                        create(
                            ReturnValue {
                                method,
                                spec: self.retype(&r.spec),
                                ..r.clone()
                            }
                            .into(),
                        );
                    }
                }
                _ => {}
            }
        }
        for e in entities {
            if let Entity::MetadataValue(v) = e
                && let Some(system) = self.systems.get(&v.system).copied()
                && let Some((field, content)) = self.value(v)
                && values.insert((system, field))
            {
                create(
                    MetadataValue {
                        system,
                        field,
                        content,
                    }
                    .into(),
                );
            }
        }

        let nodes = tops
            .iter()
            .filter_map(|n| match n {
                NodeId::System(id) => self.systems.get(id).copied().map(NodeId::System),
                NodeId::Class(id) => self.classes.get(id).copied().map(NodeId::Class),
            })
            .collect();
        Some(Pasted {
            command: Command::Batch(commands),
            nodes,
            moved: false,
        })
    }

    /// Cible d'une dépendance copiée : la copie si elle en fait partie, sinon l'original s'il
    /// existe et ne contient pas le graphe d'arrivée.
    fn target(&self, to: SystemId) -> Option<SystemId> {
        if let Some(copy) = self.systems.get(&to) {
            return Some(*copy);
        }
        let outside = self.project.system(to).is_some();
        (outside && !self.project.is_ancestor_or_self(to, self.graph)).then_some(to)
    }

    /// Chaque classe du type visera sa copie, l'original s'il est dans le projet, ou son nom.
    fn retype(&self, spec: &TypeSpec) -> TypeSpec {
        TypeSpec {
            ty: self.retype_ref(&spec.ty),
            passing: spec.passing,
        }
    }

    /// Récursif : la profondeur d'un type relu est bornée par celle que lit `serde_json`.
    fn retype_ref(&self, ty: &TypeRef) -> TypeRef {
        match ty {
            TypeRef::Class(id) => match self.classes.get(id) {
                Some(copy) => TypeRef::Class(*copy),
                None if self.project.class(*id).is_some() => TypeRef::Class(*id),
                None => self
                    .name_of(*id)
                    .map_or(TypeRef::Unspecified, TypeRef::External),
            },
            TypeRef::List(item) => TypeRef::List(Box::new(self.retype_ref(item))),
            TypeRef::Map(key, value) => TypeRef::Map(
                Box::new(self.retype_ref(key)),
                Box::new(self.retype_ref(value)),
            ),
            other => other.clone(),
        }
    }

    fn name_of(&self, class: ClassId) -> Option<String> {
        let outside = self.fragment.outside.iter().find(|(id, _)| *id == class);
        let inside = || {
            self.fragment.entities.iter().find_map(|e| match e {
                Entity::Class(c) if c.id == class => Some(c.name.clone()),
                _ => None,
            })
        };
        outside.map(|(_, name)| name.clone()).or_else(inside)
    }

    /// Champ et contenu d'une valeur copiée, si elle a encore un sens à l'arrivée.
    fn value(&self, value: &MetadataValue) -> Option<(MetadataFieldId, MetadataContent)> {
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
