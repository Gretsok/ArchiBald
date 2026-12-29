//! Disposition de l'écran : barre, graphe, inspecteur, cartouche.

use super::{CachedLabels, Editor, EditorEnv, current_project, displayed_project};
use crate::{
    action::Action,
    draft::{EditedProperty, FieldKey},
    inspector::{InspectedSubject, InspectorView},
    replay_bar::ReplayBar,
    session::analysis::Findings,
    settings::OutsideChangesDisplay,
    sounds,
    status_bar::{self, StatusBar},
    text_field::FieldEditing,
    top_bar::{self, TopBar},
};
use archibald_canvas::{
    CanvasEvent, CanvasInput, Selection,
    theme::{Palette, motion::QUICK_DURATION},
};
use archibald_core::{EntityId, SystemId, SystemKind};
use archibald_i18n::Lang;
use egui::{Key, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, vec2};

const MIN_INSPECTOR_WIDTH: f32 = 270.0;

const MAX_INSPECTOR_WIDTH: f32 = 560.0;

impl Editor {
    pub fn show(&mut self, ui: &mut Ui, env: &EditorEnv<'_>, out: &mut Vec<Action>) {
        if self.session.is_moving() {
            // Le projet affiché va être remplacé : une modification faite d'ici là annulerait le
            // changement de version. Sans voile, qui clignoterait le temps d'une lecture.
            ui.disable();
            ui.set_opacity(1.0);
        }
        if !self.local_paths_configured {
            // Où mènent les chemins locaux : un fichier SQLite en a, une base partagée non.
            crate::inspector::set_project_location(ui.ctx(), &self.session.location);
            self.local_paths_configured = true;
        }
        self.motion = env.settings.motion.is_on();
        self.wheel = env.settings.wheel.canvas_mode();
        self.effects = env.settings.effects.canvas_level();
        self.now = ui.input(|i| i.time);
        self.replay.set_speed(env.settings.live_speed, self.now);
        self.replay_enabled = self.motion && env.settings.live == OutsideChangesDisplay::Replay;
        self.follow_ai = env.settings.follow_ai;
        if !self.replay_enabled {
            self.show_actual_project();
        }
        let full = ui.max_rect();
        let palette = Palette::of(ui.ctx());
        ui.painter().rect_filled(full, 0.0, palette.panel);

        let (bar, rest) = full.split_top_bottom_at_y(full.top() + top_bar::TOP_BAR_HEIGHT);
        TopBar {
            session: &self.session,
            project: self.current_project(),
            graph: self.graph,
            lang: env.lang,
            settings: env.settings,
            inspector_open: self.inspector_open,
            versions: env.can_reopen,
            has_changes: !self.replay.changes().is_empty(),
        }
        .show(ui, bar, out);

        let rest = self.status_banner(ui, rest, env, out);
        let rest = self.transaction_strip(ui, rest, env.lang, out);
        let (middle, block) =
            rest.split_top_bottom_at_y(rest.bottom() - status_bar::STATUS_BAR_HEIGHT);

        // L'ordre d'affichage est aussi l'ordre de tabulation : graphe, inspecteur, cartouche.
        let (graph, inspector) = self.split_inspector(middle);
        self.canvas_rect = graph;
        self.show_canvas(ui, graph, palette, env.lang, out);
        if let Some(inspector) = inspector {
            if self.replay.is_playing() && is_user_acting_in(ui, inspector) {
                // On ne modifie que ce qui est vraiment là.
                self.show_actual_project();
                ui.ctx().request_repaint();
            }
            self.inspector_splitter(ui, middle, inspector, env.lang);
            ui.scope(|ui| {
                if self.session.read_only().is_some() {
                    // Rien n'y serait gardé ; le bandeau dit pourquoi. Le texte reste lisible.
                    ui.disable();
                    ui.set_opacity(1.0);
                }
                self.show_inspector(ui, inspector, palette, env.lang, out);
            });
        }
        StatusBar {
            session: &self.session,
            shown: self.current_project(),
            graph: self.graph,
            zoom: self.canvas.zoom(self.graph),
            diagnostics: self.session.findings().map(|f| f.diagnostics.as_slice()),
            lang: env.lang,
            now_ms: env.now_ms,
        }
        .show(ui, block, out);

        let ctx = ui.ctx().clone();
        let project = displayed_project(&self.replay, &self.session);
        let bar = ReplayBar {
            replay: &self.replay,
            lang: env.lang,
            graph,
            exists: &|id| project.entity(id).is_some(),
        };
        let free = bar.show(&ctx, &mut self.change_list, out);
        self.canvas.set_clear_area(free.uncovered);
        let width = free.notice_width.max(260.0);
        out.extend(self.notices.show(&ctx, free.notice_bottom, width));
        self.dialogs(&ctx, env, out);
    }

    fn split_inspector(&self, middle: Rect) -> (Rect, Option<Rect>) {
        if !self.inspector_open {
            return (middle, None);
        }
        // Laisser au moins un tiers au graphe, même en petite fenêtre agrandie.
        let most = MAX_INSPECTOR_WIDTH.min(middle.width() * 0.66);
        let width = self
            .inspector_width
            .clamp(MIN_INSPECTOR_WIDTH.min(most), most);
        let (graph, inspector) = middle.split_left_right_at_x(middle.right() - width);
        (graph, Some(inspector))
    }

    /// Bord de l'inspecteur : se tire à la souris, ou se déplace aux flèches une fois au focus.
    fn inspector_splitter(&mut self, ui: &mut Ui, middle: Rect, inspector: Rect, lang: Lang) {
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
            self.inspector_width = width.clamp(MIN_INSPECTOR_WIDTH, MAX_INSPECTOR_WIDTH);
        }
        let palette = Palette::of(ui.ctx());
        let active = response.hovered() || response.dragged() || response.has_focus();
        if active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        ui.painter()
            .vline(x, middle.y_range(), Stroke::new(1.0, palette.separator));
        let lit = crate::motion::toggle_progress(ui.ctx(), id.with("lit"), active, QUICK_DURATION);
        if lit > 0.0 {
            // Une poignée apparaît au milieu du bord.
            let grip = Rect::from_center_size(
                egui::pos2(x, middle.center().y),
                vec2(4.0, 28.0 + 12.0 * lit),
            );
            ui.painter()
                .rect_filled(grip, 2, palette.project_type.gamma_multiply(lit));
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
            project: displayed_project(&self.replay, &self.session),
            graph: self.graph,
            palette,
            lang,
            flagged: &findings.flagged,
            marks: self.replay.marks().unwrap_or(&findings.marks),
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
        let steered = self.canvas.take_view_moved_by_user();
        if self.replay.is_playing() {
            let selection = &self.canvas.selection;
            let kept = selection.nodes.is_subset(&selected.nodes)
                && (selection.dependency.is_none() || selection.dependency == selected.dependency);
            if !kept {
                // On regarde quelque chose de près : rien ne bouge plus autour.
                self.replay.set_paused(true, self.now);
            }
            if steered {
                self.replay.set_following(false);
            }
        }
        for felt in self.canvas.take_reported_gestures() {
            self.sound
                .offer(sounds::gesture_sound(felt, self.session.project()));
        }
        out.extend(
            events
                .into_iter()
                .filter_map(|e| self.action_for_canvas_event(e)),
        );
    }

    /// `None` : rien à faire pour l'instant.
    pub(super) fn action_for_canvas_event(&self, event: CanvasEvent) -> Option<Action> {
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
                let parent = self
                    .current_project()
                    .system(self.graph)
                    .and_then(|s| s.parent);
                Action::OpenGraph(parent.unwrap_or(self.graph))
            }
            CanvasEvent::Rename(EntityId::Dependency(id)) => Action::Focus(FieldKey::new(
                EntityId::Dependency(id),
                EditedProperty::Description,
            )),
            CanvasEvent::Rename(id) => Action::Focus(FieldKey::new(id, EditedProperty::Name)),
            CanvasEvent::OpenReferenceTarget(id) => Action::GoToTarget(id),
            CanvasEvent::ShowReferences(id) => Action::ShowReferences(id),
            CanvasEvent::NewReference(at) => Action::NewReference(at),
        })
    }

    fn is_reference(&self, id: SystemId) -> bool {
        let project = self.displayed_project();
        project
            .system(id)
            .is_some_and(|s| s.kind == SystemKind::Reference)
    }

    /// La sélection, sans ce qui n'est montré que pour mémoire.
    fn without_removed_elements(&self, selection: &Selection) -> Selection {
        let mut selection = selection.clone();
        let project = self.current_project();
        let exists = |id: EntityId| project.entity(id).is_some() && !self.is_removed(id);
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
        let existing = self.without_removed_elements(selection);
        let subject = if existing == Selection::default() && *selection != existing {
            InspectedSubject::Removed(selection.clone())
        } else {
            InspectedSubject::from_selection(&existing, self.graph)
        };
        // Pendant une lecture, l'inspecteur ne montre que ce qui est déjà arrivé.
        let labels = match self.replay.scene() {
            Some(scene) => {
                let key = (self.replay.scene_version(), lang);
                let new = || CachedLabels::new(scene, key);
                let cached = self.scene_labels.get_or_insert_with(new);
                cached.refresh(scene, key);
                &*cached
            }
            None => {
                self.scene_labels = None;
                &self.labels
            }
        };
        let uses = match &subject {
            InspectedSubject::Dependency(id) => {
                let key = match self.replay.scene() {
                    Some(_) => (self.replay.scene_version(), true, *id),
                    None => (self.session.epoch(), false, *id),
                };
                let project = current_project(&self.replay, &self.session);
                if self.uses.as_ref().is_none_or(|cached| cached.key != key) {
                    self.uses = Some(super::CachedUses::new(project, key));
                }
                self.uses.as_ref().map_or(&[][..], |cached| &cached.uses)
            }
            _ => &[],
        };
        let mut view = InspectorView {
            project: current_project(&self.replay, &self.session),
            shown: displayed_project(&self.replay, &self.session),
            labels: &labels.labels,
            lang,
            palette,
            fields: FieldEditing {
                drafts: &mut self.drafts,
                focus: &mut self.focus,
            },
            expanded: &mut self.expanded,
            uses,
            out,
        };
        let inner = rect.with_min_x(rect.left() + 1.0);
        let builder = UiBuilder::new().id_salt("inspector").max_rect(inner);
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            view.show(ui, &subject);
        });
    }
}

/// L'utilisateur agit dans ce panneau : un appui, ou une touche dans un champ qui a le focus.
fn is_user_acting_in(ui: &Ui, panel: Rect) -> bool {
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
