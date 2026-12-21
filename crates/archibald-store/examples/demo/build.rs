//! Constructeur de projet : tout passe par `Workspace::execute`, comme pour l'interface ou une IA.
//! Les systèmes, classes et champs sont retrouvés par nom (chemin « crate/module » pour un système).

use archibald_core::{
    Attribute, AttributeId, Change, ChangeSet, Class, ClassId, Command, Dependency, DependencyId,
    Entity, MetadataContent, MetadataField, MetadataFieldId, MetadataKind, MetadataOption,
    MetadataOptionId, MetadataScope, Method, MethodId, NodeId, Parameter, ParameterId, Passing,
    Position, Project, ReturnValue, System, SystemId, TypeRef, TypeSpec, Workspace,
};
use std::collections::HashMap;

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Index des entités déjà créées, partagé avec les transactions (mêmes identifiants).
#[derive(Clone, Default)]
pub struct Names {
    pub systems: HashMap<String, SystemId>,
    pub classes: HashMap<String, ClassId>,
    pub fields: HashMap<String, MetadataFieldId>,
    /// Couche de chaque crate ; ses modules la reprennent à leur création.
    pub layers: HashMap<String, String>,
}

pub struct Builder {
    pub ws: Workspace,
    pub names: Names,
    acc: Vec<Change>,
}

fn split_path(path: &str) -> (&str, &str) {
    match path.rfind('/') {
        Some(i) => (&path[..i], &path[i + 1..]),
        None => ("", path),
    }
}

/// « texte // description » : la description est facultative.
fn split_desc(spec: &str) -> (&str, &str) {
    match spec.split_once(" // ") {
        Some((body, desc)) => (body.trim(), desc.trim()),
        None => (spec.trim(), ""),
    }
}

/// Coupe aux virgules qui ne sont ni dans des chevrons, ni dans des parenthèses.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in text.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
        .into_iter()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect()
}

impl Builder {
    pub fn new(project_name: &str) -> Self {
        let project = Project::new(project_name);
        let mut names = Names::default();
        names.systems.insert(String::new(), project.root());
        Self {
            ws: Workspace::new(project),
            names,
            acc: Vec::new(),
        }
    }

    /// Reprend un projet relu en base (instantané d'une transaction, ou version principale).
    pub fn resume(project: Project, names: Names) -> Self {
        Self {
            ws: Workspace::new(project),
            names,
            acc: Vec::new(),
        }
    }

    pub fn reload(&mut self, project: Project) {
        self.ws = Workspace::new(project);
        self.acc.clear();
    }

    pub fn exec(&mut self, command: Command) -> Res<()> {
        let changes = self.ws.execute(command)?;
        self.acc.extend(changes.0);
        Ok(())
    }

    /// Les changements accumulés depuis le dernier appel : un commit.
    pub fn take(&mut self) -> ChangeSet {
        ChangeSet(std::mem::take(&mut self.acc))
    }

    pub fn sys(&self, path: &str) -> Res<SystemId> {
        self.names
            .systems
            .get(path)
            .copied()
            .ok_or_else(|| format!("système inconnu : « {path} »").into())
    }

    pub fn class_id(&self, name: &str) -> Res<ClassId> {
        self.names
            .classes
            .get(name)
            .copied()
            .ok_or_else(|| format!("classe inconnue : « {name} »").into())
    }

    // --- Systèmes ---

    pub fn system(&mut self, path: &str, description: &str, strict: bool) -> Res<SystemId> {
        let (parent_path, name) = split_path(path);
        let parent = self.sys(parent_path)?;
        let mut system = System::new(Some(parent), name, Position::default());
        system.description = description.into();
        system.strict_dependencies = strict;
        let id = system.id;
        self.exec(Command::Create(system.into()))?;
        self.names.systems.insert(path.into(), id);
        let top = path.split('/').next().unwrap_or(path);
        if let Some(layer) = self.names.layers.get(top).cloned() {
            self.set(path, "Couche", &layer)?;
        }
        Ok(id)
    }

    /// Crate de premier niveau : sa couche et son responsable sont renseignés tout de suite.
    pub fn krate(
        &mut self,
        name: &str,
        description: &str,
        strict: bool,
        layer: &str,
        owner: &str,
    ) -> Res<SystemId> {
        self.names.layers.insert(name.into(), layer.into());
        let id = self.system(name, description, strict)?;
        self.set(name, "Responsable", owner)?;
        Ok(id)
    }

    pub fn update_system(&mut self, path: &str, edit: impl FnOnce(&mut System)) -> Res<()> {
        let id = self.sys(path)?;
        let mut system = self
            .ws
            .project()
            .system(id)
            .cloned()
            .ok_or("système disparu")?;
        edit(&mut system);
        self.exec(Command::Update(system.into()))
    }

    pub fn update_class(&mut self, name: &str, edit: impl FnOnce(&mut Class)) -> Res<()> {
        let id = self.class_id(name)?;
        let mut class = self
            .ws
            .project()
            .class(id)
            .cloned()
            .ok_or("classe disparue")?;
        edit(&mut class);
        self.exec(Command::Update(class.into()))
    }

    pub fn dep(&mut self, from: &str, to: &str, description: &str) -> Res<()> {
        let dependency = Dependency {
            id: DependencyId::new(),
            from: self.sys(from)?,
            to: self.sys(to)?,
            description: description.into(),
        };
        self.exec(Command::Create(dependency.into()))
    }

    // --- Métadonnées ---

    /// Champ défini par `owner` pour ses descendants ; énumération si `options` n'est pas vide.
    pub fn field(
        &mut self,
        owner: &str,
        name: &str,
        description: &str,
        options: &[&str],
        required: bool,
    ) -> Res<MetadataFieldId> {
        let owner = self.sys(owner)?;
        let kind = if options.is_empty() {
            MetadataKind::FreeText
        } else {
            MetadataKind::Enumeration(
                options
                    .iter()
                    .map(|label| MetadataOption {
                        id: MetadataOptionId::new(),
                        label: (*label).into(),
                    })
                    .collect(),
            )
        };
        let order = i32::try_from(self.ws.project().fields_defined_by(owner).len())?;
        let field = MetadataField {
            id: MetadataFieldId::new(),
            owner,
            name: name.into(),
            description: description.into(),
            kind,
            scope: MetadataScope::Descendants,
            required,
            order,
        };
        let id = field.id;
        self.exec(Command::Create(field.into()))?;
        self.names.fields.insert(name.into(), id);
        Ok(id)
    }

    /// Renseigne un champ : texte libre, ou libellé d'une option de l'énumération.
    pub fn set(&mut self, path: &str, field: &str, value: &str) -> Res<()> {
        let system = self.sys(path)?;
        let field_id = *self
            .names
            .fields
            .get(field)
            .ok_or_else(|| format!("champ inconnu : « {field} »"))?;
        let definition = self
            .ws
            .project()
            .metadata_field(field_id)
            .ok_or("champ disparu")?;
        let content = match &definition.kind {
            MetadataKind::FreeText => MetadataContent::Text(value.into()),
            MetadataKind::Enumeration(options) => {
                let option = options
                    .iter()
                    .find(|o| o.label == value)
                    .ok_or_else(|| format!("option inconnue : « {value} »"))?;
                MetadataContent::Option(option.id)
            }
        };
        self.exec(Command::SetMetadata {
            system,
            field: field_id,
            content: Some(content),
        })
    }

    // --- Classes et membres ---

    pub fn class(
        &mut self,
        system: &str,
        name: &str,
        description: &str,
        attributes_exhaustive: bool,
        methods_exhaustive: bool,
    ) -> Res<ClassId> {
        if self.names.classes.contains_key(name) {
            return Err(format!("classe en double : « {name} »").into());
        }
        let mut class = Class::new(self.sys(system)?, name, Position::default());
        class.description = description.into();
        class.attributes_exhaustive = attributes_exhaustive;
        class.methods_exhaustive = methods_exhaustive;
        let id = class.id;
        self.exec(Command::Create(class.into()))?;
        self.names.classes.insert(name.into(), id);
        Ok(id)
    }

    /// `&T` et `&mut T` : par référence ; `T` : par valeur. Un nom de classe du projet devient un
    /// lien vers cette classe, tout le reste un type extérieur.
    fn type_spec(&self, raw: &str) -> TypeSpec {
        let text = raw.trim();
        let (passing, rest) = match text.strip_prefix('&') {
            Some(r) => {
                let r = r.trim_start();
                (
                    Passing::Reference,
                    r.strip_prefix("mut ").unwrap_or(r).trim(),
                )
            }
            None => (Passing::Copy, text),
        };
        let ty = match self.names.classes.get(rest) {
            Some(id) => TypeRef::Class(*id),
            None => TypeRef::External(rest.into()),
        };
        TypeSpec { ty, passing }
    }

    /// `nom: Type // description`, ou `nom` seul (variante d'énumération).
    pub fn attribute(&mut self, class: &str, spec: &str) -> Res<()> {
        let class_id = self.class_id(class)?;
        let (body, description) = split_desc(spec);
        let (name, type_spec) = match body.split_once(':') {
            Some((name, ty)) => (name.trim(), self.type_spec(ty)),
            None => (body, TypeSpec::default()),
        };
        let order = i32::try_from(self.ws.project().attributes_of(class_id).len())?;
        let attribute = Attribute {
            id: AttributeId::new(),
            class: class_id,
            name: name.into(),
            description: description.into(),
            spec: type_spec,
            order,
            comment: String::new(),
        };
        self.exec(Command::Create(attribute.into()))
    }

    /// `nom(param: Type, …) -> Retour // description`.
    pub fn method(&mut self, class: &str, spec: &str) -> Res<()> {
        let class_id = self.class_id(class)?;
        let (body, description) = split_desc(spec);
        let open = body
            .find('(')
            .ok_or_else(|| format!("méthode sans « ( » : {spec}"))?;
        let mut depth = 0;
        let mut close = None;
        for (i, c) in body.char_indices().skip(open) {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close = close.ok_or_else(|| format!("méthode sans « ) » : {spec}"))?;
        let order = i32::try_from(self.ws.project().methods_of(class_id).len())?;
        let method = Method {
            id: MethodId::new(),
            class: class_id,
            name: body[..open].trim().into(),
            description: description.into(),
            order,
            comment: String::new(),
        };
        let method_id = method.id;
        self.exec(Command::Create(method.into()))?;
        let params = split_top_level(&body[open + 1..close]);
        let mut order = 0;
        for param in params {
            if param.ends_with("self") {
                continue;
            }
            let (name, ty) = param
                .split_once(':')
                .ok_or_else(|| format!("paramètre sans type : {param}"))?;
            let parameter = Parameter {
                id: ParameterId::new(),
                method: method_id,
                name: name.trim().into(),
                description: String::new(),
                spec: self.type_spec(ty),
                order,
                comment: String::new(),
            };
            order += 1;
            self.exec(Command::Create(parameter.into()))?;
        }
        if let Some(ret) = body[close + 1..].trim().strip_prefix("->") {
            let value = ReturnValue {
                method: method_id,
                description: String::new(),
                spec: self.type_spec(ret),
                comment: String::new(),
            };
            self.exec(Command::Create(Entity::ReturnValue(value)))?;
        }
        Ok(())
    }

    // --- Positions ---

    /// Place chaque nœud du graphe selon `columns` : colonnes de gauche à droite, nœuds de haut en
    /// bas, centrés sur la colonne la plus haute. Les flèches vont ainsi vers la droite.
    pub fn arrange(&mut self, graph: &str, columns: &[&[&str]]) -> Res<()> {
        const GAP_X: f32 = 168.0;
        const GAP_Y: f32 = 72.0;
        let graph_id = self.sys(graph)?;
        let project = self.ws.project();
        let mut laid: Vec<Vec<(NodeId, f32, f32)>> = Vec::new();
        for column in columns {
            let mut nodes = Vec::new();
            for name in *column {
                let path = if graph.is_empty() {
                    (*name).to_owned()
                } else {
                    format!("{graph}/{name}")
                };
                if let Some(id) = self.names.systems.get(&path) {
                    let (w, h) = system_size(project, *id);
                    nodes.push((NodeId::System(*id), w, h));
                } else if let Some(id) = self.names.classes.get(*name) {
                    let class = project.class(*id).ok_or("classe disparue")?;
                    if class.system != graph_id {
                        return Err(format!("« {name} » n'est pas dans « {graph} »").into());
                    }
                    let (w, h) = class_size(project, *id);
                    nodes.push((NodeId::Class(*id), w, h));
                } else {
                    return Err(format!("nœud inconnu dans « {graph} » : {name}").into());
                }
            }
            laid.push(nodes);
        }
        let expected =
            project.child_systems(graph_id).count() + project.classes_of(graph_id).count();
        let placed: usize = laid.iter().map(Vec::len).sum();
        if expected != placed {
            return Err(format!("« {graph} » : {placed} nœuds placés sur {expected}").into());
        }
        let height_of = |nodes: &[(NodeId, f32, f32)]| {
            nodes.iter().map(|n| n.2).sum::<f32>() + GAP_Y * nodes.len().saturating_sub(1) as f32
        };
        let tallest = laid.iter().map(|c| height_of(c)).fold(0.0, f32::max);
        let mut moves = Vec::new();
        let mut x = 80.0;
        for column in &laid {
            let mut y = 80.0 + (tallest - height_of(column)) / 2.0;
            for (id, _, h) in column {
                moves.push((*id, Position::new(snap(x), snap(y))));
                y += h + GAP_Y;
            }
            x += column.iter().map(|n| n.1).fold(0.0, f32::max) + GAP_X;
        }
        self.exec(Command::MoveNodes(moves))
    }

    /// Emplacement libre sous tous les nœuds déjà placés du graphe, aligné à gauche.
    pub fn below(&self, graph: &str) -> Res<Position> {
        let graph_id = self.sys(graph)?;
        let project = self.ws.project();
        let mut left = f32::MAX;
        let mut bottom = 80.0f32;
        for s in project.child_systems(graph_id) {
            left = left.min(s.position.x);
            bottom = bottom.max(s.position.y + system_size(project, s.id).1);
        }
        for c in project.classes_of(graph_id) {
            left = left.min(c.position.x);
            bottom = bottom.max(c.position.y + class_size(project, c.id).1);
        }
        let left = if left == f32::MAX { 80.0 } else { left };
        Ok(Position::new(snap(left), snap(bottom + 72.0)))
    }

    pub fn place(&mut self, node: NodeId, at: Position) -> Res<()> {
        self.exec(Command::MoveNodes(vec![(node, at)]))
    }
}

fn snap(v: f32) -> f32 {
    (v / 8.0).round() * 8.0
}

/// Taille d'un système à l'écran, volontairement un peu large : mieux vaut un blanc qu'un
/// chevauchement.
pub fn system_size(project: &Project, id: SystemId) -> (f32, f32) {
    let Some(s) = project.system(id) else {
        return (280.0, 240.0);
    };
    let meta = project.metadata_values().filter(|v| v.system == id).count();
    let name = s.name.chars().count() as f32;
    let floor = if s.description.len() > 60 {
        240.0
    } else {
        200.0
    };
    let width = (name * 9.5 + 36.0).clamp(floor, 280.0);
    let inner = width - 34.0;
    let name_lines = (name * 9.5 / inner).ceil().clamp(1.0, 2.0);
    let desc_lines = if s.description.is_empty() {
        0.0
    } else {
        (s.description.chars().count() as f32 * 6.8 / inner)
            .ceil()
            .clamp(1.0, 3.0)
    };
    let mut height = 15.0 + 21.0 * name_lines + 42.0 + 8.0;
    if desc_lines > 0.0 {
        height += 3.0 + 17.0 * desc_lines;
    }
    if meta > 0 {
        height += 7.0 + 16.0 * meta.min(3) as f32 + if meta > 3 { 16.0 } else { 0.0 };
    }
    ((width / 8.0).ceil() * 8.0, (height / 8.0).ceil() * 8.0)
}

pub fn class_size(project: &Project, id: ClassId) -> (f32, f32) {
    let Some(class) = project.class(id) else {
        return (352.0, 300.0);
    };
    let type_len = |spec: &TypeSpec| match &spec.ty {
        TypeRef::Class(c) => project.class(*c).map_or(8, |c| c.name.chars().count()),
        TypeRef::External(t) => t.chars().count(),
        TypeRef::Unspecified => 0,
        // Approximation : la démo n'en contient pas.
        TypeRef::List(_) | TypeRef::Map(..) => 12,
    } + 9;
    let mut widest = class.name.chars().count() as f32 * 8.5;
    let mut rows = 0.0;
    for a in project.attributes_of(id) {
        let len = a.name.chars().count() + 2 + type_len(&a.spec);
        widest = widest.max(len as f32 * 7.3);
        rows += 1.0;
    }
    for m in project.methods_of(id) {
        let params = project.parameters_of(m.id);
        let mut len = m.name.chars().count() + 4;
        for p in &params {
            len += p.name.chars().count() + 2 + type_len(&p.spec) + 2;
        }
        if let Some(r) = project.return_value(m.id) {
            len += 4 + type_len(&r.spec);
        }
        widest = widest.max((len as f32 * 7.3).min(328.0));
        rows += if len as f32 * 7.3 > 328.0 {
            1.0 + params.len() as f32
        } else {
            1.0
        };
    }
    let width = (widest + 26.0).clamp(176.0, 352.0);
    let desc_lines = if class.description.is_empty() {
        0.0
    } else {
        (class.description.chars().count() as f32 * 6.2 / (width - 24.0))
            .ceil()
            .clamp(1.0, 2.0)
    };
    let height = 7.0 + 19.0 + 15.0 * desc_lines + 6.0 + 2.0 * 24.0 + 17.0 * rows + 8.0;
    ((width / 8.0).ceil() * 8.0, (height / 8.0).ceil() * 8.0)
}
