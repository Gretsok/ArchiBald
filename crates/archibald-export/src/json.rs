//! Rendu JSON. Structures dédiées plutôt que les types du cœur : le format est un contrat public,
//! il ne doit pas bouger quand le modèle interne évolue.

use crate::names::visible;
use crate::view::*;
use archibald_core::{
    Class, ClassId, ClassKind, ContextLink, Dependency, Diagnostic, DiagnosticKind, EntityId,
    IoDirection, LinkKind, MetadataField, MetadataKind, Method, Passing, Project, System, SystemId,
    SystemKind, TypeRef, TypeSpec,
};
use serde::Serialize;

/// 2 : genres de nœuds et de classes, références, entrées et sorties, points d'entrée et de
/// sortie, notes et liens. Les champs de la version 1 restent, avec le même sens ; mais un enfant peut désormais
/// être une référence ou une action, et les attributs d'une énumération sont ses variantes.
pub(crate) const FORMAT_VERSION: u32 = 2;

#[derive(Serialize)]
struct Document {
    format_version: u32,
    project: ProjectInfo,
    scope: SystemRef,
    /// Ancêtres du périmètre, racine en premier (vide si le périmètre est la racine).
    ancestors: Vec<Ancestor>,
    /// Systèmes hors périmètre dont il dépend.
    external_systems: Vec<ExternalSystem>,
    /// Incohérences des specs à faire trancher par leur auteur.
    issues: Vec<Issue>,
    /// Points d'entrée du périmètre (tâches, endpoints HTTP), dans l'ordre du document.
    entry_points: Vec<PointJson>,
    /// Points de sortie du périmètre (appels HTTP, fichiers, messages, notifications), de même.
    exit_points: Vec<PointJson>,
    system: SystemNode,
}

/// Point d'entrée ou de sortie.
#[derive(Serialize)]
struct PointJson {
    id: String,
    path: Vec<String>,
    kind: SystemKindJson,
    /// Application la plus proche qui le contient ; `null` si aucune.
    application: Option<SystemRef>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum SystemKindJson {
    Standard,
    Application,
    External,
    Action,
    Task,
    HttpEndpoint,
    HttpCall,
    File,
    Message,
    Notification,
    Reference,
}

impl From<SystemKind> for SystemKindJson {
    fn from(kind: SystemKind) -> Self {
        match kind {
            SystemKind::Standard => Self::Standard,
            SystemKind::Application => Self::Application,
            SystemKind::External => Self::External,
            SystemKind::Action => Self::Action,
            SystemKind::Task => Self::Task,
            SystemKind::HttpEndpoint => Self::HttpEndpoint,
            SystemKind::HttpCall => Self::HttpCall,
            SystemKind::File => Self::File,
            SystemKind::Message => Self::Message,
            SystemKind::Notification => Self::Notification,
            SystemKind::Reference => Self::Reference,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum ClassKindJson {
    Class,
    Struct,
    Enumeration,
}

#[derive(Serialize)]
struct LinkJson {
    kind: LinkKindJson,
    /// URL, ou chemin relatif au dossier du fichier de projet.
    target: String,
    label: String,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum LinkKindJson {
    Url,
    LocalPath,
}

/// Entrée ou sortie : texte libre de l'auteur et valeurs typées.
#[derive(Serialize)]
struct IoJson {
    text: String,
    values: Vec<IoValueNode>,
}

#[derive(Serialize)]
struct IoValueNode {
    id: String,
    name: String,
    description: String,
    comment: String,
    #[serde(rename = "type")]
    ty: TypeJson,
    passing: PassingJson,
}

#[derive(Serialize)]
struct TaskJson {
    /// Quand elle se lance.
    schedule: String,
    /// À quel rythme elle se répète ; vide si elle ne se répète pas.
    recurrence: String,
}

#[derive(Serialize)]
struct HttpJson {
    /// `GET`, `POST`… ; `null` si elle n'est pas précisée.
    method: Option<&'static str>,
    /// Route servie par un endpoint, adresse appelée par un appel HTTP.
    route: String,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Issue {
    /// `element` a pour type une classe de `to`, dont `from` ne dépend pas.
    MissingDependency {
        element: ElementRef,
        from: SystemRef,
        to: SystemRef,
    },
    /// Ces systèmes dépendent les uns des autres ; l'ordre ne dit rien.
    DependencyCycle { systems: Vec<SystemRef> },
}

#[derive(Serialize)]
struct ElementRef {
    kind: &'static str,
    /// Pour un retour : l'identifiant de sa méthode.
    id: String,
}

#[derive(Serialize)]
struct ProjectInfo {
    id: String,
    name: String,
}

/// Référence à un système : identifiant et chemin (noms de la racine au système).
#[derive(Serialize)]
struct SystemRef {
    id: String,
    path: Vec<String>,
}

#[derive(Serialize)]
struct ClassRef {
    id: String,
    name: String,
    system: SystemRef,
}

#[derive(Serialize)]
struct FieldRef {
    id: String,
    name: String,
}

#[derive(Serialize)]
struct Ancestor {
    id: String,
    path: Vec<String>,
    name: String,
    kind: SystemKindJson,
    description: String,
    strict_dependencies: bool,
    metadata: Vec<MetadataEntry>,
    metadata_fields: Vec<FieldDef>,
    own_metadata_fields: Vec<FieldDef>,
    dependencies: Vec<DependencyOut>,
}

#[derive(Serialize)]
struct ExternalSystem {
    id: String,
    path: Vec<String>,
    name: String,
    kind: SystemKindJson,
    description: String,
    /// Ce qu'offre un système externe.
    actions: Vec<SystemNode>,
    classes: Vec<ExternalClass>,
}

/// Définition complète : le lecteur d'un export partiel doit pouvoir utiliser cette classe.
#[derive(Serialize)]
struct ExternalClass {
    #[serde(flatten)]
    class: ClassNode,
    system: SystemRef,
}

#[derive(Serialize)]
struct SystemNode {
    id: String,
    name: String,
    path: Vec<String>,
    kind: SystemKindJson,
    description: String,
    /// Notes libres de l'auteur, en langage naturel.
    comment: String,
    links: Vec<LinkJson>,
    /// Référence : le système visé, décrit à sa propre place dans l'arbre.
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<SystemRef>,
    /// Action, tâche, endpoint HTTP, point de sortie (ce qui est envoyé).
    #[serde(skip_serializing_if = "Option::is_none")]
    input: Option<IoJson>,
    /// De même, sauf un fichier, un message ou une notification : ils partent sans réponse.
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<IoJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    task: Option<TaskJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    http: Option<HttpJson>,
    /// Fichier, message, notification : où va ce qui sort.
    #[serde(skip_serializing_if = "Option::is_none")]
    destination: Option<String>,
    strict_dependencies: bool,
    position: PositionJson,
    metadata: Vec<MetadataEntry>,
    missing_required_metadata: Vec<FieldRef>,
    /// Champs que le système transmet à son contenu.
    metadata_fields: Vec<FieldDef>,
    /// Champs propres au système : lui seul les renseigne.
    own_metadata_fields: Vec<FieldDef>,
    dependencies: Vec<DependencyOut>,
    used_by: Vec<DependencyIn>,
    classes: Vec<ClassNode>,
    children: Vec<SystemNode>,
}

#[derive(Serialize)]
struct PositionJson {
    x: f32,
    y: f32,
}

#[derive(Serialize)]
struct MetadataEntry {
    field: FieldRef,
    value: MetadataValueJson,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum MetadataValueJson {
    Text { text: String },
    Option { id: String, label: Option<String> },
}

#[derive(Serialize)]
struct FieldDef {
    id: String,
    name: String,
    description: String,
    required: bool,
    order: i32,
    kind: FieldKind,
    options: Vec<OptionDef>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum FieldKind {
    FreeText,
    Enumeration,
}

#[derive(Serialize)]
struct OptionDef {
    id: String,
    label: String,
}

#[derive(Serialize)]
struct DependencyOut {
    id: String,
    description: String,
    to: SystemRef,
}

#[derive(Serialize)]
struct DependencyIn {
    id: String,
    description: String,
    from: SystemRef,
}

#[derive(Serialize)]
struct ClassNode {
    id: String,
    name: String,
    kind: ClassKindJson,
    description: String,
    comment: String,
    links: Vec<LinkJson>,
    /// Pour une énumération : ses variantes (type facultatif = donnée portée).
    attributes_exhaustive: bool,
    methods_exhaustive: bool,
    position: PositionJson,
    attributes: Vec<AttributeNode>,
    methods: Vec<MethodNode>,
}

#[derive(Serialize)]
struct AttributeNode {
    id: String,
    name: String,
    description: String,
    comment: String,
    #[serde(rename = "type")]
    ty: TypeJson,
    passing: PassingJson,
}

#[derive(Serialize)]
struct MethodNode {
    id: String,
    name: String,
    description: String,
    comment: String,
    parameters: Vec<ParameterNode>,
    returns: Option<ReturnNode>,
}

#[derive(Serialize)]
struct ParameterNode {
    id: String,
    name: String,
    description: String,
    comment: String,
    #[serde(rename = "type")]
    ty: TypeJson,
    passing: PassingJson,
}

#[derive(Serialize)]
struct ReturnNode {
    description: String,
    comment: String,
    #[serde(rename = "type")]
    ty: TypeJson,
    passing: PassingJson,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum TypeJson {
    Unspecified,
    External {
        name: String,
    },
    Class {
        class: ClassRef,
    },
    /// Référence vers une classe qui n'existe plus.
    Missing {
        id: String,
    },
    List {
        item: Box<TypeJson>,
    },
    Map {
        key: Box<TypeJson>,
        value: Box<TypeJson>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum PassingJson {
    Unspecified,
    Copy,
    Reference,
}

pub(crate) fn render(project: &Project, scope: SystemId) -> String {
    let scope = effective_scope(project, scope);
    let b = Builder {
        project,
        dependencies: Dependencies::of(project),
    };
    let mut ancestors: Vec<_> = project.ancestors_or_self(scope).skip(1).collect();
    ancestors.reverse();
    let doc = Document {
        format_version: FORMAT_VERSION,
        project: ProjectInfo {
            id: project.root().to_string(),
            name: project.name().to_owned(),
        },
        scope: b.system_ref(scope),
        ancestors: ancestors.into_iter().map(|s| b.ancestor(s)).collect(),
        external_systems: externals(project, scope)
            .into_iter()
            .map(|e| ExternalSystem {
                id: e.system.id.to_string(),
                path: b.path(e.system.id),
                name: e.system.name.clone(),
                kind: e.system.kind.into(),
                description: e.system.description.clone(),
                actions: match e.system.kind {
                    SystemKind::External => ordered_children(project, e.system.id)
                        .into_iter()
                        .filter(|c| c.kind == SystemKind::Action)
                        .map(|c| b.node(c.id))
                        .collect(),
                    _ => Vec::new(),
                },
                classes: e
                    .classes
                    .into_iter()
                    .map(|c| ExternalClass {
                        class: b.class(c),
                        system: b.system_ref(c.system),
                    })
                    .collect(),
            })
            .collect(),
        issues: issues(project, scope)
            .iter()
            .filter_map(|d| b.issue(d))
            .collect(),
        entry_points: b.points(scope, SystemKind::is_entry_point),
        exit_points: b.points(scope, SystemKind::is_exit_point),
        system: b.node(scope),
    };
    // Une seule espace par niveau : lisible, et un tiers plus court sur un gros projet imbriqué.
    let mut bytes = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, formatter);
    // Structures sans clé non textuelle, écrites en mémoire : rien ne peut échouer.
    doc.serialize(&mut serializer)
        .expect("plain structs always serialize");
    let mut text = String::from_utf8(bytes).expect("serde_json writes UTF-8");
    text.push('\n');
    escape_invisible(&text)
}

/// serde laisse passer des caractères invisibles ou de commande (C1, inversion du sens d'écriture) :
/// les échapper garde la même donnée et ne pilote pas le terminal qui l'affiche.
fn escape_invisible(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if visible(c) == c {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

struct Builder<'a> {
    project: &'a Project,
    dependencies: Dependencies<'a>,
}

impl Builder<'_> {
    fn path(&self, id: SystemId) -> Vec<String> {
        path_names(self.project, id)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn system_ref(&self, id: SystemId) -> SystemRef {
        SystemRef {
            id: id.to_string(),
            path: self.path(id),
        }
    }

    /// Les points d'entrée ou de sortie du périmètre, dans l'ordre du document.
    fn points(&self, scope: SystemId, keep: fn(SystemKind) -> bool) -> Vec<PointJson> {
        subtree(self.project, scope)
            .into_iter()
            .filter(|s| keep(s.kind))
            .map(|s| PointJson {
                id: s.id.to_string(),
                path: self.path(s.id),
                kind: s.kind.into(),
                application: application_of(self.project, s.id).map(|a| self.system_ref(a.id)),
            })
            .collect()
    }

    fn class_ref(&self, c: &Class) -> ClassRef {
        ClassRef {
            id: c.id.to_string(),
            name: c.name.clone(),
            system: self.system_ref(c.system),
        }
    }

    fn issue(&self, d: &Diagnostic) -> Option<Issue> {
        match &d.kind {
            DiagnosticKind::MissingDependency { from, to } => {
                let (kind, id) = match d.target {
                    EntityId::IoValue(id) => ("io_value", id.to_string()),
                    EntityId::Attribute(id) => ("attribute", id.to_string()),
                    EntityId::Parameter(id) => ("parameter", id.to_string()),
                    EntityId::ReturnValue(id) => ("return", id.to_string()),
                    _ => return None,
                };
                Some(Issue::MissingDependency {
                    element: ElementRef { kind, id },
                    from: self.system_ref(*from),
                    to: self.system_ref(*to),
                })
            }
            DiagnosticKind::DependencyCycle { systems } => Some(Issue::DependencyCycle {
                systems: systems.iter().map(|s| self.system_ref(*s)).collect(),
            }),
            _ => None,
        }
    }

    fn metadata_fields(&self, id: SystemId) -> Vec<FieldDef> {
        let fields = self.project.fields_defined_by(id);
        fields.into_iter().map(Self::field_def).collect()
    }

    fn own_metadata_fields(&self, id: SystemId) -> Vec<FieldDef> {
        let fields = self.project.own_fields(id);
        fields.into_iter().map(Self::field_def).collect()
    }

    fn dependencies_of(&self, id: SystemId) -> Vec<DependencyOut> {
        let outgoing = self.dependencies.outgoing(id);
        outgoing.iter().map(|d| self.dep_out(d)).collect()
    }

    fn field_ref(f: &MetadataField) -> FieldRef {
        FieldRef {
            id: f.id.to_string(),
            name: f.name.clone(),
        }
    }

    fn metadata(&self, system: SystemId) -> (Vec<MetadataEntry>, Vec<FieldRef>) {
        let mut filled = Vec::new();
        let mut missing = Vec::new();
        for entry in metadata_of(self.project, system) {
            match entry.resolved() {
                Some(Resolved::Text(t)) => filled.push(MetadataEntry {
                    field: Self::field_ref(entry.field),
                    value: MetadataValueJson::Text { text: t.to_owned() },
                }),
                Some(Resolved::Option { id, label }) => filled.push(MetadataEntry {
                    field: Self::field_ref(entry.field),
                    value: MetadataValueJson::Option {
                        id,
                        label: label.map(str::to_owned),
                    },
                }),
                None if entry.field.required => missing.push(Self::field_ref(entry.field)),
                None => {}
            }
        }
        (filled, missing)
    }

    fn ancestor(&self, s: &System) -> Ancestor {
        Ancestor {
            id: s.id.to_string(),
            path: self.path(s.id),
            name: s.name.clone(),
            kind: s.kind.into(),
            description: s.description.clone(),
            strict_dependencies: s.strict_dependencies,
            metadata: self.metadata(s.id).0,
            metadata_fields: self.metadata_fields(s.id),
            own_metadata_fields: self.own_metadata_fields(s.id),
            dependencies: self.dependencies_of(s.id),
        }
    }

    fn node(&self, id: SystemId) -> SystemNode {
        let p = self.project;
        // `scope` et les enfants existent : ils viennent de `child_systems` ou du contrôle initial.
        let s = p.system(id).expect("system checked by the caller");
        let (metadata, missing_required_metadata) = self.metadata(id);
        let io = |direction| s.kind.accepts_io(direction).then(|| self.io(s, direction));
        SystemNode {
            id: id.to_string(),
            name: s.name.clone(),
            path: self.path(id),
            kind: s.kind.into(),
            description: s.description.clone(),
            comment: s.comment.clone(),
            links: links(&s.links),
            target: reference_target(s).map(|t| self.system_ref(t)),
            input: io(IoDirection::Input),
            output: io(IoDirection::Output),
            task: (s.kind == SystemKind::Task).then(|| TaskJson {
                schedule: s.schedule.clone(),
                recurrence: s.recurrence.clone(),
            }),
            http: s.kind.has_route().then(|| HttpJson {
                method: http_method_text(s.http_method),
                route: s.route.clone(),
            }),
            destination: s.kind.has_destination().then(|| s.destination.clone()),
            strict_dependencies: s.strict_dependencies,
            position: PositionJson {
                x: s.position.x,
                y: s.position.y,
            },
            metadata,
            missing_required_metadata,
            metadata_fields: self.metadata_fields(id),
            own_metadata_fields: self.own_metadata_fields(id),
            dependencies: self.dependencies_of(id),
            used_by: self
                .dependencies
                .incoming(id)
                .iter()
                .map(|d| self.dep_in(d))
                .collect(),
            classes: ordered_classes(p, id)
                .into_iter()
                .map(|c| self.class(c))
                .collect(),
            children: ordered_children(p, id)
                .into_iter()
                .map(|c| self.node(c.id))
                .collect(),
        }
    }

    fn io(&self, s: &System, direction: IoDirection) -> IoJson {
        let text = match direction {
            IoDirection::Input => &s.input,
            IoDirection::Output => &s.output,
        };
        let values = self.project.io_values(s.id, direction).into_iter();
        IoJson {
            text: text.clone(),
            values: values
                .map(|v| IoValueNode {
                    id: v.id.to_string(),
                    name: v.name.clone(),
                    description: v.description.clone(),
                    comment: v.comment.clone(),
                    ty: self.ty(&v.spec),
                    passing: passing(&v.spec),
                })
                .collect(),
        }
    }

    fn field_def(f: &MetadataField) -> FieldDef {
        let (kind, options) = match &f.kind {
            MetadataKind::FreeText => (FieldKind::FreeText, Vec::new()),
            MetadataKind::Enumeration(options) => (
                FieldKind::Enumeration,
                options
                    .iter()
                    .map(|o| OptionDef {
                        id: o.id.to_string(),
                        label: o.label.clone(),
                    })
                    .collect(),
            ),
        };
        FieldDef {
            id: f.id.to_string(),
            name: f.name.clone(),
            description: f.description.clone(),
            required: f.required,
            order: f.order,
            kind,
            options,
        }
    }

    fn dep_out(&self, d: &Dependency) -> DependencyOut {
        DependencyOut {
            id: d.id.to_string(),
            description: d.description.clone(),
            to: self.system_ref(d.to),
        }
    }

    fn dep_in(&self, d: &Dependency) -> DependencyIn {
        DependencyIn {
            id: d.id.to_string(),
            description: d.description.clone(),
            from: self.system_ref(d.from),
        }
    }

    fn class(&self, c: &Class) -> ClassNode {
        let p = self.project;
        ClassNode {
            id: c.id.to_string(),
            name: c.name.clone(),
            kind: match c.kind {
                ClassKind::Class => ClassKindJson::Class,
                ClassKind::Struct => ClassKindJson::Struct,
                ClassKind::Enumeration => ClassKindJson::Enumeration,
            },
            description: c.description.clone(),
            comment: c.comment.clone(),
            links: links(&c.links),
            attributes_exhaustive: c.attributes_exhaustive,
            methods_exhaustive: c.methods_exhaustive,
            position: PositionJson {
                x: c.position.x,
                y: c.position.y,
            },
            attributes: p
                .attributes_of(c.id)
                .into_iter()
                .map(|a| AttributeNode {
                    id: a.id.to_string(),
                    name: a.name.clone(),
                    description: a.description.clone(),
                    comment: a.comment.clone(),
                    ty: self.ty(&a.spec),
                    passing: passing(&a.spec),
                })
                .collect(),
            methods: p
                .methods_of(c.id)
                .into_iter()
                .map(|m| self.method(m))
                .collect(),
        }
    }

    fn method(&self, m: &Method) -> MethodNode {
        let p = self.project;
        MethodNode {
            id: m.id.to_string(),
            name: m.name.clone(),
            description: m.description.clone(),
            comment: m.comment.clone(),
            parameters: p
                .parameters_of(m.id)
                .into_iter()
                .map(|q| ParameterNode {
                    id: q.id.to_string(),
                    name: q.name.clone(),
                    description: q.description.clone(),
                    comment: q.comment.clone(),
                    ty: self.ty(&q.spec),
                    passing: passing(&q.spec),
                })
                .collect(),
            returns: p.return_value(m.id).map(|r| ReturnNode {
                description: r.description.clone(),
                comment: r.comment.clone(),
                ty: self.ty(&r.spec),
                passing: passing(&r.spec),
            }),
        }
    }

    fn ty(&self, spec: &TypeSpec) -> TypeJson {
        self.type_ref(&spec.ty)
    }

    /// Récursif : la profondeur d'un type est bornée ([`archibald_core::MAX_TYPE_DEPTH`]).
    fn type_ref(&self, ty: &TypeRef) -> TypeJson {
        match ty {
            TypeRef::Unspecified => TypeJson::Unspecified,
            TypeRef::External(name) => TypeJson::External { name: name.clone() },
            TypeRef::Class(id) => match self.project.class(*id) {
                Some(c) => TypeJson::Class {
                    class: self.class_ref(c),
                },
                None => TypeJson::Missing {
                    id: ClassId::to_string(id),
                },
            },
            TypeRef::List(item) => TypeJson::List {
                item: Box::new(self.type_ref(item)),
            },
            TypeRef::Map(key, value) => TypeJson::Map {
                key: Box::new(self.type_ref(key)),
                value: Box::new(self.type_ref(value)),
            },
        }
    }
}

fn links(links: &[ContextLink]) -> Vec<LinkJson> {
    links
        .iter()
        .map(|l| LinkJson {
            kind: match l.kind {
                LinkKind::Url => LinkKindJson::Url,
                LinkKind::LocalPath => LinkKindJson::LocalPath,
            },
            target: l.target.clone(),
            label: l.label.clone(),
        })
        .collect()
}

fn passing(spec: &TypeSpec) -> PassingJson {
    match spec.passing {
        Passing::Unspecified => PassingJson::Unspecified,
        Passing::Copy => PassingJson::Copy,
        Passing::Reference => PassingJson::Reference,
    }
}
