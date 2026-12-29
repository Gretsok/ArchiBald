//! Noms des genres de nœuds. Ce qu'on peut créer, et où, vient du graphe : `archibald_canvas::creatable_nodes`.

use archibald_core::{ClassKind, SystemKind};

/// Tous les genres de nœuds.
pub const ALL_SYSTEM_KINDS: [SystemKind; 11] = [
    SystemKind::Standard,
    SystemKind::Application,
    SystemKind::External,
    SystemKind::Action,
    SystemKind::Task,
    SystemKind::HttpEndpoint,
    SystemKind::HttpCall,
    SystemKind::File,
    SystemKind::Message,
    SystemKind::Notification,
    SystemKind::Reference,
];

/// Tous les genres de structures de données.
pub const CLASS_KINDS: [ClassKind; 5] = [
    ClassKind::Class,
    ClassKind::Struct,
    ClassKind::Enumeration,
    ClassKind::Interface,
    ClassKind::Trait,
];

/// Clé de traduction du nom d'un genre (« Tâche », « Endpoint HTTP »…).
pub fn label_key(kind: SystemKind) -> &'static str {
    match kind {
        SystemKind::Standard => "nodes.standard",
        SystemKind::Application => "nodes.application",
        SystemKind::External => "nodes.external",
        SystemKind::Action => "nodes.action",
        SystemKind::Task => "nodes.task",
        SystemKind::HttpEndpoint => "nodes.endpoint",
        SystemKind::HttpCall => "nodes.http_call",
        SystemKind::File => "nodes.file",
        SystemKind::Message => "nodes.message",
        SystemKind::Notification => "nodes.notification",
        SystemKind::Reference => "nodes.reference",
    }
}

pub fn class_kind_key(kind: ClassKind) -> &'static str {
    match kind {
        ClassKind::Class => "common.class",
        ClassKind::Struct => "inspecting.kind_struct",
        ClassKind::Enumeration => "inspecting.kind_enumeration",
        ClassKind::Interface => "inspecting.kind_interface",
        ClassKind::Trait => "inspecting.kind_trait",
    }
}
