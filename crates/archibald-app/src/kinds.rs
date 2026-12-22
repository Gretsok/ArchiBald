//! Noms des genres de nœuds. Ce qu'on peut créer, et où, vient du graphe : `archibald_canvas::creatable`.

use archibald_core::{HttpMethod, SystemKind};

/// Tous les genres de nœuds.
pub const ALL: [SystemKind; 11] = [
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

/// Méthode HTTP telle qu'on l'écrit ; rien si elle n'est pas précisée.
pub fn method_text(method: HttpMethod) -> &'static str {
    match method {
        HttpMethod::Unspecified => "",
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
        HttpMethod::Put => "PUT",
        HttpMethod::Patch => "PATCH",
        HttpMethod::Delete => "DELETE",
        HttpMethod::Head => "HEAD",
        HttpMethod::Options => "OPTIONS",
    }
}
