//! Rendu JSON. Structures dédiées plutôt que les types du cœur : le format est un contrat public,
//! il ne doit pas bouger quand le modèle interne évolue.

use crate::names::visible;
use crate::view::*;
use archibald_core::{
    Class, ClassId, ClassKind, ContextLink, Dependency, Diagnostic, DiagnosticKind, EntityId,
    IoDirection, LinkKind, MetadataField, MetadataKind, MetadataScope, Method, Passing, Project,
    System, SystemId, SystemKind, TypeRef, TypeSpec,
};
use serde::Serialize;

/// 2 : genres de nœuds et de classes, références, entrées et sorties, points d'entrée et de
/// sortie, notes et liens. Les champs de la version 1 restent, avec le même sens ; mais un enfant peut désormais
/// être une référence ou une action, et les attributs d'une énumération sont ses variantes.
pub(crate) const FORMAT_VERSION: u32 = 2;

#[derive(Serialize)]
struct Document {
    format_version: u32,
    project: NamedRef,
    scope: SystemRef,
    /// Ancêtres du périmètre, racine en premier (vide si le périmètre est la racine).
    ancestors: Vec<Ancestor>,
    /// Systèmes hors périmètre dont il dépend.
    external_systems: Vec<OutsideSystemNode>,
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
    kind: &'static str,
    /// Application la plus proche qui le contient ; `null` si aucune.
    application: Option<SystemRef>,
}

#[derive(Serialize)]
struct LinkJson {
    kind: &'static str,
    /// URL, ou chemin relatif au dossier du fichier de projet.
    target: String,
    label: String,
}

/// Entrée ou sortie : texte libre de l'auteur et valeurs typées.
#[derive(Serialize)]
struct IoJson {
    text: String,
    values: Vec<TypedMemberNode>,
}

/// Attribut, paramètre, valeur d'entrée ou de sortie.
#[derive(Serialize)]
struct TypedMemberNode {
    id: String,
    name: String,
    description: String,
    comment: String,
    #[serde(rename = "type")]
    ty: TypeJson,
    passing: &'static str,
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
    /// `element` a pour type une classe de `to`, dont `from` ne dépend pas ; si c'est une classe,
    /// elle l'implémente.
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

/// Identifiant et nom : le projet, un champ de métadonnées.
#[derive(Serialize)]
struct NamedRef {
    id: String,
    name: String,
}

#[derive(Serialize)]
struct Ancestor {
    id: String,
    path: Vec<String>,
    name: String,
    kind: &'static str,
    description: String,
    strict_dependencies: bool,
    metadata: Vec<MetadataEntry>,
    metadata_fields: Vec<FieldDef>,
    own_metadata_fields: Vec<FieldDef>,
    dependencies: Vec<DependencyOut>,
}

#[derive(Serialize)]
struct OutsideSystemNode {
    id: String,
    path: Vec<String>,
    name: String,
    kind: &'static str,
    description: String,
    /// Ce qu'offre un système externe.
    actions: Vec<SystemNode>,
    classes: Vec<OutsideClassNode>,
}

/// Définition complète : le lecteur d'un export partiel doit pouvoir utiliser cette classe.
#[derive(Serialize)]
struct OutsideClassNode {
    #[serde(flatten)]
    class: ClassNode,
    system: SystemRef,
}

#[derive(Serialize)]
struct SystemNode {
    id: String,
    name: String,
    path: Vec<String>,
    kind: &'static str,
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
    missing_required_metadata: Vec<NamedRef>,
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
    field: NamedRef,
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
    kind: &'static str,
    options: Vec<OptionDef>,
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
    /// Ce que l'auteur dit qu'elle fait intervenir : nœuds, attributs, méthodes.
    linked: Vec<LinkedElement>,
    to: SystemRef,
}

#[derive(Serialize)]
struct LinkedElement {
    kind: &'static str,
    id: String,
    /// Noms, de la racine à l'élément.
    path: Vec<String>,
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
    kind: &'static str,
    description: String,
    comment: String,
    links: Vec<LinkJson>,
    /// Pour une énumération : ses variantes (type facultatif = donnée portée).
    attributes_exhaustive: bool,
    methods_exhaustive: bool,
    position: PositionJson,
    /// Interfaces et traits implémentés ; étendus, si c'en est un.
    implements: Vec<TypeJson>,
    attributes: Vec<TypedMemberNode>,
    methods: Vec<MethodNode>,
}

#[derive(Serialize)]
struct MethodNode {
    id: String,
    name: String,
    description: String,
    comment: String,
    parameters: Vec<TypedMemberNode>,
    returns: Option<ReturnNode>,
}

#[derive(Serialize)]
struct ReturnNode {
    description: String,
    comment: String,
    #[serde(rename = "type")]
    ty: TypeJson,
    passing: &'static str,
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

pub(crate) fn render(project: &Project, scope: SystemId) -> String {
    let scope = effective_scope(project, scope);
    let builder = JsonBuilder {
        project,
        dependencies: DependenciesBySystem::of(project),
    };
    let doc = Document {
        format_version: FORMAT_VERSION,
        project: NamedRef {
            id: project.root().to_string(),
            name: project.name().to_owned(),
        },
        scope: builder.system_ref(scope),
        ancestors: ancestors_from_root(project, scope)
            .into_iter()
            .map(|s| builder.ancestor_node(s))
            .collect(),
        external_systems: systems_used_outside_scope(project, scope)
            .into_iter()
            .map(|e| OutsideSystemNode {
                id: e.system.id.to_string(),
                path: builder.path(e.system.id),
                name: e.system.name.clone(),
                kind: system_kind_name(e.system.kind),
                description: e.system.description.clone(),
                actions: match e.system.kind {
                    SystemKind::External => actions_of(project, e.system.id)
                        .into_iter()
                        .map(|c| builder.system_node(c.id))
                        .collect(),
                    _ => Vec::new(),
                },
                classes: e
                    .classes
                    .into_iter()
                    .map(|c| OutsideClassNode {
                        class: builder.class_node(c),
                        system: builder.system_ref(c.system),
                    })
                    .collect(),
            })
            .collect(),
        issues: unresolved_inconsistencies(project, scope)
            .iter()
            .filter_map(|d| builder.issue(d))
            .collect(),
        entry_points: builder.entry_or_exit_points(scope, SystemKind::is_entry_point),
        exit_points: builder.entry_or_exit_points(scope, SystemKind::is_exit_point),
        system: builder.system_node(scope),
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

struct JsonBuilder<'a> {
    project: &'a Project,
    dependencies: DependenciesBySystem<'a>,
}

impl JsonBuilder<'_> {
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
    fn entry_or_exit_points(
        &self,
        scope: SystemId,
        keep: fn(SystemKind) -> bool,
    ) -> Vec<PointJson> {
        systems_in_scope(self.project, scope)
            .into_iter()
            .filter(|s| keep(s.kind))
            .map(|s| PointJson {
                id: s.id.to_string(),
                path: self.path(s.id),
                kind: system_kind_name(s.kind),
                application: enclosing_application(self.project, s.id)
                    .map(|a| self.system_ref(a.id)),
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
                    EntityId::Class(id) => ("class", id.to_string()),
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

    fn field_defs(&self, id: SystemId, scope: MetadataScope) -> Vec<FieldDef> {
        let fields = self.project.fields_with_scope(id, scope);
        fields.into_iter().map(Self::field_def).collect()
    }

    fn dependencies_of(&self, id: SystemId) -> Vec<DependencyOut> {
        let outgoing = self.dependencies.outgoing(id);
        outgoing
            .iter()
            .map(|d| self.outgoing_dependency(d))
            .collect()
    }

    fn field_ref(f: &MetadataField) -> NamedRef {
        NamedRef {
            id: f.id.to_string(),
            name: f.name.clone(),
        }
    }

    fn filled_and_missing_metadata(&self, system: SystemId) -> (Vec<MetadataEntry>, Vec<NamedRef>) {
        let mut filled = Vec::new();
        let mut missing = Vec::new();
        for entry in applicable_fields_of(self.project, system) {
            match entry.filled_value() {
                Some(value) => filled.push(MetadataEntry {
                    field: Self::field_ref(entry.field),
                    value: match value {
                        FilledValue::Text(text) => MetadataValueJson::Text {
                            text: text.to_owned(),
                        },
                        FilledValue::Option { id, label } => MetadataValueJson::Option {
                            id,
                            label: label.map(str::to_owned),
                        },
                    },
                }),
                None if entry.field.required => missing.push(Self::field_ref(entry.field)),
                None => {}
            }
        }
        (filled, missing)
    }

    fn ancestor_node(&self, s: &System) -> Ancestor {
        Ancestor {
            id: s.id.to_string(),
            path: self.path(s.id),
            name: s.name.clone(),
            kind: system_kind_name(s.kind),
            description: s.description.clone(),
            strict_dependencies: s.strict_dependencies,
            metadata: self.filled_and_missing_metadata(s.id).0,
            metadata_fields: self.field_defs(s.id, MetadataScope::Descendants),
            own_metadata_fields: self.field_defs(s.id, MetadataScope::Own),
            dependencies: self.dependencies_of(s.id),
        }
    }

    fn system_node(&self, id: SystemId) -> SystemNode {
        let p = self.project;
        // `scope` et les enfants existent : ils viennent de `child_systems` ou du contrôle initial.
        let s = p.system(id).expect("system checked by the caller");
        let (metadata, missing_required_metadata) = self.filled_and_missing_metadata(id);
        let io = |direction| {
            s.kind
                .accepts_io(direction)
                .then(|| self.io_json(s, direction))
        };
        SystemNode {
            id: id.to_string(),
            name: s.name.clone(),
            path: self.path(id),
            kind: system_kind_name(s.kind),
            description: s.description.clone(),
            comment: s.comment.clone(),
            links: link_nodes(&s.links),
            target: reference_target(s).map(|t| self.system_ref(t)),
            input: io(IoDirection::Input),
            output: io(IoDirection::Output),
            task: (s.kind == SystemKind::Task).then(|| TaskJson {
                schedule: s.schedule.clone(),
                recurrence: s.recurrence.clone(),
            }),
            http: s.kind.has_route().then(|| HttpJson {
                method: s.http_method.verb(),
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
            metadata_fields: self.field_defs(id, MetadataScope::Descendants),
            own_metadata_fields: self.field_defs(id, MetadataScope::Own),
            dependencies: self.dependencies_of(id),
            used_by: self
                .dependencies
                .incoming(id)
                .iter()
                .map(|d| self.incoming_dependency(d))
                .collect(),
            classes: ordered_classes(p, id)
                .into_iter()
                .map(|c| self.class_node(c))
                .collect(),
            children: ordered_children(p, id)
                .into_iter()
                .map(|c| self.system_node(c.id))
                .collect(),
        }
    }

    fn io_json(&self, s: &System, direction: IoDirection) -> IoJson {
        let text = match direction {
            IoDirection::Input => &s.input,
            IoDirection::Output => &s.output,
        };
        let values = self.project.io_values(s.id, direction).into_iter();
        IoJson {
            text: text.clone(),
            values: values
                .map(|v| self.typed_member(&v.id, &v.name, &v.description, &v.comment, &v.spec))
                .collect(),
        }
    }

    fn field_def(f: &MetadataField) -> FieldDef {
        let (kind, options) = match &f.kind {
            MetadataKind::FreeText => ("free_text", Vec::new()),
            MetadataKind::Enumeration(options) => (
                "enumeration",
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

    fn outgoing_dependency(&self, d: &Dependency) -> DependencyOut {
        DependencyOut {
            id: d.id.to_string(),
            description: d.description.clone(),
            linked: (d.linked.iter())
                .filter_map(|id| self.linked_element(*id))
                .collect(),
            to: self.system_ref(d.to),
        }
    }

    fn linked_element(&self, element: EntityId) -> Option<LinkedElement> {
        let p = self.project;
        let member = |class, name: &str| {
            let class = p.class(class)?;
            let mut path = self.path(class.system);
            path.extend([class.name.clone(), name.to_owned()]);
            Some(path)
        };
        let (kind, id, path) = match element {
            EntityId::System(id) => {
                let kind = system_kind_name(p.system(id)?.kind);
                (kind, id.to_string(), self.path(id))
            }
            EntityId::Attribute(id) => {
                let attribute = p.attribute(id)?;
                let path = member(attribute.class, &attribute.name)?;
                ("attribute", id.to_string(), path)
            }
            EntityId::Method(id) => {
                let method = p.method(id)?;
                let path = member(method.class, &method.name)?;
                ("method", id.to_string(), path)
            }
            _ => return None,
        };
        Some(LinkedElement { kind, id, path })
    }

    fn incoming_dependency(&self, d: &Dependency) -> DependencyIn {
        DependencyIn {
            id: d.id.to_string(),
            description: d.description.clone(),
            from: self.system_ref(d.from),
        }
    }

    fn class_node(&self, c: &Class) -> ClassNode {
        let p = self.project;
        ClassNode {
            id: c.id.to_string(),
            name: c.name.clone(),
            kind: match c.kind {
                ClassKind::Class => "class",
                ClassKind::Struct => "struct",
                ClassKind::Enumeration => "enumeration",
                ClassKind::Interface => "interface",
                ClassKind::Trait => "trait",
            },
            description: c.description.clone(),
            comment: c.comment.clone(),
            links: link_nodes(&c.links),
            attributes_exhaustive: c.attributes_exhaustive,
            methods_exhaustive: c.methods_exhaustive,
            position: PositionJson {
                x: c.position.x,
                y: c.position.y,
            },
            implements: c.implements.iter().map(|ty| self.type_json(ty)).collect(),
            attributes: p
                .attributes_of(c.id)
                .into_iter()
                .map(|a| self.typed_member(&a.id, &a.name, &a.description, &a.comment, &a.spec))
                .collect(),
            methods: p
                .methods_of(c.id)
                .into_iter()
                .map(|m| self.method_node(m))
                .collect(),
        }
    }

    fn method_node(&self, m: &Method) -> MethodNode {
        let p = self.project;
        MethodNode {
            id: m.id.to_string(),
            name: m.name.clone(),
            description: m.description.clone(),
            comment: m.comment.clone(),
            parameters: p
                .parameters_of(m.id)
                .into_iter()
                .map(|q| self.typed_member(&q.id, &q.name, &q.description, &q.comment, &q.spec))
                .collect(),
            returns: p.return_value(m.id).map(|r| ReturnNode {
                description: r.description.clone(),
                comment: r.comment.clone(),
                ty: self.type_json(&r.spec.ty),
                passing: passing_name(r.spec.passing),
            }),
        }
    }

    fn typed_member(
        &self,
        id: &impl ToString,
        name: &str,
        description: &str,
        comment: &str,
        spec: &TypeSpec,
    ) -> TypedMemberNode {
        TypedMemberNode {
            id: id.to_string(),
            name: name.to_owned(),
            description: description.to_owned(),
            comment: comment.to_owned(),
            ty: self.type_json(&spec.ty),
            passing: passing_name(spec.passing),
        }
    }

    /// Récursif : la profondeur d'un type est bornée ([`archibald_core::MAX_TYPE_DEPTH`]).
    fn type_json(&self, ty: &TypeRef) -> TypeJson {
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
                item: Box::new(self.type_json(item)),
            },
            TypeRef::Map(key, value) => TypeJson::Map {
                key: Box::new(self.type_json(key)),
                value: Box::new(self.type_json(value)),
            },
        }
    }
}

fn link_nodes(links: &[ContextLink]) -> Vec<LinkJson> {
    links
        .iter()
        .map(|l| LinkJson {
            kind: match l.kind {
                LinkKind::Url => "url",
                LinkKind::LocalPath => "local_path",
            },
            target: l.target.clone(),
            label: l.label.clone(),
        })
        .collect()
}

fn passing_name(passing: Passing) -> &'static str {
    match passing {
        Passing::Unspecified => "unspecified",
        Passing::Copy => "copy",
        Passing::Reference => "reference",
    }
}

fn system_kind_name(kind: SystemKind) -> &'static str {
    match kind {
        SystemKind::Standard => "standard",
        SystemKind::Application => "application",
        SystemKind::External => "external",
        SystemKind::Action => "action",
        SystemKind::Task => "task",
        SystemKind::HttpEndpoint => "http_endpoint",
        SystemKind::HttpCall => "http_call",
        SystemKind::File => "file",
        SystemKind::Message => "message",
        SystemKind::Notification => "notification",
        SystemKind::Reference => "reference",
    }
}
