//! Description d'un conflit de fusion pour l'utilisateur.

use crate::changes::{EntityDescriber, displayed_fields};
use archibald_core::{CommandError, Conflict, ConflictKind, Entity, Field, Project};
use archibald_i18n::Lang;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictDescription {
    /// Ce qui est en conflit, p. ex. « Classe Boutique / Panier ».
    pub title: String,
    pub reason: String,
    /// État dans la version principale (le projet actuel).
    pub main: String,
    /// État voulu par les changements à appliquer.
    pub incoming: String,
}

pub fn describe_conflict(
    project: &Project,
    conflict: &Conflict,
    lang: Lang,
) -> ConflictDescription {
    let describer = EntityDescriber {
        projects: vec![project],
        lang,
    };
    let entity = conflict
        .target
        .as_ref()
        .or(conflict.incoming.as_ref())
        .or(conflict.base.as_ref());
    let title = entity.map_or_else(|| "?".to_owned(), |e| describer.entity_title(e));
    let label = |fields: &[Field]| {
        fields
            .iter()
            .map(|f| {
                entity.map_or_else(
                    || describer.usual_field_label(*f),
                    |e| describer.field_label(e, *f),
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let reason = match &conflict.kind {
        ConflictKind::BothChanged(fields) => {
            lang.tr_with("export.conflict_both", &[("fields", &label(fields))])
        }
        ConflictKind::DeletedInTarget => lang.tr("export.conflict_deleted_main").to_owned(),
        ConflictKind::DeletedInChanges => lang.tr("export.conflict_deleted_incoming").to_owned(),
        ConflictKind::Invalid(e) => lang.tr_with(
            "export.conflict_invalid",
            &[("reason", error_text(e, lang))],
        ),
    };
    // Champs à montrer : les désaccords, sinon ce que chaque côté a changé par rapport à la base.
    let shown = |side: &Option<Entity>| -> String {
        let Some(entity) = side else {
            return lang.tr("export.conflict_deleted").to_owned();
        };
        let fields: Vec<Field> = match &conflict.kind {
            ConflictKind::BothChanged(f) => f.clone(),
            _ => match &conflict.base {
                Some(base) => displayed_fields(entity)
                    .iter()
                    .copied()
                    .filter(|f| {
                        describer.field_value(base, *f) != describer.field_value(entity, *f)
                    })
                    .collect(),
                None => displayed_fields(entity).to_vec(),
            },
        };
        if fields.is_empty() {
            return lang.tr("export.conflict_unchanged").to_owned();
        }
        fields
            .iter()
            .map(|f| {
                let value = describer
                    .field_value(entity, *f)
                    .unwrap_or_else(|| lang.tr("export.empty_value").to_owned());
                lang.tr_with(
                    "export.labeled",
                    &[
                        ("label", describer.field_label(entity, *f)),
                        ("value", &value),
                    ],
                )
            })
            .collect::<Vec<_>>()
            .join(lang.tr("export.join_groups"))
    };
    ConflictDescription {
        title,
        reason,
        main: shown(&conflict.target),
        incoming: shown(&conflict.incoming),
    }
}

fn error_text(e: &CommandError, lang: Lang) -> &'static str {
    let key = match e {
        CommandError::NotFound(_) => "export.err_not_found",
        CommandError::AlreadyExists(_) => "export.err_already_exists",
        CommandError::RootIsFixed => "export.err_root_fixed",
        CommandError::CyclicHierarchy => "export.err_cyclic",
        CommandError::TooDeep => "export.err_too_deep",
        CommandError::SelfDependency => "export.err_self_dependency",
        CommandError::DependencyAcrossHierarchy => "export.err_across_hierarchy",
        CommandError::DuplicateDependency => "export.err_duplicate_dependency",
        CommandError::MetadataNotApplicable => "export.err_metadata_not_applicable",
        CommandError::MetadataTypeMismatch => "export.err_metadata_mismatch",
        CommandError::OwnerIsFixed => "export.err_owner_fixed",
        CommandError::KindNotAllowedHere => "export.err_kind_not_allowed",
        CommandError::InvalidReference => "export.err_invalid_reference",
        CommandError::ReferenceAboveTarget => "export.err_reference_above_target",
        CommandError::ReferenceNotAnEndpoint => "export.err_reference_endpoint",
        CommandError::TypeTooDeep => "export.err_type_too_deep",
        CommandError::SelfImplementation => "export.err_self_implementation",
        CommandError::NotLinkable => "export.err_not_linkable",
    };
    lang.tr(key)
}
