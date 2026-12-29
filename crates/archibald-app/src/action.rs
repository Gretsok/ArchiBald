//! Demandes émises par l'interface pendant une image, traitées ensuite d'un bloc : l'affichage ne
//! modifie donc jamais l'état qu'il est en train de lire.

use crate::{
    draft::FieldKey,
    settings::{Effects, Motion, OutsideChangesDisplay, ReplaySpeed, ThemeChoice, WheelAction},
};
use archibald_canvas::{NewNode, Selection};
use archibald_core::{Command, DependencyId, EntityId, NodeId, Position, SystemId};
use archibald_i18n::Lang;
use archibald_sound::Timbre;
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
    /// Relier une action, un attribut ou une méthode à cette dépendance.
    LinkToDependency(DependencyId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    // --- Projet ouvert ---
    Execute(Command),
    Undo,
    Redo,
    NewSystem,
    NewClass,
    /// Crée dans le graphe ouvert un nœud de ce genre ; un renvoi fait d'abord choisir sa cible.
    NewNode(NewNode),
    /// Fait choisir la cible d'un renvoi à créer dans le graphe ouvert, à cet endroit.
    NewReference(Position),
    OpenGraph(SystemId),
    /// Va à la cible de ce renvoi : son graphe, elle sélectionnée et cadrée.
    GoToTarget(SystemId),
    /// Montre les renvois qui visent ce système.
    ShowReferences(SystemId),
    /// La fenêtre « Entrées et sorties ».
    ShowBoundary,
    /// La fenêtre « Modèles de données ».
    ShowModels,
    /// Relit tout de suite le projet depuis la base.
    Refresh,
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
    FitGraph,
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
    SwitchVersion(Option<TransactionId>),
    Review(TransactionId),
    ApplyReview,
    DiscardTransaction(TransactionId),
    ShowHistory,
    MoreHistory(Option<i64>),
    /// Relit l'annulation de ce commit.
    Revert(Box<LoggedCommit>),
    /// Montre un élément là où il existe : dans cette transaction ou dans la version principale.
    RevealIn(Option<TransactionId>, EntityId),

    // --- Changements en direct ---
    /// Entre dans cette transaction et rejoue ce qui s'y est fait depuis son départ.
    EnterAiTransaction(TransactionId),
    /// Met la lecture en pause, ou la reprend.
    ToggleReplayPause,
    /// Va tout de suite au résultat.
    SkipReplay,
    /// La vue suit à nouveau ce qui arrive.
    FollowReplay,
    /// Montre ou cache la liste des changements.
    ToggleChangeList,
    SetOutsideChangesDisplay(OutsideChangesDisplay),
    SetFollowAi(bool),
    SetReplaySpeed(ReplaySpeed),

    // --- Application ---
    ShowShortcuts,
    /// Ouvre le dossier des journaux de l'application.
    ShowJournals,
    /// Montre le journal du lancement qui a planté.
    ShowCrashJournal,
    /// Le plantage du lancement précédent a été vu.
    CloseCrashNotice,
    SetTheme(ThemeChoice),
    SetLang(Option<Lang>),
    SetUiScale(u16),
    SetMotion(Motion),
    SetWheel(WheelAction),
    SetEffects(Effects),
    /// Volume des sons, en pour cent ; `None` les coupe.
    SetVolume(Option<u8>),
    /// Réponse à la question du premier projet ouvert.
    AnswerSoundQuestion {
        keep: bool,
    },
    SetTimbre(Timbre),
    /// Coupe le son, ou le remet comme il était.
    ToggleSound,
    CloseProject,
    AskNewProject,
    AskOpenProject,
    AskRemote(Option<Location>),
    Open(Location),
    Create(Location, String),
    ForgetRecent(usize),
    ChooseNewProjectPath(PathBuf),
    LeaveAnyway,
    CancelLeaving,

    // --- Versions de l'application ---
    /// Quitte le projet ouvert en lecture seule pour proposer de le mettre à jour.
    AskUpgrade(Location),
    /// Met à jour un projet d'une version plus ancienne ; avec copie, demande d'abord où la garder.
    Upgrade {
        location: Location,
        copy: bool,
    },
    OpenReadOnly(Location),
    /// Rouvre le projet par le lanceur, qui choisira une version capable de l'ouvrir.
    ReopenWithLauncher,
    /// Réponse à la proposition de figer le projet : sur cette version, ou pas du tout.
    AnswerPin(Option<archibald_store::PinnedVersion>),
    /// La fenêtre des versions installées et publiées.
    ShowVersions,
    FetchVersions,
    InstallVersion(archibald_versions::Version),
    UninstallVersion(archibald_versions::Version),
    /// `None` : la plus récente installée.
    SetDefaultVersion(Option<archibald_versions::Version>),
    SetCheckUpdates(bool),
    /// « Plus tard » : la version proposée n'est plus annoncée jusqu'à la prochaine recherche.
    DismissUpdate,
}
