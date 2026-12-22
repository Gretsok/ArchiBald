//! Description d'un conflit de fusion pour l'utilisateur.

use crate::changes::{Ctx, diff, fields_of};
use crate::view::fill;
use archibald_core::{CommandError, Conflict, ConflictKind, Entity, Field, Project};
use archibald_i18n::Lang;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictText {
    /// Ce qui est en conflit, p. ex. « Classe Boutique / Panier ».
    pub title: String,
    pub reason: String,
    /// État dans la version principale (le projet actuel).
    pub main: String,
    /// État voulu par les changements à appliquer.
    pub incoming: String,
}

pub fn describe_conflict(project: &Project, conflict: &Conflict, lang: Lang) -> ConflictText {
    let ctx = Ctx {
        projects: vec![project],
        lang,
    };
    let any = conflict
        .target
        .as_ref()
        .or(conflict.incoming.as_ref())
        .or(conflict.base.as_ref());
    let title = any.map_or_else(|| "?".to_owned(), |e| ctx.title_of(e));
    let label = |fields: &[Field]| {
        fields
            .iter()
            .map(|f| any.map_or_else(|| ctx.label_of(*f), |e| ctx.label_in(e, *f)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let reason = match &conflict.kind {
        ConflictKind::BothChanged(fields) => {
            fill(lang, "export.conflict_both", &[("fields", &label(fields))])
        }
        ConflictKind::DeletedInTarget => lang.tr("export.conflict_deleted_main").to_owned(),
        ConflictKind::DeletedInChanges => lang.tr("export.conflict_deleted_incoming").to_owned(),
        ConflictKind::Invalid(e) => fill(
            lang,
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
                Some(base) => {
                    let changed = diff(&ctx, base, entity);
                    fields_of(entity)
                        .iter()
                        .copied()
                        .filter(|f| changed.iter().any(|c| c.label == ctx.label_in(entity, *f)))
                        .collect()
                }
                None => fields_of(entity).to_vec(),
            },
        };
        if fields.is_empty() {
            return lang.tr("export.conflict_unchanged").to_owned();
        }
        fields
            .iter()
            .map(|f| {
                let value = ctx
                    .value_of(entity, *f)
                    .unwrap_or_else(|| lang.tr("export.empty_value").to_owned());
                fill(
                    lang,
                    "export.labeled",
                    &[("label", ctx.label_in(entity, *f)), ("value", &value)],
                )
            })
            .collect::<Vec<_>>()
            .join(lang.tr("export.join_groups"))
    };
    ConflictText {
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
    };
    lang.tr(key)
}
