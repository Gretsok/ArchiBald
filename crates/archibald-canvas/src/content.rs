//! Ce qu'un graphe montre, extrait du projet : nœuds, dépendances ramenées aux nœuds visibles et
//! types reliés à leur classe. Aucune notion de taille ni de dessin ici.

use archibald_core::{
    Class, ClassKind, ContextLink, DependencyId, EntityId, HttpMethod, IoDirection,
    MetadataContent, MetadataKind, NodeId, Passing, Position, Project, System, SystemId,
    SystemKind, TypeRef, TypeSpec,
};
use std::collections::{HashMap, HashSet};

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
    pub body: NodeBody,
    pub notes: Notes,
}

/// Ce que l'utilisateur a laissé pour l'IA en plus du nom et de la description : signalé sur la
/// carte par de petits indicateurs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes {
    pub comment: bool,
    pub links: usize,
}

impl Notes {
    fn of(comment: &str, links: &[ContextLink]) -> Self {
        Self {
            comment: !comment.trim().is_empty(),
            links: links.len(),
        }
    }

    pub fn any(&self) -> bool {
        self.comment || self.links > 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeBody {
    // En boîte : un système porte bien plus de champs qu'une classe.
    System(Box<SystemBody>),
    Class(ClassBody),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemBody {
    pub kind: SystemKind,
    pub strict: bool,
    /// Contenu direct, sans les actions, points d'entrée ou de sortie et renvois, comptés à part.
    pub systems: usize,
    pub references: usize,
    pub classes: usize,
    /// Noms des actions contenues, dans l'ordre.
    pub actions: Vec<String>,
    /// Points d'entrée : parmi tous ses descendants pour une application, sinon contenu direct.
    pub entry_points: usize,
    /// Points de sortie, comptés de la même façon.
    pub exit_points: usize,
    /// Métadonnées renseignées : (champ, valeur).
    pub metadata: Vec<(String, String)>,
    pub outside_dependencies: Vec<OutsideDependency>,
    /// Entrée et sortie d'une action ou d'un point d'entrée ; pour un point de sortie, ce qui est
    /// envoyé et la réponse.
    pub input: InputOrOutput,
    pub output: InputOrOutput,
    pub schedule: String,
    pub recurrence: String,
    pub method: HttpMethod,
    pub route: String,
    /// Où écrit un fichier, un message, une notification.
    pub destination: String,
    /// Ce que vise une référence ; `None` hors d'une référence.
    pub reference: Option<ReferenceTarget>,
}

impl SystemBody {
    /// Où écrit un point de sortie : l'adresse d'un appel, la destination des autres.
    pub fn address_or_destination(&self) -> &str {
        match self.kind {
            SystemKind::HttpCall => &self.route,
            _ => &self.destination,
        }
    }

    /// Route d'un endpoint ; sans précision, celle de la racine.
    pub fn route_or_root(&self) -> &str {
        match self.route.as_str() {
            "" => "/",
            route => route,
        }
    }
}

/// Entrée ou sortie : valeurs typées, puis texte libre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputOrOutput {
    pub values: Vec<TypedMember>,
    pub text: String,
}

impl InputOrOutput {
    pub fn is_empty(&self) -> bool {
        self.values.is_empty() && self.text.is_empty()
    }
}

/// Cible d'une référence, telle qu'on la montre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReferenceTarget {
    /// `None` : cible absente ou disparue.
    pub id: Option<SystemId>,
    pub name: String,
    pub kind: SystemKind,
    /// Chemin du parent de la cible depuis la racine exclue.
    pub path: Vec<String>,
}

/// Dépendance entre un nœud (ou son contenu) et un système situé hors du graphe.
#[derive(Clone, Debug, PartialEq)]
pub struct OutsideDependency {
    pub outgoing: bool,
    /// Le système concerné à l'intérieur du nœud, si ce n'est pas le nœud lui-même.
    pub inner: Option<String>,
    /// Chemin du système extérieur, du plus large au plus précis.
    pub outer: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClassBody {
    pub kind: ClassKind,
    pub attributes: Vec<TypedMember>,
    pub methods: Vec<MethodContent>,
    /// Ce qu'elle implémente ou étend, morceaux d'un type comme [`TypedMember::ty`] ; vide si rien.
    pub implements: Vec<(String, bool)>,
    pub attributes_exhaustive: bool,
    pub methods_exhaustive: bool,
}

/// Attribut, paramètre ou valeur de retour.
#[derive(Clone, Debug, PartialEq)]
pub struct TypedMember {
    pub id: EntityId,
    pub name: String,
    /// Morceaux du type, vide s'il n'est pas spécifié ; vrai pour une classe du projet. Une
    /// collection donne son enveloppe (`List<`, `>`) en morceaux à part.
    pub ty: Vec<(String, bool)>,
    pub passing: Passing,
    pub comment: bool,
}

impl ClassBody {
    /// Une structure ou une énumération n'a pas de comportement propre.
    pub fn shows_methods(&self) -> bool {
        self.kind == ClassKind::Class || self.kind.is_contract()
    }

    /// Une interface n'a en général que des méthodes : une liste d'attributs vide n'y apprend rien.
    pub fn shows_attributes(&self) -> bool {
        let is_silent = self.attributes.is_empty() && !self.attributes_exhaustive;
        !(self.kind.is_contract() && is_silent)
    }

    /// Clé de « implémente », ou de « étend » pour ce qui est lui-même à implémenter.
    pub fn implements_key(&self) -> &'static str {
        if self.kind.is_contract() {
            "node.extends"
        } else {
            "node.implements"
        }
    }

    /// Ce qu'elle implémente, en toutes lettres.
    pub fn implements_text(&self) -> String {
        joined(&self.implements)
    }
}

fn joined(pieces: &[(String, bool)]) -> String {
    pieces.iter().map(|(text, _)| text.as_str()).collect()
}

impl TypedMember {
    /// Le type en toutes lettres.
    pub fn type_text(&self) -> String {
        joined(&self.ty)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MethodContent {
    pub id: EntityId,
    pub name: String,
    pub parameters: Vec<TypedMember>,
    pub returns: Option<TypedMember>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    System(SystemKind),
    Class(ClassKind),
}

impl NodeKind {
    /// Un système du genre `parent` peut contenir un tel nœud.
    pub fn is_accepted_by(self, parent: SystemKind) -> bool {
        match self {
            Self::System(kind) => parent.accepts_child(kind),
            Self::Class(_) => parent.accepts_classes(),
        }
    }

    pub fn is_entry_point(self) -> bool {
        matches!(self, Self::System(k) if k.is_entry_point())
    }

    pub fn is_exit_point(self) -> bool {
        matches!(self, Self::System(k) if k.is_exit_point())
    }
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
    Grouped(Vec<DeeperDependency>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeeperDependency {
    pub id: DependencyId,
    pub from: String,
    pub to: String,
}

/// Type d'un membre visant une classe du projet, ramené au nœud visible.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeLink {
    pub from: usize,
    /// Attribut, paramètre ou retour d'où part la flèche ; la classe elle-même pour ce qu'elle
    /// implémente.
    pub member: EntityId,
    pub to: usize,
}

impl NodeContent {
    pub fn system(&self) -> Option<&SystemBody> {
        match &self.body {
            NodeBody::System(s) => Some(s),
            NodeBody::Class(_) => None,
        }
    }

    pub fn is_reference(&self) -> bool {
        self.kind() == NodeKind::System(SystemKind::Reference)
    }

    /// Genre du nœud, pour choisir sa silhouette.
    pub fn kind(&self) -> NodeKind {
        match &self.body {
            NodeBody::System(s) => NodeKind::System(s.kind),
            NodeBody::Class(c) => NodeKind::Class(c.kind),
        }
    }

    /// Les membres du nœud (attributs, méthodes… ; entrées et sorties d'une action), pour savoir
    /// si l'un d'eux est signalé.
    pub fn members(&self) -> Vec<EntityId> {
        let class = match &self.body {
            NodeBody::Class(class) => class,
            NodeBody::System(system) => {
                let values = system.input.values.iter().chain(&system.output.values);
                return values.map(|v| v.id).collect();
            }
        };
        let methods = class.methods.iter().flat_map(|m| {
            let typed = m.parameters.iter().chain(&m.returns);
            std::iter::once(m.id).chain(typed.map(|t| t.id))
        });
        let attributes = class.attributes.iter().map(|a| a.id);
        attributes.chain(methods).collect()
    }

    /// Le nœud ou l'un de ses membres est signalé par un diagnostic.
    pub fn is_flagged(&self, flagged: &HashSet<EntityId>) -> bool {
        !flagged.is_empty()
            && (flagged.contains(&self.id.into())
                || self.members().iter().any(|m| flagged.contains(m)))
    }
}

impl Content {
    /// Les nœuds sont triés par identifiant, donc par ordre de création.
    pub fn new(project: &Project, graph: SystemId, unnamed: &str) -> Self {
        let reader = ContentReader {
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

/// Lit dans le projet ce que montre un graphe.
struct ContentReader<'a> {
    project: &'a Project,
    graph: SystemId,
    /// Ce qu'on écrit à la place d'un nom vide.
    unnamed: &'a str,
}

/// Ce que contient un système, compté par famille.
#[derive(Default)]
struct SystemContents<'a> {
    systems: usize,
    references: usize,
    classes: usize,
    actions: Vec<&'a System>,
    entry_points: usize,
    exit_points: usize,
}

/// Sur une ligne : un retour ou une tabulation n'a pas de dessin dans les polices.
pub fn single_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

impl ContentReader<'_> {
    fn name_or_unnamed(&self, name: &str) -> String {
        let name = single_line(name);
        if name.is_empty() {
            self.unnamed.to_owned()
        } else {
            name
        }
    }

    /// Compte le contenu de chaque système du projet, en un seul passage.
    fn count_contents(&self) -> HashMap<SystemId, SystemContents<'_>> {
        let project = self.project;
        let mut contents: HashMap<SystemId, SystemContents<'_>> = HashMap::new();
        for s in project.systems() {
            let Some(parent) = s.parent else { continue };
            let inside = contents.entry(parent).or_default();
            match s.kind {
                SystemKind::Action => inside.actions.push(s),
                SystemKind::Reference => inside.references += 1,
                kind if kind.is_entry_point() => inside.entry_points += 1,
                kind if kind.is_exit_point() => inside.exit_points += 1,
                _ => inside.systems += 1,
            }
        }
        for class in project.classes() {
            contents.entry(class.system).or_default().classes += 1;
        }
        // Les applications du graphe comptent aussi les points de tous leurs descendants.
        let has_application =
            (project.child_systems(self.graph)).any(|s| s.kind == SystemKind::Application);
        if has_application {
            let is_point = |s: &&System| s.kind.is_entry_point() || s.kind.is_exit_point();
            for s in project.systems().filter(is_point) {
                // Le parent a déjà compté ce point comme contenu direct.
                let outer = project.ancestors_or_self(s.id).skip(2);
                for a in outer.take_while(|a| a.id != self.graph) {
                    if a.kind == SystemKind::Application && a.parent == Some(self.graph) {
                        let inside = contents.entry(a.id).or_default();
                        if s.kind.is_exit_point() {
                            inside.exit_points += 1;
                        } else {
                            inside.entry_points += 1;
                        }
                    }
                }
            }
        }
        contents
    }

    fn systems(&self) -> Vec<NodeContent> {
        let project = self.project;
        let contents = self.count_contents();
        let nothing = SystemContents::default();
        // Tous les enfants d'un système partagent la même liste de champs hérités ; chacun y ajoute
        // les siens.
        let mut inherited = project.fields_inherited_by(self.graph);
        inherited.extend(project.fields_transmitted_by(self.graph));
        let node = |s: &System| {
            let own = project.own_fields(s.id);
            let metadata = inherited
                .iter()
                .chain(&own)
                .filter_map(|f| {
                    let value = match &project.metadata_value(s.id, f.id)?.content {
                        MetadataContent::Text(text) => single_line(text),
                        MetadataContent::Option(id) => match &f.kind {
                            MetadataKind::Enumeration(options) => {
                                single_line(&options.iter().find(|o| o.id == *id)?.label)
                            }
                            MetadataKind::FreeText => return None,
                        },
                    };
                    (!value.is_empty()).then(|| (self.name_or_unnamed(&f.name), value))
                })
                .collect();
            let inside = contents.get(&s.id).unwrap_or(&nothing);
            let mut actions = inside.actions.clone();
            actions.sort_by_key(|a| a.id);
            let reference = (s.kind == SystemKind::Reference).then(|| self.reference_target(s));
            // Une référence porte le nom de sa cible : le sien n'apprend rien.
            let name = match &reference {
                Some(target) if target.id.is_some() => target.name.clone(),
                _ => self.name_or_unnamed(&s.name),
            };
            NodeContent {
                id: NodeId::System(s.id),
                name,
                description: s.description.trim().to_owned(),
                position: s.position,
                notes: Notes::of(&s.comment, &s.links),
                body: NodeBody::System(Box::new(SystemBody {
                    kind: s.kind,
                    strict: s.strict_dependencies,
                    systems: inside.systems,
                    references: inside.references,
                    classes: inside.classes,
                    actions: actions
                        .iter()
                        .map(|a| self.name_or_unnamed(&a.name))
                        .collect(),
                    entry_points: inside.entry_points,
                    exit_points: inside.exit_points,
                    metadata,
                    outside_dependencies: Vec::new(),
                    input: self.input_or_output(s, IoDirection::Input),
                    output: self.input_or_output(s, IoDirection::Output),
                    schedule: single_line(&s.schedule),
                    recurrence: single_line(&s.recurrence),
                    method: s.http_method,
                    route: single_line(&s.route),
                    destination: single_line(&s.destination),
                    reference,
                })),
            }
        };
        project.child_systems(self.graph).map(node).collect()
    }

    fn input_or_output(&self, system: &System, direction: IoDirection) -> InputOrOutput {
        if !system.kind.accepts_io(direction) {
            return InputOrOutput::default();
        }
        let values = self.project.io_values(system.id, direction).into_iter();
        let text = match direction {
            IoDirection::Input => &system.input,
            IoDirection::Output => &system.output,
        };
        InputOrOutput {
            values: values
                .map(|v| self.typed(EntityId::IoValue(v.id), &v.name, &v.spec, &v.comment))
                .collect(),
            text: single_line(text),
        }
    }

    fn reference_target(&self, reference: &System) -> ReferenceTarget {
        let target = reference.target.and_then(|t| self.project.system(t));
        let Some(target) = target else {
            return ReferenceTarget::default();
        };
        let mut path = self.names_from_root(target.id);
        path.pop();
        ReferenceTarget {
            id: Some(target.id),
            name: self.name_or_unnamed(&target.name),
            kind: target.kind,
            path,
        }
    }

    /// Noms des ancêtres de `system` puis le sien, sans la racine, qui n'apprend rien.
    fn names_from_root(&self, system: SystemId) -> Vec<String> {
        let mut names: Vec<_> = self
            .project
            .ancestors_or_self(system)
            .filter(|s| s.parent.is_some())
            .map(|s| self.name_or_unnamed(&s.name))
            .collect();
        names.reverse();
        names
    }

    /// Morceaux d'un type ; récursif, la profondeur d'un type est bornée
    /// ([`archibald_core::MAX_TYPE_DEPTH`]).
    fn type_pieces(&self, ty: &TypeRef, out: &mut Vec<(String, bool)>) {
        let push = push_type_piece;
        match ty {
            TypeRef::Unspecified => {}
            TypeRef::External(name) => push(out, &single_line(name), false),
            TypeRef::Class(id) => {
                if let Some(c) = self.project.class(*id) {
                    push(out, &self.name_or_unnamed(&c.name), true);
                }
            }
            TypeRef::List(item) => {
                push(out, "List<", false);
                self.type_pieces(item, out);
                push(out, ">", false);
            }
            TypeRef::Map(key, value) => {
                push(out, "Map<", false);
                self.type_pieces(key, out);
                push(out, ", ", false);
                self.type_pieces(value, out);
                push(out, ">", false);
            }
        }
    }

    fn implements(&self, class: &Class) -> Vec<(String, bool)> {
        let mut pieces = Vec::new();
        for ty in &class.implements {
            if !pieces.is_empty() {
                push_type_piece(&mut pieces, ", ", false);
            }
            self.type_pieces(ty, &mut pieces);
        }
        pieces
    }

    fn typed(&self, id: EntityId, name: &str, spec: &TypeSpec, comment: &str) -> TypedMember {
        let mut ty = Vec::new();
        self.type_pieces(&spec.ty, &mut ty);
        TypedMember {
            id,
            name: self.name_or_unnamed(name),
            ty,
            passing: spec.passing,
            comment: !comment.trim().is_empty(),
        }
    }

    fn class(&self, class: &Class) -> NodeContent {
        let attributes = self.project.attributes_of(class.id).into_iter();
        let methods = self.project.methods_of(class.id).into_iter();
        let body = ClassBody {
            kind: class.kind,
            attributes: attributes
                .map(|a| self.typed(EntityId::Attribute(a.id), &a.name, &a.spec, &a.comment))
                .collect(),
            methods: methods
                .map(|m| MethodContent {
                    id: EntityId::Method(m.id),
                    name: self.name_or_unnamed(&m.name),
                    parameters: self
                        .project
                        .parameters_of(m.id)
                        .into_iter()
                        .map(|p| self.typed(EntityId::Parameter(p.id), &p.name, &p.spec, ""))
                        .collect(),
                    returns: self
                        .project
                        .return_value(m.id)
                        .map(|r| self.typed(EntityId::ReturnValue(m.id), "", &r.spec, "")),
                })
                .collect(),
            implements: self.implements(class),
            attributes_exhaustive: class.attributes_exhaustive,
            methods_exhaustive: class.methods_exhaustive,
        };
        NodeContent {
            id: NodeId::Class(class.id),
            name: self.name_or_unnamed(&class.name),
            description: class.description.trim().to_owned(),
            position: class.position,
            body: NodeBody::Class(body),
            notes: Notes::of(&class.comment, &class.links),
        }
    }

    fn name_of(&self, system: SystemId) -> String {
        let name = self.project.system(system).map_or("", |s| &s.name);
        self.name_or_unnamed(name)
    }

    fn edges(&self, nodes: &mut [NodeContent], rank: &HashMap<NodeId, usize>) -> Vec<EdgeContent> {
        let mut edges = Vec::new();
        let mut groups: HashMap<(usize, usize), usize> = HashMap::new();
        // Références posées dans ce graphe, par cible : elles y représentent leur cible, et ce
        // qu'elle contient.
        let mut stand_ins: HashMap<SystemId, SystemId> = HashMap::new();
        for s in self.project.child_systems(self.graph) {
            if let (SystemKind::Reference, Some(target)) = (s.kind, s.target) {
                stand_ins.entry(target).or_insert(s.id);
            }
        }
        // Nœud du graphe qui représente `s`, et s'il le représente exactement.
        // Une référence plus proche de `s` que son ancêtre visible le représente mieux : la
        // dépendance va à « Comptabilité » plutôt qu'au « Back-office » qui la contient.
        let place = |s: SystemId| {
            let visible = self.project.node_representing(self.graph, s);
            if visible == Some(s) {
                return Some((s, true));
            }
            if !stand_ins.is_empty() && !self.project.is_ancestor_or_self(s, self.graph) {
                let chain = self.project.ancestors_or_self(s);
                let closer = chain
                    .take_while(|a| Some(a.id) != visible)
                    .find_map(|a| stand_ins.get(&a.id).map(|r| (*r, a.id == s)));
                if closer.is_some() {
                    return closer;
                }
            }
            visible.map(|v| (v, false))
        };
        for d in self.project.dependencies() {
            let (from, to) = (place(d.from), place(d.to));
            let at = |s: SystemId| rank.get(&NodeId::System(s)).copied();
            match (from, to) {
                (Some((from, exact_from)), Some((to, exact_to))) if from != to => {
                    let (Some(i), Some(j)) = (at(from), at(to)) else {
                        continue;
                    };
                    if exact_from && exact_to {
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
                    let deeper = DeeperDependency {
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
                (Some((inside, _)), None) | (None, Some((inside, _))) => {
                    let outgoing = from.is_some();
                    let (inner, outer) = if outgoing {
                        (d.from, d.to)
                    } else {
                        (d.to, d.from)
                    };
                    let dependency = OutsideDependency {
                        outgoing,
                        inner: (inner != inside).then(|| self.name_of(inner)),
                        outer: self.names_from_root(outer).join(" / "),
                    };
                    if let Some(i) = at(inside)
                        && let NodeBody::System(body) = &mut nodes[i].body
                    {
                        body.outside_dependencies.push(dependency);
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
                NodeId::System(self.project.node_representing(self.graph, system)?)
            };
            rank.get(&node).copied()
        };
        let members = (self.project.class_member_type_uses())
            .map(|(member, class, aimed)| (member, NodeId::Class(class), aimed));
        // Entrées et sorties d'une action : une flèche par classe visée, comme un attribut.
        let io_values = self.project.all_io_values().flat_map(|v| {
            let classes = v.spec.classes().into_iter();
            classes.map(move |c| (EntityId::IoValue(v.id), NodeId::System(v.owner), c))
        });
        let links = members
            .chain(io_values)
            .filter_map(|(member, owner, aimed)| {
                let from = *rank.get(&owner)?;
                let to = target(aimed)?;
                (from != to).then_some(TypeLink { from, member, to })
            });
        links.collect()
    }
}

/// Les morceaux qui ne sont pas des classes se suivent en un seul.
fn push_type_piece(out: &mut Vec<(String, bool)>, text: &str, is_class: bool) {
    match out.last_mut() {
        Some((last, false)) if !is_class => last.push_str(text),
        _ => out.push((text.to_owned(), is_class)),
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

        fn kind(&mut self, parent: SystemId, name: &str, kind: SystemKind) -> SystemId {
            let mut s = System::new(Some(parent), name, Position::default());
            s.kind = kind;
            let id = s.id;
            self.entities.push(s.into());
            id
        }

        fn reference(&mut self, parent: SystemId, target: SystemId) -> SystemId {
            let mut s = System::new(Some(parent), "", Position::default());
            s.kind = SystemKind::Reference;
            s.target = Some(target);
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
                    linked: Vec::new(),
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
            body.outside_dependencies,
            [
                OutsideDependency {
                    outgoing: true,
                    inner: Some("Profond".into()),
                    outer: "B / B1".into()
                },
                OutsideDependency {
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

    #[test]
    fn a_dependency_leaving_the_graph_reaches_a_reference_to_its_end() {
        let (mut w, root) = World::new();
        let (a, b) = (w.system(root, "A"), w.system(root, "B"));
        let (b1, b11) = (w.system(b, "B1"), w.system(b, "B2"));
        let deep = w.system(b11, "Profond");
        let to_b1 = w.reference(a, b1);
        let to_b11 = w.reference(a, b11);
        let a1 = w.system(a, "A1");
        let exact = w.depends(a1, b1);
        w.depends(a1, deep);
        let c = w.content(a);
        let name = |id: SystemId| {
            let found = c.nodes.iter().position(|n| n.id == NodeId::System(id));
            found.expect("visible")
        };
        assert_eq!(c.edges.len(), 2, "{:?}", c.edges);
        let direct = c
            .edges
            .iter()
            .find(|e| e.to == name(to_b1))
            .expect("vers B1");
        assert_eq!(direct.from, name(a1));
        assert!(matches!(direct.kind, EdgeKind::Direct { id, .. } if id == exact));
        let deeper = c
            .edges
            .iter()
            .find(|e| e.to == name(to_b11))
            .expect("vers B2");
        assert!(matches!(&deeper.kind, EdgeKind::Grouped(list) if list[0].to == "Profond"));
        // Plus rien n'est « hors du graphe ».
        let a1_body = c.nodes[name(a1)].system().expect("système");
        assert!(a1_body.outside_dependencies.is_empty());
        // La référence montre sa cible et le chemin de son parent.
        let aim = c.nodes[name(to_b11)]
            .system()
            .and_then(|s| s.reference.clone());
        let aim = aim.expect("une référence");
        assert_eq!(
            (aim.name.as_str(), aim.path.clone()),
            ("B2", vec!["B".to_owned()])
        );
    }

    #[test]
    fn systems_list_their_actions_and_applications_count_entry_points() {
        let (mut w, root) = World::new();
        let app = w.kind(root, "Boutique", SystemKind::Application);
        let api = w.system(app, "API");
        w.kind(api, "Lister", SystemKind::HttpEndpoint);
        w.kind(app, "Nettoyer", SystemKind::Task);
        w.kind(app, "Calculer", SystemKind::Action);
        w.kind(app, "Ajouter", SystemKind::Action);
        let c = w.content(root);
        let body = c.nodes[0].system().expect("système");
        assert_eq!(body.kind, SystemKind::Application);
        assert_eq!(body.actions, ["Calculer", "Ajouter"]);
        assert_eq!(
            body.systems, 1,
            "ni la tâche, ni l'endpoint, ni les actions"
        );
        assert_eq!(body.entry_points, 2);
    }

    #[test]
    fn exit_points_are_counted_apart_with_the_descendants_of_an_application() {
        let (mut w, root) = World::new();
        let app = w.kind(root, "Boutique", SystemKind::Application);
        let orders = w.system(app, "Commandes");
        w.kind(app, "Annoncer", SystemKind::Message);
        w.kind(orders, "Débiter", SystemKind::HttpCall);
        w.kind(orders, "Facturer", SystemKind::File);
        w.kind(orders, "Commander", SystemKind::HttpEndpoint);
        let tools = w.system(root, "Outils");
        w.kind(tools, "Prévenir", SystemKind::Notification);
        let inner = w.system(tools, "Plus profond");
        w.kind(inner, "Écrire", SystemKind::File);
        let c = w.content(root);
        let counts = |i: usize| {
            let body = c.nodes[i].system().expect("système");
            (body.systems, body.entry_points, body.exit_points)
        };
        assert_eq!(counts(0), (1, 1, 3), "application : tous ses descendants");
        assert_eq!(counts(1), (1, 0, 1), "système : son contenu direct");
    }

    #[test]
    fn an_exit_point_carries_its_destination_and_what_it_sends() {
        let (mut w, root) = World::new();
        let mut point = |name: &str, kind, change: fn(&mut System)| {
            let mut s = System::new(Some(root), name, Position::default());
            s.kind = kind;
            change(&mut s);
            w.entities.push(s.into());
        };
        point("Débiter", SystemKind::HttpCall, |s| {
            s.http_method = HttpMethod::Post;
            s.route = "https://api.exemple\n/v1".into();
            s.input = "le montant".into();
            s.output = "payé, ou refusé".into();
        });
        point("Facturer", SystemKind::File, |s| {
            s.destination = " factures/{mois}.pdf ".into();
            s.input = "la facture".into();
        });
        let c = w.content(root);
        let call = c.nodes[0].system().expect("système");
        assert_eq!(call.method, HttpMethod::Post);
        assert_eq!(call.route, "https://api.exemple /v1");
        assert_eq!(
            (call.input.text.as_str(), call.output.text.as_str()),
            ("le montant", "payé, ou refusé")
        );
        let file = c.nodes[1].system().expect("système");
        assert_eq!(file.destination, "factures/{mois}.pdf");
        assert_eq!(file.input.text, "la facture");
        assert!(file.output.is_empty());
        assert!(c.nodes[1].kind().is_exit_point() && !c.nodes[1].kind().is_entry_point());
    }

    #[test]
    fn a_classic_system_counts_its_own_entry_points_and_references_apart() {
        let (mut w, root) = World::new();
        let tools = w.system(root, "Outils");
        w.kind(tools, "Purger", SystemKind::Task);
        let inner = w.system(tools, "Santé");
        w.kind(inner, "Répondre", SystemKind::HttpEndpoint);
        let other = w.system(root, "Autre");
        let target = w.system(other, "Cible");
        w.reference(tools, target);
        let c = w.content(root);
        let body = c.nodes[0].system().expect("système");
        assert_eq!(
            (body.systems, body.entry_points, body.references),
            (1, 1, 1)
        );
    }

    #[test]
    fn collections_keep_their_classes_apart_from_their_wrapping() {
        let (mut w, root) = World::new();
        let here = Class::new(root, "Ici", Position::default());
        let line = Class::new(root, "Ligne", Position::default());
        let ty = TypeRef::Map(
            Box::new(TypeRef::External("String".into())),
            Box::new(TypeRef::List(Box::new(TypeRef::Class(line.id)))),
        );
        let attribute = Attribute {
            id: AttributeId::new(),
            class: here.id,
            name: "lignes".into(),
            description: String::new(),
            spec: TypeSpec {
                ty,
                passing: Passing::Unspecified,
            },
            order: 0,
            comment: "à trier".into(),
        };
        w.entities
            .extend([attribute.into(), here.into(), line.into()]);
        let c = w.content(root);
        let NodeBody::Class(class) = &c.nodes[0].body else {
            panic!("une classe")
        };
        let typed = &class.attributes[0];
        let pieces: Vec<(&str, bool)> = typed.ty.iter().map(|(t, c)| (t.as_str(), *c)).collect();
        assert_eq!(
            pieces,
            [("Map<String, List<", false), ("Ligne", true), (">>", false)]
        );
        assert!(typed.comment);
        assert_eq!(c.types.len(), 1);
    }
}
