//! Commandes émises par le graphe : création, liens, suppression.

use crate::{
    CanvasEvent, CanvasInput, CanvasState, Selection,
    geometry::{free_spot, snap_pos, tame},
};
use archibald_core::{
    Attribute, AttributeId, Class, ClassId, Command, Dependency, DependencyId, EntityId, Method,
    MethodId, NodeId, Position, Project, System, SystemId, TypeSpec,
};
use egui::{Pos2, Rect, Vec2, vec2};
use std::collections::HashSet;

/// Encombrement d'un nœud tout juste créé.
const NEW_SYSTEM: Vec2 = vec2(200.0, 80.0);
const NEW_CLASS: Vec2 = vec2(176.0, 80.0);
/// Encombrement supposé d'un nœud d'un graphe qui n'est pas affiché.
pub(crate) const GUESS_SYSTEM: Vec2 = vec2(240.0, 140.0);
pub(crate) const GUESS_CLASS: Vec2 = vec2(240.0, 200.0);

impl CanvasState {
    /// Crée un système dans un emplacement libre près du centre de la vue, le sélectionne et
    /// demande son nom.
    pub fn create_system(&mut self, input: &CanvasInput<'_>) -> Vec<CanvasEvent> {
        let at = self.free_place(input, NEW_SYSTEM);
        self.create_system_at(input, at)
    }

    /// Comme [`CanvasState::create_system`], pour une classe.
    pub fn create_class(&mut self, input: &CanvasInput<'_>) -> Vec<CanvasEvent> {
        let at = self.free_place(input, NEW_CLASS);
        self.create_class_at(input, at)
    }

    /// `at` : coin haut-gauche.
    pub(crate) fn create_system_at(
        &mut self,
        input: &CanvasInput<'_>,
        at: Pos2,
    ) -> Vec<CanvasEvent> {
        let name = free_name(input.lang.tr("canvas.new_system"), &names(input));
        let system = System::new(Some(input.graph), name, Position::new(at.x, at.y));
        self.select_when_ready(
            input.graph,
            Selection::node(NodeId::System(system.id)),
            false,
        );
        let id = EntityId::System(system.id);
        vec![
            CanvasEvent::Execute(Command::Create(system.into())),
            CanvasEvent::Rename(id),
        ]
    }

    pub(crate) fn create_class_at(
        &mut self,
        input: &CanvasInput<'_>,
        at: Pos2,
    ) -> Vec<CanvasEvent> {
        let name = free_name(input.lang.tr("canvas.new_class"), &names(input));
        let class = Class::new(input.graph, name, Position::new(at.x, at.y));
        self.select_when_ready(input.graph, Selection::node(NodeId::Class(class.id)), false);
        let id = EntityId::Class(class.id);
        vec![
            CanvasEvent::Execute(Command::Create(class.into())),
            CanvasEvent::Rename(id),
        ]
    }

    /// Crée la dépendance et la sélectionne. Rien si elle n'est pas permise.
    pub(crate) fn create_dependency(
        &mut self,
        input: &CanvasInput<'_>,
        from: SystemId,
        to: SystemId,
    ) -> Vec<CanvasEvent> {
        if link_problem(input.project, from, NodeId::System(to)).is_some() {
            return Vec::new();
        }
        let dependency = Dependency {
            id: DependencyId::new(),
            from,
            to,
            description: String::new(),
        };
        self.select_when_ready(input.graph, Selection::dependency(dependency.id), false);
        vec![CanvasEvent::Execute(Command::Create(dependency.into()))]
    }

    fn free_place(&self, input: &CanvasInput<'_>, size: Vec2) -> Pos2 {
        let center = self.view_center(input.graph);
        match &self.scene {
            Some(scene) if scene.graph == input.graph => free_spot(&scene.rects, size, center),
            // Graphe pas encore dessiné : tailles approximatives.
            _ => {
                let rect = |p: Position, size| Rect::from_min_size(tame(p.x, p.y), size);
                let systems = input.project.child_systems(input.graph);
                let classes = input.project.classes_of(input.graph);
                let rects: Vec<Rect> = systems
                    .map(|s| rect(s.position, GUESS_SYSTEM))
                    .chain(classes.map(|c| rect(c.position, GUESS_CLASS)))
                    .collect();
                free_spot(&rects, size, center)
            }
        }
    }
}

/// Coin haut-gauche d'un nouveau nœud centré sur `pointer`.
pub(crate) fn corner_under(pointer: Pos2, system: bool) -> Pos2 {
    let size = if system { NEW_SYSTEM } else { NEW_CLASS };
    snap_pos(pointer - size / 2.0)
}

fn names<'a>(input: &CanvasInput<'a>) -> HashSet<&'a str> {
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
    if to == from {
        return Some("canvas.link_to_self");
    }
    if project.is_ancestor_or_self(from, to) || project.is_ancestor_or_self(to, from) {
        return Some("canvas.link_to_family");
    }
    let exists = project.dependencies().any(|d| d.from == from && d.to == to);
    exists.then_some("canvas.link_exists")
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
    let id = EntityId::Attribute(attribute.id);
    vec![
        CanvasEvent::Execute(Command::Create(attribute.into())),
        CanvasEvent::Rename(id),
    ]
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
    let id = EntityId::Method(method.id);
    vec![
        CanvasEvent::Execute(Command::Create(method.into())),
        CanvasEvent::Rename(id),
    ]
}

/// La dépendance dans l'autre sens, sauf si elle existe déjà.
pub(crate) fn reversed(project: &Project, id: DependencyId) -> Option<Command> {
    let dependency = project.dependency(id)?;
    let (from, to) = (dependency.to, dependency.from);
    let exists = project.dependencies().any(|d| d.from == from && d.to == to);
    (!exists).then(|| {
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
}
