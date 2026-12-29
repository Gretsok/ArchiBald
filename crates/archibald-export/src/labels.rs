//! Clés de traduction des genres : comment chaque sorte d'entité se nomme dans les specs, les listes
//! de changements et les résumés.

use archibald_core::{ClassKind, Entity, IoDirection, SystemKind};

/// Sorte d'entité telle qu'un lecteur la distingue : genre compris, et une entrée n'est pas une
/// sortie. L'ordre des variantes est celui des résumés de changements.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EntityKind {
    System(SystemKind),
    Class(ClassKind),
    Attribute,
    Method,
    Parameter,
    ReturnValue,
    IoValue(IoDirection),
    Dependency,
    MetadataField,
    MetadataValue,
}

/// Clés de traduction d'une sorte d'entité.
pub(crate) struct KindLabels {
    /// En tête d'une ligne : « Classe ».
    pub title: &'static str,
    /// Dans une phrase, seule : « la classe {name} ».
    pub one: &'static str,
    /// Dans une phrase, à plusieurs : « {count} classes ».
    pub many: &'static str,
}

/// Les trois clés ne diffèrent que par ce nom : `kind_<nom>`, `item_<nom>_one`, `item_<nom>_many`.
macro_rules! kind_labels {
    ($name:literal) => {
        KindLabels {
            title: concat!("export.kind_", $name),
            one: concat!("export.item_", $name, "_one"),
            many: concat!("export.item_", $name, "_many"),
        }
    };
}

impl EntityKind {
    pub fn of(entity: &Entity) -> Self {
        match entity {
            Entity::System(s) => Self::System(s.kind),
            Entity::Class(c) => Self::Class(c.kind),
            Entity::Attribute(_) => Self::Attribute,
            Entity::Method(_) => Self::Method,
            Entity::Parameter(_) => Self::Parameter,
            Entity::ReturnValue(_) => Self::ReturnValue,
            Entity::IoValue(v) => Self::IoValue(v.direction),
            Entity::Dependency(_) => Self::Dependency,
            Entity::MetadataField(_) => Self::MetadataField,
            Entity::MetadataValue(_) => Self::MetadataValue,
        }
    }

    pub fn labels(self) -> KindLabels {
        match self {
            Self::System(kind) => match kind {
                SystemKind::Standard => kind_labels!("system"),
                SystemKind::Application => kind_labels!("application"),
                SystemKind::External => kind_labels!("external"),
                SystemKind::Action => kind_labels!("action"),
                SystemKind::Task => kind_labels!("task"),
                SystemKind::HttpEndpoint => kind_labels!("http_endpoint"),
                SystemKind::HttpCall => kind_labels!("http_call"),
                SystemKind::File => kind_labels!("file"),
                SystemKind::Message => kind_labels!("message"),
                SystemKind::Notification => kind_labels!("notification"),
                SystemKind::Reference => kind_labels!("reference"),
            },
            Self::Class(ClassKind::Class) => kind_labels!("class"),
            Self::Class(ClassKind::Struct) => kind_labels!("struct"),
            Self::Class(ClassKind::Enumeration) => kind_labels!("enumeration"),
            Self::Class(ClassKind::Interface) => kind_labels!("interface"),
            Self::Class(ClassKind::Trait) => kind_labels!("trait"),
            Self::Attribute => kind_labels!("attribute"),
            Self::Method => kind_labels!("method"),
            Self::Parameter => kind_labels!("parameter"),
            Self::ReturnValue => kind_labels!("return"),
            Self::IoValue(IoDirection::Input) => kind_labels!("input"),
            Self::IoValue(IoDirection::Output) => kind_labels!("output"),
            Self::Dependency => kind_labels!("dependency"),
            Self::MetadataField => kind_labels!("field"),
            Self::MetadataValue => kind_labels!("value"),
        }
    }
}

/// Libellé d'un genre de système.
pub(crate) fn system_kind_key(kind: SystemKind) -> &'static str {
    EntityKind::System(kind).labels().title
}

/// Genre en minuscules, à la suite d'un nom ; `None` pour le système classique et la référence.
pub(crate) fn system_kind_tag(kind: SystemKind) -> Option<&'static str> {
    Some(match kind {
        SystemKind::Standard | SystemKind::Reference => return None,
        SystemKind::Application => "export.tag_application",
        SystemKind::External => "export.tag_external",
        SystemKind::Action => "export.tag_action",
        SystemKind::Task => "export.tag_task",
        SystemKind::HttpEndpoint => "export.tag_http_endpoint",
        SystemKind::HttpCall => "export.tag_http_call",
        SystemKind::File => "export.tag_file",
        SystemKind::Message => "export.tag_message",
        SystemKind::Notification => "export.tag_notification",
    })
}

pub(crate) fn class_kind_key(kind: ClassKind) -> &'static str {
    match kind {
        ClassKind::Class => "export.class_label",
        ClassKind::Struct => "export.kind_struct",
        ClassKind::Enumeration => "export.kind_enumeration",
        ClassKind::Interface => "export.kind_interface",
        ClassKind::Trait => "export.kind_trait",
    }
}

/// « Implémente », ou « Étend » quand c'est un contrat qui en reprend un autre.
pub(crate) fn implements_key(kind: ClassKind) -> &'static str {
    if kind.is_contract() {
        "export.fl_extends"
    } else {
        "export.fl_implements"
    }
}

/// Ce qu'un point de sortie envoie ou reçoit, dans ses mots ; `None` pour les autres genres, qui ont
/// une entrée et une sortie.
pub(crate) fn exit_io_key(kind: SystemKind, direction: IoDirection) -> Option<&'static str> {
    if !kind.is_exit_point() {
        return None;
    }
    Some(match direction {
        IoDirection::Input if kind.has_destination() => "export.content_title",
        IoDirection::Input => "export.sent_title",
        IoDirection::Output => "export.response_title",
    })
}
