//! Transforme un projet en specs lisibles par une IA.
//!
//! Deux formats : un Markdown compact qui distingue ce qui est imposé de ce qui est libre
//! ([`to_markdown`]), et un JSON stable indépendant de la langue ([`to_json`]).

mod changes;
mod conflict;
mod describe;
mod json;
mod labels;
mod markdown;
mod names;
mod view;

use archibald_core::{Project, SystemId};
use archibald_i18n::Lang;

pub use changes::{ChangeAction, ChangeLine, FieldChange, describe_changes, summarize_changes};
pub use conflict::{ConflictDescription, describe_conflict};
pub use describe::describe_diagnostic;
pub use names::one_line;
pub use view::{display_name, ordered_children, path_label, system_label};

/// Version du format JSON ; à incrémenter à tout changement incompatible.
pub const JSON_FORMAT_VERSION: u32 = json::FORMAT_VERSION;

/// Specs complètes de `scope` et de ses descendants, avec leur contexte, en Markdown.
/// Un `scope` inconnu est remplacé par la racine.
pub fn to_markdown(project: &Project, scope: SystemId, lang: Lang) -> String {
    markdown::render(project, scope, lang)
}

/// Mêmes informations dans un JSON stable, imbriqué et indépendant de la langue.
pub fn to_json(project: &Project, scope: SystemId) -> String {
    json::render(project, scope)
}
