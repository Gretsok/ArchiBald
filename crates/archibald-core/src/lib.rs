//! Cœur d'ArchiBald : modèle de données, commandes annulables et diagnostics.
//!
//! Ce crate ne connaît ni l'interface ni la base de données. Toute modification passe par
//! [`Workspace::execute`], qui renvoie un [`ChangeSet`] : l'unité commune à l'annulation, à la
//! persistance et à la synchronisation.

mod change;
mod command;
mod diagnostics;
mod fragment;
mod id;
mod implementations;
mod index;
mod merge;
mod model;
mod project;
mod shared;
mod story;
mod text;
mod transaction;
mod uses;
mod workspace;

pub use change::{Change, ChangeSet};
pub use command::{Command, CommandError};
pub use diagnostics::{Diagnostic, DiagnosticKind, Severity, diagnose};
pub use fragment::{Fragment, PasteOutcome, move_nodes_command};
pub use id::*;
pub use merge::{Conflict, ConflictKind, Field, Resolution, Resolutions, merge};
pub use model::*;
pub use project::{MAX_DEPTH, Project};
pub use story::{StoryStep, StoryStepKind, steps_between};
pub use text::fold_case_and_accents;
pub use uses::Use;
pub use workspace::Workspace;
