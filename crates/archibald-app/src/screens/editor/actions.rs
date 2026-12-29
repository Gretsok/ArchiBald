//! Traitement des demandes émises par l'affichage.

use super::{Editor, displayed_project};
use crate::{
    action::{Action, PickerPurpose},
    ai_dialog::AiDialog,
    boundary::BoundaryDialog,
    draft,
    export_dialog::ExportDialog,
    history::HistoryDialog,
    models::ModelsDialog,
    picker::Picker,
    reference_target::ReferenceTargetDialog,
    references_dialog::ReferencesDialog,
    review::ReviewSubject,
    review_dialog::ReviewDialog,
    session::{Session, analysis::Findings},
    sounds,
    text_field::validate_unfocused_draft,
};
use archibald_canvas::{CanvasInput, NewNode, theme::Palette};
use archibald_core::{
    ChangeSet, ClassKind, Command, CommandError, Entity, EntityId, Position, System, SystemId,
    SystemKind,
};
use archibald_export::display_name;
use archibald_i18n::Lang;
use archibald_sound::{Cue, Sound};
use archibald_store::TransactionId;
use egui::Context;
use std::time::Duration;

/// Attente des écritures en cours avant de changer de version.
const MAX_WRITE_WAIT: Duration = Duration::from_secs(3);

impl Editor {
    /// Valide les saisies dont le champ n'a plus le focus.
    pub fn write_unfocused_drafts(&mut self, ctx: &Context, lang: Lang) {
        validate_unfocused_draft(ctx, &mut self.drafts);
        self.write_validated_drafts(lang);
    }

    /// Écrit toutes les saisies, même celle du champ actif.
    pub fn write_drafts(&mut self, lang: Lang) {
        self.drafts.validate();
        self.write_validated_drafts(lang);
    }

    fn write_validated_drafts(&mut self, lang: Lang) {
        for draft in self.drafts.take_validated() {
            self.show_actual_project();
            self.refresh_class_labels(lang);
            let project = self.session.project();
            if let Some(command) = draft::command_for_draft(project, &self.labels.labels, &draft) {
                self.execute_command(command, lang);
            }
        }
    }

    /// Traite la demande, ou la rend si elle concerne l'application entière.
    pub fn perform(&mut self, action: Action, lang: Lang) -> Option<Action> {
        if self.session.read_only().is_some() && changes_project(&action) {
            self.notices.refuse(lang.tr("notice.read_only"));
            return None;
        }
        if let Action::Execute(command) = action {
            // Elle a été calculée sur le projet affiché, sans la saisie en cours : la faire passer
            // après remettrait l'ancien texte.
            if self
                .replay
                .is_command_outdated(&command, self.session.project())
            {
                self.show_actual_project();
                self.notices.refuse(lang.tr("live.outdated"));
            } else if !self.session.is_moving() {
                self.execute_command(command, lang);
            }
            self.write_drafts(lang);
            return None;
        }
        // Une autre action suppose que ce qui vient d'être tapé est déjà pris en compte.
        self.write_drafts(lang);
        if self.replay.is_playing() {
            self.adapt_replay_to(&action);
        }
        match action {
            // Le projet affiché va être remplacé : ce changement irait dans la version quittée.
            Action::Undo
            | Action::Redo
            | Action::NewSystem
            | Action::NewClass
            | Action::NewNode(_)
            | Action::NewReference(_)
            | Action::Refresh
                if self.session.is_moving() => {}
            Action::ExplainRemoved => self.notices.refuse(lang.tr("notice.removed_element")),
            Action::Undo | Action::Redo => {
                let path = self.path_of_open_graph();
                let (done, cue) = if action == Action::Undo {
                    (self.session.undo(), Cue::Undo)
                } else {
                    (self.session.redo(), Cue::Redo)
                };
                self.sound
                    .offer(Sound::new(if done { cue } else { Cue::Refuse }));
                self.repair_graph_and_selection(&path);
            }
            Action::NewSystem => self.create_node(None, lang),
            Action::NewClass => self.create_node(Some(NewNode::Class(ClassKind::Class)), lang),
            Action::NewNode(new) => self.create_node(Some(new), lang),
            Action::NewReference(at) => {
                let project = self.session.project_with_removed();
                let dialog = ReferenceTargetDialog::new(project, self.graph, at, lang);
                self.reference_target = Some(dialog);
            }
            Action::GoToTarget(reference) => self.go_to_target(reference, lang),
            Action::ShowReferences(target) => {
                let project = self.session.project_with_removed();
                self.references = Some(ReferencesDialog::new(project, target, lang));
            }
            Action::ShowBoundary => {
                let project = self.session.project_with_removed();
                self.boundary = Some(BoundaryDialog::new(project, lang));
            }
            Action::ShowModels => {
                let project = self.session.project();
                self.models = Some(ModelsDialog::new(project, lang));
            }
            Action::Refresh => self.session.refresh(),
            Action::OpenGraph(id) => self.open_graph(id),
            Action::Reveal(target) => self.reveal(target, lang),
            Action::Select(graph, selection) => {
                self.open_graph(graph);
                if let Some(node) = selection.nodes.first() {
                    self.canvas.reveal_node(graph, *node);
                }
                self.canvas.selection = selection;
                self.repair_graph_and_selection(&[graph]);
            }
            Action::Focus(key) => {
                self.inspector_open = true;
                self.focus = Some(key);
            }
            Action::Pick(purpose) => {
                self.picker = Some(Picker::new(purpose, self.current_project(), lang));
            }
            Action::Zoom(zoom) => self.canvas.set_zoom(self.graph, zoom),
            Action::FitGraph => self.canvas.fit_graph_to_view(self.graph),
            Action::ToggleInspector => self.inspector_open = !self.inspector_open,
            Action::ShowExport => self.export = Some(ExportDialog::new(self.graph)),
            Action::ShowAiLink => self.ai = Some(AiDialog::default()),
            Action::RetryWrites => self.session.retry_writes(),
            Action::AskDiscardUnwritten => self.confirm_discard = true,
            Action::AnswerPin(pin) => {
                self.session.answer_pin(pin);
                if let Some(pin) = pin {
                    let text = lang.tr_with("pin.done", &[("version", &pin.to_string())]);
                    self.notices.info(text);
                }
            }
            Action::DiscardUnwritten => self.session.discard_unwritten(),
            Action::AskNewTransaction => self.new_transaction = Some(String::new()),
            Action::BeginTransaction(title) => {
                if self.ensure_written_before_moving(lang) {
                    self.session.begin_transaction(title);
                }
            }
            Action::SwitchVersion(place) => self.switch_place(place, lang),
            Action::EnterAiTransaction(id) => {
                let here = self.session.transaction_id();
                if here != Some(id) && self.ensure_written_before_moving(lang) {
                    self.enter_ai_transaction(id);
                }
            }
            Action::ToggleReplayPause => {
                let paused = !self.replay.is_paused();
                self.replay.set_paused(paused, self.now);
            }
            Action::SkipReplay => {
                if self.replay.is_playing() {
                    self.skip_replay();
                }
            }
            Action::FollowReplay => {
                self.replay.set_following(true);
                if let Some(graph) = self.replay.next_step_graph() {
                    self.show_replayed_graph(graph);
                }
            }
            Action::ToggleChangeList => self.change_list.toggle(&self.replay, self.canvas_rect),
            Action::Review(id) => {
                if self.ensure_written_before_moving(lang) {
                    self.start_review(ReviewSubject::Transaction(id));
                }
            }
            Action::Revert(commit) => {
                if self.ensure_written_before_moving(lang) {
                    self.start_review(ReviewSubject::Revert(commit));
                }
            }
            Action::ApplyReview => self.apply_review(lang),
            Action::DiscardTransaction(id) => {
                if self.ensure_written_before_moving(lang) {
                    self.session.discard_transaction(id);
                }
            }
            Action::ShowHistory => {
                if self.ensure_written_before_moving(lang) {
                    self.history = Some(HistoryDialog::new());
                    self.session.ask_history(None);
                }
            }
            Action::MoreHistory(before) => self.session.ask_history(before),
            Action::RevealIn(place, target) => {
                self.review = None;
                self.history = None;
                if self.session.transaction_id() == place {
                    self.reveal(target, lang);
                } else {
                    self.reveal_after_move = Some(target);
                    self.switch_place(place, lang);
                }
            }
            other => return Some(other),
        }
        self.refresh_class_labels(lang);
        None
    }

    /// Changer de version suppose que celle-ci est écrite : sinon, le dire et rester.
    fn ensure_written_before_moving(&mut self, lang: Lang) -> bool {
        if self.session.is_moving() {
            return false;
        }
        let ready = self.session.wait_until_written(MAX_WRITE_WAIT);
        if !ready {
            self.notices.error(lang.tr("notice.unsaved_first"));
        }
        ready
    }

    fn switch_place(&mut self, place: Option<TransactionId>, lang: Lang) {
        let here = self.session.transaction_id();
        if here != place && self.ensure_written_before_moving(lang) {
            self.session.move_to(place);
        }
    }

    fn start_review(&mut self, subject: ReviewSubject) {
        self.session.ask_review(subject.transaction());
        self.review = Some(ReviewDialog::new(subject));
    }

    fn apply_review(&mut self, lang: Lang) {
        let Some(dialog) = &self.review else {
            return;
        };
        let message = match dialog.subject() {
            // Vide : le titre de la transaction.
            ReviewSubject::Transaction(_) => String::new(),
            ReviewSubject::Revert(commit) if commit.signature.message.is_empty() => {
                lang.tr("history.reverted").to_owned()
            }
            ReviewSubject::Revert(commit) => {
                let name = commit.signature.message.as_str();
                lang.tr_with("history.reverted_named", &[("name", name)])
            }
        };
        if let Some(application) = dialog.review().and_then(|r| r.merge_to_apply(message))
            && self.ensure_written_before_moving(lang)
        {
            self.session.apply_merge(application);
        }
    }

    fn execute_command(&mut self, command: Command, lang: Lang) {
        self.show_actual_project();
        if self.session.read_only().is_some() {
            self.notices.refuse(lang.tr("notice.read_only"));
            return;
        }
        let Some(command) = without_removed_targets(&self.session, command) else {
            self.notices.refuse(lang.tr("notice.removed_element"));
            return;
        };
        let path = self.path_of_open_graph();
        let explicit = creates_dependency(&command);
        match self.session.execute(command) {
            Ok(changes) => {
                self.auto_entered = None;
                self.repair_graph_and_selection(&path);
                if let Some(cue) = sounds::cue_for_changes(&changes) {
                    let place = sounds::position_of_changes(&changes, self.graph);
                    let pan = place.map_or(0.0, |at| self.canvas.stereo_pan_of(self.graph, at));
                    let family = sounds::family_of_changes(&changes);
                    self.sound.offer(Sound::new(cue).with_pan(pan).on(family));
                } else if sounds::is_edit(&changes) {
                    self.sound.offer(Sound::new(Cue::Confirm));
                }
                if !explicit {
                    self.announce_dependencies(&changes, lang);
                }
                // Un champ neuf reste à régler : le montrer déplié.
                let new_fields = created_entities(&changes)
                    .map(Entity::id)
                    .filter(|id| matches!(id, EntityId::MetadataField(_)));
                self.expanded.extend(new_fields);
            }
            Err(CommandError::NotFound(id)) if self.session.is_removed(id) => {
                self.notices.refuse(lang.tr("notice.removed_element"));
            }
            Err(error) => self.notices.error(lang.tr(command_error_key(&error))),
        }
        self.refresh_class_labels(lang);
    }

    fn announce_dependencies(&mut self, changes: &ChangeSet, lang: Lang) {
        let project = self.session.project();
        let name = |id| display_name(lang, project.system(id).map_or("", |s| &s.name));
        for entity in created_entities(changes) {
            let Entity::Dependency(link) = entity else {
                continue;
            };
            let args = [("from", &*name(link.from)), ("to", &*name(link.to))];
            let text = lang.tr_with("notice.dependency_added", &args);
            let action = Action::Reveal(EntityId::Dependency(link.id));
            self.notices
                .with_action(text, lang.tr("notice.show"), action);
        }
    }

    /// Crée ce nœud dans le graphe ouvert, comme le menu du graphe : à une place libre, sélectionné,
    /// nom à saisir. `None` : le système qu'accepte le graphe (une action dans un système
    /// externe). Un renvoi fait d'abord choisir sa cible.
    fn create_node(&mut self, new: Option<NewNode>, lang: Lang) {
        let palette = &Palette::LIGHT;
        let nothing = Findings::default();
        let findings = self.session.findings().unwrap_or(&nothing);
        let input = CanvasInput {
            project: displayed_project(&self.replay, &self.session),
            graph: self.graph,
            palette,
            lang,
            flagged: &findings.flagged,
            marks: &findings.marks,
            motion: self.motion,
            effects: self.effects,
            wheel: self.wheel,
        };
        let events = match new {
            None => self.canvas.create_system(&input),
            Some(new) => self.canvas.create_node(&input, new),
        };
        if events.is_empty() {
            self.notices.error(lang.tr("command.kind_not_allowed"));
            return;
        }
        let to_action = |event| self.action_for_canvas_event(event);
        let actions: Vec<_> = events.into_iter().filter_map(to_action).collect();
        for action in actions {
            // Création et nom à saisir : rien qui remonte à l'application.
            let _ = self.perform(action, lang);
        }
    }

    /// Le renvoi naît d'une seule commande, déjà tourné vers sa cible et nommé comme elle : une
    /// seule étape d'annulation.
    pub(super) fn create_reference(
        &mut self,
        graph: SystemId,
        at: Position,
        target: SystemId,
        lang: Lang,
    ) {
        let project = self.session.project();
        let Some(aim) = project.system(target) else {
            return;
        };
        let mut reference = System::new(Some(graph), aim.name.clone(), at);
        reference.kind = SystemKind::Reference;
        reference.target = Some(target);
        let id = reference.id;
        self.execute_command(Command::Create(reference.into()), lang);
        if self.session.project().system(id).is_some() {
            self.reveal(EntityId::System(id), lang);
        }
    }
}

/// Retire d'une demande sur plusieurs éléments ceux que la transaction a déjà supprimés. `None` s'il
/// ne reste rien à faire.
fn without_removed_targets(session: &Session, command: Command) -> Option<Command> {
    let exists = |id: EntityId| !session.is_removed(id);
    match command {
        Command::Delete(mut ids) if !ids.is_empty() => {
            ids.retain(|id| exists(*id));
            (!ids.is_empty()).then_some(Command::Delete(ids))
        }
        Command::MoveNodes(mut moves) if !moves.is_empty() => {
            moves.retain(|(node, _)| exists((*node).into()));
            (!moves.is_empty()).then_some(Command::MoveNodes(moves))
        }
        other => Some(other),
    }
}

fn created_entities(changes: &ChangeSet) -> impl Iterator<Item = &Entity> {
    let created = changes.0.iter().filter(|change| change.before.is_none());
    created.filter_map(|change| change.after.as_ref())
}

fn creates_dependency(command: &Command) -> bool {
    match command {
        Command::Create(Entity::Dependency(_)) => true,
        Command::Batch(commands) => commands.iter().any(creates_dependency),
        _ => false,
    }
}

/// Ce qui changerait le projet : refusé, avec une explication, quand il est en lecture seule.
pub(super) fn changes_project(action: &Action) -> bool {
    matches!(
        action,
        Action::Execute(_)
            | Action::Undo
            | Action::Redo
            | Action::NewSystem
            | Action::NewClass
            | Action::NewNode(_)
            | Action::NewReference(_)
            | Action::AskNewTransaction
            | Action::BeginTransaction(_)
            | Action::ApplyReview
            | Action::DiscardTransaction(_)
            | Action::Revert(_)
            | Action::Pick(
                PickerPurpose::AddDependency { .. }
                    | PickerPurpose::Move { .. }
                    | PickerPurpose::LinkToDependency(_)
            )
    )
}

fn command_error_key(error: &CommandError) -> &'static str {
    match error {
        CommandError::NotFound(_) => "command.not_found",
        CommandError::AlreadyExists(_) => "command.already_exists",
        CommandError::RootIsFixed => "command.root_is_fixed",
        CommandError::CyclicHierarchy => "command.cyclic_hierarchy",
        CommandError::TooDeep => "command.too_deep",
        CommandError::SelfDependency => "command.self_dependency",
        CommandError::DependencyAcrossHierarchy => "command.across_hierarchy",
        CommandError::DuplicateDependency => "command.duplicate_dependency",
        CommandError::MetadataNotApplicable => "command.metadata_not_applicable",
        CommandError::MetadataTypeMismatch => "command.metadata_mismatch",
        CommandError::OwnerIsFixed => "command.owner_is_fixed",
        CommandError::KindNotAllowedHere => "command.kind_not_allowed",
        CommandError::InvalidReference => "command.invalid_reference",
        CommandError::ReferenceAboveTarget => "command.reference_above_target",
        CommandError::ReferenceNotAnEndpoint => "command.reference_not_endpoint",
        CommandError::TypeTooDeep => "command.type_too_deep",
        CommandError::SelfImplementation => "command.self_implementation",
        CommandError::NotLinkable => "command.not_linkable",
    }
}
