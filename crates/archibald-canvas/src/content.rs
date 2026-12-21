//! Ce qu'un graphe montre, extrait du projet : nœuds, dépendances ramenées aux nœuds visibles et
//! types reliés à leur classe. Aucune notion de taille ni de dessin ici.

use archibald_core::{
    Class, DependencyId, EntityId, MetadataContent, MetadataKind, NodeId, Passing, Position,
    Project, System, SystemId, TypeRef, TypeSpec,
};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub nodes: Vec<NodeContent>,
    pub edges: Vec<EdgeContent>,
    pub types: Vec<TypeLink>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeContent {
    pub id: NodeId,
    pub name: String,
    pub description: String,
    pub position: Position,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    System(SystemBody),
    Class(ClassBody),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemBody {
    pub strict: bool,
    /// Contenu direct.
    pub systems: usize,
    pub classes: usize,
    /// Métadonnées renseignées : (champ, valeur).
    pub metadata: Vec<(String, String)>,
    pub externals: Vec<External>,
}

/// Dépendance entre un nœud (ou son contenu) et un système situé hors du graphe.
#[derive(Clone, Debug, PartialEq)]
pub struct External {
    pub outgoing: bool,
    /// Le système concerné à l'intérieur du nœud, si ce n'est pas le nœud lui-même.
    pub inner: Option<String>,
    /// Chemin du système extérieur, du plus large au plus précis.
    pub outer: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClassBody {
    pub attributes: Vec<Typed>,
    pub methods: Vec<MethodContent>,
    pub attributes_exhaustive: bool,
    pub methods_exhaustive: bool,
}

/// Attribut, paramètre ou valeur de retour.
#[derive(Clone, Debug, PartialEq)]
pub struct Typed {
    pub id: EntityId,
    pub name: String,
    /// Vide si le type n'est pas spécifié.
    pub ty: String,
    /// Le type est une classe du projet.
    pub in_project: bool,
    pub passing: Passing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MethodContent {
    pub id: EntityId,
    pub name: String,
    pub parameters: Vec<Typed>,
    pub returns: Option<Typed>,
}

/// Dépendance entre deux nœuds du graphe, désignés par leur rang.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeContent {
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EdgeKind {
    Direct {
        id: DependencyId,
        description: String,
    },
    /// Dépendances portées par des systèmes plus profonds que le graphe, par couple de nœuds.
    Grouped(Vec<Deeper>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Deeper {
    pub id: DependencyId,
    pub from: String,
    pub to: String,
}

/// Type d'un membre visant une classe du projet, ramené au nœud visible.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeLink {
    pub from: usize,
    /// Attribut, paramètre ou retour d'où part la flèche.
    pub member: EntityId,
    pub to: usize,
}

impl NodeContent {
    pub fn system(&self) -> Option<&SystemBody> {
        match &self.body {
            Body::System(s) => Some(s),
            Body::Class(_) => None,
        }
    }

    /// Le nœud et ses membres, pour savoir si l'un d'eux est signalé.
    pub fn members(&self) -> Vec<EntityId> {
        let Body::Class(class) = &self.body else {
            return Vec::new();
        };
        let methods = class.methods.iter().flat_map(|m| {
            std::iter::once(m.id)
                .chain(m.parameters.iter().map(|p| p.id))
                .chain(m.returns.iter().map(|r| r.id))
        });
        class
            .attributes
            .iter()
            .map(|a| a.id)
            .chain(methods)
            .collect()
    }
}

impl Content {
    /// Les nœuds sont triés par identifiant, donc par ordre de création.
    pub fn new(project: &Project, graph: SystemId, unnamed: &str) -> Self {
        let reader = Reader {
            project,
            graph,
            unnamed,
        };
        let mut nodes = reader.systems();
        nodes.extend(project.classes_of(graph).map(|c| reader.class(c)));
        let rank: HashMap<NodeId, usize> =
            nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let edges = reader.edges(&mut nodes, &rank);
        let types = reader.types(&rank);
        Self {
            nodes,
            edges,
            types,
        }
    }
}

struct Reader<'a> {
    project: &'a Project,
    graph: SystemId,
    unnamed: &'a str,
}

/// Sur une ligne : un retour ou une tabulation n'a pas de dessin dans les polices.
pub fn flat(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

impl Reader<'_> {
    fn named(&self, name: &str) -> String {
        let name = flat(name);
        if name.is_empty() {
            self.unnamed.to_owned()
        } else {
            name
        }
    }

    fn systems(&self) -> Vec<NodeContent> {
        let mut systems: HashMap<SystemId, usize> = HashMap::new();
        let mut classes: HashMap<SystemId, usize> = HashMap::new();
        for parent in self.project.systems().filter_map(|s| s.parent) {
            *systems.entry(parent).or_default() += 1;
        }
        for class in self.project.classes() {
            *classes.entry(class.system).or_default() += 1;
        }
        // Tous les enfants d'un système partagent la même liste de champs hérités ; chacun y ajoute
        // les siens.
        let mut inherited = self.project.fields_inherited_by(self.graph);
        inherited.extend(self.project.fields_defined_by(self.graph));
        let node = |s: &System| {
            let own = self.project.own_fields(s.id);
            let metadata = inherited
                .iter()
                .chain(&own)
                .filter_map(|f| {
                    let value = match &self.project.metadata_value(s.id, f.id)?.content {
                        MetadataContent::Text(text) => flat(text),
                        MetadataContent::Option(id) => match &f.kind {
                            MetadataKind::Enumeration(options) => {
                                flat(&options.iter().find(|o| o.id == *id)?.label)
                            }
                            MetadataKind::FreeText => return None,
                        },
                    };
                    (!value.is_empty()).then(|| (self.named(&f.name), value))
                })
                .collect();
            NodeContent {
                id: NodeId::System(s.id),
                name: self.named(&s.name),
                description: s.description.trim().to_owned(),
                position: s.position,
                body: Body::System(SystemBody {
                    strict: s.strict_dependencies,
                    systems: systems.get(&s.id).copied().unwrap_or(0),
                    classes: classes.get(&s.id).copied().unwrap_or(0),
                    metadata,
                    externals: Vec::new(),
                }),
            }
        };
        self.project.child_systems(self.graph).map(node).collect()
    }

    /// Récursif : la profondeur d'un type est bornée ([`archibald_core::MAX_TYPE_DEPTH`]).
    fn type_text(&self, ty: &TypeRef) -> String {
        match ty {
            TypeRef::Unspecified => String::new(),
            TypeRef::External(name) => flat(name),
            TypeRef::Class(id) => self
                .project
                .class(*id)
                .map_or_else(String::new, |c| self.named(&c.name)),
            TypeRef::List(item) => format!("List<{}>", self.type_text(item)),
            TypeRef::Map(key, value) => {
                format!("Map<{}, {}>", self.type_text(key), self.type_text(value))
            }
        }
    }

    fn typed(&self, id: EntityId, name: &str, spec: &TypeSpec) -> Typed {
        Typed {
            id,
            name: self.named(name),
            ty: self.type_text(&spec.ty),
            in_project: matches!(spec.ty, TypeRef::Class(_)),
            passing: spec.passing,
        }
    }

    fn class(&self, class: &Class) -> NodeContent {
        let attributes = self.project.attributes_of(class.id).into_iter();
        let methods = self.project.methods_of(class.id).into_iter();
        let body = ClassBody {
            attributes: attributes
                .map(|a| self.typed(EntityId::Attribute(a.id), &a.name, &a.spec))
                .collect(),
            methods: methods
                .map(|m| MethodContent {
                    id: EntityId::Method(m.id),
                    name: self.named(&m.name),
                    parameters: self
                        .project
                        .parameters_of(m.id)
                        .into_iter()
                        .map(|p| self.typed(EntityId::Parameter(p.id), &p.name, &p.spec))
                        .collect(),
                    returns: self
                        .project
                        .return_value(m.id)
                        .map(|r| self.typed(EntityId::ReturnValue(m.id), "", &r.spec)),
                })
                .collect(),
            attributes_exhaustive: class.attributes_exhaustive,
            methods_exhaustive: class.methods_exhaustive,
        };
        NodeContent {
            id: NodeId::Class(class.id),
            name: self.named(&class.name),
            description: class.description.trim().to_owned(),
            position: class.position,
            body: Body::Class(body),
        }
    }

    fn name_of(&self, system: SystemId) -> String {
        let name = self.project.system(system).map_or("", |s| &s.name);
        self.named(name)
    }

    /// Chemin sans la racine, qui n'apprend rien.
    fn path_of(&self, system: SystemId) -> String {
        let mut names: Vec<_> = self
            .project
            .ancestors_or_self(system)
            .filter(|s| s.parent.is_some())
            .map(|s| self.named(&s.name))
            .collect();
        names.reverse();
        names.join(" / ")
    }

    fn edges(&self, nodes: &mut [NodeContent], rank: &HashMap<NodeId, usize>) -> Vec<EdgeContent> {
        let mut edges = Vec::new();
        let mut groups: HashMap<(usize, usize), usize> = HashMap::new();
        for d in self.project.dependencies() {
            let visible = |s| self.project.visible_in(self.graph, s);
            let (from, to) = (visible(d.from), visible(d.to));
            let at = |s: SystemId| rank.get(&NodeId::System(s)).copied();
            match (from, to) {
                (Some(from), Some(to)) if from != to => {
                    let (Some(i), Some(j)) = (at(from), at(to)) else {
                        continue;
                    };
                    if from == d.from && to == d.to {
                        edges.push(EdgeContent {
                            from: i,
                            to: j,
                            kind: EdgeKind::Direct {
                                id: d.id,
                                description: d.description.trim().to_owned(),
                            },
                        });
                        continue;
                    }
                    let deeper = Deeper {
                        id: d.id,
                        from: self.name_of(d.from),
                        to: self.name_of(d.to),
                    };
                    let slot = *groups.entry((i, j)).or_insert_with(|| {
                        edges.push(EdgeContent {
                            from: i,
                            to: j,
                            kind: EdgeKind::Grouped(Vec::new()),
                        });
                        edges.len() - 1
                    });
                    if let EdgeKind::Grouped(list) = &mut edges[slot].kind {
                        list.push(deeper);
                    }
                }
                (Some(inside), None) | (None, Some(inside)) => {
                    let outgoing = from.is_some();
                    let (inner, outer) = if outgoing {
                        (d.from, d.to)
                    } else {
                        (d.to, d.from)
                    };
                    let external = External {
                        outgoing,
                        inner: (inner != inside).then(|| self.name_of(inner)),
                        outer: self.path_of(outer),
                    };
                    if let Some(i) = at(inside)
                        && let Body::System(body) = &mut nodes[i].body
                    {
                        body.externals.push(external);
                    }
                }
                _ => {}
            }
        }
        edges
    }

    fn types(&self, rank: &HashMap<NodeId, usize>) -> Vec<TypeLink> {
        let target = |class| {
            let system = self.project.class(class)?.system;
            let node = if system == self.graph {
                NodeId::Class(class)
            } else {
                NodeId::System(self.project.visible_in(self.graph, system)?)
            };
            rank.get(&node).copied()
        };
        self.project
            .type_references()
            .filter_map(|(member, owner, aimed)| {
                let from = *rank.get(&NodeId::Class(owner))?;
                let to = target(aimed)?;
                (from != to).then_some(TypeLink { from, member, to })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Attribute, AttributeId, Dependency, Entity};

    struct World {
        entities: Vec<Entity>,
    }

    impl World {
        fn new() -> (Self, SystemId) {
            let root = System::new(None, "Projet", Position::default());
            let id = root.id;
            (
                Self {
                    entities: vec![root.into()],
                },
                id,
            )
        }

        fn system(&mut self, parent: SystemId, name: &str) -> SystemId {
            let s = System::new(Some(parent), name, Position::default());
            let id = s.id;
            self.entities.push(s.into());
            id
        }

        fn depends(&mut self, from: SystemId, to: SystemId) -> DependencyId {
            let id = DependencyId::new();
            self.entities.push(
                Dependency {
                    id,
                    from,
                    to,
                    description: String::new(),
                }
                .into(),
            );
            id
        }

        fn content(self, graph: SystemId) -> Content {
            let project = Project::from_entities(self.entities).expect("one root");
            Content::new(&project, graph, "Sans nom")
        }
    }

    fn ends(content: &Content, edge: &EdgeContent) -> (String, String) {
        let name = |i: usize| content.nodes[i].name.clone();
        (name(edge.from), name(edge.to))
    }

    #[test]
    fn nodes_show_their_own_metadata_but_not_the_graph_own() {
        use archibald_core::{
            MetadataContent, MetadataField, MetadataFieldId, MetadataKind, MetadataScope,
            MetadataValue,
        };
        let (mut w, root) = World::new();
        let a = w.system(root, "A");
        w.system(root, "B");
        let mut own = |owner, name: &str, text: &str| {
            let field = MetadataField {
                id: MetadataFieldId::new(),
                owner,
                name: name.into(),
                description: String::new(),
                kind: MetadataKind::FreeText,
                scope: MetadataScope::Own,
                required: false,
                order: 0,
            };
            let value = MetadataValue {
                system: owner,
                field: field.id,
                content: MetadataContent::Text(text.into()),
            };
            w.entities.extend([field.into(), value.into()]);
        };
        own(root, "Dépôt", "git");
        own(a, "Contact", "Alice");
        let c = w.content(root);
        let metadata = |name: &str| {
            let node = c.nodes.iter().find(|n| n.name == name).expect("nœud");
            node.system().expect("système").metadata.clone()
        };
        assert_eq!(metadata("A"), [("Contact".into(), "Alice".into())]);
        assert!(metadata("B").is_empty());
    }

    #[test]
    fn direct_dependencies_stay_separate_from_deeper_ones() {
        let (mut w, root) = World::new();
        let (a, b) = (w.system(root, "A"), w.system(root, "B"));
        let (a1, a2) = (w.system(a, "A1"), w.system(a, "A2"));
        let direct = w.depends(a, b);
        let deeper = [w.depends(a1, b), w.depends(a2, b)];
        let c = w.content(root);
        assert_eq!(c.edges.len(), 2);
        for edge in &c.edges {
            assert_eq!(ends(&c, edge), ("A".into(), "B".into()));
            match &edge.kind {
                EdgeKind::Direct { id, .. } => assert_eq!(*id, direct),
                EdgeKind::Grouped(list) => {
                    let ids: Vec<_> = list.iter().map(|d| d.id).collect();
                    assert_eq!(ids, deeper);
                    assert_eq!(list[0].from, "A1");
                }
            }
        }
    }

    #[test]
    fn opposite_directions_are_not_grouped_together() {
        let (mut w, root) = World::new();
        let (a, b) = (w.system(root, "A"), w.system(root, "B"));
        let (a1, b1) = (w.system(a, "A1"), w.system(b, "B1"));
        w.depends(a1, b1);
        w.depends(b1, a1);
        assert_eq!(w.content(root).edges.len(), 2);
    }

    #[test]
    fn dependencies_inside_one_node_are_hidden() {
        let (mut w, root) = World::new();
        let a = w.system(root, "A");
        let (a1, a2) = (w.system(a, "A1"), w.system(a, "A2"));
        w.depends(a1, a2);
        assert!(w.content(root).edges.is_empty());
    }

    #[test]
    fn dependencies_leaving_the_graph_are_listed_on_the_node() {
        let (mut w, root) = World::new();
        let (a, b) = (w.system(root, "A"), w.system(root, "B"));
        let (a1, b1) = (w.system(a, "A1"), w.system(b, "B1"));
        let inner = w.system(a1, "Profond");
        w.depends(inner, b1);
        w.depends(b, a1);
        let c = w.content(a);
        assert!(c.edges.is_empty());
        let body = c.nodes[0].system().expect("a system");
        assert_eq!(
            body.externals,
            [
                External {
                    outgoing: true,
                    inner: Some("Profond".into()),
                    outer: "B / B1".into()
                },
                External {
                    outgoing: false,
                    inner: None,
                    outer: "B".into()
                },
            ]
        );
    }

    #[test]
    fn types_aim_at_the_class_or_at_the_visible_system_holding_it() {
        let (mut w, root) = World::new();
        let a = w.system(root, "A");
        let a1 = w.system(a, "A1");
        let here = Class::new(root, "Ici", Position::default());
        let near = Class::new(root, "Voisine", Position::default());
        let deep = Class::new(a1, "Profonde", Position::default());
        let attribute = |order, target: &Class| Attribute {
            id: AttributeId::new(),
            class: here.id,
            name: "x".into(),
            description: String::new(),
            spec: TypeSpec {
                ty: TypeRef::Class(target.id),
                passing: Passing::Reference,
            },
            order,
            comment: String::new(),
        };
        let attributes = [
            attribute(0, &near),
            attribute(1, &deep),
            attribute(2, &here),
        ];
        let ids = attributes.clone().map(|a| EntityId::Attribute(a.id));
        w.entities.extend(attributes.map(Entity::from));
        w.entities.extend([here, near, deep].map(Entity::from));
        let c = w.content(root);
        let found: Vec<_> = c
            .types
            .iter()
            .map(|t| (t.member, c.nodes[t.to].name.as_str()))
            .collect();
        // Une classe qui se vise elle-même n'a pas de flèche.
        assert_eq!(found, [(ids[0], "Voisine"), (ids[1], "A")]);
    }

    #[test]
    fn names_fit_on_one_line() {
        let (mut w, root) = World::new();
        w.system(root, " Deux\n\tlignes ");
        assert_eq!(w.content(root).nodes[0].name, "Deux lignes");
    }

    #[test]
    fn counts_only_direct_content_and_names_the_unnamed() {
        let (mut w, root) = World::new();
        let a = w.system(root, " ");
        let a1 = w.system(a, "A1");
        w.system(a1, "A11");
        let c = w.content(root);
        assert_eq!(c.nodes[0].name, "Sans nom");
        assert_eq!(c.nodes[0].system().map(|s| s.systems), Some(1));
    }
}
