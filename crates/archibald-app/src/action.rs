//! Demandes émises par l'interface pendant une image, traitées ensuite d'un bloc : l'affichage ne
//! modifie donc jamais l'état qu'il est en train de lire.

use crate::{
    draft::FieldKey,
    settings::{Motion, ThemeChoice},
};
use archibald_canvas::Selection;
use archibald_core::{Command, EntityId, NodeId, SystemId};
use archibald_i18n::Lang;
use archibald_store::{Location, LoggedCommit, TransactionId};
use std::path::PathBuf;

/// Ce que l'élément choisi dans la palette va servir à faire.
#[derive(Clone, Debug, PartialEq)]
pub enum PickerPurpose {
    /// Aller à l'élément.
    Search,
    AddDependency {
        from: SystemId,
    },
    Move {
        nodes: Vec<NodeId>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    // --- Projet ouvert ---
    Execute(Command),
    Undo,
    Redo,
    NewSystem,
    NewClass,
    OpenGraph(SystemId),
    /// Montre l'élément dans son graphe et le sélectionne.
    Reveal(EntityId),
    /// Ouvre ce graphe avec cette sélection.
    Select(SystemId, Selection),
    /// Dit pourquoi un élément montré pour mémoire ne s'ouvre ni ne se modifie.
    ExplainRemoved,
    /// Donne le focus à un champ de l'inspecteur.
    Focus(FieldKey),
    Pick(PickerPurpose),
    Zoom(f32),
    Fit,
    ToggleInspector,
    ShowExport,
    ShowAiLink,
    RetryWrites,
    AskDiscardUnwritten,
    DiscardUnwritten,
    Copy(String),
    SaveText {
        file_name: String,
        text: String,
    },

    // --- Versions ---
    AskNewTransaction,
    BeginTransaction(String),
    /// Travaille dans cette transaction, ou dans la version principale.
    GoTo(Option<TransactionId>),
    Review(TransactionId),
    ApplyReview,
    DiscardTransaction(TransactionId),
    ShowHistory,
    MoreHistory(Option<i64>),
    /// Relit l'annulation de ce commit.
    Revert(Box<LoggedCommit>),
    /// Montre un élément là où il existe : dans cette transaction ou dans la version principale.
    RevealIn(Option<TransactionId>, EntityId),

    // --- Application ---
    ShowShortcuts,
    SetTheme(ThemeChoice),
    SetLang(Option<Lang>),
    SetUiScale(u16),
    SetMotion(Motion),
    CloseProject,
    AskNewProject,
    AskOpenProject,
    AskRemote(Option<Location>),
    Open(Location),
    Create(Location, String),
    ForgetRecent(usize),
    ChooseNewProjectPath(PathBuf),
    LeaveAnyway,
    Stay,
}
