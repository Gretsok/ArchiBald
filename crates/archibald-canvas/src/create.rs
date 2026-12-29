//! Commandes émises par le graphe : création, liens, suppression.

use crate::{
    CanvasEvent, CanvasInput, CanvasState, Selection,
    geometry::{clamp_position, free_spot, snap_pos},
};
use archibald_core::{
    Attribute, AttributeId, Class, ClassId, ClassKind, Command, Dependency, DependencyId, Entity,
    Method, MethodId, NodeId, Position, Project, System, SystemId, SystemKind, TypeSpec,
};
use egui::{Pos2, Rect, Vec2, vec2};
use std::collections::HashSet;

/// Encombrement d'un nœud tout juste créé.
const NEW_SYSTEM: Vec2 = vec2(200.0, 80.0);
const NEW_CLASS: Vec2 = vec2(176.0, 80.0);
/// Encombrement supposé d'un nœud d'un graphe qui n'est pas affiché.
pub(crate) const SUPPOSED_SYSTEM: Vec2 = vec2(240.0, 140.0);
const SUPPOSED_CLASS: Vec2 = vec2(240.0, 200.0);

/// Genre de nœud que le graphe propose de créer. Un renvoi demande en plus une cible : le graphe
/// le signale (`CanvasEvent::NewReference`) et l'application la fait choisir.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NewNode {
    System(SystemKind),
    Class(ClassKind),
}

/// Famille d'un nœud à créer : les menus les séparent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NewNodeGroup {
    /// Les plus courants.
    Main,
    /// Applications et systèmes externes.
    Scope,
    EntryPoints,
    ExitPoints,
    /// Structures, énumérations, interfaces et traits.
    Data,
    Reference,
}

impl NewNodeGroup {
    /// Titre de la famille (clé de traduction), là où les noms seuls ne suffisent pas : « Nouveau
    /// fichier » ne dit pas qu'il s'agit d'une sortie.
    pub fn title_key(self) -> Option<&'static str> {
        match self {
            Self::EntryPoints => Some("node.menu_entry_points"),
            Self::ExitPoints => Some("node.menu_exit_points"),
            Self::Main | Self::Scope | Self::Data | Self::Reference => None,
        }
    }
}

impl NewNode {
    /// Dans l'ordre des menus : les plus courants d'abord, chaque famille d'un seul tenant, les
    /// sorties juste après les entrées.
    pub const ALL: [Self; 16] = [
        Self::System(SystemKind::Standard),
        Self::Class(ClassKind::Class),
        Self::System(SystemKind::Action),
        Self::System(SystemKind::Application),
        Self::System(SystemKind::External),
        Self::System(SystemKind::Task),
        Self::System(SystemKind::HttpEndpoint),
        Self::System(SystemKind::HttpCall),
        Self::System(SystemKind::File),
        Self::System(SystemKind::Message),
        Self::System(SystemKind::Notification),
        Self::Class(ClassKind::Struct),
        Self::Class(ClassKind::Enumeration),
        Self::Class(ClassKind::Interface),
        Self::Class(ClassKind::Trait),
        Self::System(SystemKind::Reference),
    ];

    /// Nom donné au nœud créé (clé de traduction), qui sert aussi d'entrée de menu.
    pub fn name_key(self) -> &'static str {
        match self {
            Self::System(SystemKind::Standard) => "canvas.new_system",
            Self::System(SystemKind::Reference) => "node.new_reference",
            Self::System(SystemKind::Application) => "node.new_application",
            Self::System(SystemKind::External) => "node.new_external",
            Self::System(SystemKind::Action) => "node.new_action",
            Self::System(SystemKind::Task) => "node.new_task",
            Self::System(SystemKind::HttpEndpoint) => "node.new_endpoint",
            Self::System(SystemKind::HttpCall) => "node.new_http_call",
            Self::System(SystemKind::File) => "node.new_file",
            Self::System(SystemKind::Message) => "node.new_message",
            Self::System(SystemKind::Notification) => "node.new_notification",
            Self::Class(ClassKind::Class) => "canvas.new_class",
            Self::Class(ClassKind::Struct) => "node.new_struct",
            Self::Class(ClassKind::Enumeration) => "node.new_enum",
            Self::Class(ClassKind::Interface) => "node.new_interface",
            Self::Class(ClassKind::Trait) => "node.new_trait",
        }
    }

    pub fn group(self) -> NewNodeGroup {
        match self {
            Self::System(SystemKind::Standard | SystemKind::Action)
            | Self::Class(ClassKind::Class) => NewNodeGroup::Main,
            Self::System(SystemKind::Application | SystemKind::External) => NewNodeGroup::Scope,
            Self::System(SystemKind::Task | SystemKind::HttpEndpoint) => NewNodeGroup::EntryPoints,
            Self::System(
                SystemKind::HttpCall
                | SystemKind::File
                | SystemKind::Message
                | SystemKind::Notification,
            ) => NewNodeGroup::ExitPoints,
            Self::System(SystemKind::Reference) => NewNodeGroup::Reference,
            Self::Class(
                ClassKind::Struct
                | ClassKind::Enumeration
                | ClassKind::Interface
                | ClassKind::Trait,
            ) => NewNodeGroup::Data,
        }
    }

    /// Touche du graphe qui le crée directement.
    pub fn shortcut(self) -> &'static str {
        match self {
            Self::System(SystemKind::Standard) => "S",
            Self::Class(ClassKind::Class) => "C",
            Self::System(SystemKind::Action) => "A",
            _ => "",
        }
    }

    fn size(self) -> Vec2 {
        match self {
            Self::System(_) => NEW_SYSTEM,
            Self::Class(_) => NEW_CLASS,
        }
    }
}

/// Ce qu'on peut créer dans le graphe de `graph`, selon les règles de son genre : rien n'est
/// proposé qui serait refusé.
pub fn creatable_nodes(project: &Project, graph: SystemId) -> Vec<NewNode> {
    let Some(kind) = project.system(graph).map(|s| s.kind) else {
        return Vec::new();
    };
    let allowed = |new: &NewNode| match *new {
        NewNode::System(child) => kind.accepts_child(child),
        NewNode::Class(_) => kind.accepts_classes(),
    };
    NewNode::ALL.into_iter().filter(allowed).collect()
}

impl CanvasState {
    /// Crée un système dans un emplacement libre près du centre de la vue, le sélectionne et
    /// demande son nom. Là où un système classique est refusé (dans un système externe), crée le
    /// premier genre permis ; rien si aucun ne l'est.
    pub fn create_system(&mut self, input: &CanvasInput<'_>) -> Vec<CanvasEvent> {
        let allowed = creatable_nodes(input.project, input.graph);
        let found = allowed
            .into_iter()
            .find(|n| matches!(n, NewNode::System(_)));
        found.map_or_else(Vec::new, |new| self.create_node(input, new))
    }

    /// Comme [`CanvasState::create_system`], pour une classe ; rien là où une classe est refusée.
    pub fn create_class(&mut self, input: &CanvasInput<'_>) -> Vec<CanvasEvent> {
        self.create_node(input, NewNode::Class(ClassKind::Class))
    }

    /// Crée un nœud de ce genre près du centre de la vue ; rien s'il est refusé ici.
    pub fn create_node(&mut self, input: &CanvasInput<'_>, new: NewNode) -> Vec<CanvasEvent> {
        let at = self.free_corner(input, new.size());
        self.create_node_at(input, new, at)
    }

    /// `at` : coin haut-gauche.
    pub(crate) fn create_node_at(
        &mut self,
        input: &CanvasInput<'_>,
        new: NewNode,
        at: Pos2,
    ) -> Vec<CanvasEvent> {
        if !creatable_nodes(input.project, input.graph).contains(&new) {
            return Vec::new();
        }
        if new == NewNode::System(SystemKind::Reference) {
            return vec![CanvasEvent::NewReference(Position::new(at.x, at.y))];
        }
        let name = free_name(input.lang.tr(new.name_key()), &names_in_graph(input));
        let corner = Position::new(at.x, at.y);
        let (id, entity): (NodeId, Entity) = match new {
            NewNode::System(kind) => {
                let mut system = System::new(Some(input.graph), name, corner);
                system.kind = kind;
                (NodeId::System(system.id), system.into())
            }
            NewNode::Class(kind) => {
                let mut class = Class::new(input.graph, name, corner);
                class.kind = kind;
                (NodeId::Class(class.id), class.into())
            }
        };
        self.select_when_ready(input.graph, Selection::node(id), false);
        create_then_rename(entity)
    }

    /// Crée la dépendance et la sélectionne. Rien si elle n'est pas permise. Une référence
    /// prête son extrémité à sa cible : c'est elle qui dépend, ou dont on dépend.
    pub(crate) fn create_dependency(
        &mut self,
        input: &CanvasInput<'_>,
        from: SystemId,
        to: SystemId,
    ) -> Vec<CanvasEvent> {
        if link_problem(input.project, from, NodeId::System(to)).is_some() {
            return Vec::new();
        }
        let (from, to) = (
            input.project.reference_target_or_self(from),
            input.project.reference_target_or_self(to),
        );
        let dependency = Dependency {
            id: DependencyId::new(),
            from,
            to,
            description: String::new(),
            linked: Vec::new(),
        };
        self.select_when_ready(input.graph, Selection::dependency(dependency.id), false);
        vec![CanvasEvent::Execute(Command::Create(dependency.into()))]
    }

    fn free_corner(&self, input: &CanvasInput<'_>, size: Vec2) -> Pos2 {
        let center = self.view_center(input.graph);
        match &self.scene {
            Some(scene) if scene.graph == input.graph => free_spot(&scene.rects, size, center),
            // Graphe pas encore dessiné : tailles approximatives.
            _ => {
                let rects = supposed_rects(input.project, input.graph).map(|(_, rect)| rect);
                free_spot(&rects.collect::<Vec<_>>(), size, center)
            }
        }
    }
}

/// Encombrement supposé des nœuds d'un système : le sien n'est connu qu'une fois affiché.
pub(crate) fn supposed_rects(
    project: &Project,
    system: SystemId,
) -> impl Iterator<Item = (NodeId, Rect)> {
    let systems = project
        .child_systems(system)
        .map(|s| supposed_rect(NodeId::System(s.id), s.position));
    let classes = project
        .classes_of(system)
        .map(|c| supposed_rect(NodeId::Class(c.id), c.position));
    systems.chain(classes)
}

pub(crate) fn supposed_rect(id: NodeId, corner: Position) -> (NodeId, Rect) {
    let size = match id {
        NodeId::System(_) => SUPPOSED_SYSTEM,
        NodeId::Class(_) => SUPPOSED_CLASS,
    };
    (
        id,
        Rect::from_min_size(clamp_position(corner.x, corner.y), size),
    )
}

/// Coin haut-gauche d'un nouveau nœud centré sur `pointer`.
pub(crate) fn corner_under(pointer: Pos2, new: NewNode) -> Pos2 {
    snap_pos(pointer - new.size() / 2.0)
}

fn names_in_graph<'a>(input: &CanvasInput<'a>) -> HashSet<&'a str> {
    let project = input.project;
    let systems = project.child_systems(input.graph).map(|s| s.name.as_str());
    let classes = project.classes_of(input.graph).map(|c| c.name.as_str());
    systems.chain(classes).collect()
}

/// `base`, ou `base 2`, `base 3`… si le nom est déjà pris.
fn free_name(base: &str, taken: &HashSet<&str>) -> String {
    let numbered = (2..).map(|n| format!("{base} {n}"));
    std::iter::once(base.to_owned())
        .chain(numbered)
        .find(|name| !taken.contains(name.as_str()))
        .unwrap_or_else(|| base.to_owned())
}

/// Ce qui empêche `from` de dépendre de `to` : la clé du texte à afficher.
pub(crate) fn link_problem(project: &Project, from: SystemId, to: NodeId) -> Option<&'static str> {
    let NodeId::System(to) = to else {
        return Some("canvas.link_to_class");
    };
    let (from, to) = (
        project.reference_target_or_self(from),
        project.reference_target_or_self(to),
    );
    // Une référence sans cible ne représente plus rien.
    let lost = |id| {
        project
            .system(id)
            .is_none_or(|s| s.kind == SystemKind::Reference)
    };
    if lost(from) || lost(to) {
        return Some("node.link_lost_reference");
    }
    if to == from {
        return Some("canvas.link_to_self");
    }
    if project.is_ancestor_or_self(from, to) || project.is_ancestor_or_self(to, from) {
        return Some("canvas.link_to_family");
    }
    has_dependency(project, from, to).then_some("canvas.link_exists")
}

/// Crée une entité puis demande son nom : celui qu'elle porte n'est que provisoire.
fn create_then_rename(entity: Entity) -> Vec<CanvasEvent> {
    let id = entity.id();
    vec![
        CanvasEvent::Execute(Command::Create(entity)),
        CanvasEvent::Rename(id),
    ]
}

pub(crate) fn add_attribute(input: &CanvasInput<'_>, class: ClassId) -> Vec<CanvasEvent> {
    let existing = input.project.attributes_of(class);
    let taken = existing.iter().map(|a| a.name.as_str()).collect();
    let attribute = Attribute {
        id: AttributeId::new(),
        class,
        name: free_name(input.lang.tr("canvas.new_attribute"), &taken),
        description: String::new(),
        spec: TypeSpec::default(),
        order: existing.last().map_or(0, |a| a.order.saturating_add(1)),
        comment: String::new(),
    };
    create_then_rename(attribute.into())
}

pub(crate) fn add_method(input: &CanvasInput<'_>, class: ClassId) -> Vec<CanvasEvent> {
    let existing = input.project.methods_of(class);
    let taken = existing.iter().map(|m| m.name.as_str()).collect();
    let method = Method {
        id: MethodId::new(),
        class,
        name: free_name(input.lang.tr("canvas.new_method"), &taken),
        description: String::new(),
        order: existing.last().map_or(0, |m| m.order.saturating_add(1)),
        comment: String::new(),
    };
    create_then_rename(method.into())
}

fn has_dependency(project: &Project, from: SystemId, to: SystemId) -> bool {
    project.dependencies().any(|d| d.from == from && d.to == to)
}

/// La dépendance dans l'autre sens, sauf si elle existe déjà.
pub(crate) fn reversed(project: &Project, id: DependencyId) -> Option<Command> {
    let dependency = project.dependency(id)?;
    let (from, to) = (dependency.to, dependency.from);
    (!has_dependency(project, from, to)).then(|| {
        let reversed = Dependency {
            from,
            to,
            ..dependency.clone()
        };
        Command::Update(reversed.into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_names_are_numbered() {
        let taken = HashSet::from(["Nouveau", "Nouveau 2"]);
        assert_eq!(free_name("Nouveau", &taken), "Nouveau 3");
        assert_eq!(free_name("Autre", &taken), "Autre");
    }

    #[test]
    fn only_allowed_dependencies_can_be_drawn() {
        let root = System::new(None, "P", Position::default());
        let a = System::new(Some(root.id), "A", Position::default());
        let a1 = System::new(Some(a.id), "A1", Position::default());
        let b = System::new(Some(root.id), "B", Position::default());
        let dependency = Dependency {
            id: DependencyId::new(),
            from: a.id,
            to: b.id,
            description: String::new(),
            linked: Vec::new(),
        };
        let (ia, ia1, ib, id) = (a.id, a1.id, b.id, dependency.id);
        let entities = [
            root.into(),
            a.into(),
            a1.into(),
            b.into(),
            dependency.into(),
        ];
        let project = Project::from_entities(entities).expect("one root");
        let problem = |from, to| link_problem(&project, from, NodeId::System(to));
        assert_eq!(problem(ib, ia), None);
        assert_eq!(problem(ia, ib), Some("canvas.link_exists"));
        assert_eq!(problem(ia, ia), Some("canvas.link_to_self"));
        assert_eq!(problem(ia, ia1), Some("canvas.link_to_family"));
        assert!(matches!(reversed(&project, id), Some(Command::Update(_))));
    }

    #[test]
    fn a_link_to_or_from_a_reference_is_the_link_of_its_target() {
        let root = System::new(None, "P", Position::default());
        let a = System::new(Some(root.id), "A", Position::default());
        let b = System::new(Some(root.id), "B", Position::default());
        let b1 = System::new(Some(b.id), "B1", Position::default());
        let mut to_b1 = System::new(Some(a.id), "", Position::default());
        to_b1.kind = SystemKind::Reference;
        to_b1.target = Some(b1.id);
        let mut lost = System::new(Some(a.id), "", Position::default());
        lost.kind = SystemKind::Reference;
        let (ib, ib1, iref, ilost) = (b.id, b1.id, to_b1.id, lost.id);
        let entities = [
            root.into(),
            a.into(),
            b.into(),
            b1.into(),
            to_b1.into(),
            lost.into(),
        ];
        let project = Project::from_entities(entities).expect("one root");
        let problem = |from, to| link_problem(&project, from, NodeId::System(to));
        assert_eq!(problem(iref, ib1), Some("canvas.link_to_self"));
        assert_eq!(problem(iref, ib), Some("canvas.link_to_family"));
        assert_eq!(problem(ilost, ib), Some("node.link_lost_reference"));
    }

    #[test]
    fn menus_keep_each_family_together_with_exits_right_after_entries() {
        let mut groups: Vec<NewNodeGroup> = NewNode::ALL.iter().map(|n| n.group()).collect();
        groups.dedup();
        assert_eq!(
            groups,
            [
                NewNodeGroup::Main,
                NewNodeGroup::Scope,
                NewNodeGroup::EntryPoints,
                NewNodeGroup::ExitPoints,
                NewNodeGroup::Data,
                NewNodeGroup::Reference
            ]
        );
    }

    #[test]
    fn only_what_the_graph_accepts_is_offered() {
        let root = System::new(None, "P", Position::default());
        let mut bank = System::new(Some(root.id), "Banque", Position::default());
        bank.kind = SystemKind::External;
        let mut action = System::new(Some(root.id), "Payer", Position::default());
        action.kind = SystemKind::Action;
        let (root_id, ib, ia) = (root.id, bank.id, action.id);
        let project =
            Project::from_entities([root.into(), bank.into(), action.into()]).expect("racine");
        assert_eq!(creatable_nodes(&project, root_id), NewNode::ALL);
        assert_eq!(
            creatable_nodes(&project, ib),
            [NewNode::System(SystemKind::Action)]
        );
        assert!(creatable_nodes(&project, ia).is_empty());
    }
}
