//! Description lisible de ce qu'un `ChangeSet` modifie : lignes détaillées pour l'affichage,
//! résumé d'une ligne pour les commits sans message.

use crate::view::{
    class_kind_key, display_name, exit_io_key, fill, http_method_text, path_label,
    reference_target, system_kind_key,
};
use archibald_core::{
    Change, ChangeSet, ClassId, ClassKind, Entity, EntityId, Field, IoDirection, LinkKind,
    MetadataContent, MetadataKind, MetadataScope, MethodId, Passing, Project, System, SystemId,
    SystemKind, TypeRef,
};
use archibald_i18n::Lang;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChangeAction {
    Added,
    Modified,
    Removed,
}

/// Un champ qui change ; `None` = vide ou absent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldChange {
    pub label: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeLine {
    pub entity: EntityId,
    pub action: ChangeAction,
    /// Par exemple « Classe Boutique / Panier ».
    pub title: String,
    pub details: Vec<FieldChange>,
}

/// Les projets où chercher un nom ou un chemin : une entité ajoutée n'existe que dans l'un, une
/// entité supprimée que dans l'autre.
pub(crate) struct Ctx<'a> {
    pub projects: Vec<&'a Project>,
    pub lang: Lang,
}

impl Ctx<'_> {
    fn t(&self, key: &'static str) -> &'static str {
        self.lang.tr(key)
    }

    fn name(&self, name: &str) -> String {
        display_name(self.lang, name)
    }

    fn system_path(&self, id: SystemId) -> Option<String> {
        let p = self.projects.iter().find(|p| p.system(id).is_some())?;
        Some(path_label(p, id, self.lang))
    }

    fn class_path(&self, id: ClassId) -> Option<String> {
        let c = self.projects.iter().find_map(|p| p.class(id))?;
        Some(format!(
            "{} / {}",
            self.system_path(c.system)?,
            self.name(&c.name)
        ))
    }

    fn method(&self, id: MethodId) -> Option<&archibald_core::Method> {
        self.projects.iter().find_map(|p| p.method(id))
    }

    fn method_path(&self, id: MethodId) -> Option<String> {
        let m = self.method(id)?;
        Some(format!(
            "{} / {}",
            self.class_path(m.class)?,
            self.name(&m.name)
        ))
    }

    /// Nom d'un système ; une référence sans nom à elle se nomme d'après sa cible.
    fn system_name(&self, s: &System) -> String {
        match reference_target(s).and_then(|t| self.system_path(t)) {
            Some(target) if s.name.trim().is_empty() => format!("→ {target}"),
            _ => self.name(&s.name),
        }
    }

    /// Chemin lisible d'une entité d'après son contenu : fonctionne aussi pour une entité absente
    /// des projets, tant que ce qui la contient y est.
    pub fn path_of(&self, e: &Entity) -> String {
        let under = |parent: Option<String>, name: &str| match parent {
            Some(p) => format!("{p} / {}", self.name(name)),
            None => self.name(name),
        };
        match e {
            Entity::System(s) => match s.parent.and_then(|p| self.system_path(p)) {
                Some(p) => format!("{p} / {}", self.system_name(s)),
                None => self.system_name(s),
            },
            Entity::Class(c) => under(self.system_path(c.system), &c.name),
            Entity::Attribute(a) => under(self.class_path(a.class), &a.name),
            Entity::Method(m) => under(self.class_path(m.class), &m.name),
            Entity::Parameter(p) => under(self.method_path(p.method), &p.name),
            Entity::ReturnValue(r) => format!(
                "{} / {}",
                self.method_path(r.method)
                    .unwrap_or_else(|| self.t("export.unknown_type").to_owned()),
                self.t("export.return_label")
            ),
            Entity::Dependency(d) => format!(
                "{} → {}",
                self.system_path(d.from).unwrap_or_else(|| "?".into()),
                self.system_path(d.to).unwrap_or_else(|| "?".into())
            ),
            Entity::MetadataField(f) => under(self.system_path(f.owner), &f.name),
            Entity::IoValue(v) => under(self.system_path(v.owner), &v.name),
            Entity::MetadataValue(v) => {
                let field = self.projects.iter().find_map(|p| p.metadata_field(v.field));
                under(
                    self.system_path(v.system),
                    field.map_or("?", |f| f.name.as_str()),
                )
            }
        }
    }

    pub fn title_of(&self, e: &Entity) -> String {
        let of_exit = match e {
            Entity::IoValue(v) => {
                let owner = self.projects.iter().find_map(|p| p.system(v.owner));
                owner.and_then(|s| exit_io_key(s.kind, v.direction))
            }
            _ => None,
        };
        let kind = of_exit.unwrap_or_else(|| kind_label_key(kind_of(e)));
        format!("{} {}", self.t(kind), self.path_of(e))
    }

    /// Nom court, sans chemin.
    fn short_name(&self, e: &Entity) -> String {
        match e {
            Entity::System(s) => self.system_name(s),
            Entity::Class(c) => self.name(&c.name),
            Entity::Attribute(a) => self.name(&a.name),
            Entity::Method(m) => self.name(&m.name),
            Entity::Parameter(p) => self.name(&p.name),
            Entity::ReturnValue(r) => self
                .method(r.method)
                .map_or("?".into(), |m| self.name(&m.name)),
            Entity::Dependency(d) => {
                let n = |id| {
                    self.projects
                        .iter()
                        .find_map(|p| p.system(id))
                        .map_or("?".to_owned(), |s| self.name(&s.name))
                };
                format!("{} → {}", n(d.from), n(d.to))
            }
            Entity::MetadataField(f) => self.name(&f.name),
            Entity::IoValue(v) => self.name(&v.name),
            Entity::MetadataValue(v) => self
                .projects
                .iter()
                .find_map(|p| p.metadata_field(v.field))
                .map_or("?".into(), |f| self.name(&f.name)),
        }
    }

    fn yes_no(&self, b: bool) -> String {
        self.t(if b { "export.yes" } else { "export.no" })
            .to_owned()
    }

    fn type_text(&self, ty: &TypeRef) -> String {
        match ty {
            TypeRef::Unspecified => "?".to_owned(),
            TypeRef::External(t) if t.trim().is_empty() => "?".to_owned(),
            TypeRef::External(t) => t.clone(),
            TypeRef::Class(id) => self
                .class_path(*id)
                .unwrap_or_else(|| self.t("export.unknown_type").to_owned()),
            TypeRef::List(item) => format!("List<{}>", self.type_text(item)),
            TypeRef::Map(key, value) => {
                format!("Map<{}, {}>", self.type_text(key), self.type_text(value))
            }
        }
    }

    fn passing_text(&self, p: Passing) -> String {
        match p {
            Passing::Unspecified => self.t("export.passing_unspecified"),
            Passing::Copy => self.t("export.passing_copy"),
            Passing::Reference => self.t("export.passing_reference"),
        }
        .to_owned()
    }

    /// Valeur lisible d'un champ ; `None` si l'entité n'a pas ce champ ou si il est vide.
    pub fn value_of(&self, e: &Entity, field: Field) -> Option<String> {
        let text = |s: &str| (!s.trim().is_empty()).then(|| s.to_owned());
        let system = |id| self.system_path(id).or_else(|| Some("?".to_owned()));
        let pos = |p: archibald_core::Position| Some(format!("({}, {})", p.x, p.y));
        match (e, field) {
            (Entity::System(s), Field::Name) => text(&s.name),
            (Entity::System(s), Field::Description) => text(&s.description),
            (Entity::System(s), Field::Owner) => s.parent.and_then(system),
            (Entity::System(s), Field::StrictDependencies) => {
                Some(self.yes_no(s.strict_dependencies))
            }
            (Entity::System(s), Field::Position) => pos(s.position),
            (Entity::System(s), Field::Kind) => Some(
                self.t(system_kind_key(s.kind).unwrap_or("export.kind_system"))
                    .to_owned(),
            ),
            (Entity::System(s), Field::Comment) => text(&s.comment),
            (Entity::System(s), Field::Links) => self.links_text(&s.links),
            (Entity::System(s), Field::Target) => reference_target(s).and_then(system),
            (Entity::System(s), Field::Input) => text(&s.input),
            (Entity::System(s), Field::Output) => text(&s.output),
            (Entity::System(s), Field::Schedule) => text(&s.schedule),
            (Entity::System(s), Field::Recurrence) => text(&s.recurrence),
            (Entity::System(s), Field::HttpMethod) => {
                http_method_text(s.http_method).map(str::to_owned)
            }
            (Entity::System(s), Field::Route) => text(&s.route),
            (Entity::System(s), Field::Destination) => text(&s.destination),
            (Entity::Class(c), Field::Kind) => Some(self.t(class_kind_key(c.kind)).to_owned()),
            (Entity::Class(c), Field::Comment) => text(&c.comment),
            (Entity::Class(c), Field::Links) => self.links_text(&c.links),
            (Entity::Attribute(a), Field::Comment) => text(&a.comment),
            (Entity::Method(m), Field::Comment) => text(&m.comment),
            (Entity::Parameter(p), Field::Comment) => text(&p.comment),
            (Entity::ReturnValue(r), Field::Comment) => text(&r.comment),
            (Entity::IoValue(v), Field::Comment) => text(&v.comment),
            (Entity::IoValue(v), Field::Direction) => Some(
                self.t(match v.direction {
                    IoDirection::Input => "export.kind_input",
                    IoDirection::Output => "export.kind_output",
                })
                .to_owned(),
            ),
            (Entity::Class(c), Field::Name) => text(&c.name),
            (Entity::Class(c), Field::Description) => text(&c.description),
            (Entity::Class(c), Field::Owner) => system(c.system),
            (Entity::Class(c), Field::AttributesExhaustive) => {
                Some(self.yes_no(c.attributes_exhaustive))
            }
            (Entity::Class(c), Field::MethodsExhaustive) => Some(self.yes_no(c.methods_exhaustive)),
            (Entity::Class(c), Field::Position) => pos(c.position),
            (Entity::MetadataField(f), Field::Name) => text(&f.name),
            (Entity::MetadataField(f), Field::Description) => text(&f.description),
            (Entity::MetadataField(f), Field::Owner) => system(f.owner),
            (Entity::MetadataField(f), Field::Required) => Some(self.yes_no(f.required)),
            (Entity::MetadataField(f), Field::Scope) => Some(self.scope_text(f.scope)),
            (Entity::MetadataField(f), Field::Order) => Some(f.order.to_string()),
            (Entity::MetadataField(f), Field::Kind) => Some(match &f.kind {
                MetadataKind::FreeText => self.t("export.field_free").to_owned(),
                MetadataKind::Enumeration(o) => {
                    let labels: Vec<_> = o.iter().map(|o| o.label.as_str()).collect();
                    fill(
                        self.lang,
                        "export.field_choice",
                        &[("options", &labels.join(", "))],
                    )
                }
            }),
            (Entity::MetadataValue(v), Field::Content) => match &v.content {
                MetadataContent::Text(t) => text(t),
                MetadataContent::Option(id) => Some(
                    self.projects
                        .iter()
                        .find_map(|p| p.metadata_field(v.field))
                        .and_then(|f| match &f.kind {
                            MetadataKind::Enumeration(o) => {
                                o.iter().find(|o| o.id == *id).map(|o| o.label.clone())
                            }
                            MetadataKind::FreeText => None,
                        })
                        .unwrap_or_else(|| self.t("export.metadata_unknown_option").to_owned()),
                ),
            },
            (Entity::Dependency(d), Field::From) => system(d.from),
            (Entity::Dependency(d), Field::To) => system(d.to),
            (Entity::Dependency(d), Field::Description) => text(&d.description),
            (Entity::Attribute(a), Field::Name) => text(&a.name),
            (Entity::Attribute(a), Field::Description) => text(&a.description),
            (Entity::Attribute(a), Field::Type) => Some(self.type_text(&a.spec.ty)),
            (Entity::Attribute(a), Field::Passing) => Some(self.passing_text(a.spec.passing)),
            (Entity::Attribute(a), Field::Order) => Some(a.order.to_string()),
            (Entity::Method(m), Field::Name) => text(&m.name),
            (Entity::Method(m), Field::Description) => text(&m.description),
            (Entity::Method(m), Field::Order) => Some(m.order.to_string()),
            (Entity::Parameter(p), Field::Name) => text(&p.name),
            (Entity::Parameter(p), Field::Description) => text(&p.description),
            (Entity::Parameter(p), Field::Type) => Some(self.type_text(&p.spec.ty)),
            (Entity::Parameter(p), Field::Passing) => Some(self.passing_text(p.spec.passing)),
            (Entity::Parameter(p), Field::Order) => Some(p.order.to_string()),
            (Entity::ReturnValue(r), Field::Description) => text(&r.description),
            (Entity::ReturnValue(r), Field::Type) => Some(self.type_text(&r.spec.ty)),
            (Entity::ReturnValue(r), Field::Passing) => Some(self.passing_text(r.spec.passing)),
            (Entity::IoValue(v), Field::Name) => text(&v.name),
            (Entity::IoValue(v), Field::Description) => text(&v.description),
            (Entity::IoValue(v), Field::Type) => Some(self.type_text(&v.spec.ty)),
            (Entity::IoValue(v), Field::Passing) => Some(self.passing_text(v.spec.passing)),
            (Entity::IoValue(v), Field::Order) => Some(v.order.to_string()),
            _ => None,
        }
    }

    /// `libellé (cible)`, séparés par des virgules ; `None` sans lien.
    fn links_text(&self, links: &[archibald_core::ContextLink]) -> Option<String> {
        let items: Vec<_> = links
            .iter()
            .map(|l| {
                let target = match l.kind {
                    LinkKind::Url => l.target.clone(),
                    LinkKind::LocalPath => {
                        format!("{} ({})", l.target, self.t("export.link_local"))
                    }
                };
                if l.label.trim().is_empty() {
                    target
                } else {
                    format!("{} ({target})", l.label)
                }
            })
            .collect();
        (!items.is_empty()).then(|| items.join(", "))
    }

    /// Libellé d'un champ pour cette entité : le genre d'un système ou d'une classe n'est pas le
    /// type d'un champ de métadonnées, et un point de sortie envoie au lieu de recevoir.
    pub fn label_in(&self, e: &Entity, field: Field) -> &'static str {
        let exit_io = |s: &System, d| exit_io_key(s.kind, d).map(|key| self.t(key));
        match (e, field) {
            (Entity::System(s), Field::Input) => {
                exit_io(s, IoDirection::Input).unwrap_or_else(|| self.label_of(field))
            }
            (Entity::System(s), Field::Output) => {
                exit_io(s, IoDirection::Output).unwrap_or_else(|| self.label_of(field))
            }
            (Entity::System(s), Field::Route) if s.kind == SystemKind::HttpCall => {
                self.t("export.fl_address")
            }
            (Entity::System(_) | Entity::Class(_), Field::Kind) => self.t("export.fl_node_kind"),
            _ => self.label_of(field),
        }
    }

    fn scope_text(&self, scope: MetadataScope) -> String {
        self.t(match scope {
            MetadataScope::Descendants => "export.scope_descendants",
            MetadataScope::Own => "export.scope_own",
        })
        .to_owned()
    }

    pub fn label_of(&self, field: Field) -> &'static str {
        self.lang.tr(match field {
            Field::Name => "export.fl_name",
            Field::Description => "export.fl_description",
            Field::Owner => "export.fl_owner",
            Field::Position => "export.fl_position",
            Field::StrictDependencies => "export.fl_strict",
            Field::Kind => "export.fl_kind",
            Field::Required => "export.fl_required",
            Field::Scope => "export.fl_scope",
            Field::Order => "export.fl_order",
            Field::Content => "export.fl_content",
            Field::From => "export.fl_from",
            Field::To => "export.fl_to",
            Field::AttributesExhaustive => "export.fl_attributes_exhaustive",
            Field::MethodsExhaustive => "export.fl_methods_exhaustive",
            Field::Type => "export.fl_type",
            Field::Passing => "export.fl_passing",
            Field::Comment => "export.fl_comment",
            Field::Links => "export.fl_links",
            Field::Target => "export.fl_target",
            Field::Input => "export.fl_input",
            Field::Output => "export.fl_output",
            Field::Schedule => "export.fl_schedule",
            Field::Recurrence => "export.fl_recurrence",
            Field::HttpMethod => "export.fl_http_method",
            Field::Route => "export.fl_route",
            Field::Destination => "export.fl_destination",
            Field::Direction => "export.fl_direction",
        })
    }
}

/// Les champs qu'une entité peut porter, dans l'ordre d'affichage.
pub(crate) fn fields_of(e: &Entity) -> &'static [Field] {
    match e {
        Entity::System(_) => &[
            Field::Name,
            Field::Description,
            Field::Owner,
            Field::Kind,
            Field::Comment,
            Field::Links,
            Field::Target,
            Field::Input,
            Field::Output,
            Field::Schedule,
            Field::Recurrence,
            Field::HttpMethod,
            Field::Route,
            Field::Destination,
            Field::StrictDependencies,
            Field::Position,
        ],
        Entity::Class(_) => &[
            Field::Name,
            Field::Description,
            Field::Owner,
            Field::Kind,
            Field::Comment,
            Field::Links,
            Field::AttributesExhaustive,
            Field::MethodsExhaustive,
            Field::Position,
        ],
        Entity::MetadataField(_) => &[
            Field::Name,
            Field::Description,
            Field::Owner,
            Field::Kind,
            Field::Scope,
            Field::Required,
            Field::Order,
        ],
        Entity::MetadataValue(_) => &[Field::Content],
        Entity::Dependency(_) => &[Field::From, Field::To, Field::Description],
        Entity::Attribute(_) | Entity::Parameter(_) => &[
            Field::Name,
            Field::Description,
            Field::Comment,
            Field::Type,
            Field::Passing,
            Field::Order,
        ],
        Entity::IoValue(_) => &[
            Field::Name,
            Field::Description,
            Field::Comment,
            Field::Direction,
            Field::Type,
            Field::Passing,
            Field::Order,
        ],
        Entity::Method(_) => &[
            Field::Name,
            Field::Description,
            Field::Comment,
            Field::Order,
        ],
        Entity::ReturnValue(_) => &[
            Field::Description,
            Field::Comment,
            Field::Type,
            Field::Passing,
        ],
    }
}

/// Champs dont la valeur affichée diffère.
pub(crate) fn diff(ctx: &Ctx, before: &Entity, after: &Entity) -> Vec<FieldChange> {
    fields_of(after)
        .iter()
        .filter_map(|&f| {
            let (b, a) = (ctx.value_of(before, f), ctx.value_of(after, f));
            // Une valeur effacée par un changement de genre garde le nom qu'elle avait.
            let named = if a.is_some() { after } else { before };
            (b != a).then(|| FieldChange {
                label: ctx.label_in(named, f).to_owned(),
                before: b,
                after: a,
            })
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Kind {
    System,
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
    Class,
    Struct,
    Enumeration,
    Attribute,
    Method,
    Parameter,
    Return,
    Input,
    Output,
    Dependency,
    Field,
    Value,
}

fn kind_of(e: &Entity) -> Kind {
    match e {
        Entity::System(s) => match s.kind {
            SystemKind::Standard => Kind::System,
            SystemKind::Application => Kind::Application,
            SystemKind::External => Kind::External,
            SystemKind::Action => Kind::Action,
            SystemKind::Task => Kind::Task,
            SystemKind::HttpEndpoint => Kind::HttpEndpoint,
            SystemKind::HttpCall => Kind::HttpCall,
            SystemKind::File => Kind::File,
            SystemKind::Message => Kind::Message,
            SystemKind::Notification => Kind::Notification,
            SystemKind::Reference => Kind::Reference,
        },
        Entity::Class(c) => match c.kind {
            ClassKind::Class => Kind::Class,
            ClassKind::Struct => Kind::Struct,
            ClassKind::Enumeration => Kind::Enumeration,
        },
        Entity::Attribute(_) => Kind::Attribute,
        Entity::Method(_) => Kind::Method,
        Entity::Parameter(_) => Kind::Parameter,
        Entity::ReturnValue(_) => Kind::Return,
        Entity::Dependency(_) => Kind::Dependency,
        Entity::MetadataField(_) => Kind::Field,
        Entity::MetadataValue(_) => Kind::Value,
        Entity::IoValue(v) => match v.direction {
            IoDirection::Input => Kind::Input,
            IoDirection::Output => Kind::Output,
        },
    }
}

fn kind_label_key(k: Kind) -> &'static str {
    match k {
        Kind::System => "export.kind_system",
        Kind::Application => "export.kind_application",
        Kind::External => "export.kind_external",
        Kind::Action => "export.kind_action",
        Kind::Task => "export.kind_task",
        Kind::HttpEndpoint => "export.kind_http_endpoint",
        Kind::HttpCall => "export.kind_http_call",
        Kind::File => "export.kind_file",
        Kind::Message => "export.kind_message",
        Kind::Notification => "export.kind_notification",
        Kind::Reference => "export.kind_reference",
        Kind::Struct => "export.kind_struct",
        Kind::Enumeration => "export.kind_enumeration",
        Kind::Input => "export.kind_input",
        Kind::Output => "export.kind_output",
        Kind::Class => "export.kind_class",
        Kind::Attribute => "export.kind_attribute",
        Kind::Method => "export.kind_method",
        Kind::Parameter => "export.kind_parameter",
        Kind::Return => "export.kind_return",
        Kind::Dependency => "export.kind_dependency",
        Kind::Field => "export.kind_field",
        Kind::Value => "export.kind_value",
    }
}

fn item_keys(k: Kind) -> (&'static str, &'static str) {
    match k {
        Kind::System => ("export.item_system_one", "export.item_system_many"),
        Kind::Application => (
            "export.item_application_one",
            "export.item_application_many",
        ),
        Kind::External => ("export.item_external_one", "export.item_external_many"),
        Kind::Action => ("export.item_action_one", "export.item_action_many"),
        Kind::Task => ("export.item_task_one", "export.item_task_many"),
        Kind::HttpEndpoint => (
            "export.item_http_endpoint_one",
            "export.item_http_endpoint_many",
        ),
        Kind::HttpCall => ("export.item_http_call_one", "export.item_http_call_many"),
        Kind::File => ("export.item_file_one", "export.item_file_many"),
        Kind::Message => ("export.item_message_one", "export.item_message_many"),
        Kind::Notification => (
            "export.item_notification_one",
            "export.item_notification_many",
        ),
        Kind::Reference => ("export.item_reference_one", "export.item_reference_many"),
        Kind::Struct => ("export.item_struct_one", "export.item_struct_many"),
        Kind::Enumeration => (
            "export.item_enumeration_one",
            "export.item_enumeration_many",
        ),
        Kind::Input => ("export.item_input_one", "export.item_input_many"),
        Kind::Output => ("export.item_output_one", "export.item_output_many"),
        Kind::Class => ("export.item_class_one", "export.item_class_many"),
        Kind::Attribute => ("export.item_attribute_one", "export.item_attribute_many"),
        Kind::Method => ("export.item_method_one", "export.item_method_many"),
        Kind::Parameter => ("export.item_parameter_one", "export.item_parameter_many"),
        Kind::Return => ("export.item_return_one", "export.item_return_many"),
        Kind::Dependency => ("export.item_dependency_one", "export.item_dependency_many"),
        Kind::Field => ("export.item_field_one", "export.item_field_many"),
        Kind::Value => ("export.item_value_one", "export.item_value_many"),
    }
}

fn action_of(c: &Change) -> ChangeAction {
    match (&c.before, &c.after) {
        (None, _) => ChangeAction::Added,
        (_, None) => ChangeAction::Removed,
        _ => ChangeAction::Modified,
    }
}

/// Seule la position d'un système ou d'une classe a changé.
fn is_move(ctx: &Ctx, c: &Change) -> bool {
    let (Some(b), Some(a)) = (&c.before, &c.after) else {
        return false;
    };
    matches!(a, Entity::System(_) | Entity::Class(_)) && {
        let d = diff(ctx, b, a);
        !d.is_empty() && d.iter().all(|f| f.label == ctx.label_of(Field::Position))
    }
}

struct Item<'a> {
    change: &'a Change,
    entity: &'a Entity,
    action: ChangeAction,
}

enum Fold {
    No,
    IntoSystem(SystemId),
    IntoClass(ClassId),
    IntoMethod(MethodId),
    Hidden,
}

pub fn describe_changes(
    before: &Project,
    after: &Project,
    changes: &ChangeSet,
    lang: Lang,
) -> Vec<ChangeLine> {
    let ctx = Ctx {
        projects: vec![after, before],
        lang,
    };
    let items: Vec<Item> = changes
        .0
        .iter()
        .filter_map(|c| {
            Some(Item {
                change: c,
                entity: c.after.as_ref().or(c.before.as_ref())?,
                action: action_of(c),
            })
        })
        .collect();
    let whole = |kind_class: bool| -> (HashSet<ClassId>, HashSet<MethodId>) {
        let mut classes = HashSet::new();
        let mut methods = HashSet::new();
        for i in items.iter().filter(|i| i.action != ChangeAction::Modified) {
            match i.entity {
                Entity::Class(c) if kind_class => drop(classes.insert(c.id)),
                Entity::Method(m) if !kind_class => drop(methods.insert(m.id)),
                _ => {}
            }
        }
        (classes, methods)
    };
    let (whole_classes, _) = whole(true);
    let whole_systems: HashSet<SystemId> = items
        .iter()
        .filter(|i| i.action != ChangeAction::Modified)
        .filter_map(|i| match i.entity {
            Entity::System(s) => Some(s.id),
            _ => None,
        })
        .collect();
    let (_, whole_methods) = whole(false);
    let mut class_of_method = HashMap::new();
    for item in &items {
        if let Entity::Method(m) = item.entity {
            class_of_method.entry(m.id).or_insert(m.class);
        }
    }
    let method_class = |id: MethodId| {
        let changed = class_of_method.get(&id).copied();
        changed.or_else(|| ctx.method(id).map(|m| m.class))
    };
    let fold = |i: &Item| -> Fold {
        if i.action == ChangeAction::Modified {
            return Fold::No;
        }
        let of_method = |m: MethodId| {
            if method_class(m).is_some_and(|c| whole_classes.contains(&c)) {
                Fold::Hidden
            } else if whole_methods.contains(&m) {
                Fold::IntoMethod(m)
            } else {
                Fold::No
            }
        };
        match i.entity {
            Entity::IoValue(v) if whole_systems.contains(&v.owner) => Fold::IntoSystem(v.owner),
            Entity::Attribute(a) if whole_classes.contains(&a.class) => Fold::IntoClass(a.class),
            Entity::Method(m) if whole_classes.contains(&m.class) => Fold::IntoClass(m.class),
            Entity::Parameter(p) => of_method(p.method),
            Entity::ReturnValue(r) => of_method(r.method),
            _ => Fold::No,
        }
    };

    // Rangés une fois pour toutes : un gros système supprimé compte des milliers de membres.
    let mut members_of_system: HashMap<SystemId, Vec<&Entity>> = HashMap::new();
    let mut members_of_class: HashMap<ClassId, Vec<&Entity>> = HashMap::new();
    let mut members_of_method: HashMap<MethodId, Vec<&Entity>> = HashMap::new();
    for item in &items {
        match fold(item) {
            Fold::IntoSystem(id) => members_of_system.entry(id).or_default().push(item.entity),
            Fold::IntoClass(id) => members_of_class.entry(id).or_default().push(item.entity),
            Fold::IntoMethod(id) => members_of_method.entry(id).or_default().push(item.entity),
            Fold::No | Fold::Hidden => {}
        }
    }

    let moves: Vec<&Item> = items.iter().filter(|i| is_move(&ctx, i.change)).collect();
    let mut lines = Vec::new();
    let mut moves_done = false;
    for item in &items {
        if !matches!(fold(item), Fold::No) {
            continue;
        }
        let id = item.entity.id();
        if moves.len() > 1 && is_move(&ctx, item.change) {
            if !moves_done {
                moves_done = true;
                lines.push(ChangeLine {
                    entity: moves[0].entity.id(),
                    action: ChangeAction::Modified,
                    title: fill(
                        lang,
                        "export.change_moved",
                        &[("count", &moves.len().to_string())],
                    ),
                    details: Vec::new(),
                });
            }
            continue;
        }
        let mut details = match (&item.change.before, &item.change.after) {
            (Some(b), Some(a)) => diff(&ctx, b, a),
            _ => Vec::new(),
        };
        let mut member_detail = |label: &'static str, names: Vec<String>| {
            if names.is_empty() {
                return;
            }
            let list = Some(names.join(", "));
            let (b, a) = match item.action {
                ChangeAction::Removed => (list, None),
                _ => (None, list),
            };
            details.push(FieldChange {
                label: lang.tr(label).to_owned(),
                before: b,
                after: a,
            });
        };
        match item.entity {
            Entity::System(s) if item.action != ChangeAction::Modified => {
                let members = members_of_system.get(&s.id).map_or(&[][..], Vec::as_slice);
                let ctx = &ctx;
                let values = |direction| {
                    let names = members.iter().filter_map(move |e| match e {
                        Entity::IoValue(v) if v.direction == direction => Some(ctx.name(&v.name)),
                        _ => None,
                    });
                    names.collect::<Vec<_>>()
                };
                let label = |direction, usual| exit_io_key(s.kind, direction).unwrap_or(usual);
                member_detail(
                    label(IoDirection::Input, "export.inputs_label"),
                    values(IoDirection::Input),
                );
                member_detail(
                    label(IoDirection::Output, "export.outputs_label"),
                    values(IoDirection::Output),
                );
            }
            Entity::Class(c) if item.action != ChangeAction::Modified => {
                let members = members_of_class.get(&c.id).map_or(&[][..], Vec::as_slice);
                let attributes = members.iter().filter_map(|e| match e {
                    Entity::Attribute(a) => Some(ctx.name(&a.name)),
                    _ => None,
                });
                let methods = members.iter().filter_map(|e| match e {
                    Entity::Method(m) => Some(ctx.name(&m.name)),
                    _ => None,
                });
                member_detail("export.attributes_label", attributes.collect());
                member_detail("export.methods_label", methods.collect());
            }
            Entity::Method(m) if item.action != ChangeAction::Modified => {
                let members = members_of_method.get(&m.id).map_or(&[][..], Vec::as_slice);
                let parameters = members.iter().filter_map(|e| match e {
                    Entity::Parameter(p) => Some(ctx.name(&p.name)),
                    _ => None,
                });
                let returns = members.iter().filter_map(|e| match e {
                    Entity::ReturnValue(_) => ctx.value_of(e, Field::Type),
                    _ => None,
                });
                member_detail("export.parameters_label", parameters.collect());
                member_detail("export.return_label", returns.collect());
            }
            _ => {}
        }
        lines.push(ChangeLine {
            entity: id,
            action: item.action,
            title: ctx.title_of(item.entity),
            details,
        });
    }
    lines
}

/// Une ligne, p. ex. « Ajout de la classe Panier et de 3 attributs ».
pub fn summarize(before: &Project, after: &Project, changes: &ChangeSet, lang: Lang) -> String {
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Group {
        Added,
        Modified,
        Moved,
        Removed,
    }
    let ctx = Ctx {
        projects: vec![after, before],
        lang,
    };
    let mut groups: BTreeMap<Group, BTreeMap<Kind, Vec<String>>> = BTreeMap::new();
    for c in &changes.0 {
        let Some(e) = c.after.as_ref().or(c.before.as_ref()) else {
            continue;
        };
        let group = if is_move(&ctx, c) {
            Group::Moved
        } else {
            match action_of(c) {
                ChangeAction::Added => Group::Added,
                ChangeAction::Modified => Group::Modified,
                ChangeAction::Removed => Group::Removed,
            }
        };
        groups
            .entry(group)
            .or_default()
            .entry(kind_of(e))
            .or_default()
            .push(ctx.short_name(e));
    }
    if groups.is_empty() {
        return lang.tr("export.sum_none").to_owned();
    }
    let mut parts = Vec::new();
    for (group, kinds) in groups {
        let items: Vec<String> = kinds
            .into_iter()
            .map(|(kind, names)| {
                let (one, many) = item_keys(kind);
                if names.len() == 1 {
                    fill(lang, one, &[("name", &names[0])])
                } else {
                    fill(lang, many, &[("count", &names.len().to_string())])
                }
            })
            .collect();
        let joined = match items.as_slice() {
            [] => String::new(),
            [only] => only.clone(),
            [head @ .., last] => fill(
                lang,
                "export.join_and",
                &[("head", &head.join(", ")), ("last", last)],
            ),
        };
        let key = match group {
            Group::Added => "export.sum_added",
            Group::Modified => "export.sum_modified",
            Group::Moved => "export.sum_moved",
            Group::Removed => "export.sum_removed",
        };
        parts.push(fill(lang, key, &[("items", &joined)]));
    }
    let mut out = String::new();
    for (i, part) in parts.into_iter().enumerate() {
        if i == 0 {
            out = part;
        } else {
            out.push_str(lang.tr("export.join_groups"));
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_lowercase());
                out.push_str(chars.as_str());
            }
        }
    }
    out
}
