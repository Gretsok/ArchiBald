//! Écran d'un projet ouvert : barre, graphe, inspecteur, cartouche.

mod actions;
mod banners;
mod dialogs;
mod layout;
mod navigation;
mod replayed_changes;
mod updates;

use crate::{
    ai_dialog::AiDialog,
    boundary::BoundaryDialog,
    diff::path_to_root,
    draft::{Drafts, FieldKey},
    export_dialog::ExportDialog,
    history::HistoryDialog,
    models::ModelsDialog,
    notices::Notices,
    picker::Picker,
    reference_target::ReferenceTargetDialog,
    references_dialog::ReferencesDialog,
    replay::Replay,
    replay_bar::ChangeListVisibility,
    review_dialog::ReviewDialog,
    session::Session,
    settings::Settings,
    sounds::FrameSound,
    types::ClassLabels,
};
use archibald_canvas::{CanvasState, WheelMode};
use archibald_core::{DependencyId, EntityId, Project, SystemId, Use};
use archibald_i18n::Lang;
use archibald_sound::{Cue, Sound};
use archibald_store::TransactionId;
use egui::Rect;
use std::{collections::HashSet, path::Path};

/// Ce que l'application prête à l'éditeur pour une image.
pub struct EditorEnv<'a> {
    pub lang: Lang,
    pub now_ms: i64,
    pub settings: &'a Settings,
    pub ai_server: Option<&'a Path>,
    /// Un lanceur peut rouvrir le projet dans une autre version.
    pub can_reopen: bool,
}

/// Noms des classes d'un projet, refaits seulement quand sa version ou la langue change. Calculés
/// sur place : la saisie d'un type doit reconnaître une classe créée à l'instant.
struct CachedLabels {
    /// Version du projet, et langue.
    key: (u64, Lang),
    labels: ClassLabels,
}

impl CachedLabels {
    fn new(project: &Project, key: (u64, Lang)) -> Self {
        Self {
            key,
            labels: ClassLabels::new(project, key.1),
        }
    }

    fn refresh(&mut self, project: &Project, key: (u64, Lang)) {
        if self.key != key {
            *self = Self::new(project, key);
        }
    }
}

/// Usages derrière la dépendance que montre l'inspecteur : les chercher parcourt ses deux bouts,
/// trop pour chaque image sur un grand projet.
struct CachedUses {
    key: UsesKey,
    uses: Vec<Use>,
}

/// Version du projet, vrai s'il s'agit de la lecture en cours, et dépendance.
type UsesKey = (u64, bool, DependencyId);

impl CachedUses {
    fn new(project: &Project, key: UsesKey) -> Self {
        let dependency = project.dependency(key.2);
        Self {
            key,
            uses: dependency.map_or_else(Vec::new, |d| project.uses_behind(d)),
        }
    }
}

pub struct Editor {
    pub session: Session,
    pub canvas: CanvasState,
    pub graph: SystemId,
    pub inspector_width: f32,
    inspector_open: bool,
    drafts: Drafts,
    focus: Option<FieldKey>,
    expanded: HashSet<EntityId>,
    labels: CachedLabels,
    notices: Notices,
    picker: Option<Picker>,
    export: Option<ExportDialog>,
    ai: Option<AiDialog>,
    confirm_discard: bool,
    /// Proposition de figer le projet sur cette version, en attente de réponse.
    pin_offer: Option<archibald_store::PinnedVersion>,
    history: Option<HistoryDialog>,
    review: Option<ReviewDialog>,
    boundary: Option<BoundaryDialog>,
    models: Option<ModelsDialog>,
    references: Option<ReferencesDialog>,
    /// Choix de la cible d'un nouveau renvoi.
    reference_target: Option<ReferenceTargetDialog>,
    /// L'inspecteur sait où se trouve le projet (chemins locaux).
    local_paths_configured: bool,
    /// Titre en cours de saisie d'une nouvelle transaction.
    new_transaction: Option<String>,
    /// La dernière version venue d'ailleurs a vidé l'annulation.
    undo_history_lost: bool,
    /// Élément à montrer une fois la version demandée affichée.
    reveal_after_move: Option<EntityId>,
    /// Animations du graphe, d'après les réglages.
    motion: bool,
    /// Petits effets autour des gestes, d'après les réglages.
    effects: archibald_canvas::EffectsIntensity,
    /// Ce que fait la molette, d'après les réglages.
    wheel: WheelMode,
    sound: FrameSound,
    /// Ce qui est venu d'ailleurs, rejoué dans le graphe. Le vrai projet est toujours celui de
    /// `session`.
    replay: Replay,
    /// Les changements venus d'ailleurs se rejouent, d'après les réglages.
    replay_enabled: bool,
    /// Entrer tout seul là où une IA se met à écrire, d'après les réglages.
    follow_ai: bool,
    /// Transaction d'une IA à rejoindre dès que l'utilisateur sera libre.
    followed_transaction: Option<TransactionId>,
    /// Prêtes à relire, et pas encore annoncées.
    submissions_to_announce: Vec<TransactionId>,
    /// Transaction où l'on a été mené sans le demander, tant qu'on n'y a rien modifié.
    auto_entered: Option<TransactionId>,
    /// Dernier clic ou dernière frappe, en secondes.
    last_input_at: f64,
    change_list: ChangeListVisibility,
    /// Noms de classes de la scène rejouée, tant qu'il y en a une.
    scene_labels: Option<CachedLabels>,
    uses: Option<CachedUses>,
    /// Place du graphe à la dernière image.
    canvas_rect: Rect,
    /// Heure de l'image en cours, en secondes.
    now: f64,
}

/// Le projet que montre le graphe : la lecture en cours, sinon le vrai, avec ce que la transaction
/// ouverte a supprimé.
fn displayed_project<'a>(replay: &'a Replay, session: &'a Session) -> &'a Project {
    replay
        .scene()
        .unwrap_or_else(|| session.project_with_removed())
}

/// Le même, sans ce qui n'est montré que pour mémoire.
fn current_project<'a>(replay: &'a Replay, session: &'a Session) -> &'a Project {
    replay.scene().unwrap_or_else(|| session.project())
}

impl Editor {
    pub fn new(session: Session, lang: Lang, inspector_width: f32) -> Self {
        let graph = session.project().root();
        let mut canvas = CanvasState::default();
        canvas.fit_graph_to_view(graph);
        Self {
            labels: CachedLabels::new(session.project(), (session.epoch(), lang)),
            session,
            canvas,
            graph,
            inspector_width,
            inspector_open: true,
            drafts: Drafts::default(),
            focus: None,
            expanded: HashSet::new(),
            notices: Notices::default(),
            picker: None,
            export: None,
            ai: None,
            confirm_discard: false,
            pin_offer: None,
            history: None,
            review: None,
            boundary: None,
            models: None,
            references: None,
            reference_target: None,
            local_paths_configured: false,
            new_transaction: None,
            reveal_after_move: None,
            undo_history_lost: false,
            motion: true,
            effects: archibald_canvas::EffectsIntensity::default(),
            wheel: WheelMode::Auto,
            sound: FrameSound::default(),
            replay: Replay::default(),
            replay_enabled: false,
            follow_ai: false,
            followed_transaction: None,
            submissions_to_announce: Vec::new(),
            auto_entered: None,
            last_input_at: f64::NEG_INFINITY,
            change_list: ChangeListVisibility::default(),
            scene_labels: None,
            uses: None,
            canvas_rect: Rect::ZERO,
            now: 0.0,
        }
    }

    /// Le projet que montre le graphe.
    pub fn displayed_project(&self) -> &Project {
        displayed_project(&self.replay, &self.session)
    }

    /// Le même, sans ce qui n'est montré que pour mémoire.
    fn current_project(&self) -> &Project {
        current_project(&self.replay, &self.session)
    }

    /// Du graphe ouvert à la racine : de quoi savoir où remonter s'il disparaît.
    fn path_of_open_graph(&self) -> Vec<SystemId> {
        path_to_root(self.current_project(), self.graph)
    }

    /// Montré pour mémoire : la transaction ouverte l'a supprimé.
    fn is_removed(&self, id: EntityId) -> bool {
        if self.replay.is_playing() {
            self.replay.is_removed(id)
        } else {
            self.session.is_removed(id)
        }
    }

    pub fn replay(&self) -> &Replay {
        &self.replay
    }

    /// Une saisie n'est pas encore dans le projet.
    pub fn is_typing(&self) -> bool {
        self.drafts.has_unwritten_text()
    }

    pub fn notices(&mut self) -> &mut Notices {
        &mut self.notices
    }

    /// Le son de l'image qui se termine, à l'instant `now` (en secondes).
    /// `touched` : le petit son du bouton ou du champ qu'on vient de toucher.
    pub fn take_sound(&mut self, touched: Option<Cue>, now: f64) -> Option<Sound> {
        if let Some(cue) = touched {
            self.sound.offer(Sound::new(cue));
        }
        if self.notices.take_refusal() {
            self.sound.offer(Sound::new(Cue::Refuse));
        }
        self.sound.take(now)
    }
}

pub fn title_or_untitled(title: &str, lang: Lang) -> &str {
    match title.trim() {
        "" => lang.tr("version.untitled"),
        title => title,
    }
}
