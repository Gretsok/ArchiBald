//! Description lisible de ce qu'un `ChangeSet` modifie : lignes détaillées pour l'affichage,
//! résumé d'une ligne pour les commits sans message.

use crate::labels::{EntityKind, class_kind_key, exit_io_key, implements_key, system_kind_key};
use crate::view::{display_name, option_label, path_label, reference_target};
use archibald_core::{
    Change, ChangeSet, ClassId, ContextLink, Entity, EntityId, Field, IoDirection, LinkKind,
    MetadataContent, MetadataField, MetadataFieldId, MetadataKind, MetadataScope, Method, MethodId,
    Parameter, Passing, Position, Project, ReturnValue, System, SystemId, SystemKind, TypeRef,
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

/// Met en mots une entité et ses champs. Cherche noms et chemins dans plusieurs projets : une entité
/// ajoutée n'existe que dans l'un, une entité supprimée que dans l'autre.
pub(crate) struct EntityDescriber<'a> {
    pub projects: Vec<&'a Project>,
    pub lang: Lang,
}

impl<'a> EntityDescriber<'a> {
    /// Ce que donne le premier projet qui connaît l'entité cherchée.
    fn find<T>(&self, lookup: impl Fn(&'a Project) -> Option<T>) -> Option<T> {
        self.projects.iter().find_map(|p| lookup(p))
    }

    fn tr(&self, key: &'static str) -> &'static str {
        self.lang.tr(key)
    }

    fn name(&self, name: &str) -> String {
        display_name(self.lang, name)
    }

    fn system(&self, id: SystemId) -> Option<&'a System> {
        self.find(|p| p.system(id))
    }

    fn method(&self, id: MethodId) -> Option<&'a Method> {
        self.find(|p| p.method(id))
    }

    fn metadata_field(&self, id: MetadataFieldId) -> Option<&'a MetadataField> {
        self.find(|p| p.metadata_field(id))
    }

    fn system_path(&self, id: SystemId) -> Option<String> {
        self.find(|p| p.system(id).map(|_| path_label(p, id, self.lang)))
    }

    fn class_path(&self, id: ClassId) -> Option<String> {
        let class = self.find(|p| p.class(id))?;
        let system = self.system_path(class.system)?;
        Some(format!("{system} / {}", self.name(&class.name)))
    }

    fn method_path(&self, id: MethodId) -> Option<String> {
        let method = self.method(id)?;
        let class = self.class_path(method.class)?;
        Some(format!("{class} / {}", self.name(&method.name)))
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
    pub fn entity_path(&self, entity: &Entity) -> String {
        let container = match entity {
            Entity::System(s) => s.parent.and_then(|p| self.system_path(p)),
            Entity::Class(c) => self.system_path(c.system),
            Entity::Attribute(a) => self.class_path(a.class),
            Entity::Method(m) => self.class_path(m.class),
            Entity::Parameter(p) => self.method_path(p.method),
            Entity::MetadataField(f) => self.system_path(f.owner),
            Entity::MetadataValue(v) => self.system_path(v.system),
            Entity::IoValue(v) => self.system_path(v.owner),
            Entity::ReturnValue(r) => {
                let method = self.method_path(r.method);
                Some(method.unwrap_or_else(|| self.tr("export.unknown_type").to_owned()))
            }
            Entity::Dependency(d) => {
                let path = |id| self.system_path(id).unwrap_or_else(|| "?".to_owned());
                return format!("{} → {}", path(d.from), path(d.to));
            }
        };
        let name = match entity {
            Entity::ReturnValue(_) => self.tr("export.return_label").to_owned(),
            _ => self.short_name(entity),
        };
        match container {
            Some(container) => format!("{container} / {name}"),
            None => name,
        }
    }

    /// Sorte d'entité, puis chemin : « Classe Boutique / Panier ».
    pub fn entity_title(&self, entity: &Entity) -> String {
        let exit_label = match entity {
            Entity::IoValue(v) => {
                (self.system(v.owner)).and_then(|s| exit_io_key(s.kind, v.direction))
            }
            _ => None,
        };
        let kind = exit_label.unwrap_or_else(|| EntityKind::of(entity).labels().title);
        format!("{} {}", self.tr(kind), self.entity_path(entity))
    }

    /// Nom court, sans chemin. Un retour prend celui de sa méthode, une valeur celui de son champ.
    fn short_name(&self, entity: &Entity) -> String {
        let name = match entity {
            Entity::System(s) => return self.system_name(s),
            Entity::Dependency(d) => {
                let name = |id| {
                    self.system(id)
                        .map_or("?".to_owned(), |s| self.name(&s.name))
                };
                return format!("{} → {}", name(d.from), name(d.to));
            }
            Entity::ReturnValue(r) => self.method(r.method).map(|m| m.name.as_str()),
            Entity::MetadataValue(v) => self.metadata_field(v.field).map(|f| f.name.as_str()),
            _ => entity.name(),
        };
        name.map_or("?".to_owned(), |name| self.name(name))
    }

    fn yes_no(&self, b: bool) -> String {
        self.tr(if b { "export.yes" } else { "export.no" })
            .to_owned()
    }

    fn type_text(&self, ty: &TypeRef) -> String {
        match ty {
            TypeRef::Unspecified => "?".to_owned(),
            TypeRef::External(t) if t.trim().is_empty() => "?".to_owned(),
            TypeRef::External(t) => t.clone(),
            TypeRef::Class(id) => self
                .class_path(*id)
                .unwrap_or_else(|| self.tr("export.unknown_type").to_owned()),
            TypeRef::List(item) => format!("List<{}>", self.type_text(item)),
            TypeRef::Map(key, value) => {
                format!("Map<{}, {}>", self.type_text(key), self.type_text(value))
            }
        }
    }

    fn passing_text(&self, p: Passing) -> String {
        match p {
            Passing::Unspecified => self.tr("export.passing_unspecified"),
            Passing::Copy => self.tr("export.passing_copy"),
            Passing::Reference => self.tr("export.passing_reference"),
        }
        .to_owned()
    }

    /// Valeur lisible d'un champ ; `None` si l'entité n'a pas ce champ ou s'il est vide.
    pub fn field_value(&self, e: &Entity, field: Field) -> Option<String> {
        let text = |s: &str| (!s.trim().is_empty()).then(|| s.to_owned());
        let system = |id| self.system_path(id).or_else(|| Some("?".to_owned()));
        let position = |p: Position| format!("({}, {})", p.x, p.y);
        match (e, field) {
            (_, Field::Name) => e.name().and_then(text),
            (_, Field::Position) => e.position().map(position),
            (_, Field::Type) => e.type_spec().map(|spec| self.type_text(&spec.ty)),
            (_, Field::Passing) => e.type_spec().map(|spec| self.passing_text(spec.passing)),
            (Entity::System(s), Field::Description) => text(&s.description),
            (Entity::System(s), Field::Owner) => s.parent.and_then(system),
            (Entity::System(s), Field::StrictDependencies) => {
                Some(self.yes_no(s.strict_dependencies))
            }
            (Entity::System(s), Field::Kind) => Some(self.tr(system_kind_key(s.kind)).to_owned()),
            (Entity::System(s), Field::Comment) => text(&s.comment),
            (Entity::System(s), Field::Links) => self.links_text(&s.links),
            (Entity::System(s), Field::Target) => reference_target(s).and_then(system),
            (Entity::System(s), Field::Input) => text(&s.input),
            (Entity::System(s), Field::Output) => text(&s.output),
            (Entity::System(s), Field::Schedule) => text(&s.schedule),
            (Entity::System(s), Field::Recurrence) => text(&s.recurrence),
            (Entity::System(s), Field::HttpMethod) => s.http_method.verb().map(str::to_owned),
            (Entity::System(s), Field::Route) => text(&s.route),
            (Entity::System(s), Field::Destination) => text(&s.destination),
            (Entity::Class(c), Field::Kind) => Some(self.tr(class_kind_key(c.kind)).to_owned()),
            (Entity::Class(c), Field::Implements) => {
                let types: Vec<_> = c.implements.iter().map(|ty| self.type_text(ty)).collect();
                (!types.is_empty()).then(|| types.join(", "))
            }
            (Entity::Class(c), Field::Comment) => text(&c.comment),
            (Entity::Class(c), Field::Links) => self.links_text(&c.links),
            (Entity::Attribute(a), Field::Comment) => text(&a.comment),
            (Entity::Method(m), Field::Comment) => text(&m.comment),
            (Entity::Parameter(p), Field::Comment) => text(&p.comment),
            (Entity::ReturnValue(r), Field::Comment) => text(&r.comment),
            (Entity::IoValue(v), Field::Comment) => text(&v.comment),
            (Entity::IoValue(_), Field::Direction) => {
                Some(self.tr(EntityKind::of(e).labels().title).to_owned())
            }
            (Entity::Class(c), Field::Description) => text(&c.description),
            (Entity::Class(c), Field::Owner) => system(c.system),
            (Entity::Class(c), Field::AttributesExhaustive) => {
                Some(self.yes_no(c.attributes_exhaustive))
            }
            (Entity::Class(c), Field::MethodsExhaustive) => Some(self.yes_no(c.methods_exhaustive)),
            (Entity::MetadataField(f), Field::Description) => text(&f.description),
            (Entity::MetadataField(f), Field::Owner) => system(f.owner),
            (Entity::MetadataField(f), Field::Required) => Some(self.yes_no(f.required)),
            (Entity::MetadataField(f), Field::Scope) => Some(self.scope_text(f.scope)),
            (Entity::MetadataField(f), Field::Order) => Some(f.order.to_string()),
            (Entity::MetadataField(f), Field::Kind) => Some(match &f.kind {
                MetadataKind::FreeText => self.tr("export.field_free").to_owned(),
                MetadataKind::Enumeration(o) => {
                    let labels: Vec<_> = o.iter().map(|o| o.label.as_str()).collect();
                    let options = labels.join(", ");
                    (self.lang).tr_with("export.field_choice", &[("options", &options)])
                }
            }),
            (Entity::MetadataValue(v), Field::Content) => match &v.content {
                MetadataContent::Text(t) => text(t),
                MetadataContent::Option(id) => {
                    let label = (self.metadata_field(v.field)).and_then(|f| option_label(f, *id));
                    let label = label.unwrap_or_else(|| self.tr("export.metadata_unknown_option"));
                    Some(label.to_owned())
                }
            },
            (Entity::Dependency(d), Field::From) => system(d.from),
            (Entity::Dependency(d), Field::To) => system(d.to),
            (Entity::Dependency(d), Field::Description) => text(&d.description),
            (Entity::Dependency(d), Field::Linked) => {
                let title = |id: &EntityId| {
                    let entity = self.find(|p| p.entity(*id));
                    entity.map_or_else(|| "?".to_owned(), |e| self.entity_title(&e))
                };
                let titles: Vec<_> = d.linked.iter().map(title).collect();
                (!titles.is_empty()).then(|| titles.join(", "))
            }
            (Entity::Attribute(a), Field::Description) => text(&a.description),
            (Entity::Attribute(a), Field::Order) => Some(a.order.to_string()),
            (Entity::Method(m), Field::Description) => text(&m.description),
            (Entity::Method(m), Field::Order) => Some(m.order.to_string()),
            (Entity::Parameter(p), Field::Description) => text(&p.description),
            (Entity::Parameter(p), Field::Order) => Some(p.order.to_string()),
            (Entity::ReturnValue(r), Field::Description) => text(&r.description),
            (Entity::IoValue(v), Field::Description) => text(&v.description),
            (Entity::IoValue(v), Field::Order) => Some(v.order.to_string()),
            _ => None,
        }
    }

    /// `libellé (cible)`, séparés par des virgules ; `None` sans lien.
    fn links_text(&self, links: &[ContextLink]) -> Option<String> {
        let items: Vec<_> = links
            .iter()
            .map(|l| {
                let target = match l.kind {
                    LinkKind::Url => l.target.clone(),
                    LinkKind::LocalPath => {
                        format!("{} ({})", l.target, self.tr("export.link_local"))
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
    pub fn field_label(&self, e: &Entity, field: Field) -> &'static str {
        let exit_io = |s: &System, direction| {
            let key = exit_io_key(s.kind, direction);
            key.map_or_else(|| self.usual_field_label(field), |key| self.tr(key))
        };
        match (e, field) {
            (Entity::System(s), Field::Input) => exit_io(s, IoDirection::Input),
            (Entity::System(s), Field::Output) => exit_io(s, IoDirection::Output),
            (Entity::System(s), Field::Route) if s.kind == SystemKind::HttpCall => {
                self.tr("export.fl_address")
            }
            (Entity::System(_) | Entity::Class(_), Field::Kind) => self.tr("export.fl_node_kind"),
            (Entity::Class(c), Field::Implements) => self.tr(implements_key(c.kind)),
            _ => self.usual_field_label(field),
        }
    }

    fn scope_text(&self, scope: MetadataScope) -> String {
        self.tr(match scope {
            MetadataScope::Descendants => "export.scope_descendants",
            MetadataScope::Own => "export.scope_own",
        })
        .to_owned()
    }

    /// Libellé d'un champ quand on ne sait pas quelle entité le porte.
    pub fn usual_field_label(&self, field: Field) -> &'static str {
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
            Field::Implements => "export.fl_implements",
            Field::Linked => "export.fl_linked",
        })
    }
}

/// Les champs qu'une entité peut porter, dans l'ordre d'affichage.
pub(crate) fn displayed_fields(e: &Entity) -> &'static [Field] {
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
            Field::Implements,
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
        Entity::Dependency(_) => &[Field::From, Field::To, Field::Description, Field::Linked],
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
fn changed_fields(
    describer: &EntityDescriber,
    before: &Entity,
    after: &Entity,
) -> Vec<FieldChange> {
    let changes = displayed_fields(after).iter().filter_map(|&field| {
        let old = describer.field_value(before, field);
        let new = describer.field_value(after, field);
        // Une valeur effacée par un changement de genre garde le nom qu'elle avait.
        let holder = if new.is_some() { after } else { before };
        (old != new).then(|| FieldChange {
            label: describer.field_label(holder, field).to_owned(),
            before: old,
            after: new,
        })
    });
    changes.collect()
}

impl ChangeAction {
    fn of(change: &Change) -> Self {
        match (&change.before, &change.after) {
            (None, _) => Self::Added,
            (_, None) => Self::Removed,
            _ => Self::Modified,
        }
    }
}

/// Seule la position d'un système ou d'une classe a changé.
fn only_moves_node(describer: &EntityDescriber, change: &Change) -> bool {
    let (Some(before), Some(after)) = (&change.before, &change.after) else {
        return false;
    };
    if after.position().is_none() {
        return false;
    }
    let position = describer.usual_field_label(Field::Position);
    let fields = changed_fields(describer, before, after);
    !fields.is_empty() && fields.iter().all(|f| f.label == position)
}

/// Où se lit un changement.
enum Placement {
    OwnLine,
    /// Nommé dans la ligne de ce qui le contient.
    WithinLineOf(EntityId),
    /// Passé sous silence : la classe entière est ajoutée ou supprimée, sa ligne suffit.
    Omitted,
}

/// Ajouter ou supprimer une classe touche aussi chacun de ses membres : ils se lisent dans la ligne
/// de ce qui les contient, sinon l'essentiel se noierait.
struct MemberFolding<'a> {
    describer: &'a EntityDescriber<'a>,
    /// Entités ajoutées ou supprimées en entier.
    whole: HashSet<EntityId>,
    /// Classe des méthodes touchées : les projets ne les connaissent pas forcément.
    class_of_changed_method: HashMap<MethodId, ClassId>,
}

impl<'a> MemberFolding<'a> {
    fn new(describer: &'a EntityDescriber<'a>, changes: &[(&Change, &Entity)]) -> Self {
        let mut whole = HashSet::new();
        let mut class_of_changed_method = HashMap::new();
        for (change, entity) in changes {
            if ChangeAction::of(change) != ChangeAction::Modified {
                whole.insert(entity.id());
            }
            if let Entity::Method(m) = entity {
                class_of_changed_method.entry(m.id).or_insert(m.class);
            }
        }
        Self {
            describer,
            whole,
            class_of_changed_method,
        }
    }

    fn class_of_method(&self, id: MethodId) -> Option<ClassId> {
        let changed = self.class_of_changed_method.get(&id).copied();
        changed.or_else(|| self.describer.method(id).map(|m| m.class))
    }

    fn placement(&self, change: &Change, entity: &Entity) -> Placement {
        if ChangeAction::of(change) == ChangeAction::Modified {
            return Placement::OwnLine;
        }
        let container = match entity {
            Entity::IoValue(v) => EntityId::System(v.owner),
            Entity::Attribute(a) => EntityId::Class(a.class),
            Entity::Method(m) => EntityId::Class(m.class),
            Entity::Parameter(Parameter { method, .. })
            | Entity::ReturnValue(ReturnValue { method, .. }) => {
                let class = self.class_of_method(*method);
                if class.is_some_and(|c| self.whole.contains(&EntityId::Class(c))) {
                    return Placement::Omitted;
                }
                EntityId::Method(*method)
            }
            _ => return Placement::OwnLine,
        };
        if self.whole.contains(&container) {
            Placement::WithinLineOf(container)
        } else {
            Placement::OwnLine
        }
    }
}

/// Ce que la ligne d'une entité ajoutée ou supprimée dit de ses membres, une rubrique par sorte.
fn member_fields(
    describer: &EntityDescriber,
    entity: &Entity,
    action: ChangeAction,
    members: &[&Entity],
) -> Vec<FieldChange> {
    let sections = match entity {
        Entity::System(s) => {
            let label = |direction, usual| exit_io_key(s.kind, direction).unwrap_or(usual);
            let (input, output) = (IoDirection::Input, IoDirection::Output);
            [
                (
                    label(input, "export.inputs_label"),
                    EntityKind::IoValue(input),
                ),
                (
                    label(output, "export.outputs_label"),
                    EntityKind::IoValue(output),
                ),
            ]
        }
        Entity::Class(_) => [
            ("export.attributes_label", EntityKind::Attribute),
            ("export.methods_label", EntityKind::Method),
        ],
        Entity::Method(_) => [
            ("export.parameters_label", EntityKind::Parameter),
            ("export.return_label", EntityKind::ReturnValue),
        ],
        _ => return Vec::new(),
    };
    let mut fields = Vec::new();
    for (label, kind) in sections {
        let of_kind = members.iter().filter(|m| EntityKind::of(m) == kind);
        let names: Vec<_> = of_kind
            .map(|member| match member {
                // Un retour n'a pas de nom : c'est son type qui le décrit.
                Entity::ReturnValue(r) => describer.type_text(&r.spec.ty),
                _ => describer.short_name(member),
            })
            .collect();
        if names.is_empty() {
            continue;
        }
        let list = Some(names.join(", "));
        let (before, after) = match action {
            ChangeAction::Removed => (list, None),
            _ => (None, list),
        };
        fields.push(FieldChange {
            label: describer.tr(label).to_owned(),
            before,
            after,
        });
    }
    fields
}

pub fn describe_changes(
    before: &Project,
    after: &Project,
    changes: &ChangeSet,
    lang: Lang,
) -> Vec<ChangeLine> {
    let describer = EntityDescriber {
        projects: vec![after, before],
        lang,
    };
    let changes: Vec<(&Change, &Entity)> = (changes.0.iter())
        .filter_map(|c| Some((c, c.after.as_ref().or(c.before.as_ref())?)))
        .collect();
    let folding = MemberFolding::new(&describer, &changes);

    // Rangés une fois pour toutes : un gros système supprimé compte des milliers de membres.
    let mut members: HashMap<EntityId, Vec<&Entity>> = HashMap::new();
    let mut own_lines = Vec::new();
    for (change, entity) in changes {
        match folding.placement(change, entity) {
            Placement::OwnLine => {
                own_lines.push((change, entity, only_moves_node(&describer, change)));
            }
            Placement::WithinLineOf(id) => members.entry(id).or_default().push(entity),
            Placement::Omitted => {}
        }
    }

    // Ranger un graphe déplace beaucoup de nœuds : une seule ligne pour tous, à la place du premier.
    let move_count = own_lines.iter().filter(|(.., moved)| *moved).count();
    let mut moves_told = false;
    let mut lines = Vec::new();
    for (change, entity, moved) in own_lines {
        let entity_id = entity.id();
        if moved && move_count > 1 {
            if !moves_told {
                moves_told = true;
                let count = move_count.to_string();
                lines.push(ChangeLine {
                    entity: entity_id,
                    action: ChangeAction::Modified,
                    title: lang.tr_with("export.change_moved", &[("count", &count)]),
                    details: Vec::new(),
                });
            }
            continue;
        }
        let action = ChangeAction::of(change);
        let details = match (&change.before, &change.after) {
            (Some(before), Some(after)) => changed_fields(&describer, before, after),
            _ => {
                let members = members.get(&entity_id).map_or(&[][..], Vec::as_slice);
                member_fields(&describer, entity, action, members)
            }
        };
        lines.push(ChangeLine {
            entity: entity_id,
            action,
            title: describer.entity_title(entity),
            details,
        });
    }
    lines
}

/// Une ligne, p. ex. « Ajout de la classe Panier et de 3 attributs ».
pub fn summarize_changes(
    before: &Project,
    after: &Project,
    changes: &ChangeSet,
    lang: Lang,
) -> String {
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Group {
        Added,
        Modified,
        Moved,
        Removed,
    }
    let describer = EntityDescriber {
        projects: vec![after, before],
        lang,
    };
    let mut groups: BTreeMap<Group, BTreeMap<EntityKind, Vec<String>>> = BTreeMap::new();
    for c in &changes.0 {
        let Some(e) = c.after.as_ref().or(c.before.as_ref()) else {
            continue;
        };
        let group = if only_moves_node(&describer, c) {
            Group::Moved
        } else {
            match ChangeAction::of(c) {
                ChangeAction::Added => Group::Added,
                ChangeAction::Modified => Group::Modified,
                ChangeAction::Removed => Group::Removed,
            }
        };
        groups
            .entry(group)
            .or_default()
            .entry(EntityKind::of(e))
            .or_default()
            .push(describer.short_name(e));
    }
    if groups.is_empty() {
        return lang.tr("export.sum_none").to_owned();
    }
    let mut parts = Vec::new();
    for (group, kinds) in groups {
        let items: Vec<String> = kinds
            .into_iter()
            .map(|(kind, names)| {
                let labels = kind.labels();
                match names.as_slice() {
                    [name] => lang.tr_with(labels.one, &[("name", name)]),
                    _ => lang.tr_with(labels.many, &[("count", &names.len().to_string())]),
                }
            })
            .collect();
        let joined = match items.as_slice() {
            [] => String::new(),
            [only] => only.clone(),
            [head @ .., last] => lang.tr_with(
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
        parts.push(lang.tr_with(key, &[("items", &joined)]));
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
