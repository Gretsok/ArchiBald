//! Fenêtres ouvertes par-dessus l'écran.

use super::{Editor, EditorEnv};
use crate::{
    action::{Action, PickerPurpose},
    app::repaint_waker,
    boundary, dialog, history, models,
    picker::{Outcome, Picker},
    reference_target, references_dialog,
    widgets::{self, ButtonStyle},
};
use archibald_core::{Command, Dependency, DependencyId, Entity, EntityId};
use archibald_i18n::Lang;
use egui::{Context, Key, Label};

impl Editor {
    pub fn has_dialog(&self) -> bool {
        self.picker.is_some()
            || self.export.is_some()
            || self.ai.is_some()
            || self.confirm_discard
            || self.pin_offer.is_some()
            || self.history.is_some()
            || self.review.is_some()
            || self.boundary.is_some()
            || self.models.is_some()
            || self.references.is_some()
            || self.reference_target.is_some()
            || self.new_transaction.is_some()
    }

    /// Une fenêtre où l'on travaille sur le projet : il ne doit pas s'y rejouer autre chose.
    pub(super) fn is_editing_in_dialog(&self) -> bool {
        let searching = |p: &Picker| p.purpose == PickerPurpose::Search;
        let reading = self.ai.is_some() || self.picker.as_ref().is_some_and(searching);
        self.has_dialog() && !reading
    }

    pub(super) fn dialogs(&mut self, ctx: &Context, env: &EditorEnv<'_>, out: &mut Vec<Action>) {
        let lang = env.lang;
        if let Some(picker) = &mut self.picker {
            match picker.show(ctx, lang) {
                Outcome::Open => {}
                Outcome::Closed => self.picker = None,
                Outcome::Picked(target) => {
                    let purpose = picker.purpose.clone();
                    self.picker = None;
                    out.push(self.action_for_picked(purpose, target));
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
        let wake = repaint_waker(ctx);
        let shown = history::HistoryEnv {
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
        if let Some(dialog) = &mut self.models {
            match dialog.show(ctx, self.session.project(), &self.labels.labels, lang) {
                models::Outcome::Open => {}
                models::Outcome::Closed => self.models = None,
                models::Outcome::Picked(id) => {
                    self.models = None;
                    out.push(Action::Reveal(id));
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
        self.discard_unwritten_dialog(ctx, lang, out);
        self.pin_dialog(ctx, lang, out);
    }

    fn new_transaction_dialog(&mut self, ctx: &Context, lang: Lang, out: &mut Vec<Action>) {
        let Some(title) = &mut self.new_transaction else {
            return;
        };
        let name = lang.tr("version.new_title");
        let close = lang.tr("app.close");
        let (begun, closed) =
            dialog::show_dialog(ctx, "transaction", name, close, 460.0, |ui, opened| {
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
                dialog::button_row(ui, |ui| {
                    let begin = ui.add_enabled_ui(ready, |ui| {
                        widgets::button(ui, ButtonStyle::Accent, None, lang.tr("version.new_begin"))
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

    fn discard_unwritten_dialog(&mut self, ctx: &Context, lang: Lang, out: &mut Vec<Action>) {
        if self.confirm_discard {
            let title = lang.tr("banner.discard_title");
            let close = lang.tr("app.close");
            let (chosen, closed) =
                dialog::show_dialog(ctx, "discard", title, close, 440.0, |ui, opened| {
                    let count = self.session.unwritten_count().to_string();
                    ui.label(lang.tr_with("banner.discard_text", &[("n", &count)]));
                    dialog::button_row(ui, |ui| {
                        let keep =
                            widgets::button(ui, ButtonStyle::Accent, None, lang.tr("banner.keep"));
                        if opened.0 {
                            keep.request_focus();
                        }
                        let discard = lang.tr("banner.discard_confirm");
                        let discard = widgets::button(ui, ButtonStyle::Outline, None, discard);
                        if discard.clicked() {
                            out.push(Action::DiscardUnwritten);
                        }
                        keep.clicked() || discard.clicked()
                    })
                });
            self.confirm_discard = !(chosen || closed);
        }
    }

    /// « Figer ce projet ? » Fermer sans répondre la laisse pour la prochaine ouverture.
    fn pin_dialog(&mut self, ctx: &Context, lang: Lang, out: &mut Vec<Action>) {
        let Some(pin) = self.pin_offer else {
            return;
        };
        let version = pin.to_string();
        let title = lang.tr_with("pin.title", &[("version", &version)]);
        let close = lang.tr("app.close");
        let (answered, closed) =
            dialog::show_dialog(ctx, "pin", &title, close, 480.0, |ui, opened| {
                ui.add(Label::new(lang.tr_with("pin.text", &[("version", &version)])).wrap());
                ui.add_space(6.0);
                widgets::hint(ui, lang.tr("pin.help"));
                dialog::button_row(ui, |ui| {
                    let label = lang.tr_with("pin.accept", &[("version", &version)]);
                    let accept = widgets::button(ui, ButtonStyle::Accent, None, &label);
                    if opened.0 {
                        accept.request_focus();
                    }
                    if accept.clicked() {
                        out.push(Action::AnswerPin(Some(pin)));
                    }
                    let decline =
                        widgets::button(ui, ButtonStyle::Outline, None, lang.tr("pin.decline"));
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

    fn action_for_picked(&self, purpose: PickerPurpose, target: EntityId) -> Action {
        match (purpose, target) {
            (PickerPurpose::AddDependency { from }, EntityId::System(to)) => {
                Action::Execute(Command::Create(Entity::Dependency(Dependency {
                    id: DependencyId::new(),
                    from,
                    to,
                    description: String::new(),
                    linked: Vec::new(),
                })))
            }
            (PickerPurpose::Move { nodes }, EntityId::System(to)) => Action::Execute(
                archibald_canvas::move_into_system_command(self.session.project(), &nodes, to),
            ),
            (PickerPurpose::LinkToDependency(id), target) => {
                let dependency = self.session.project().dependency(id);
                dependency.map_or(Action::Reveal(target), |dependency| {
                    let mut dependency = dependency.clone();
                    dependency.linked.push(target);
                    Action::Execute(Command::Update(dependency.into()))
                })
            }
            _ => Action::Reveal(target),
        }
    }
}
