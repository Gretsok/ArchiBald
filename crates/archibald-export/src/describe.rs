//! Phrase lisible pour un diagnostic, partagée par la CLI et l'application.

use crate::changes::EntityDescriber;
use crate::view::{display_name, path_label};
use archibald_core::{Diagnostic, DiagnosticKind, EntityId, Project, Severity};
use archibald_i18n::Lang;

/// `[erreur] Projet / Système / Classe : message`, sans retour à la ligne final.
pub fn describe_diagnostic(project: &Project, diagnostic: &Diagnostic, lang: Lang) -> String {
    let severity = match diagnostic.severity {
        Severity::Error => lang.tr("export.severity_error"),
        Severity::Warning => lang.tr("export.severity_warning"),
        Severity::Info => lang.tr("export.severity_info"),
    };
    let describer = EntityDescriber {
        projects: vec![project],
        lang,
    };
    let path = project
        .entity(diagnostic.target)
        .map_or("?".to_owned(), |entity| describer.entity_path(&entity));
    let args = [
        ("severity", severity),
        ("path", &path),
        ("message", &message(project, diagnostic, lang)),
    ];
    lang.tr_with("export.diag_line", &args)
}

fn message(project: &Project, d: &Diagnostic, lang: Lang) -> String {
    let path = |id| path_label(project, id, lang);
    let key = match &d.kind {
        DiagnosticKind::MissingName => "export.diag_missing_name",
        DiagnosticKind::DuplicateName => "export.diag_duplicate_name",
        DiagnosticKind::MissingDescription => "export.diag_missing_description",
        DiagnosticKind::MissingSchedule => "export.diag_missing_schedule",
        DiagnosticKind::MissingRoute => "export.diag_missing_route",
        DiagnosticKind::MissingDestination => "export.diag_missing_destination",
        DiagnosticKind::EmptyEnumeration => "export.diag_empty_enumeration",
        DiagnosticKind::EntryPointOutsideApplication => {
            "export.diag_entry_point_outside_application"
        }
        DiagnosticKind::ExitPointOutsideApplication => "export.diag_exit_point_outside_application",
        DiagnosticKind::MissingIo => {
            // Un fichier, un message ou une notification n'a pas de sortie à décrire.
            let only_content = matches!(d.target, EntityId::System(id)
                if project.system(id).is_some_and(|s| s.kind.has_destination()));
            if only_content {
                "export.diag_missing_content"
            } else {
                "export.diag_missing_io"
            }
        }
        DiagnosticKind::MissingMetadata { field } => {
            let field = display_name(lang, field);
            return lang.tr_with("export.diag_missing_metadata", &[("field", &field)]);
        }
        DiagnosticKind::MissingDependency { from, to } => {
            let (from, to) = (path(*from), path(*to));
            let args = [("from", from.as_str()), ("to", &to)];
            let key = match d.target {
                EntityId::Class(_) => "export.diag_missing_implemented_dependency",
                _ => "export.diag_missing_dependency",
            };
            return lang.tr_with(key, &args);
        }
        DiagnosticKind::UndescribedDependency => {
            let from = match d.target {
                EntityId::Dependency(id) => project.dependency(id).map(|dep| path(dep.from)),
                _ => None,
            };
            let args = [("from", from.as_deref().unwrap_or("?"))];
            return lang.tr_with("export.diag_undescribed_dependency", &args);
        }
        DiagnosticKind::DependencyCycle { systems } => {
            // Le diagnostic donne un ensemble trié, pas l'ordre des flèches : pas de « A → B ».
            let names: Vec<_> = systems.iter().map(|s| path(*s)).collect();
            return lang.tr_with("export.diag_cycle", &[("cycle", &names.join(", "))]);
        }
        DiagnosticKind::LinkOutsideProject { link }
        | DiagnosticKind::LinkToLocalFile { link }
        | DiagnosticKind::LinkUnsupported { link } => {
            let links = match d.target {
                EntityId::System(id) => project.system(id).map(|s| &s.links),
                EntityId::Class(id) => project.class(id).map(|c| &c.links),
                _ => None,
            };
            let found = links.into_iter().flatten().find(|l| l.id == *link);
            let target = found.map_or("?", |l| l.target.as_str());
            let key = match d.kind {
                DiagnosticKind::LinkToLocalFile { .. } => "export.diag_link_to_local_file",
                DiagnosticKind::LinkUnsupported { .. } => "export.diag_link_unsupported",
                _ => "export.diag_link_outside_project",
            };
            return lang.tr_with(key, &[("path", target)]);
        }
    };
    lang.tr(key).to_owned()
}
