//! La lecture en direct dans le graphe, et l'entrée automatique là où une IA travaille.

use super::{Editor, actions::changes_project, title_or_untitled, updates::ai_working_text};
use crate::{
    action::Action,
    diff::path_to_root,
    replay::{self, ReplayEvent},
    session::{SyncStatus, worker::is_in_progress},
    sounds,
};
use archibald_canvas::Selection;
use archibald_core::{EntityId, NodeId, Project, StoryStep, StoryStepKind, SystemId};
use archibald_i18n::Lang;
use archibald_store::TransactionId;
use egui::Context;
use std::time::Duration;

/// Sans clic ni frappe depuis ce temps, en secondes, l'utilisateur peut être mené ailleurs.
const IDLE_DELAY: f64 = 3.0;

/// Étapes que l'on peut passer d'un coup sans que leurs effets se couvrent.
const MAX_STEPS_WITH_EFFECTS: usize = 12;

impl Editor {
    /// Avance la lecture des changements venus d'ailleurs.
    pub(super) fn advance_replay(&mut self, ctx: &Context, gesture: bool, lang: Lang) {
        let held = gesture || self.has_dialog();
        for event in self.replay.play_due_steps(self.now, held, self.graph) {
            match event {
                ReplayEvent::GraphChanged(graph) => self.show_replayed_graph(graph),
                ReplayEvent::StepPlayed(step) => self.present_replayed_step(&step),
                ReplayEvent::Finished { first_time: true } => {
                    self.sound.offer(sounds::replay_finished_sound());
                }
                ReplayEvent::Finished { first_time: false } => {}
                ReplayEvent::BarClosed => {
                    // La barre a tout dit, sauf que l'annulation est repartie de zéro.
                    if std::mem::take(&mut self.undo_history_lost) {
                        let summary = self.replay.diff().summary(lang);
                        let args = [("summary", &*summary)];
                        let text = lang.tr_with("notice.reloaded_history", &args);
                        self.notices.info(text);
                    }
                }
            }
        }
        // La scène a pu perdre le système ouvert.
        if self.current_project().system(self.graph).is_none() {
            let path = path_to_root(self.session.project(), self.graph);
            self.repair_graph_and_selection(&path);
        }
        if let Some(wait) = self.replay.seconds_until_next_event(self.now, held) {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }
    }

    /// On peut emmener l'utilisateur ailleurs : il n'a rien en cours ici.
    pub(super) fn is_user_idle(&self) -> bool {
        let here = self.session.transaction_id();
        // Sa propre transaction, il l'a choisie ; celle d'une IA où on l'a mené, non.
        (here.is_none() || here == self.auto_entered)
            && !self.has_dialog()
            && !self.drafts.has_unwritten_text()
            && !self.replay.is_playing()
            && !self.session.is_moving()
            && self.session.status() == SyncStatus::Saved
            && self.now - self.last_input_at >= IDLE_DELAY
    }

    /// Entre dans la transaction où une IA s'est mise à écrire, dès que l'utilisateur est libre.
    pub(super) fn enter_followed_transaction(&mut self, ctx: &Context, lang: Lang) {
        let Some(id) = self.followed_transaction else {
            return;
        };
        let transaction = self.session.transactions().iter().find(|t| t.id == id);
        let already_inside = self.session.transaction_id() == Some(id);
        let waits =
            transaction.filter(|t| self.follow_ai && !already_inside && is_in_progress(t.status));
        let Some(transaction) = waits else {
            self.followed_transaction = None;
            return;
        };
        if !self.is_user_idle() {
            let calm = self.last_input_at + IDLE_DELAY - self.now;
            if calm > 0.0 {
                ctx.request_repaint_after(Duration::from_secs_f64(calm));
            }
            return;
        }
        let name = title_or_untitled(&transaction.signature.message, lang).to_owned();
        self.notices.remove(&ai_working_text(&name, lang));
        self.followed_transaction = None;
        self.auto_entered = Some(id);
        self.enter_ai_transaction(id);
        if !self.replay_enabled {
            // Sans barre de lecture, dire pourquoi l'écran vient de changer.
            self.notices
                .info(lang.tr_with("live.following", &[("name", &name)]));
        }
    }

    pub(super) fn enter_ai_transaction(&mut self, id: TransactionId) {
        if self.replay_enabled {
            self.session.enter_and_replay(id);
        } else {
            self.session.move_to(Some(id));
        }
    }

    /// La vue suit la lecture dans ce graphe, sans les sons d'un geste.
    pub(super) fn show_replayed_graph(&mut self, graph: SystemId) {
        if self.graph != graph {
            self.graph = graph;
            self.canvas.selection = Selection::default();
        }
    }

    /// Fait entendre cette étape, et la garde sous les yeux.
    fn present_replayed_step(&mut self, step: &StoryStep) {
        let here = step.graph == self.graph;
        if let Some(sound) = sounds::replayed_step_sound(step) {
            let place = replay::position_of_step(step).filter(|_| here);
            let pan = place.map_or(0.0, |at| self.canvas.stereo_pan_of(step.graph, at));
            self.sound.offer(sound.with_pan(pan));
        }
        if !here || step.kind == StoryStepKind::Removed || !self.replay.is_following() {
            return;
        }
        let nodes = nodes_showing(self.current_project(), self.graph, step.subject);
        self.canvas.follow_nodes(self.graph, nodes);
    }

    /// Va au résultat à la demande de l'utilisateur : ce qui arrive d'un coup vient sous ses yeux.
    pub(super) fn skip_replay(&mut self) {
        let upcoming = self.replay.upcoming_steps_in(self.graph);
        let upcoming: Vec<EntityId> = upcoming.map(|step| step.subject).collect();
        self.show_actual_project();
        self.sound.offer(sounds::replay_finished_sound());
        let nodes: Vec<NodeId> = (upcoming.into_iter())
            .flat_map(|id| nodes_showing(self.current_project(), self.graph, id))
            .collect();
        if !nodes.is_empty() {
            self.canvas.follow_nodes(self.graph, nodes);
        }
    }

    /// Montre tout de suite le vrai projet. À appeler avant d'agir sur lui : la scène d'une
    /// lecture est en retard.
    pub(super) fn show_actual_project(&mut self) {
        if !self.replay.is_playing() {
            return;
        }
        let path = self.path_of_open_graph();
        let skipped = self.replay.skip_to_result(self.now);
        if skipped.is_some_and(|steps| steps > MAX_STEPS_WITH_EFFECTS) {
            self.canvas.skip_next_change_effects();
        }
        self.repair_graph_and_selection(&path);
    }

    /// Ce que devient la lecture en cours quand l'utilisateur demande ceci.
    pub(super) fn adapt_replay_to(&mut self, action: &Action) {
        let absent = |id: &EntityId| self.displayed_project().entity(*id).is_none();
        let late = match action {
            // Pas encore arrivé dans la scène : trouvé par un point à revoir, un avis…
            Action::Reveal(target) => absent(target),
            Action::Select(_, selection) => {
                (selection.nodes.iter()).any(|node| absent(&EntityId::from(*node)))
            }
            action => needs_actual_project(action),
        };
        if late {
            self.show_actual_project();
            return;
        }
        match action {
            Action::Reveal(_) | Action::Select(..) | Action::GoToTarget(_) => {
                self.replay.set_paused(true, self.now);
                self.replay.set_following(false);
            }
            Action::OpenGraph(_) | Action::Zoom(_) | Action::FitGraph => {
                self.replay.set_following(false);
            }
            _ => {}
        }
    }
}

/// Ce qui porte sur le vrai projet, et non sur ce que la lecture en montre encore.
fn needs_actual_project(action: &Action) -> bool {
    changes_project(action)
        || matches!(
            action,
            Action::Focus(_)
                | Action::SwitchVersion(_)
                | Action::EnterAiTransaction(_)
                | Action::Review(_)
                | Action::RevealIn(..)
                | Action::ShowHistory
                | Action::ShowExport
                | Action::ShowBoundary
                | Action::ShowModels
                | Action::ShowReferences(_)
                | Action::DiscardUnwritten
        )
}

/// Nœuds de ce graphe où se voit cette entité : elle-même, ou les deux bouts d'une dépendance.
fn nodes_showing(project: &Project, graph: SystemId, id: EntityId) -> Vec<NodeId> {
    match id {
        EntityId::System(id) => vec![NodeId::System(id)],
        EntityId::Class(id) => vec![NodeId::Class(id)],
        EntityId::Dependency(id) => {
            let ends = project.dependency(id).map(|d| [d.from, d.to]);
            let ends = ends.into_iter().flatten();
            ends.filter_map(|end| project.node_representing(graph, end))
                .map(NodeId::System)
                .collect()
        }
        _ => Vec::new(),
    }
}
