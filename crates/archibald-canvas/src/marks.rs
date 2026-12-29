//! Relecture d'une transaction : ramène chaque changement à ce que le graphe montre (nœud, ligne
//! d'un membre, flèche), ou au système visible qui le contient en profondeur.

use crate::{
    ChangeMark,
    content::{Content, EdgeKind},
    layout::{MEMBER_LINE, NodeLayout},
};
use archibald_core::{DependencyId, EntityId, NodeId, Project, SystemId};
use std::collections::HashMap;

#[derive(Default)]
pub struct Marks {
    nodes: HashMap<NodeId, ChangeMark>,
    members: HashMap<EntityId, ChangeMark>,
    /// Nombre de changements plus profonds que le graphe, par système visible.
    inner_changes: HashMap<SystemId, usize>,
    /// Dans l'ordre de `Content::edges`.
    edges: Vec<Option<ChangeMark>>,
}

impl Marks {
    pub fn new(
        project: &Project,
        graph: SystemId,
        content: &Content,
        changes: &HashMap<EntityId, ChangeMark>,
    ) -> Self {
        let mut marks = Self::default();
        if changes.is_empty() {
            return marks;
        }
        let of_dependency = |id: DependencyId| changes.get(&EntityId::Dependency(id)).copied();
        let mut shown = std::collections::HashSet::new();
        for edge in &content.edges {
            marks.edges.push(match &edge.kind {
                EdgeKind::Direct { id, .. } => {
                    shown.insert(*id);
                    of_dependency(*id)
                }
                EdgeKind::Grouped(inner) => {
                    shown.extend(inner.iter().map(|d| d.id));
                    let mut all = inner.iter().map(|d| of_dependency(d.id));
                    let first = all.next().flatten();
                    let same = all.clone().all(|m| m == first);
                    let any = first.is_some() || all.any(|m| m.is_some());
                    // Un groupe qui garde d'autres dépendances est seulement modifié.
                    let mixed = any.then_some(ChangeMark::Modified);
                    if same { first } else { mixed }
                }
            });
        }
        for (&id, &mark) in changes {
            match id {
                EntityId::System(system) => marks.mark_system(project, graph, system, mark),
                EntityId::MetadataValue(system, _) => {
                    marks.mark_system(project, graph, system, ChangeMark::Modified);
                }
                EntityId::MetadataField(field) => {
                    if let Some(field) = project.metadata_field(field) {
                        marks.mark_system(project, graph, field.owner, ChangeMark::Modified);
                    }
                }
                EntityId::IoValue(value) => {
                    if let Some(value) = project.io_value(value) {
                        marks.mark_system(project, graph, value.owner, ChangeMark::Modified);
                    }
                }
                EntityId::Dependency(dependency) => {
                    let hidden = project
                        .dependency(dependency)
                        .filter(|_| !shown.contains(&dependency));
                    // Interne à un nœud, ou vers l'extérieur du graphe.
                    let visible = |s| project.node_representing(graph, s);
                    if let Some(system) =
                        hidden.and_then(|d| visible(d.from).or_else(|| visible(d.to)))
                    {
                        *marks.inner_changes.entry(system).or_default() += 1;
                    }
                }
                EntityId::Class(_)
                | EntityId::Attribute(_)
                | EntityId::Method(_)
                | EntityId::Parameter(_)
                | EntityId::ReturnValue(_) => marks.mark_member(project, graph, id, mark),
            }
        }
        marks
    }

    fn mark_system(
        &mut self,
        project: &Project,
        graph: SystemId,
        system: SystemId,
        mark: ChangeMark,
    ) {
        match project.node_representing(graph, system) {
            Some(visible) if visible == system => self.mark_node(NodeId::System(system), mark),
            Some(visible) => *self.inner_changes.entry(visible).or_default() += 1,
            None => {}
        }
    }

    /// Classe, attribut, méthode, paramètre ou retour.
    fn mark_member(&mut self, project: &Project, graph: SystemId, id: EntityId, mark: ChangeMark) {
        let Some(class) = project.owning_class(id).and_then(|c| project.class(c)) else {
            return;
        };
        if class.system != graph {
            if let Some(visible) = project.node_representing(graph, class.system) {
                *self.inner_changes.entry(visible).or_default() += 1;
            }
            return;
        }
        let node = NodeId::Class(class.id);
        if id == EntityId::Class(class.id) {
            self.mark_node(node, mark);
        } else {
            self.members.insert(id, mark);
            self.mark_node(node, ChangeMark::Modified);
        }
    }

    /// « Modifié » ne remplace jamais « ajouté » ou « retiré ».
    fn mark_node(&mut self, id: NodeId, mark: ChangeMark) {
        let known = self.nodes.entry(id).or_insert(mark);
        if *known == ChangeMark::Modified {
            *known = mark;
        }
    }

    pub fn of_node(&self, id: NodeId) -> Option<ChangeMark> {
        self.nodes.get(&id).copied()
    }

    pub fn of_edge(&self, i: usize) -> Option<ChangeMark> {
        self.edges.get(i).copied().flatten()
    }

    pub fn has_edge(&self) -> bool {
        self.edges.iter().any(Option::is_some)
    }

    pub fn of_member(&self, id: EntityId) -> Option<ChangeMark> {
        self.members.get(&id).copied()
    }

    /// Changements dans le contenu profond. Zéro si le système entier est ajouté ou retiré : le
    /// reste en découle.
    pub fn inner_change_count(&self, id: NodeId) -> usize {
        match id {
            NodeId::System(system) if !self.is_whole(id) => {
                self.inner_changes.get(&system).copied().unwrap_or(0)
            }
            _ => 0,
        }
    }

    /// Le nœud entier est ajouté ou retiré.
    pub fn is_whole(&self, id: NodeId) -> bool {
        self.of_node(id).is_some_and(|m| m != ChangeMark::Modified)
    }

    /// Bandes à marquer dans une classe modifiée : (haut, bas, changement).
    pub fn member_bands(&self, id: NodeId, layout: &NodeLayout) -> Vec<(f32, f32, ChangeMark)> {
        const LINE: f32 = MEMBER_LINE;
        let mut bands = Vec::new();
        if self.members.is_empty() || self.is_whole(id) {
            return bands;
        }
        for &(row, top, bottom) in &layout.rows {
            if let Some(mark) = self.of_member(row) {
                bands.push((top, bottom, mark));
                continue;
            }
            let here = layout
                .anchors
                .iter()
                .filter(|(_, y)| (top..bottom).contains(y));
            let mut inside = here.filter_map(|(id, y)| Some((*y, self.of_member(*id)?)));
            if bottom - top > LINE + 0.5 {
                bands.extend(inside.map(|(y, m)| (y - LINE / 2.0, y + LINE / 2.0, m)));
            } else if inside.next().is_some() {
                // Signature sur une ligne : un paramètre qui change modifie la méthode.
                bands.push((top, bottom, ChangeMark::Modified));
            }
        }
        bands
    }
}

impl ChangeMark {
    /// Clé du nom de ce changement.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Added => "canvas.mark_added",
            Self::Modified => "canvas.mark_modified",
            Self::Removed => "canvas.mark_removed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{layout_node, tests::Fixed};
    use ChangeMark::{Added, Modified, Removed};
    use archibald_core::*;

    struct Sample {
        project: Project,
        graph: SystemId,
        /// A, A1, B
        systems: [SystemId; 3],
        links: [DependencyId; 3],
        class: ClassId,
        attribute: AttributeId,
        parameters: [ParameterId; 2],
        method: MethodId,
    }

    /// A → B directe, A1 → B et A1 → A2 plus profondes ; une classe avec un attribut et une
    /// méthode, dont la signature tient sur une ligne ou non.
    fn sample(long: bool) -> Sample {
        let at = Position::default();
        let root = System::new(None, "P", at);
        let a = System::new(Some(root.id), "A", at);
        let a1 = System::new(Some(a.id), "A1", at);
        let a2 = System::new(Some(a.id), "A2", at);
        let b = System::new(Some(root.id), "B", at);
        let link = |from, to| Dependency {
            id: DependencyId::new(),
            from,
            to,
            description: String::new(),
            linked: Vec::new(),
        };
        let deps = [link(a.id, b.id), link(a1.id, b.id), link(a1.id, a2.id)];
        let class = Class::new(root.id, "C", at);
        let attribute = Attribute {
            id: AttributeId::new(),
            class: class.id,
            name: "x".into(),
            description: String::new(),
            spec: TypeSpec::default(),
            order: 0,
            comment: String::new(),
        };
        let method = Method {
            id: MethodId::new(),
            class: class.id,
            name: "m".into(),
            description: String::new(),
            order: 0,
            comment: String::new(),
        };
        let parameter = |order| Parameter {
            id: ParameterId::new(),
            method: method.id,
            name: if long { "p".repeat(30) } else { "p".into() },
            description: String::new(),
            spec: TypeSpec::default(),
            order,
            comment: String::new(),
        };
        let parameters = [parameter(0), parameter(1)];
        let (graph, systems) = (root.id, [a.id, a1.id, b.id]);
        let (class_id, attribute_id, method_id) = (class.id, attribute.id, method.id);
        let links = deps.each_ref().map(|d| d.id);
        let parameter_ids = parameters.each_ref().map(|p| p.id);
        let mut entities: Vec<Entity> = vec![root.into(), a.into(), a1.into(), a2.into()];
        entities.extend([b.into(), class.into(), attribute.into(), method.into()]);
        entities.extend(deps.map(Entity::from));
        entities.extend(parameters.map(Entity::from));
        Sample {
            project: Project::from_entities(entities).expect("one root"),
            graph,
            systems,
            links,
            class: class_id,
            attribute: attribute_id,
            parameters: parameter_ids,
            method: method_id,
        }
    }

    type Changes<'a> = &'a [(EntityId, ChangeMark)];

    impl Sample {
        fn marks(&self, changes: Changes<'_>) -> (Content, Marks) {
            let content = Content::new(&self.project, self.graph, "?");
            let changes = changes.iter().copied().collect();
            let marks = Marks::new(&self.project, self.graph, &content, &changes);
            (content, marks)
        }

        fn bands(&self, changes: Changes<'_>) -> Vec<(f32, f32, ChangeMark)> {
            let (content, marks) = self.marks(changes);
            let id = NodeId::Class(self.class);
            let node = content.nodes.iter().find(|n| n.id == id).expect("shown");
            let layout = layout_node(node, archibald_i18n::Lang::Fr, &mut Fixed);
            marks.member_bands(id, &layout)
        }
    }

    #[test]
    fn deep_changes_are_counted_on_the_visible_system() {
        let s = sample(false);
        let [a, a1, b] = s.systems;
        let (_, marks) = s.marks(&[
            (EntityId::System(a1), Added),
            (EntityId::Dependency(s.links[2]), Removed),
            (EntityId::System(b), Added),
        ]);
        assert_eq!(marks.of_node(NodeId::System(a)), None);
        assert_eq!(marks.inner_change_count(NodeId::System(a)), 2);
        assert_eq!(marks.of_node(NodeId::System(b)), Some(Added));
        // Un système entièrement ajouté n'annonce pas en plus son contenu.
        let (_, marks) = s.marks(&[(EntityId::System(a), Added), (EntityId::System(a1), Added)]);
        assert_eq!(marks.inner_change_count(NodeId::System(a)), 0);
    }

    #[test]
    fn dependencies_are_marked_on_their_arrow() {
        let s = sample(false);
        let (content, marks) = s.marks(&[
            (EntityId::Dependency(s.links[0]), Removed),
            (EntityId::Dependency(s.links[1]), Added),
        ]);
        assert_eq!(content.edges.len(), 2);
        for (i, edge) in content.edges.iter().enumerate() {
            let expected = match edge.kind {
                EdgeKind::Direct { .. } => Removed,
                EdgeKind::Grouped(_) => Added,
            };
            assert_eq!(marks.of_edge(i), Some(expected));
        }
    }

    #[test]
    fn a_changed_member_modifies_its_class() {
        let s = sample(false);
        let class = NodeId::Class(s.class);
        let attribute = (EntityId::Attribute(s.attribute), Added);
        let (_, marks) = s.marks(&[attribute]);
        assert_eq!(marks.of_node(class), Some(Modified));
        assert_eq!(marks.of_member(attribute.0), Some(Added));
        let whole = [attribute, (EntityId::Class(s.class), Added)];
        assert_eq!(s.marks(&whole).1.of_node(class), Some(Added));
        assert!(s.bands(&whole).is_empty());
    }

    #[test]
    fn a_parameter_marks_its_own_line_or_else_the_method() {
        let change = |s: &Sample| [(EntityId::Parameter(s.parameters[1]), Added)];
        let short = sample(false);
        assert!(matches!(
            short.bands(&change(&short))[..],
            [(_, _, Modified)]
        ));
        let long = sample(true);
        let one = long.bands(&change(&long));
        assert!(matches!(one[..], [(_, _, Added)]), "{one:?}");
        let whole = long.bands(&[(EntityId::Method(long.method), Removed)]);
        assert!(whole[0].1 - whole[0].0 > 2.0 * (one[0].1 - one[0].0));
    }
}
