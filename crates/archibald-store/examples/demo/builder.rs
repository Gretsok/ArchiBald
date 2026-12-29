//! Constructeur de projet : tout passe par `Workspace::execute`, comme pour l'interface ou une IA.
//! Les systèmes, classes et champs sont retrouvés par nom (chemin « crate/module » pour un système).

use crate::outline::path_in;
use archibald_core::{
    Attribute, AttributeId, Change, ChangeSet, Class, ClassId, Command, Dependency, DependencyId,
    MetadataContent, MetadataField, MetadataFieldId, MetadataKind, MetadataOption,
    MetadataOptionId, MetadataScope, Method, MethodId, NodeId, Parameter, ParameterId, Passing,
    Position, Project, ReturnValue, System, SystemId, TypeRef, TypeSpec, Workspace,
};
use std::collections::HashMap;

pub type DemoResult<T> = Result<T, Box<dyn std::error::Error>>;

/// Espace entre deux colonnes, et entre deux nœuds d'une colonne.
const COLUMN_GAP: f32 = 168.0;
const NODE_GAP: f32 = 72.0;
const MARGIN: f32 = 80.0;

/// Identifiants des entités déjà créées, par nom. Partagé avec les transactions, qui travaillent
/// sur une copie du projet où les identifiants sont les mêmes.
#[derive(Clone, Default)]
pub struct EntityNames {
    systems: HashMap<String, SystemId>,
    classes: HashMap<String, ClassId>,
    fields: HashMap<String, MetadataFieldId>,
    /// Couche de chaque crate ; ses modules la reprennent à leur création.
    crate_layers: HashMap<String, String>,
}

pub struct Builder {
    workspace: Workspace,
    names: EntityNames,
    uncommitted: Vec<Change>,
}

/// « texte // description » : la description est facultative.
pub fn split_description(line: &str) -> (&str, &str) {
    line.split_once(" // ").unwrap_or((line, ""))
}

/// Coupe aux virgules qui ne sont ni dans des chevrons, ni dans des parenthèses ou des crochets.
fn split_parameters(text: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0i32;
    text.split(move |c| {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            _ => {}
        }
        c == ',' && depth == 0
    })
    .map(str::trim)
    .filter(|parameter| !parameter.is_empty())
}

pub fn metadata_option(label: &str) -> MetadataOption {
    MetadataOption {
        id: MetadataOptionId::new(),
        label: label.into(),
    }
}

impl Builder {
    pub fn new(project_name: &str) -> Self {
        let project = Project::new(project_name);
        let mut names = EntityNames::default();
        names.systems.insert(String::new(), project.root());
        Self::resume(project, names)
    }

    /// Reprend un projet relu en base (instantané d'une transaction, ou version principale).
    pub fn resume(project: Project, names: EntityNames) -> Self {
        Self {
            workspace: Workspace::new(project),
            names,
            uncommitted: Vec::new(),
        }
    }

    pub fn project(&self) -> &Project {
        self.workspace.project()
    }

    pub fn names(&self) -> &EntityNames {
        &self.names
    }

    pub fn execute(&mut self, command: Command) -> DemoResult<()> {
        let changes = self.workspace.execute(command)?;
        self.uncommitted.extend(changes.0);
        Ok(())
    }

    /// Les changements accumulés depuis le dernier appel : un commit.
    pub fn take_changes(&mut self) -> ChangeSet {
        ChangeSet(std::mem::take(&mut self.uncommitted))
    }

    fn system_id(&self, path: &str) -> DemoResult<SystemId> {
        let id = self.names.systems.get(path).copied();
        id.ok_or_else(|| format!("système inconnu : « {path} »").into())
    }

    pub fn class_id(&self, name: &str) -> DemoResult<ClassId> {
        let id = self.names.classes.get(name).copied();
        id.ok_or_else(|| format!("classe inconnue : « {name} »").into())
    }

    pub fn field(&self, name: &str) -> DemoResult<&MetadataField> {
        let id = self.names.fields.get(name);
        id.and_then(|id| self.project().metadata_field(*id))
            .ok_or_else(|| format!("champ inconnu : « {name} »").into())
    }

    // --- Systèmes ---

    pub fn create_system(
        &mut self,
        path: &str,
        description: &str,
        strict: bool,
    ) -> DemoResult<SystemId> {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let parent = self.system_id(parent)?;
        let mut system = System::new(Some(parent), name, Position::default());
        system.description = description.into();
        system.strict_dependencies = strict;
        let id = system.id;
        self.execute(Command::Create(system.into()))?;
        self.names.systems.insert(path.into(), id);
        let crate_name = path.split('/').next().unwrap_or(path);
        if let Some(layer) = self.names.crate_layers.get(crate_name).cloned() {
            self.set_metadata(path, "Couche", &layer)?;
        }
        Ok(id)
    }

    /// Crate de premier niveau : sa couche et son responsable sont renseignés tout de suite.
    pub fn create_crate(
        &mut self,
        name: &str,
        description: &str,
        strict: bool,
        layer: &str,
        owner: &str,
    ) -> DemoResult<()> {
        self.names.crate_layers.insert(name.into(), layer.into());
        self.create_system(name, description, strict)?;
        self.set_metadata(name, "Responsable", owner)
    }

    pub fn update_system(&mut self, path: &str, edit: impl FnOnce(&mut System)) -> DemoResult<()> {
        let system = self.project().system(self.system_id(path)?).cloned();
        let mut system = system.ok_or("système disparu")?;
        edit(&mut system);
        self.execute(Command::Update(system.into()))
    }

    pub fn update_class(&mut self, name: &str, edit: impl FnOnce(&mut Class)) -> DemoResult<()> {
        let class = self.project().class(self.class_id(name)?).cloned();
        let mut class = class.ok_or("classe disparue")?;
        edit(&mut class);
        self.execute(Command::Update(class.into()))
    }

    pub fn create_dependency(&mut self, from: &str, to: &str, description: &str) -> DemoResult<()> {
        let dependency = Dependency {
            id: DependencyId::new(),
            from: self.system_id(from)?,
            to: self.system_id(to)?,
            description: description.into(),
            linked: Vec::new(),
        };
        self.execute(Command::Create(dependency.into()))
    }

    // --- Métadonnées ---

    /// Champ défini par `owner` pour ses descendants ; énumération si `options` n'est pas vide.
    pub fn create_field(
        &mut self,
        owner: &str,
        name: &str,
        description: &str,
        options: &[&str],
        required: bool,
    ) -> DemoResult<()> {
        let owner = self.system_id(owner)?;
        let options: Vec<_> = options.iter().map(|label| metadata_option(label)).collect();
        let field = MetadataField {
            id: MetadataFieldId::new(),
            owner,
            name: name.into(),
            description: description.into(),
            kind: match options.is_empty() {
                true => MetadataKind::FreeText,
                false => MetadataKind::Enumeration(options),
            },
            scope: MetadataScope::Descendants,
            required,
            order: i32::try_from(self.project().fields_transmitted_by(owner).len())?,
        };
        self.names.fields.insert(name.into(), field.id);
        self.execute(Command::Create(field.into()))
    }

    /// Renseigne un champ : texte libre, ou libellé d'une option de l'énumération.
    pub fn set_metadata(&mut self, path: &str, field: &str, value: &str) -> DemoResult<()> {
        let field = self.field(field)?;
        let content = match &field.kind {
            MetadataKind::FreeText => MetadataContent::Text(value.into()),
            MetadataKind::Enumeration(options) => {
                let option = options.iter().find(|o| o.label == value);
                let option = option.ok_or_else(|| format!("option inconnue : « {value} »"))?;
                MetadataContent::Option(option.id)
            }
        };
        self.execute(Command::SetMetadata {
            system: self.system_id(path)?,
            field: field.id,
            content: Some(content),
        })
    }

    // --- Classes et membres ---

    pub fn create_class(
        &mut self,
        system: &str,
        name: &str,
        description: &str,
        attributes_exhaustive: bool,
        methods_exhaustive: bool,
    ) -> DemoResult<()> {
        let mut class = Class::new(self.system_id(system)?, name, Position::default());
        class.description = description.into();
        class.attributes_exhaustive = attributes_exhaustive;
        class.methods_exhaustive = methods_exhaustive;
        if self.names.classes.insert(name.into(), class.id).is_some() {
            return Err(format!("classe en double : « {name} »").into());
        }
        self.execute(Command::Create(class.into()))
    }

    /// `&T` et `&mut T` : par référence ; `T` : par valeur. Un nom de classe du projet devient un
    /// lien vers cette classe, tout le reste un type extérieur.
    fn parse_type_spec(&self, text: &str) -> TypeSpec {
        let text = text.trim();
        let (passing, name) = match text.strip_prefix('&') {
            Some(target) => (
                Passing::Reference,
                target.strip_prefix("mut ").unwrap_or(target),
            ),
            None => (Passing::Copy, text),
        };
        let ty = match self.names.classes.get(name) {
            Some(id) => TypeRef::Class(*id),
            None => TypeRef::External(name.into()),
        };
        TypeSpec { ty, passing }
    }

    /// Une méthode si une parenthèse vient avant tout « : », sinon un attribut.
    pub fn create_member(&mut self, class: &str, line: &str) -> DemoResult<()> {
        let class = self.class_id(class)?;
        let (body, description) = split_description(line);
        match body.find(['(', ':']).map(|i| body.as_bytes()[i]) {
            Some(b'(') => self.create_method(class, body, description),
            _ => self.create_attribute(class, body, description),
        }
    }

    /// `nom: Type`, ou `nom` seul (variante d'énumération).
    fn create_attribute(
        &mut self,
        class: ClassId,
        body: &str,
        description: &str,
    ) -> DemoResult<()> {
        let (name, spec) = match body.split_once(':') {
            Some((name, ty)) => (name, self.parse_type_spec(ty)),
            None => (body, TypeSpec::default()),
        };
        let attribute = Attribute {
            id: AttributeId::new(),
            class,
            name: name.into(),
            description: description.into(),
            spec,
            order: i32::try_from(self.project().attributes_of(class).len())?,
            comment: String::new(),
        };
        self.execute(Command::Create(attribute.into()))
    }

    /// `nom(param: Type, …) -> Retour`.
    fn create_method(&mut self, class: ClassId, body: &str, description: &str) -> DemoResult<()> {
        let (signature, returned) = match body.split_once(") -> ") {
            Some((signature, returned)) => (signature, Some(returned)),
            None => (body.trim_end_matches(')'), None),
        };
        let (name, parameters) = signature.split_once('(').ok_or("méthode sans « ( »")?;
        let method = Method {
            id: MethodId::new(),
            class,
            name: name.into(),
            description: description.into(),
            order: i32::try_from(self.project().methods_of(class).len())?,
            comment: String::new(),
        };
        let method_id = method.id;
        self.execute(Command::Create(method.into()))?;
        let parameters = split_parameters(parameters).filter(|p| !p.ends_with("self"));
        for (order, parameter) in (0..).zip(parameters) {
            let (name, ty) = parameter
                .split_once(':')
                .ok_or_else(|| format!("paramètre sans type : {parameter}"))?;
            let parameter = Parameter {
                id: ParameterId::new(),
                method: method_id,
                name: name.into(),
                description: String::new(),
                spec: self.parse_type_spec(ty),
                order,
                comment: String::new(),
            };
            self.execute(Command::Create(parameter.into()))?;
        }
        if let Some(returned) = returned {
            let value = ReturnValue {
                method: method_id,
                description: String::new(),
                spec: self.parse_type_spec(returned),
                comment: String::new(),
            };
            self.execute(Command::Create(value.into()))?;
        }
        Ok(())
    }

    // --- Positions ---

    /// Place chaque nœud du graphe selon `columns` : colonnes de gauche à droite, nœuds de haut en
    /// bas, centrés sur la colonne la plus haute. Les flèches vont ainsi vers la droite.
    pub fn arrange_in_columns(&mut self, graph: &str, columns: &[Vec<&str>]) -> DemoResult<()> {
        let graph_id = self.system_id(graph)?;
        let project = self.project();
        let column_height = |nodes: &[(NodeId, f32, f32)]| {
            let gaps = NODE_GAP * nodes.len().saturating_sub(1) as f32;
            nodes.iter().map(|(_, _, height)| height).sum::<f32>() + gaps
        };
        let mut sized_columns = Vec::new();
        for column in columns {
            let mut nodes = Vec::new();
            for name in column {
                let node = match self.names.systems.get(&path_in(graph, name)) {
                    Some(id) => NodeId::System(*id),
                    None => NodeId::Class(self.class_id(name)?),
                };
                let (width, height) = estimated_size(project, node);
                nodes.push((node, width, height));
            }
            sized_columns.push(nodes);
        }
        let in_graph =
            project.child_systems(graph_id).count() + project.classes_of(graph_id).count();
        let placed: usize = sized_columns.iter().map(Vec::len).sum();
        if in_graph != placed {
            return Err(format!("« {graph} » : {placed} nœuds placés sur {in_graph}").into());
        }
        let tallest = sized_columns
            .iter()
            .map(|nodes| column_height(nodes))
            .fold(0.0, f32::max);
        let mut moves = Vec::new();
        let mut x = MARGIN;
        for nodes in &sized_columns {
            let mut y = MARGIN + (tallest - column_height(nodes)) / 2.0;
            for (node, _, height) in nodes {
                moves.push((*node, snapped_position(x, y)));
                y += height + NODE_GAP;
            }
            x += nodes.iter().map(|(_, width, _)| *width).fold(0.0, f32::max) + COLUMN_GAP;
        }
        self.execute(Command::MoveNodes(moves))
    }

    /// Emplacement libre sous tous les nœuds déjà placés du graphe, aligné à gauche.
    pub fn free_position_below(&self, graph: &str) -> DemoResult<Position> {
        let graph = self.system_id(graph)?;
        let project = self.project();
        let systems = project
            .child_systems(graph)
            .map(|s| (NodeId::System(s.id), s.position));
        let classes = project
            .classes_of(graph)
            .map(|c| (NodeId::Class(c.id), c.position));
        let (mut left, mut bottom) = (f32::MAX, MARGIN);
        for (node, position) in systems.chain(classes) {
            left = left.min(position.x);
            bottom = bottom.max(position.y + estimated_size(project, node).1);
        }
        Ok(snapped_position(left, bottom + NODE_GAP))
    }
}

/// Aligné sur la grille du graphe.
fn snapped_position(x: f32, y: f32) -> Position {
    let snap = |v: f32| (v / 8.0).round() * 8.0;
    Position::new(snap(x), snap(y))
}

/// Taille d'un nœud à l'écran, volontairement un peu large : mieux vaut un blanc qu'un
/// chevauchement. Estimée, car ce crate ne connaît ni les polices ni le graphe d'egui.
fn estimated_size(project: &Project, node: NodeId) -> (f32, f32) {
    let (width, height) = match node {
        NodeId::System(id) => estimated_system_size(project, id),
        NodeId::Class(id) => estimated_class_size(project, id),
    };
    ((width / 8.0).ceil() * 8.0, (height / 8.0).ceil() * 8.0)
}

/// Lignes que prend `text` une fois coupé à `width`, `maximum` au plus ; aucune s'il est vide.
fn line_count(text: &str, character_width: f32, width: f32, maximum: f32) -> f32 {
    (text.chars().count() as f32 * character_width / width)
        .ceil()
        .min(maximum)
}

fn estimated_system_size(project: &Project, id: SystemId) -> (f32, f32) {
    let Some(system) = project.system(id) else {
        return (280.0, 240.0);
    };
    let narrowest = match system.description.len() > 60 {
        true => 240.0,
        false => 200.0,
    };
    let width = (system.name.chars().count() as f32 * 9.5 + 36.0).clamp(narrowest, 280.0);
    let text_width = width - 34.0;
    let name_lines = line_count(&system.name, 9.5, text_width, 2.0).max(1.0);
    let description_lines = line_count(&system.description, 6.8, text_width, 3.0);
    let mut height = 15.0 + 21.0 * name_lines + 42.0 + 8.0;
    if description_lines > 0.0 {
        height += 3.0 + 17.0 * description_lines;
    }
    let metadata = project.metadata_values().filter(|v| v.system == id).count();
    if metadata > 0 {
        // Trois valeurs au plus, puis une ligne pour dire qu'il y en a d'autres.
        height += 7.0 + 16.0 * metadata.min(4) as f32;
    }
    (width, height)
}

fn estimated_class_size(project: &Project, id: ClassId) -> (f32, f32) {
    /// Au-delà, une méthode passe à une ligne par paramètre.
    const WIDEST_ROW: f32 = 328.0;
    let Some(class) = project.class(id) else {
        return (352.0, 300.0);
    };
    let length = |text: &str| text.chars().count();
    let type_length = |spec: &TypeSpec| match &spec.ty {
        TypeRef::Class(c) => project.class(*c).map_or(8, |c| length(&c.name)),
        TypeRef::External(name) => length(name),
        TypeRef::Unspecified => 0,
        // Approximation : la démo n'en contient pas.
        TypeRef::List(_) | TypeRef::Map(..) => 12,
    } + 9;
    let mut widest = length(&class.name) as f32 * 8.5;
    let mut rows = 0.0;
    for a in project.attributes_of(id) {
        widest = widest.max((length(&a.name) + 2 + type_length(&a.spec)) as f32 * 7.3);
        rows += 1.0;
    }
    for m in project.methods_of(id) {
        let parameters = project.parameters_of(m.id);
        let parameters_length: usize = parameters
            .iter()
            .map(|p| length(&p.name) + 4 + type_length(&p.spec))
            .sum();
        let returned = project.return_value(m.id);
        let returned_length = returned.map_or(0, |r| 4 + type_length(&r.spec));
        let width = (length(&m.name) + 4 + parameters_length + returned_length) as f32 * 7.3;
        widest = widest.max(width.min(WIDEST_ROW));
        rows += 1.0;
        if width > WIDEST_ROW {
            rows += parameters.len() as f32;
        }
    }
    let width = (widest + 26.0).clamp(176.0, 352.0);
    let description_lines = line_count(&class.description, 6.2, width - 24.0, 2.0);
    let height = 7.0 + 19.0 + 15.0 * description_lines + 6.0 + 2.0 * 24.0 + 17.0 * rows + 8.0;
    (width, height)
}
