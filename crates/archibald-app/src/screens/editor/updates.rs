//! Ce qui vient de la base : projet remplacé, réponses aux demandes, avis à donner.

use super::{Editor, displayed_project, title_or_untitled};
use crate::{
    action::Action,
    app::repaint_waker,
    diff::{ProjectDiff, nearest_surviving_graph, node_containing},
    history::HistoryDialog,
    replay::{BatchOutcome, ChangeOrigin},
    review::ReviewSubject,
    session::{
        Reloaded, SessionEvent,
        backend::FailureKind,
        worker::{InterfaceWaker, RequestKind},
    },
};
use archibald_canvas::Selection;
use archibald_core::SystemId;
use archibald_i18n::Lang;
use archibald_sound::{Cue, Sound};
use archibald_store::TransactionStatus;
use egui::Context;

impl Editor {
    /// Réponses de la base. Le projet n'est jamais remplacé pendant une saisie ou un geste.
    pub fn receive_updates(&mut self, ctx: &Context, lang: Lang) {
        let gesture;
        (gesture, self.now) = ctx.input(|i| (i.pointer.any_down(), i.time));
        if gesture || ctx.input(|i| i.events.iter().any(is_press_or_typing)) {
            self.last_input_at = self.now;
        }
        if self.drafts.has_unwritten_text() {
            self.show_actual_project();
        }
        let path = self.path_of_open_graph();
        let may_reload = !self.drafts.has_unwritten_text() && !gesture;
        let had_undo = self.session.can_undo();
        if let Some(reloaded) = self.session.poll(may_reload) {
            self.undo_history_lost =
                !reloaded.place_changed && (self.undo_history_lost || had_undo);
            self.show_reloaded_project(reloaded);
            self.repair_graph_and_selection(&path);
        }
        if self.session.take_removed_reappeared() && !self.replay.is_playing() {
            // Ce que la transaction a supprimé revient pour mémoire : personne ne l'a créé.
            self.canvas.skip_next_change_effects();
        }
        if let Some(target) = self.reveal_after_move
            && !self.session.is_moving()
        {
            // Un élément supprimé n'est connu qu'une fois la transaction comparée à son origine.
            let exists = self.session.project().entity(target).is_some();
            if exists || self.session.has_current_findings() {
                self.reveal_after_move = None;
                self.reveal(target, lang);
            }
        }
        let wake = repaint_waker(ctx);
        for event in self.session.take_events() {
            self.handle_session_event(event, lang, &wake);
        }
        self.advance_replay(ctx, gesture, lang);
        self.enter_followed_transaction(ctx, lang);
        self.announce_submitted_transactions(lang);
        let (session, review) = (&self.session, &mut self.review);
        if let Some(dialog) = review {
            let main = session.revision().number;
            let outdated =
                dialog.request_reading_if_outdated(|r| r.is_outdated(main, session.transactions()));
            // Préparée dans une autre langue : la relire plutôt que la montrer.
            if dialog.take_prepared_review(lang) || outdated {
                self.session.ask_review(dialog.subject().transaction());
            }
        }
        if let Some(history) = &mut self.history
            && history.take_described(lang, &wake)
        {
            *history = HistoryDialog::new();
            self.session.ask_history(None);
        }
        self.refresh_class_labels(lang);
    }

    /// Un autre projet vient de prendre la place de celui qu'on voyait.
    fn show_reloaded_project(&mut self, reloaded: Reloaded) {
        let can_be_replayed = !reloaded.place_changed || reloaded.from_base;
        if reloaded.place_changed {
            self.replay.clear();
        }
        if can_be_replayed && self.replay_enabled && !self.is_editing_in_dialog() {
            let open = self.session.transaction();
            let origin = ChangeOrigin {
                by_ai: open.is_some_and(|t| t.has_ai_commits),
                in_transaction: open.is_some(),
            };
            let until = self.session.epoch();
            self.replay
                .hold_replaced_project(reloaded.replaced, origin, reloaded.epoch, until);
            return;
        }
        self.show_actual_project();
        // Sans différence, l'ordre resterait en attente et priverait d'effet le prochain geste.
        if reloaded.place_changed && reloaded.replaced.workspace.project() != self.session.project()
        {
            self.canvas.skip_next_change_effects();
        }
    }

    fn handle_session_event(&mut self, event: SessionEvent, lang: Lang, wake: &InterfaceWaker) {
        match event {
            SessionEvent::PinOffered(pin) => self.pin_offer = Some(pin),
            SessionEvent::ChangedElsewhere(batch) => {
                let from_base = batch.from_base;
                let playing = self.replay.is_playing();
                let path = self.path_of_open_graph();
                match self.replay.enqueue(*batch, self.now) {
                    // Regarder une transaction trop longue y fait seulement entrer.
                    BatchOutcome::Unannounced(diff) if !from_base => {
                        self.announce_outside_changes(&diff, lang)
                    }
                    BatchOutcome::Unannounced(_) | BatchOutcome::Shown => {}
                }
                if playing && (from_base || !self.replay.is_playing()) {
                    // Un autre projet, et non un geste de plus.
                    self.canvas.skip_next_change_effects();
                }
                self.repair_graph_and_selection(&path);
            }
            SessionEvent::AiWorking(transaction) => {
                if self.follow_ai {
                    self.followed_transaction = Some(transaction.id);
                    if self.is_user_idle() {
                        return;
                    }
                }
                if transaction.status != TransactionStatus::Open {
                    // Déjà annoncée comme prête à relire.
                    return;
                }
                let text = ai_working_text(&transaction.signature.message, lang);
                let label = if self.replay_enabled {
                    "live.watch"
                } else {
                    "live.open"
                };
                let action = Action::EnterAiTransaction(transaction.id);
                self.notices.with_action(text, lang.tr(label), action);
            }
            SessionEvent::ReviewReady(data) => {
                if let Some(dialog) = &mut self.review {
                    dialog.prepare_review(*data, lang, wake.clone());
                }
            }
            SessionEvent::HistoryRead(page) => {
                if let Some(history) = &mut self.history {
                    history.describe_received_page(*page, lang, wake.clone());
                }
            }
            SessionEvent::MergeApplied => {
                let reverted = self
                    .review
                    .take()
                    .is_some_and(|dialog| matches!(dialog.subject(), ReviewSubject::Revert(_)));
                self.history = None;
                if reverted {
                    self.sound.offer(Sound::new(Cue::Undo));
                    self.notices.info(lang.tr("notice.reverted"));
                } else {
                    self.sound.offer(Sound::new(Cue::Done));
                    self.notices.success(lang.tr("notice.applied"));
                }
            }
            SessionEvent::TransactionDiscarded => {
                self.review = None;
                self.notices.info(lang.tr("notice.discarded"));
            }
            SessionEvent::TransactionsSubmitted(transactions) => {
                self.submissions_to_announce
                    .extend(transactions.iter().map(|t| t.id));
            }
            SessionEvent::TransactionClosed(status) => {
                let key = if status == TransactionStatus::Applied {
                    "notice.applied_elsewhere"
                } else {
                    "notice.discarded_elsewhere"
                };
                self.review = None;
                self.notices.important(lang.tr(key));
            }
            SessionEvent::AlreadyUpToDate => self.notices.info(lang.tr("refresh.up_to_date")),
            SessionEvent::RefreshFailed(failure) => {
                self.notices.error(lang.tr(failure.message_key()))
            }
            SessionEvent::ContinuedInNewTransaction => {
                self.notices.important(lang.tr("notice.continued"))
            }
            SessionEvent::ChangeDropped => self.notices.error(lang.tr("notice.dropped")),
            SessionEvent::RequestRefused(request, failure) => {
                if request == RequestKind::Move {
                    self.reveal_after_move = None;
                }
                if request == RequestKind::History {
                    // Sans page à montrer, la fenêtre attendrait sans fin.
                    self.history.take_if(|history| !history.stop_reading());
                }
                let outdated = failure.kind == FailureKind::Stale;
                if let Some(dialog) = &mut self.review
                    && outdated
                {
                    // Quelqu'un a écrit entre la relecture et la décision : relire à nouveau.
                    if dialog.request_reading_if_outdated(|_| true) {
                        self.session.ask_review(dialog.subject().transaction());
                    }
                    return;
                }
                if failure.kind == FailureKind::TransactionClosed || request == RequestKind::Review
                {
                    self.review = None;
                }
                self.notices.error(lang.tr(failure.message_key()));
            }
        }
    }

    fn announce_outside_changes(&mut self, diff: &ProjectDiff, lang: Lang) {
        let project = self.session.project();
        let summary = diff.summary(lang);
        // L'annulation repart de zéro : dire où retrouver ce qui précède.
        let key = if std::mem::take(&mut self.undo_history_lost) {
            "notice.reloaded_history"
        } else {
            "notice.reloaded"
        };
        let text = lang.tr_with(key, &[("summary", &summary)]);
        match diff.touched_nodes(project, self.graph) {
            Some(touched) => {
                let selection = Selection {
                    nodes: touched.nodes,
                    dependency: None,
                };
                let action = Action::Select(touched.graph, selection);
                self.notices
                    .with_action(text, lang.tr("notice.show"), action);
            }
            None => self.notices.info(text),
        }
    }

    /// Annonce ce qui est prêt à relire, mais pas par-dessus une lecture : l'avis cacherait ce qui
    /// arrive.
    fn announce_submitted_transactions(&mut self, lang: Lang) {
        let leaving = self.session.is_moving()
            || (self.followed_transaction.is_some() && self.is_user_idle());
        if leaving || self.replay.is_playing() || self.replay.shows_bar() {
            return;
        }
        for id in std::mem::take(&mut self.submissions_to_announce) {
            let known = self.session.transactions().iter();
            let mut submitted = known.filter(|t| t.status == TransactionStatus::Submitted);
            let Some(transaction) = submitted.find(|t| t.id == id) else {
                continue;
            };
            let title = title_or_untitled(&transaction.signature.message, lang);
            self.notices.remove(&ai_working_text(title, lang));
            let text = lang.tr_with("notice.submitted", &[("name", title)]);
            let label = lang.tr("notice.review");
            self.notices.with_action(text, label, Action::Review(id));
        }
    }

    pub(super) fn refresh_class_labels(&mut self, lang: Lang) {
        let key = (self.session.epoch(), lang);
        self.labels.refresh(self.session.project(), key);
    }

    /// Après une modification : remonte si le système ouvert a disparu, et retire de la sélection
    /// ce qui n'existe plus ou n'est plus dans ce graphe.
    pub(super) fn repair_graph_and_selection(&mut self, path: &[SystemId]) {
        let graph = nearest_surviving_graph(path, self.current_project());
        let project = displayed_project(&self.replay, &self.session);
        if graph != self.graph {
            self.graph = graph;
            self.canvas.selection = Selection::default();
        }
        let selection = &mut self.canvas.selection;
        selection
            .nodes
            .retain(|n| node_containing(project, (*n).into()) == Some((graph, *n)));
        selection
            .dependency
            .take_if(|d| project.dependency(*d).is_none());
    }
}

pub(super) fn ai_working_text(title: &str, lang: Lang) -> String {
    let name = title_or_untitled(title, lang);
    lang.tr_with("live.working", &[("name", name)])
}

/// L'utilisateur fait quelque chose, et ne bouge pas seulement la souris.
fn is_press_or_typing(event: &egui::Event) -> bool {
    use egui::Event;
    matches!(
        event,
        Event::Key { .. } | Event::Text(_) | Event::PointerButton { .. } | Event::Paste(_)
    )
}
