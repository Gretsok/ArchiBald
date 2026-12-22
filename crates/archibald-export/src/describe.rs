//! Phrase lisible pour un diagnostic, partagée par la CLI et l'application.

use crate::view::{display_name, fill, path_label};
use archibald_core::{Diagnostic, DiagnosticKind, EntityId, Project, Severity};
use archibald_i18n::Lang;

/// `[erreur] Projet / Système / Classe : message`, sans retour à la ligne final.
pub fn describe(project: &Project, diagnostic: &Diagnostic, lang: Lang) -> String {
    let severity = match diagnostic.severity {
        Severity::Error => lang.tr("export.severity_error"),
        Severity::Warning => lang.tr("export.severity_warning"),
        Severity::Info => lang.tr("export.severity_info"),
    };
    fill(
        lang,
        "export.diag_line",
        &[
            ("severity", severity),
            (
                "path",
                &entity_path(project, diagnostic.target, lang).unwrap_or_else(|| "?".to_owned()),
            ),
            ("message", &message(project, diagnostic, lang)),
        ],
    )
}

fn message(project: &Project, d: &Diagnostic, lang: Lang) -> String {
    let path = |id| path_label(project, id, lang);
    match &d.kind {
        DiagnosticKind::MissingName => lang.tr("export.diag_missing_name").to_owned(),
        DiagnosticKind::DuplicateName => lang.tr("export.diag_duplicate_name").to_owned(),
        DiagnosticKind::MissingDescription => lang.tr("export.diag_missing_description").to_owned(),
        DiagnosticKind::MissingMetadata { field } => fill(
            lang,
            "export.diag_missing_metadata",
            &[("field", &display_name(lang, field))],
        ),
        DiagnosticKind::MissingDependency { from, to } => fill(
            lang,
            "export.diag_missing_dependency",
            &[("from", &path(*from)), ("to", &path(*to))],
        ),
        DiagnosticKind::UndescribedDependency => {
            let from = match d.target {
                EntityId::Dependency(id) => project.dependency(id).map(|dep| path(dep.from)),
                _ => None,
            };
            fill(
                lang,
                "export.diag_undescribed_dependency",
                &[("from", &from.unwrap_or_else(|| "?".to_owned()))],
            )
        }
        DiagnosticKind::DependencyCycle { systems } => {
            // Le diagnostic donne un ensemble trié, pas l'ordre des flèches : pas de « A → B ».
            let names: Vec<_> = systems.iter().map(|s| path(*s)).collect();
            fill(lang, "export.diag_cycle", &[("cycle", &names.join(", "))])
        }
        DiagnosticKind::MissingIo => {
            // Un fichier, un message ou une notification n'a pas de sortie à décrire.
            let only_content = matches!(d.target, EntityId::System(id)
                if project.system(id).is_some_and(|s| s.kind.has_destination()));
            let key = if only_content {
                "export.diag_missing_content"
            } else {
                "export.diag_missing_io"
            };
            lang.tr(key).to_owned()
        }
        DiagnosticKind::MissingSchedule => lang.tr("export.diag_missing_schedule").to_owned(),
        DiagnosticKind::MissingRoute => lang.tr("export.diag_missing_route").to_owned(),
        DiagnosticKind::MissingDestination => lang.tr("export.diag_missing_destination").to_owned(),
        DiagnosticKind::ExitPointOutsideApplication => lang
            .tr("export.diag_exit_point_outside_application")
            .to_owned(),
        DiagnosticKind::EmptyEnumeration => lang.tr("export.diag_empty_enumeration").to_owned(),
        DiagnosticKind::EntryPointOutsideApplication => lang
            .tr("export.diag_entry_point_outside_application")
            .to_owned(),
        DiagnosticKind::LinkOutsideProject { link } => {
            let links = match d.target {
                EntityId::System(id) => project.system(id).map(|s| &s.links),
                EntityId::Class(id) => project.class(id).map(|c| &c.links),
                _ => None,
            };
            let found = links.into_iter().flatten().find(|l| l.id == *link);
            let target = found.map_or("?", |l| l.target.as_str());
            fill(
                lang,
                "export.diag_link_outside_project",
                &[("path", target)],
            )
        }
    }
}

/// Chemin lisible d'une entité : ses ancêtres dans le projet, puis son nom.
pub(crate) fn entity_path(project: &Project, id: EntityId, lang: Lang) -> Option<String> {
    let name = |n: &str| display_name(lang, n);
    let class_path = |class| {
        let class = project.class(class)?;
        Some(format!(
            "{} / {}",
            path_label(project, class.system, lang),
            name(&class.name)
        ))
    };
    let method_path = |method| {
        let m = project.method(method)?;
        Some(format!("{} / {}", class_path(m.class)?, name(&m.name)))
    };
    match id {
        EntityId::System(s) => project.system(s).map(|_| path_label(project, s, lang)),
        EntityId::MetadataField(f) => project
            .metadata_field(f)
            .map(|f| format!("{} / {}", path_label(project, f.owner, lang), name(&f.name))),
        EntityId::MetadataValue(s, f) => project
            .metadata_field(f)
            .map(|f| format!("{} / {}", path_label(project, s, lang), name(&f.name))),
        EntityId::Dependency(d) => project.dependency(d).map(|d| {
            format!(
                "{} → {}",
                path_label(project, d.from, lang),
                path_label(project, d.to, lang)
            )
        }),
        EntityId::Class(c) => class_path(c),
        EntityId::Attribute(a) => project
            .attribute(a)
            .and_then(|a| Some(format!("{} / {}", class_path(a.class)?, name(&a.name)))),
        EntityId::Method(m) => method_path(m),
        EntityId::Parameter(p) => project
            .parameter(p)
            .and_then(|p| Some(format!("{} / {}", method_path(p.method)?, name(&p.name)))),
        EntityId::ReturnValue(m) => {
            method_path(m).map(|m| format!("{m} / {}", lang.tr("export.return_label")))
        }
        EntityId::IoValue(v) => project
            .io_value(v)
            .map(|v| format!("{} / {}", path_label(project, v.owner, lang), name(&v.name))),
    }
}
