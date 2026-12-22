//! Écran d'un projet ouvert : barre, graphe, inspecteur, cartouche.

use crate::{
    action::{Action, PickerPurpose},
    ai_dialog::AiDialog,
    boundary::{self, BoundaryDialog},
    dialog,
    diff::{ProjectDiff, node_of, path_to_root, surviving_graph},
    draft::{self, Drafts, FieldKey, Slot},
    export_dialog::ExportDialog,
    history::{self, History},
    icons::Icon,
    inspector::{Subject, View},
    live::{self, Beat, Live, Origin, Told},
    live_bar::{self, Panels},
    notices::Notices,
    picker::{Outcome, Picker},
    reference_target::{self, ReferenceTargetDialog},
    references_dialog::{self, ReferencesDialog},
    review::Subject as ReviewSubject,
    review_dialog::ReviewDialog,
    session::{
        Event, ReadOnly, Reloaded, Session,
        analysis::Findings,
        backend::FailureKind,
        worker::{Asked, Waker},
    },
    settings::{LiveChanges, Settings},
    sounds::{self, Ear},
    text_field::{FieldState, validate_orphans},
    title_block::{self, TitleBlock},
    top_bar::{self, TopBar},
    types::ClassLabels,
    widgets::{self, Look},
};
use archibald_canvas::{
    CanvasEvent, CanvasInput, CanvasState, NewNode, Selection, WheelMode,
    theme::{Palette, motion::QUICK},
};
use archibald_core::{
    ChangeSet, ClassKind, Command, CommandError, Dependency, DependencyId, Entity, EntityId,
    NodeId, Position, Project, Step, StepKind, System, SystemId, SystemKind,
};
use archibald_export::display_name;
use archibald_i18n::Lang;
use archibald_sound::{Cue, Sound};
use archibald_store::{Location, TransactionId, TransactionStatus};
use egui::{Context, Key, Label, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, vec2};
use std::{
    collections::{BTreeSet, HashSet},
    path::Path,
    sync::Arc,
    time::Duration,
};

const INSPECTOR_MIN: f32 = 270.0;
const INSPECTOR_MAX: f32 = 560.0;
/// Hauteur du rappel « dans une transaction ».
const STRIP: f32 = 48.0;
/// Attente des écritures en cours avant de changer de version.
const PATIENCE: Duration = Duration::from_secs(3);

/// Sans clic ni frappe depuis ce temps, en secondes, l'utilisateur peut être mené ailleurs.
const CALM: f64 = 3.0;

/// Étapes que l'on peut passer d'un coup sans que leurs effets se couvrent.
const FEW_STEPS: usize = 12;

/// Ce que l'application prête à l'éditeur pour une image.
pub struct Env<'a> {
    pub lang: Lang,
    pub now_ms: i64,
    pub settings: &'a Settings,
    pub ai_server: Option<&'a Path>,
    /// Un lanceur peut rouvrir le projet dans une autre version.
    pub can_reopen: bool,
}

/// Refait seulement quand le projet ou la langue change. Calculé sur place : la saisie d'un type
/// doit reconnaître une classe créée à l'instant.
struct Index {
    key: (u64, Lang),
    labels: ClassLabels,
}

impl Index {
    fn new(project: &Project, key: (u64, Lang)) -> Self {
        Self {
            key,
            labels: ClassLabels::new(project, key.1),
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
    index: Index,
    notices: Notices,
    picker: Option<Picker>,
    export: Option<ExportDialog>,
    ai: Option<AiDialog>,
    confirm_discard: bool,
    /// Proposition de figer le projet sur cette version, en attente de réponse.
    pin_offer: Option<archibald_store::Pin>,
    history: Option<History>,
    review: Option<ReviewDialog>,
    boundary: Option<BoundaryDialog>,
    references: Option<ReferencesDialog>,
    /// Choix de la cible d'un nouveau renvoi.
    reference_target: Option<ReferenceTargetDialog>,
    /// L'inspecteur sait où se trouve le projet (chemins locaux).
    location_told: bool,
    /// Titre en cours de saisie d'une nouvelle transaction.
    new_transaction: Option<String>,
    /// La dernière version venue d'ailleurs a vidé l'annulation.
    lost_undo: bool,
    /// Élément à montrer une fois la version demandée affichée.
    reveal_after_move: Option<EntityId>,
    /// Animations du graphe, d'après les réglages.
    motion: bool,
    /// Petits effets autour des gestes, d'après les réglages.
    effects: archibald_canvas::Effects,
    /// Ce que fait la molette, d'après les réglages.
    wheel: WheelMode,
    ear: Ear,
    /// Ce qui est venu d'ailleurs, rejoué dans le graphe. Le vrai projet est toujours celui de
    /// `session`.
    live: Live,
    /// Les changements venus d'ailleurs se rejouent, d'après les réglages.
    replays: bool,
    /// Entrer tout seul là où une IA se met à écrire, d'après les réglages.
    follows_ai: bool,
    /// Transaction d'une IA à rejoindre dès que l'utilisateur sera libre.
    to_follow: Option<TransactionId>,
    /// Prêtes à relire, et pas encore annoncées.
    to_announce: Vec<TransactionId>,
    /// Transaction où l'on a été mené sans le demander, tant qu'on n'y a rien modifié.
    brought_to: Option<TransactionId>,
    /// Dernier clic ou dernière frappe, en secondes.
    touched_at: f64,
    panels: Panels,
    /// Noms de classes de la scène rejouée, et sa version.
    live_labels: Option<((u64, Lang), ClassLabels)>,
    /// Place du graphe à la dernière image.
    canvas_rect: Rect,
    /// Heure de l'image en cours, en secondes.
    now: f64,
}

/// Le projet que montre le graphe : la lecture en cours, sinon le vrai, avec ce que la transaction
/// ouverte a supprimé.
fn view_of<'a>(live: &'a Live, session: &'a Session) -> &'a Project {
    live.project().unwrap_or_else(|| session.shown())
}

impl Editor {
    pub fn new(session: Session, lang: Lang, inspector_width: f32) -> Self {
        let graph = session.project().root();
        let mut canvas = CanvasState::default();
        canvas.fit(graph);
        Self {
            index: Index::new(session.project(), (session.epoch(), lang)),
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
            references: None,
            reference_target: None,
            location_told: false,
            new_transaction: None,
            reveal_after_move: None,
            lost_undo: false,
            motion: true,
            effects: archibald_canvas::Effects::default(),
            wheel: WheelMode::Auto,
            ear: Ear::default(),
            live: Live::default(),
            replays: false,
            follows_ai: false,
            to_follow: None,
            to_announce: Vec::new(),
            brought_to: None,
            touched_at: f64::NEG_INFINITY,
            panels: Panels::default(),
            live_labels: None,
            canvas_rect: Rect::ZERO,
            now: 0.0,
        }
    }

    pub fn has_dialog(&self) -> bool {
        self.picker.is_some()
            || self.export.is_some()
            || self.ai.is_some()
            || self.confirm_discard
            || self.pin_offer.is_some()
            || self.history.is_some()
            || self.review.is_some()
            || self.boundary.is_some()
            || self.references.is_some()
            || self.reference_target.is_some()
            || self.new_transaction.is_some()
    }

    /// Une fenêtre où l'on travaille sur le projet : il ne doit pas s'y rejouer autre chose.
    fn works_in_dialog(&self) -> bool {
        let searching = |p: &Picker| p.purpose == PickerPurpose::Search;
        let reading = self.ai.is_some() || self.picker.as_ref().is_some_and(searching);
        self.has_dialog() && !reading
    }

    /// Le projet que montre le graphe.
    pub fn view(&self) -> &Project {
        view_of(&self.live, &self.session)
    }

    /// Le même, sans ce qui n'est montré que pour mémoire.
    fn present(&self) -> &Project {
        self.live
            .project()
            .unwrap_or_else(|| self.session.project())
    }

    /// Montré pour mémoire : la transaction ouverte l'a supprimé.
    fn is_removed(&self, id: EntityId) -> bool {
        if self.live.is_playing() {
            self.live.is_removed(id)
        } else {
            self.session.is_removed(id)
        }
    }

    pub fn live(&self) -> &Live {
        &self.live
    }

    /// Une saisie n'est pas encore dans le projet.
    pub fn is_typing(&self) -> bool {
        self.drafts.is_dirty()
    }

    pub fn notices(&mut self) -> &mut Notices {
        &mut self.notices
    }

    /// Le son de l'image qui se termine, à l'instant `now` (en secondes).
    pub fn take_sound(&mut self, now: f64) -> Option<Sound> {
        if self.notices.take_refused() {
            self.ear.hear(Sound::new(Cue::Refuse));
        }
        self.ear.take(now)
    }

    /// Réponses de la base. Le projet n'est jamais remplacé pendant une saisie ou un geste.
    pub fn sync(&mut self, ctx: &Context, lang: Lang) {
        let gesture;
        (gesture, self.now) = ctx.input(|i| (i.pointer.any_down(), i.time));
        if gesture || ctx.input(|i| i.events.iter().any(is_touch)) {
            self.touched_at = self.now;
        }
        if self.drafts.is_dirty() {
            self.show_result();
        }
        let path = path_to_root(self.present(), self.graph);
        let may_reload = !self.drafts.is_dirty() && !gesture;
        let had_undo = self.session.can_undo();
        if let Some(reloaded) = self.session.poll(may_reload) {
            self.lost_undo = !reloaded.moved && (self.lost_undo || had_undo);
            self.welcome(reloaded);
            self.keep_valid(&path);
        }
        if self.session.take_restored() && !self.live.is_playing() {
            // Ce que la transaction a supprimé revient pour mémoire : personne ne l'a créé.
            self.canvas.skip_effects();
        }
        if let Some(target) = self.reveal_after_move
            && !self.session.is_moving()
        {
            // Un élément supprimé n'est connu qu'une fois la transaction comparée à son origine.
            let exists = self.session.project().get(target).is_some();
            if exists || self.session.is_examined() {
                self.reveal_after_move = None;
                self.reveal(target, lang);
            }
        }
        let wake = waker(ctx);
        for event in self.session.take_events() {
            self.receive(event, lang, &wake);
        }
        self.play_live(ctx, gesture, lang);
        self.follow_ai(ctx, lang);
        self.announce_submitted(lang);
        let (session, review) = (&self.session, &mut self.review);
        if let Some(dialog) = review {
            let main = session.revision().number;
            let outdated = dialog.needs_reading(|r| r.is_outdated(main, session.transactions()));
            // Préparée dans une autre langue : la relire plutôt que la montrer.
            if dialog.poll(lang) || outdated {
                self.session.ask_review(dialog.subject().transaction());
            }
        }
        if let Some(history) = &mut self.history
            && history.poll(lang, &wake)
        {
            *history = History::new();
            self.session.ask_history(None);
        }
        self.refresh(lang);
    }

    /// Un autre projet vient de prendre la place de celui qu'on voyait.
    fn welcome(&mut self, reloaded: Reloaded) {
        let told = !reloaded.moved || reloaded.watched;
        if reloaded.moved {
            self.live.forget();
        }
        if told && self.replays && !self.works_in_dialog() {
            let open = self.session.transaction();
            let origin = Origin {
                ai: open.is_some_and(|t| t.has_ai_commits),
                in_transaction: open.is_some(),
            };
            let until = self.session.epoch();
            self.live
                .hold(reloaded.previous, origin, reloaded.since, until);
            return;
        }
        self.show_result();
        // Sans différence, l'ordre resterait en attente et priverait d'effet le prochain geste.
        if reloaded.moved && reloaded.previous.workspace.project() != self.session.project() {
            self.canvas.skip_effects();
        }
    }

    /// Avance la lecture des changements venus d'ailleurs.
    fn play_live(&mut self, ctx: &Context, gesture: bool, lang: Lang) {
        let held = gesture || self.has_dialog();
        for beat in self.live.advance(self.now, held, self.graph) {
            match beat {
                Beat::Turn(graph) => self.look_at(graph),
                Beat::Played(step) => self.witness(&step),
                Beat::Finished { first } => {
                    if first {
                        self.ear.hear(sounds::of_result());
                    }
                }
                Beat::Closed => {
                    // La barre a tout dit, sauf que l'annulation est repartie de zéro.
                    let lost = std::mem::take(&mut self.lost_undo);
                    if let Some(diff) = self.live.diff().filter(|_| lost) {
                        let summary = diff.summary(lang);
                        let args = [("summary", &*summary)];
                        let text = lang.tr_with("notice.reloaded_history", &args);
                        self.notices.info(text);
                    }
                }
            }
        }
        // La scène a pu perdre le système ouvert.
        if self.present().system(self.graph).is_none() {
            let path = path_to_root(self.session.project(), self.graph);
            self.keep_valid(&path);
        }
        if let Some(wait) = self.live.wait(self.now, held) {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }
    }

    /// On peut emmener l'utilisateur ailleurs : il n'a rien en cours ici.
    fn is_free(&self) -> bool {
        let here = self.session.transaction().map(|t| t.id);
        // Sa propre transaction, il l'a choisie ; celle d'une IA où on l'a mené, non.
        (here.is_none() || here == self.brought_to)
            && !self.has_dialog()
            && !self.drafts.is_dirty()
            && !self.live.is_playing()
            && !self.session.is_moving()
            && self.session.status() == crate::session::SyncStatus::Saved
            && self.now - self.touched_at >= CALM
    }

    /// Entre dans la transaction où une IA s'est mise à écrire, dès que l'utilisateur est libre.
    fn follow_ai(&mut self, ctx: &Context, lang: Lang) {
        let Some(id) = self.to_follow else { return };
        let transaction = self.session.transactions().iter().find(|t| t.id == id);
        let waits = transaction.filter(|t| {
            let seen = self.session.transaction().is_some_and(|here| here.id == id);
            let alive = matches!(
                t.status,
                TransactionStatus::Open | TransactionStatus::Submitted
            );
            self.follows_ai && alive && !seen
        });
        let Some(transaction) = waits else {
            self.to_follow = None;
            return;
        };
        if !self.is_free() {
            let calm = self.touched_at + CALM - self.now;
            if calm > 0.0 {
                ctx.request_repaint_after(Duration::from_secs_f64(calm));
            }
            return;
        }
        let name = transaction_title(&transaction.signature.message, lang).to_owned();
        self.notices.forget(&ai_working(&name, lang));
        self.to_follow = None;
        self.brought_to = Some(id);
        self.join(id);
        if !self.replays {
            // Sans barre de lecture, dire pourquoi l'écran vient de changer.
            self.notices
                .info(lang.tr_with("live.following", &[("name", &name)]));
        }
    }

    /// Annonce ce qui est prêt à relire, mais pas par-dessus une lecture : l'avis cacherait ce qui
    /// arrive.
    fn announce_submitted(&mut self, lang: Lang) {
        let leaving = self.session.is_moving() || (self.to_follow.is_some() && self.is_free());
        if leaving || self.live.is_playing() || self.live.has_bar() {
            return;
        }
        for id in std::mem::take(&mut self.to_announce) {
            let known = self.session.transactions().iter();
            let mut submitted = known.filter(|t| t.status == TransactionStatus::Submitted);
            let Some(transaction) = submitted.find(|t| t.id == id) else {
                continue;
            };
            let title = transaction_title(&transaction.signature.message, lang);
            self.notices.forget(&ai_working(title, lang));
            let text = lang.tr_with("notice.submitted", &[("name", title)]);
            let label = lang.tr("notice.review");
            self.notices.with_action(text, label, Action::Review(id));
        }
    }

    fn join(&mut self, id: TransactionId) {
        if self.replays {
            self.session.watch(id);
        } else {
            self.session.switch(Some(id));
        }
    }

    /// La vue suit la lecture dans ce graphe, sans les sons d'un geste.
    fn look_at(&mut self, graph: SystemId) {
        if self.graph != graph {
            self.graph = graph;
            self.canvas.selection = Selection::default();
        }
    }

    /// Fait entendre cette étape, et la garde sous les yeux.
    fn witness(&mut self, step: &Step) {
        let here = step.graph == self.graph;
        if let Some(sound) = sounds::of_step(step) {
            let place = live::place_of(step).filter(|_| here);
            let pan = place.map_or(0.0, |at| self.canvas.pan_of(step.graph, at));
            self.ear.hear(sound.at(pan));
        }
        if !here || step.kind == StepKind::Removed || !self.live.is_following() {
            return;
        }
        let nodes = nodes_shown(self.present(), self.graph, step.subject);
        self.canvas.follow(self.graph, nodes);
    }

    /// Va au résultat à la demande de l'utilisateur : ce qui arrive d'un coup vient sous ses yeux.
    fn skip_live(&mut self) {
        let coming: Vec<EntityId> = (self.live.coming(self.graph))
            .map(|step| step.subject)
            .collect();
        self.show_result();
        self.ear.hear(sounds::of_result());
        let nodes: Vec<NodeId> = (coming.into_iter())
            .flat_map(|id| nodes_shown(self.present(), self.graph, id))
            .collect();
        if !nodes.is_empty() {
            self.canvas.follow(self.graph, nodes);
        }
    }

    /// Montre tout de suite le vrai projet. À appeler avant d'agir sur lui : la scène d'une
    /// lecture est en retard.
    fn show_result(&mut self) {
        if !self.live.is_playing() {
            return;
        }
        let path = path_to_root(self.present(), self.graph);
        if self
            .live
            .skip(self.now)
            .is_some_and(|left| left > FEW_STEPS)
        {
            self.canvas.skip_effects();
        }
        self.keep_valid(&path);
    }

    fn announce_reload(&mut self, diff: &ProjectDiff, lang: Lang) {
        let project = self.session.project();
        let summary = diff.summary(lang);
        // L'annulation repart de zéro : dire où retrouver ce qui précède.
        let key = if std::mem::take(&mut self.lost_undo) {
            "notice.reloaded_history"
        } else {
            "notice.reloaded"
        };
        let text = lang.tr_with(key, &[("summary", &summary)]);
        match diff.touched(project, self.graph) {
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

    fn receive(&mut self, event: Event, lang: Lang, wake: &Waker) {
        match event {
            Event::OfferPin(pin) => self.pin_offer = Some(pin),
            Event::Changed(story) => {
                let from_base = story.from_base;
                let playing = self.live.is_playing();
                let path = path_to_root(self.present(), self.graph);
                match self.live.tell(*story, self.now) {
                    // Regarder une transaction trop longue y fait seulement entrer.
                    Told::Silent(diff) if !from_base => self.announce_reload(&diff, lang),
                    Told::Silent(_) | Told::Shown => {}
                }
                if playing && (from_base || !self.live.is_playing()) {
                    // Un autre projet, et non un geste de plus.
                    self.canvas.skip_effects();
                }
                self.keep_valid(&path);
            }
            Event::AiWorking(transaction) => {
                if self.follows_ai {
                    self.to_follow = Some(transaction.id);
                    if self.is_free() {
                        return;
                    }
                }
                if transaction.status != TransactionStatus::Open {
                    // Déjà annoncée comme prête à relire.
                    return;
                }
                let text = ai_working(&transaction.signature.message, lang);
                let label = if self.replays {
                    "live.watch"
                } else {
                    "live.open"
                };
                let action = Action::Watch(transaction.id);
                self.notices.with_action(text, lang.tr(label), action);
            }
            Event::Review(data) => {
                if let Some(dialog) = &mut self.review {
                    dialog.receive(*data, lang, wake.clone());
                }
            }
            Event::History(page) => {
                if let Some(history) = &mut self.history {
                    history.receive(*page, lang, wake.clone());
                }
            }
            Event::Applied => {
                let reverted = self
                    .review
                    .take()
                    .is_some_and(|dialog| matches!(dialog.subject(), ReviewSubject::Revert(_)));
                let key = if reverted {
                    "notice.reverted"
                } else {
                    "notice.applied"
                };
                self.history = None;
                if reverted {
                    self.ear.hear(Sound::new(Cue::Undo));
                    self.notices.info(lang.tr(key));
                } else {
                    self.ear.hear(Sound::new(Cue::Done));
                    self.notices.success(lang.tr(key));
                }
            }
            Event::Discarded => {
                self.review = None;
                self.notices.info(lang.tr("notice.discarded"));
            }
            Event::Submitted(transactions) => {
                self.to_announce.extend(transactions.iter().map(|t| t.id));
            }
            Event::Closed(status) => {
                let key = if status == TransactionStatus::Applied {
                    "notice.applied_elsewhere"
                } else {
                    "notice.discarded_elsewhere"
                };
                self.review = None;
                self.notices.elsewhere(lang.tr(key));
            }
            Event::UpToDate => self.notices.info(lang.tr("refresh.up_to_date")),
            Event::RefreshFailed(failure) => self.notices.error(lang.tr(failure.message_key())),
            Event::Continued => self.notices.elsewhere(lang.tr("notice.continued")),
            Event::Dropped => self.notices.error(lang.tr("notice.dropped")),
            Event::Refused(asked, failure) => {
                if asked == Asked::Move {
                    self.reveal_after_move = None;
                }
                if asked == Asked::History {
                    // Sans page à montrer, la fenêtre attendrait sans fin.
                    self.history.take_if(|history| !history.give_up());
                }
                let outdated = failure.kind == FailureKind::Stale;
                if let Some(dialog) = &mut self.review
                    && outdated
                {
                    // Quelqu'un a écrit entre la relecture et la décision : relire à nouveau.
                    if dialog.needs_reading(|_| true) {
                        self.session.ask_review(dialog.subject().transaction());
                    }
                    return;
                }
                if failure.kind == FailureKind::TransactionClosed || asked == Asked::Review {
                    self.review = None;
                }
                self.notices.error(lang.tr(failure.message_key()));
            }
        }
    }

    fn refresh(&mut self, lang: Lang) {
        let key = (self.session.epoch(), lang);
        if self.index.key != key {
            self.index = Index::new(self.session.project(), key);
        }
    }

    /// Après une modification : remonte si le système ouvert a disparu, et retire de la sélection
    /// ce qui n'existe plus ou n'est plus dans ce graphe.
    fn keep_valid(&mut self, path: &[SystemId]) {
        let graph = surviving_graph(path, self.present());
        let project = view_of(&self.live, &self.session);
        if graph != self.graph {
            self.graph = graph;
            self.canvas.selection = Selection::default();
        }
        let selection = &mut self.canvas.selection;
        selection
            .nodes
            .retain(|n| node_of(project, (*n).into()) == Some((graph, *n)));
        selection
            .dependency
            .take_if(|d| project.dependency(*d).is_none());
    }

    // --- Affichage ---

    pub fn show(&mut self, ui: &mut Ui, env: &Env<'_>, out: &mut Vec<Action>) {
        if self.session.is_moving() {
            // Le projet affiché va être remplacé : une modification faite d'ici là annulerait le
            // changement de version. Sans voile, qui clignoterait le temps d'une lecture.
            ui.disable();
            ui.set_opacity(1.0);
        }
        if !self.location_told {
            // Où mènent les chemins locaux : un fichier SQLite en a, une base partagée non.
            crate::inspector::set_location(ui.ctx(), &self.session.location);
            self.location_told = true;
        }
        self.motion = env.settings.motion.is_on();
        self.wheel = env.settings.wheel.mode();
        self.effects = env.settings.effects.level();
        self.now = ui.input(|i| i.time);
        self.live.set_speed(env.settings.live_speed, self.now);
        self.replays = self.motion && env.settings.live == LiveChanges::Replay;
        self.follows_ai = env.settings.follow_ai;
        if !self.replays {
            self.show_result();
        }
        let full = ui.max_rect();
        let palette = Palette::of(ui.ctx());
        ui.painter().rect_filled(full, 0.0, palette.panel);

        let (bar, rest) = full.split_top_bottom_at_y(full.top() + top_bar::HEIGHT);
        TopBar {
            session: &self.session,
            project: self.present(),
            graph: self.graph,
            lang: env.lang,
            settings: env.settings,
            inspector_open: self.inspector_open,
            versions: env.can_reopen,
            has_changes: !self.live.lines().is_empty(),
        }
        .show(ui, bar, out);

        let rest = self.banner(ui, rest, env, out);
        let rest = self.transaction_strip(ui, rest, env.lang, out);
        let (middle, block) = rest.split_top_bottom_at_y(rest.bottom() - title_block::HEIGHT);

        // L'ordre d'affichage est aussi l'ordre de tabulation : graphe, inspecteur, cartouche.
        let (graph, inspector) = self.split_inspector(middle);
        self.canvas_rect = graph;
        self.show_canvas(ui, graph, palette, env.lang, out);
        if let Some(inspector) = inspector {
            if self.live.is_playing() && is_used(ui, inspector) {
                // On ne modifie que ce qui est vraiment là.
                self.show_result();
                ui.ctx().request_repaint();
            }
            self.splitter(ui, middle, inspector, env.lang);
            ui.scope(|ui| {
                if self.session.read_only().is_some() {
                    // Rien n'y serait gardé ; le bandeau dit pourquoi. Le texte reste lisible.
                    ui.disable();
                    ui.set_opacity(1.0);
                }
                self.show_inspector(ui, inspector, palette, env.lang, out);
            });
        }
        TitleBlock {
            session: &self.session,
            shown: self.present(),
            graph: self.graph,
            zoom: self.canvas.zoom(self.graph),
            diagnostics: self.session.findings().map(|f| f.diagnostics.as_slice()),
            lang: env.lang,
            now_ms: env.now_ms,
        }
        .show(ui, block, out);

        let ctx = ui.ctx().clone();
        let project = view_of(&self.live, &self.session);
        let bar = live_bar::View {
            live: &self.live,
            lang: env.lang,
            graph,
            exists: &|id| project.get(id).is_some(),
        };
        let room = bar.show(&ctx, &mut self.panels, out);
        self.canvas.set_clear_area(room.clear);
        out.extend(self.notices.show(&ctx, room.bottom, room.width.max(260.0)));
        self.dialogs(&ctx, env, out);
    }

    fn split_inspector(&self, middle: Rect) -> (Rect, Option<Rect>) {
        if !self.inspector_open {
            return (middle, None);
        }
        // Laisser au moins un tiers au graphe, même en petite fenêtre agrandie.
        let most = INSPECTOR_MAX.min(middle.width() * 0.66);
        let width = self.inspector_width.clamp(INSPECTOR_MIN.min(most), most);
        let (graph, inspector) = middle.split_left_right_at_x(middle.right() - width);
        (graph, Some(inspector))
    }

    /// Bord de l'inspecteur : se tire à la souris, ou se déplace aux flèches une fois au focus.
    fn splitter(&mut self, ui: &mut Ui, middle: Rect, inspector: Rect, lang: Lang) {
        let x = inspector.left();
        let grip = Rect::from_x_y_ranges(x - 3.0..=x + 4.0, middle.y_range());
        let id = ui.scope_id().with("inspector_splitter");
        let response = ui.interact(grip, id, Sense::CLICK | Sense::DRAG);
        let name = lang.tr("bar.resize_inspector");
        let mut width = inspector.width();
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Splitter, true, name);
            info.value = Some(f64::from(width));
            info
        });
        if response.dragged() {
            width -= response.drag_delta().x;
        }
        if response.has_focus() {
            ui.memory_mut(|m| {
                let filter = egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                };
                m.set_focus_lock_filter(id, filter);
            });
            ui.input(|i| {
                width += 16.0 * (i.num_presses(Key::ArrowLeft) as f32);
                width -= 16.0 * (i.num_presses(Key::ArrowRight) as f32);
            });
        }
        if (width - inspector.width()).abs() > 0.01 {
            self.inspector_width = width.clamp(INSPECTOR_MIN, INSPECTOR_MAX);
        }
        let palette = Palette::of(ui.ctx());
        let active = response.hovered() || response.dragged() || response.has_focus();
        if active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        ui.painter()
            .vline(x, middle.y_range(), Stroke::new(1.0, palette.rule));
        let lit = crate::motion::toggle(ui.ctx(), id.with("lit"), active, QUICK);
        if lit > 0.0 {
            // Une poignée apparaît au milieu du bord.
            let grip = Rect::from_center_size(
                egui::pos2(x, middle.center().y),
                vec2(4.0, 28.0 + 12.0 * lit),
            );
            ui.painter()
                .rect_filled(grip, 2, palette.pencil.gamma_multiply(lit));
        }
    }

    fn show_canvas(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        palette: &Palette,
        lang: Lang,
        out: &mut Vec<Action>,
    ) {
        let nothing = Findings::default();
        let findings = self.session.findings().unwrap_or(&nothing);
        let input = CanvasInput {
            project: view_of(&self.live, &self.session),
            graph: self.graph,
            palette,
            lang,
            flagged: &findings.flagged,
            marks: self.live.marks().unwrap_or(&findings.marks),
            motion: self.motion,
            effects: self.effects,
            wheel: self.wheel,
        };
        let selected = self.canvas.selection.clone();
        let builder = UiBuilder::new().id_salt("canvas").max_rect(rect);
        let events = ui
            .scope_builder(builder, |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                self.canvas.show(ui, &input)
            })
            .inner;
        let steered = self.canvas.take_steered();
        if self.live.is_playing() {
            let selection = &self.canvas.selection;
            let kept = selection.nodes.is_subset(&selected.nodes)
                && (selection.dependency.is_none() || selection.dependency == selected.dependency);
            if !kept {
                // On regarde quelque chose de près : rien ne bouge plus autour.
                self.live.set_paused(true, self.now);
            }
            if steered {
                self.live.set_following(false);
            }
        }
        for felt in self.canvas.take_felt() {
            self.ear.hear(sounds::of_feel(felt));
        }
        out.extend(events.into_iter().filter_map(|e| self.action_of(e)));
    }

    /// `None` : rien à faire pour l'instant.
    fn action_of(&self, event: CanvasEvent) -> Option<Action> {
        Some(match event {
            CanvasEvent::Execute(command) => Action::Execute(command),
            CanvasEvent::OpenSystem(id) if self.is_removed(EntityId::System(id)) => {
                Action::ExplainRemoved
            }
            CanvasEvent::Rename(id) if self.is_removed(id) => Action::ExplainRemoved,
            // Entrée sur un renvoi : on va où il mène ; son graphe à lui est vide.
            CanvasEvent::OpenSystem(id) if self.is_reference(id) => Action::GoToTarget(id),
            CanvasEvent::OpenSystem(id) => Action::OpenGraph(id),
            CanvasEvent::OpenParent => {
                let parent = self.present().system(self.graph).and_then(|s| s.parent);
                Action::OpenGraph(parent.unwrap_or(self.graph))
            }
            CanvasEvent::Rename(EntityId::Dependency(id)) => {
                Action::Focus(FieldKey::new(EntityId::Dependency(id), Slot::Description))
            }
            CanvasEvent::Rename(id) => Action::Focus(FieldKey::new(id, Slot::Name)),
            CanvasEvent::OpenReferenceTarget(id) => Action::GoToTarget(id),
            CanvasEvent::ShowReferences(id) => Action::ShowReferences(id),
            CanvasEvent::NewReference(at) => Action::NewReference(at),
        })
    }

    fn is_reference(&self, id: SystemId) -> bool {
        let project = self.view();
        project
            .system(id)
            .is_some_and(|s| s.kind == SystemKind::Reference)
    }

    /// La sélection, sans ce qui n'est montré que pour mémoire.
    fn existing(&self, selection: &Selection) -> Selection {
        let mut selection = selection.clone();
        let project = self.present();
        let exists = |id: EntityId| project.get(id).is_some() && !self.is_removed(id);
        selection.nodes.retain(|n| exists((*n).into()));
        selection
            .dependency
            .take_if(|d| !exists(EntityId::Dependency(*d)));
        selection
    }

    fn show_inspector(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        palette: &Palette,
        lang: Lang,
        out: &mut Vec<Action>,
    ) {
        let selection = &self.canvas.selection;
        let existing = self.existing(selection);
        let subject = if existing == Selection::default() && *selection != existing {
            Subject::Removed(selection.clone())
        } else {
            Subject::of(&existing, self.graph)
        };
        // Pendant une lecture, l'inspecteur ne montre que ce qui est déjà arrivé.
        let labels = match self.live.project() {
            Some(scene) => {
                let key = (self.live.revision(), lang);
                if self.live_labels.as_ref().is_none_or(|(k, _)| *k != key) {
                    self.live_labels = Some((key, ClassLabels::new(scene, lang)));
                }
                self.live_labels.as_ref().map(|(_, labels)| labels)
            }
            None => {
                self.live_labels = None;
                None
            }
        };
        let mut view = View {
            project: self
                .live
                .project()
                .unwrap_or_else(|| self.session.project()),
            shown: view_of(&self.live, &self.session),
            labels: labels.unwrap_or(&self.index.labels),
            lang,
            palette,
            fields: FieldState {
                drafts: &mut self.drafts,
                focus: &mut self.focus,
            },
            expanded: &mut self.expanded,
            out,
        };
        let inner = rect.with_min_x(rect.left() + 1.0);
        let builder = UiBuilder::new().id_salt("inspector").max_rect(inner);
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            view.show(ui, &subject);
        });
    }

    /// Échec d'écriture : reste affiché tant que tout n'est pas écrit. Renvoie la place restante.
    fn banner(&self, ui: &mut Ui, rect: Rect, env: &Env<'_>, out: &mut Vec<Action>) -> Rect {
        let lang = env.lang;
        let palette = Palette::of(ui.ctx());
        let read_only = self.session.read_only();
        let failure = self.session.failure();
        let tone = match (read_only, failure) {
            (Some(_), _) => palette.warning,
            (None, Some(_)) => palette.error,
            (None, None) => return rect,
        };
        let shown = ui.scope_builder(UiBuilder::new().id_salt("banner").max_rect(rect), |ui| {
            egui::Frame::new()
                .fill(palette.panel)
                .inner_margin(egui::Margin::symmetric(16, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let mut frame = widgets::tinted(palette, tone);
                    frame.inner_margin = egui::Margin::symmetric(14, 10);
                    frame.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            let (icon, _) =
                                ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
                            Icon::Warning.paint(ui.painter(), icon, tone);
                            ui.vertical(|ui| match (read_only, failure) {
                                (Some(read_only), _) => {
                                    self.read_only_text(ui, read_only, env, out);
                                }
                                (None, Some(failure)) => self.banner_text(ui, failure, lang, out),
                                (None, None) => {}
                            });
                        });
                    });
                });
        });
        let bottom = shown.response.rect.bottom();
        ui.painter()
            .hline(rect.x_range(), bottom, Stroke::new(1.0, palette.rule));
        rect.with_min_y(bottom + 1.0)
    }

    /// Pourquoi rien ne peut être modifié, et comment en sortir.
    fn read_only_text(
        &self,
        ui: &mut Ui,
        read_only: ReadOnly,
        env: &Env<'_>,
        out: &mut Vec<Action>,
    ) {
        let lang = env.lang;
        let (title, text) = match read_only {
            ReadOnly::Outdated => ("banner.read_only_old", "banner.read_only_old_text"),
            ReadOnly::Newer { .. } => ("banner.read_only_newer", "banner.read_only_newer_text"),
        };
        let font = egui::FontId::new(14.0, archibald_canvas::theme::semibold());
        let title = ui.add(Label::new(egui::RichText::new(lang.tr(title)).font(font)).wrap());
        ui.ctx().accesskit_node_builder(title.id, |node| {
            node.set_live(egui::accesskit::Live::Assertive);
        });
        ui.add(Label::new(lang.tr(text)).wrap());
        if let ReadOnly::Newer { lost } = read_only
            && lost > 0
        {
            let key = if lost == 1 {
                "banner.lost_one"
            } else {
                "banner.lost_many"
            };
            ui.add(Label::new(lang.tr_with(key, &[("n", &lost.to_string())])).wrap());
        }
        let location = &self.session.location;
        let action = match read_only {
            ReadOnly::Outdated => Some(("banner.upgrade", Action::AskUpgrade(location.clone()))),
            // Le lanceur ne rouvre qu'un fichier ; une base partagée se rouvre à la main.
            ReadOnly::Newer { .. } if env.can_reopen && matches!(location, Location::Sqlite(_)) => {
                Some(("banner.reopen", Action::ReopenWithLauncher))
            }
            ReadOnly::Newer { .. } => None,
        };
        if let Some((label, action)) = action {
            ui.add_space(4.0);
            if widgets::button(ui, Look::Outline, None, lang.tr(label)).clicked() {
                out.push(action);
            }
        }
    }

    fn banner_text(
        &self,
        ui: &mut Ui,
        failure: &crate::session::backend::Failure,
        lang: Lang,
        out: &mut Vec<Action>,
    ) {
        let count = self.session.pending().to_string();
        let key = if self.session.pending() == 1 {
            "banner.unwritten_one"
        } else {
            "banner.unwritten_many"
        };
        let title = lang.tr_with(key, &[("n", &count)]);
        let font = egui::FontId::new(14.0, archibald_canvas::theme::semibold());
        let title = ui.add(Label::new(egui::RichText::new(title).font(font)).wrap());
        ui.ctx().accesskit_node_builder(title.id, |node| {
            node.set_live(egui::accesskit::Live::Assertive);
        });
        ui.add(Label::new(lang.tr(failure.message_key())).wrap());
        if !failure.detail.is_empty() {
            let detail = widgets::small(ui, &failure.detail);
            ui.add(Label::new(detail).truncate());
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let retry = lang.tr("banner.retry");
            if widgets::button(ui, Look::Outline, Some(Icon::Sync), retry).clicked() {
                out.push(Action::RetryWrites);
            }
            let discard = lang.tr("banner.discard");
            if widgets::button(ui, Look::Quiet, None, discard).clicked() {
                out.push(Action::AskDiscardUnwritten);
            }
        });
    }

    /// Rappel permanent que l'on n'est pas dans la version principale. Renvoie la place restante.
    fn transaction_strip(
        &self,
        ui: &mut Ui,
        rect: Rect,
        lang: Lang,
        out: &mut Vec<Action>,
    ) -> Rect {
        let Some(open) = self.session.transaction() else {
            return rect;
        };
        let palette = Palette::of(ui.ctx());
        let (strip, rest) = rect.split_top_bottom_at_y(rect.top() + STRIP);
        // Teinte de la transaction, doublée d'une pastille écrite.
        ui.painter().rect_filled(
            strip,
            0.0,
            palette.panel.lerp_to_gamma(palette.modified, 0.06),
        );
        let line = Stroke::new(1.0, palette.panel.lerp_to_gamma(palette.modified, 0.25));
        ui.painter()
            .hline(strip.x_range(), strip.bottom() - 0.5, line);

        let compact = strip.width() < 620.0;
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        let inner = strip.with_min_x(strip.left() + 16.0);
        let inner = inner.with_max_x(strip.right() - 12.0);
        let builder = UiBuilder::new()
            .id_salt("strip")
            .max_rect(inner)
            .layout(layout);
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let review = lang.tr("version.review");
            let review = widgets::button_with(ui, Look::Accent, Some(Icon::Check), review, false);
            if review.clicked() {
                out.push(Action::Review(open.id));
            }
            let back = lang.tr("version.back_to_main");
            let back = widgets::button_with(ui, Look::Quiet, Some(Icon::ArrowLeft), back, compact);
            if back.clicked() {
                out.push(Action::GoTo(None));
            }
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            ui.with_layout(layout, |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let kind = lang.tr("version.transaction");
                let font = egui::FontId::new(12.0, archibald_canvas::theme::semibold());
                let tag = ui
                    .painter()
                    .layout_no_wrap(kind.to_owned(), font, palette.ink);
                let size = tag.size() + vec2(26.0, 8.0);
                let (pill, _) = ui.allocate_exact_size(size, Sense::hover());
                let fill = palette.panel.lerp_to_gamma(palette.modified, 0.16);
                ui.painter().rect_filled(pill, pill.height() / 2.0, fill);
                let dot = egui::pos2(pill.left() + 10.0, pill.center().y);
                ui.painter().circle_filled(dot, 3.5, palette.modified);
                let at = egui::pos2(pill.left() + 18.0, pill.center().y - tag.size().y / 2.0);
                ui.painter().galley(at, tag, palette.ink);

                let title = transaction_title(&open.signature.message, lang);
                let font = egui::FontId::new(14.0, archibald_canvas::theme::semibold());
                let text = egui::RichText::new(title).font(font);
                ui.add(Label::new(text).truncate());
                if ui.available_width() > 240.0 {
                    let help = widgets::small(ui, lang.tr("version.in_transaction_help"));
                    ui.add(Label::new(help).truncate());
                }
            });
        });
        rest
    }

    fn new_transaction_dialog(&mut self, ctx: &Context, lang: Lang, out: &mut Vec<Action>) {
        let Some(title) = &mut self.new_transaction else {
            return;
        };
        let name = lang.tr("version.new_title");
        let close = lang.tr("app.close");
        let (begun, closed) = dialog::show(ctx, "transaction", name, close, 460.0, |ui, opened| {
            ui.add(Label::new(lang.tr("version.new_help")).wrap());
            ui.add_space(14.0);
            let id = ui.scope_id().with("title");
            let label = widgets::field_label(ui, lang.tr("version.new_name"));
            let edit = egui::TextEdit::singleline(title).hint_text(lang.tr("version.new_hint"));
            let field = widgets::text_input(ui, id, edit).labelled_by(label);
            if opened.0 {
                field.request_focus();
            }
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let ready = !title.trim().is_empty();
            dialog::buttons(ui, |ui| {
                let begin = ui.add_enabled_ui(ready, |ui| {
                    widgets::button(ui, Look::Accent, None, lang.tr("version.new_begin"))
                });
                ready && (begin.inner.clicked() || enter)
            })
        });
        if begun {
            out.push(Action::BeginTransaction(title.trim().to_owned()));
        }
        if begun || closed {
            self.new_transaction = None;
        }
    }

    fn dialogs(&mut self, ctx: &Context, env: &Env<'_>, out: &mut Vec<Action>) {
        let lang = env.lang;
        if let Some(picker) = &mut self.picker {
            match picker.show(ctx, lang) {
                Outcome::Open => {}
                Outcome::Closed => self.picker = None,
                Outcome::Picked(target) => {
                    let purpose = picker.purpose.clone();
                    self.picker = None;
                    out.push(self.picked(purpose, target));
                }
            }
        }
        if let Some(dialog) = &mut self.reference_target {
            match dialog.show(ctx, lang) {
                reference_target::Outcome::Open => {}
                reference_target::Outcome::Closed => self.reference_target = None,
                reference_target::Outcome::Picked(target) => {
                    let (graph, at) = (dialog.graph, dialog.at);
                    self.reference_target = None;
                    self.create_reference(graph, at, target, lang);
                }
            }
        }
        let session = &mut self.session;
        self.export
            .take_if(|dialog| !dialog.show(ctx, session, lang, out));
        let location = &self.session.location;
        self.ai
            .take_if(|dialog| !dialog.show(ctx, location, env.ai_server, lang, out));
        self.new_transaction_dialog(ctx, lang, out);
        let wake = waker(ctx);
        let shown = history::Shown {
            lang,
            now_ms: env.now_ms,
            wake: &wake,
        };
        self.history
            .take_if(|history| !history.show(ctx, shown, out));
        self.review
            .take_if(|dialog| !dialog.show(ctx, lang, env.now_ms, out));
        if let Some(dialog) = &mut self.boundary {
            match dialog.show(ctx, lang) {
                boundary::Outcome::Open => {}
                boundary::Outcome::Closed => self.boundary = None,
                boundary::Outcome::Picked(id) => {
                    self.boundary = None;
                    out.push(Action::Reveal(EntityId::System(id)));
                }
            }
        }
        if let Some(dialog) = &mut self.references {
            match dialog.show(ctx, lang) {
                references_dialog::Outcome::Open => {}
                references_dialog::Outcome::Closed => self.references = None,
                references_dialog::Outcome::Picked(id) => {
                    self.references = None;
                    out.push(Action::Reveal(EntityId::System(id)));
                }
            }
        }
        if self.confirm_discard {
            let title = lang.tr("banner.discard_title");
            let close = lang.tr("app.close");
            let (chosen, closed) =
                dialog::show(ctx, "discard", title, close, 440.0, |ui, opened| {
                    let count = self.session.pending().to_string();
                    ui.label(lang.tr_with("banner.discard_text", &[("n", &count)]));
                    dialog::buttons(ui, |ui| {
                        let keep = widgets::button(ui, Look::Accent, None, lang.tr("banner.keep"));
                        if opened.0 {
                            keep.request_focus();
                        }
                        let discard = lang.tr("banner.discard_confirm");
                        let discard = widgets::button(ui, Look::Outline, None, discard);
                        if discard.clicked() {
                            out.push(Action::DiscardUnwritten);
                        }
                        keep.clicked() || discard.clicked()
                    })
                });
            self.confirm_discard = !(chosen || closed);
        }
        self.pin_dialog(ctx, lang, out);
    }

    /// « Figer ce projet ? » Fermer sans répondre la laisse pour la prochaine ouverture.
    fn pin_dialog(&mut self, ctx: &Context, lang: Lang, out: &mut Vec<Action>) {
        let Some(pin) = self.pin_offer else {
            return;
        };
        let version = pin.to_string();
        let title = lang.tr_with("pin.title", &[("version", &version)]);
        let close = lang.tr("app.close");
        let (answered, closed) = dialog::show(ctx, "pin", &title, close, 480.0, |ui, opened| {
            ui.add(Label::new(lang.tr_with("pin.text", &[("version", &version)])).wrap());
            ui.add_space(6.0);
            widgets::hint(ui, lang.tr("pin.help"));
            dialog::buttons(ui, |ui| {
                let label = lang.tr_with("pin.accept", &[("version", &version)]);
                let accept = widgets::button(ui, Look::Accent, None, &label);
                if opened.0 {
                    accept.request_focus();
                }
                if accept.clicked() {
                    out.push(Action::AnswerPin(Some(pin)));
                }
                let decline = widgets::button(ui, Look::Outline, None, lang.tr("pin.decline"));
                if decline.clicked() {
                    out.push(Action::AnswerPin(None));
                }
                accept.clicked() || decline.clicked()
            })
        });
        if answered || closed {
            self.pin_offer = None;
        }
    }

    fn picked(&self, purpose: PickerPurpose, target: EntityId) -> Action {
        match (purpose, target) {
            (PickerPurpose::AddDependency { from }, EntityId::System(to)) => {
                Action::Execute(Command::Create(Entity::Dependency(Dependency {
                    id: DependencyId::new(),
                    from,
                    to,
                    description: String::new(),
                })))
            }
            (PickerPurpose::Move { nodes }, EntityId::System(to)) => Action::Execute(
                archibald_canvas::move_into(self.session.project(), &nodes, to),
            ),
            _ => Action::Reveal(target),
        }
    }

    // --- Traitement des demandes ---

    /// Valide les saisies dont le champ n'a plus le focus.
    pub fn end_frame(&mut self, ctx: &Context, lang: Lang) {
        validate_orphans(ctx, &mut self.drafts);
        self.write_ready(lang);
    }

    /// Écrit toutes les saisies, même celle du champ actif.
    pub fn write_drafts(&mut self, lang: Lang) {
        self.drafts.validate();
        self.write_ready(lang);
    }

    fn write_ready(&mut self, lang: Lang) {
        for draft in self.drafts.take_ready() {
            self.show_result();
            self.refresh(lang);
            let project = self.session.project();
            if let Some(command) = draft::command(project, &self.index.labels, &draft) {
                self.execute(command, lang);
            }
        }
    }

    /// Traite la demande, ou la rend si elle concerne l'application entière.
    pub fn handle(&mut self, action: Action, lang: Lang) -> Option<Action> {
        if self.session.read_only().is_some() && modifies(&action) {
            self.notices.refuse(lang.tr("notice.read_only"));
            return None;
        }
        if let Action::Execute(command) = action {
            // Elle a été calculée sur le projet affiché, sans la saisie en cours : la faire passer
            // après remettrait l'ancien texte.
            if self.live.is_outdated(&command, self.session.project()) {
                self.show_result();
                self.notices.refuse(lang.tr("live.outdated"));
            } else if !self.session.is_moving() {
                self.execute(command, lang);
            }
            self.write_drafts(lang);
            return None;
        }
        // Une autre action suppose que ce qui vient d'être tapé est déjà pris en compte.
        self.write_drafts(lang);
        if self.live.is_playing() {
            self.meet(&action);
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
                let path = path_to_root(self.session.project(), self.graph);
                let (possible, cue) = if action == Action::Undo {
                    (self.session.can_undo(), Cue::Undo)
                } else {
                    (self.session.can_redo(), Cue::Redo)
                };
                self.ear
                    .hear(Sound::new(if possible { cue } else { Cue::Refuse }));
                if action == Action::Undo {
                    self.session.undo();
                } else {
                    self.session.redo();
                }
                self.keep_valid(&path);
            }
            Action::NewSystem => self.create(None, lang),
            Action::NewClass => self.create(Some(NewNode::Class(ClassKind::Class)), lang),
            Action::NewNode(new) => self.create(Some(new), lang),
            Action::NewReference(at) => {
                let project = self.session.shown();
                let dialog = ReferenceTargetDialog::new(project, self.graph, at, lang);
                self.reference_target = Some(dialog);
            }
            Action::GoToTarget(reference) => self.go_to_target(reference, lang),
            Action::ShowReferences(target) => {
                let project = self.session.shown();
                self.references = Some(ReferencesDialog::new(project, target, lang));
            }
            Action::ShowBoundary => {
                self.boundary = Some(BoundaryDialog::new(self.session.shown(), lang));
            }
            Action::Refresh => self.session.refresh(),
            Action::OpenGraph(id) => self.open_graph(id),
            Action::Reveal(target) => self.reveal(target, lang),
            Action::Select(graph, selection) => {
                self.open_graph(graph);
                if let Some(node) = selection.nodes.first() {
                    self.canvas.reveal(graph, *node);
                }
                self.canvas.selection = selection;
                self.keep_valid(&[graph]);
            }
            Action::Focus(key) => {
                self.inspector_open = true;
                self.focus = Some(key);
            }
            Action::Pick(purpose) => {
                self.picker = Some(Picker::new(purpose, self.present(), lang));
            }
            Action::Zoom(zoom) => self.canvas.set_zoom(self.graph, zoom),
            Action::Fit => self.canvas.fit(self.graph),
            Action::ToggleInspector => self.inspector_open = !self.inspector_open,
            Action::ShowExport => self.export = Some(ExportDialog::new(self.graph)),
            Action::ShowAiLink => self.ai = Some(AiDialog::default()),
            Action::RetryWrites => self.session.retry(),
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
                if self.ready_to_move(lang) {
                    self.session.begin(title);
                }
            }
            Action::GoTo(place) => self.go_to(place, lang),
            Action::Watch(id) => {
                let here = self.session.transaction().map(|t| t.id);
                if here != Some(id) && self.ready_to_move(lang) {
                    self.join(id);
                }
            }
            Action::PauseLive => {
                let paused = !self.live.is_paused();
                self.live.set_paused(paused, self.now);
            }
            Action::SkipLive => {
                if self.live.is_playing() {
                    self.skip_live();
                }
            }
            Action::FollowLive => {
                self.live.set_following(true);
                if let Some(graph) = self.live.next_graph() {
                    self.look_at(graph);
                }
            }
            Action::ToggleChanges => self.panels.toggle(&self.live, self.canvas_rect),
            Action::Review(id) => {
                if self.ready_to_move(lang) {
                    self.start_review(ReviewSubject::Transaction(id));
                }
            }
            Action::Revert(commit) => {
                if self.ready_to_move(lang) {
                    self.start_review(ReviewSubject::Revert(commit));
                }
            }
            Action::ApplyReview => self.apply_review(lang),
            Action::DiscardTransaction(id) => {
                if self.ready_to_move(lang) {
                    self.session.discard_transaction(id);
                }
            }
            Action::ShowHistory => {
                if self.ready_to_move(lang) {
                    self.history = Some(History::new());
                    self.session.ask_history(None);
                }
            }
            Action::MoreHistory(before) => self.session.ask_history(before),
            Action::RevealIn(place, target) => {
                self.review = None;
                self.history = None;
                if self.session.transaction().map(|t| t.id) == place {
                    self.reveal(target, lang);
                } else {
                    self.reveal_after_move = Some(target);
                    self.go_to(place, lang);
                }
            }
            other => return Some(other),
        }
        self.refresh(lang);
        None
    }

    /// Ce que devient la lecture en cours quand l'utilisateur demande ceci.
    fn meet(&mut self, action: &Action) {
        let absent = |id: &EntityId| self.view().get(*id).is_none();
        let late = match action {
            // Pas encore arrivé dans la scène : trouvé par un point à revoir, un avis…
            Action::Reveal(target) => absent(target),
            Action::Select(_, selection) => {
                (selection.nodes.iter()).any(|node| absent(&EntityId::from(*node)))
            }
            action => needs_result(action),
        };
        if late {
            self.show_result();
            return;
        }
        match action {
            Action::Reveal(_) | Action::Select(..) | Action::GoToTarget(_) => {
                self.live.set_paused(true, self.now);
                self.live.set_following(false);
            }
            Action::OpenGraph(_) | Action::Zoom(_) | Action::Fit => {
                self.live.set_following(false);
            }
            _ => {}
        }
    }

    /// Changer de version suppose que celle-ci est écrite : sinon, le dire et rester.
    fn ready_to_move(&mut self, lang: Lang) -> bool {
        if self.session.is_moving() {
            return false;
        }
        let ready = self.session.settle(PATIENCE);
        if !ready {
            self.notices.error(lang.tr("notice.unsaved_first"));
        }
        ready
    }

    fn go_to(&mut self, place: Option<TransactionId>, lang: Lang) {
        let here = self.session.transaction().map(|t| t.id);
        if here != place && self.ready_to_move(lang) {
            self.session.switch(place);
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
        if let Some(application) = dialog.review().and_then(|r| r.application(message))
            && self.ready_to_move(lang)
        {
            self.session.apply(application);
        }
    }

    fn execute(&mut self, command: Command, lang: Lang) {
        self.show_result();
        if self.session.read_only().is_some() {
            self.notices.refuse(lang.tr("notice.read_only"));
            return;
        }
        let Some(command) = without_removed(&self.session, command) else {
            self.notices.refuse(lang.tr("notice.removed_element"));
            return;
        };
        let path = path_to_root(self.session.project(), self.graph);
        let explicit = creates_dependency(&command);
        match self.session.execute(command) {
            Ok(changes) => {
                self.brought_to = None;
                self.keep_valid(&path);
                if let Some(cue) = sounds::of_changes(&changes) {
                    let place = sounds::place_of(&changes, self.graph);
                    let pan = place.map_or(0.0, |at| self.canvas.pan_of(self.graph, at));
                    self.ear.hear(Sound::new(cue).at(pan));
                }
                if !explicit {
                    self.announce_dependencies(&changes, lang);
                }
                for change in &changes.0 {
                    if let (None, Some(Entity::MetadataField(field))) =
                        (&change.before, &change.after)
                    {
                        // Un champ neuf reste à régler : le montrer déplié.
                        self.expanded.insert(EntityId::MetadataField(field.id));
                    }
                }
            }
            Err(CommandError::NotFound(id)) if self.session.is_removed(id) => {
                self.notices.refuse(lang.tr("notice.removed_element"));
            }
            Err(error) => self.notices.error(lang.tr(error_key(&error))),
        }
        self.refresh(lang);
    }

    fn announce_dependencies(&mut self, changes: &ChangeSet, lang: Lang) {
        let project = self.session.project();
        let name = |id| display_name(lang, project.system(id).map_or("", |s| &s.name));
        let created: Vec<_> = changes
            .0
            .iter()
            .filter_map(|change| match (&change.before, &change.after) {
                (None, Some(Entity::Dependency(d))) => Some(d.clone()),
                _ => None,
            })
            .collect();
        for link in created {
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
    fn create(&mut self, new: Option<NewNode>, lang: Lang) {
        let palette = &Palette::LIGHT;
        let nothing = Findings::default();
        let findings = self.session.findings().unwrap_or(&nothing);
        let input = CanvasInput {
            project: view_of(&self.live, &self.session),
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
        let mut out = Vec::new();
        for event in events {
            if let Some(action) = self.action_of(event) {
                out.push(action);
            }
        }
        for action in out {
            // Création et nom à saisir : rien qui remonte à l'application.
            let _ = self.handle(action, lang);
        }
    }

    /// Le renvoi naît d'une seule commande, déjà tourné vers sa cible et nommé comme elle : une
    /// seule étape d'annulation.
    fn create_reference(&mut self, graph: SystemId, at: Position, target: SystemId, lang: Lang) {
        let project = self.session.project();
        let Some(aim) = project.system(target) else {
            return;
        };
        let mut reference = System::new(Some(graph), aim.name.clone(), at);
        reference.kind = SystemKind::Reference;
        reference.target = Some(target);
        let id = reference.id;
        self.execute(Command::Create(reference.into()), lang);
        if self.session.project().system(id).is_some() {
            self.reveal(EntityId::System(id), lang);
        }
    }

    /// Double-clic sur un renvoi : son système visé, dans son graphe, sélectionné et cadré.
    fn go_to_target(&mut self, reference: SystemId, lang: Lang) {
        let project = self.view();
        let target = project.resolve(reference);
        if target == reference || project.system(target).is_none() {
            self.notices.refuse(lang.tr("references.broken"));
            return;
        }
        self.reveal(EntityId::System(target), lang);
    }

    fn open_graph(&mut self, id: SystemId) {
        if id == self.graph || self.present().system(id).is_none() {
            return;
        }
        let previous = path_to_root(self.present(), self.graph);
        self.graph = id;
        self.canvas.selection = Selection::default();
        // En remontant, garder sous les yeux le système d'où l'on vient.
        if let Some(at) = previous.iter().position(|s| *s == id)
            && at > 0
        {
            let from = NodeId::System(previous[at - 1]);
            self.canvas.selection.nodes = BTreeSet::from([from]);
            self.ear.hear(Sound::new(Cue::Leave));
        } else {
            self.ear.hear(Sound::new(Cue::Enter));
        }
    }

    /// Donne le clavier au graphe, sauf si un champ l'attend déjà.
    pub fn focus_graph(&mut self) {
        if self.focus.is_none() {
            self.canvas.request_focus();
        }
    }

    fn reveal(&mut self, target: EntityId, lang: Lang) {
        let project = view_of(&self.live, &self.session);
        if project.get(target).is_none() {
            // Par exemple un élément de l'historique, supprimé depuis.
            self.notices.refuse(lang.tr("command.not_found"));
            return;
        }
        self.focus = match target {
            EntityId::Attribute(_) | EntityId::Method(_) | EntityId::Parameter(_) => {
                Some(FieldKey::new(target, Slot::Name))
            }
            EntityId::ReturnValue(_) => Some(FieldKey::new(target, Slot::Type)),
            EntityId::MetadataValue(..) => Some(FieldKey::new(target, Slot::Value)),
            EntityId::MetadataField(_) => Some(FieldKey::new(target, Slot::Name)),
            _ => None,
        };
        // Un paramètre ou un retour n'est visible que dans sa méthode dépliée.
        match target {
            EntityId::Parameter(id) => {
                let method = project.parameter(id).map(|p| p.method);
                self.expanded.extend(method.map(EntityId::Method));
            }
            EntityId::ReturnValue(method) => drop(self.expanded.insert(EntityId::Method(method))),
            _ => {}
        }
        if target != EntityId::System(project.root()) {
            self.inspector_open = true;
        }
        if let EntityId::Dependency(id) = target {
            if let Some(graph) = project.dependency(id).map(|d| common_graph(project, d)) {
                self.open_graph(graph);
                self.canvas.reveal_dependency(graph, id);
            }
            return;
        }
        match node_of(project, target) {
            Some((graph, node)) => {
                self.open_graph(graph);
                self.canvas.reveal(graph, node);
                self.canvas.selection = Selection {
                    nodes: BTreeSet::from([node]),
                    dependency: None,
                };
                self.focus_graph();
            }
            // La racine n'est un nœud nulle part : l'inspecteur la montre quand rien n'est choisi.
            None if project.get(target).is_some() => {
                let root = project.root();
                self.open_graph(root);
                self.canvas.selection = Selection::default();
                self.inspector_open = true;
            }
            None => {}
        }
    }
}

/// Retire d'une demande sur plusieurs éléments ceux que la transaction a déjà supprimés. `None` s'il
/// ne reste rien à faire.
fn without_removed(session: &Session, command: Command) -> Option<Command> {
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

/// L'utilisateur fait quelque chose, et ne bouge pas seulement la souris.
fn is_touch(event: &egui::Event) -> bool {
    use egui::Event;
    matches!(
        event,
        Event::Key { .. } | Event::Text(_) | Event::PointerButton { .. } | Event::Paste(_)
    )
}

fn ai_working(title: &str, lang: Lang) -> String {
    let name = transaction_title(title, lang);
    lang.tr_with("live.working", &[("name", name)])
}

/// L'utilisateur agit dans ce panneau : un appui, ou une touche dans un champ qui a le focus.
fn is_used(ui: &Ui, panel: Rect) -> bool {
    // Le bord se tire pour changer la largeur.
    let inside = panel.with_min_x(panel.left() + 5.0);
    let (pressed, typed) = ui.input(|i| {
        let at = i.pointer.interact_pos().filter(|_| i.pointer.any_pressed());
        let typed = i.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Text(_)
                    | egui::Event::Paste(_)
                    | egui::Event::Cut
                    | egui::Event::Ime(_)
            ) || matches!(
                // Ctrl+Maj : un raccourci, comme la pause, et non une saisie.
                event,
                egui::Event::Key { pressed: true, modifiers, .. }
                    if !(modifiers.command && modifiers.shift)
            )
        });
        (at.is_some_and(|at| inside.contains(at)), typed)
    });
    let focused = || {
        let id = ui.memory(|m| m.focused())?;
        ui.ctx().read_response(id)
    };
    pressed || (typed && focused().is_some_and(|r| inside.contains_rect(r.rect)))
}

pub fn transaction_title(title: &str, lang: Lang) -> &str {
    match title.trim() {
        "" => lang.tr("version.untitled"),
        title => title,
    }
}

/// Plus petit système qui contient les deux bouts de la dépendance : son graphe la montre.
fn common_graph(project: &Project, link: &Dependency) -> SystemId {
    project
        .ancestors_or_self(link.from)
        .skip(1)
        .map(|s| s.id)
        .find(|id| project.is_ancestor_or_self(*id, link.to))
        .unwrap_or_else(|| project.root())
}

fn creates_dependency(command: &Command) -> bool {
    match command {
        Command::Create(Entity::Dependency(_)) => true,
        Command::Batch(commands) => commands.iter().any(creates_dependency),
        _ => false,
    }
}

/// Ce qui changerait le projet : refusé, avec une explication, quand il est en lecture seule.
fn modifies(action: &Action) -> bool {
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
            | Action::Pick(PickerPurpose::AddDependency { .. } | PickerPurpose::Move { .. })
    )
}

/// Ce qui porte sur le vrai projet, et non sur ce que la lecture en montre encore.
fn needs_result(action: &Action) -> bool {
    modifies(action)
        || matches!(
            action,
            Action::Focus(_)
                | Action::GoTo(_)
                | Action::Watch(_)
                | Action::Review(_)
                | Action::RevealIn(..)
                | Action::ShowHistory
                | Action::ShowExport
                | Action::ShowBoundary
                | Action::ShowReferences(_)
                | Action::DiscardUnwritten
        )
}

fn error_key(error: &CommandError) -> &'static str {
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
    }
}

/// Redessine l'interface quand un calcul fait à part est prêt.
fn waker(ctx: &Context) -> Waker {
    let ctx = ctx.clone();
    Arc::new(move || ctx.request_repaint())
}

/// Nœuds de ce graphe où se voit cette entité : elle-même, ou les deux bouts d'une dépendance.
fn nodes_shown(project: &Project, graph: SystemId, id: EntityId) -> Vec<NodeId> {
    match id {
        EntityId::System(id) => vec![NodeId::System(id)],
        EntityId::Class(id) => vec![NodeId::Class(id)],
        EntityId::Dependency(id) => {
            let ends = project.dependency(id).map(|d| [d.from, d.to]);
            let ends = ends.into_iter().flatten();
            ends.filter_map(|end| project.visible_in(graph, end))
                .map(NodeId::System)
                .collect()
        }
        _ => Vec::new(),
    }
}
