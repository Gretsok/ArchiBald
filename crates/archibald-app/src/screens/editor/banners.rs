//! Bandeaux posés sous la barre : écriture impossible, lecture seule, transaction ouverte.

use super::{Editor, EditorEnv, title_or_untitled};
use crate::{
    action::Action,
    icons::Icon,
    session::ReadOnly,
    widgets::{self, ButtonStyle},
};
use archibald_canvas::theme::{Palette, semibold_font};
use archibald_i18n::Lang;
use archibald_store::Location;
use egui::{FontId, Label, Rect, RichText, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

/// Hauteur du rappel « dans une transaction ».
const TRANSACTION_STRIP_HEIGHT: f32 = 48.0;

impl Editor {
    /// Échec d'écriture : reste affiché tant que tout n'est pas écrit. Renvoie la place restante.
    pub(super) fn status_banner(
        &self,
        ui: &mut Ui,
        rect: Rect,
        env: &EditorEnv<'_>,
        out: &mut Vec<Action>,
    ) -> Rect {
        let lang = env.lang;
        let palette = Palette::of(ui.ctx());
        let read_only = self.session.read_only();
        let failure = self.session.write_failure();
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
                    let mut frame = widgets::tinted_frame(palette, tone);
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
                                (None, Some(failure)) => {
                                    self.write_failure_text(ui, failure, lang, out)
                                }
                                (None, None) => {}
                            });
                        });
                    });
                });
        });
        let bottom = shown.response.rect.bottom();
        ui.painter()
            .hline(rect.x_range(), bottom, Stroke::new(1.0, palette.separator));
        rect.with_min_y(bottom + 1.0)
    }

    /// Pourquoi rien ne peut être modifié, et comment en sortir.
    fn read_only_text(
        &self,
        ui: &mut Ui,
        read_only: ReadOnly,
        env: &EditorEnv<'_>,
        out: &mut Vec<Action>,
    ) {
        let lang = env.lang;
        let (title, text) = match read_only {
            ReadOnly::Outdated => ("banner.read_only_old", "banner.read_only_old_text"),
            ReadOnly::Newer { .. } => ("banner.read_only_newer", "banner.read_only_newer_text"),
        };
        banner_title(ui, lang.tr(title));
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
            if widgets::button(ui, ButtonStyle::Outline, None, lang.tr(label)).clicked() {
                out.push(action);
            }
        }
    }

    fn write_failure_text(
        &self,
        ui: &mut Ui,
        failure: &crate::session::backend::Failure,
        lang: Lang,
        out: &mut Vec<Action>,
    ) {
        let count = self.session.unwritten_count().to_string();
        let key = if self.session.unwritten_count() == 1 {
            "banner.unwritten_one"
        } else {
            "banner.unwritten_many"
        };
        banner_title(ui, &lang.tr_with(key, &[("n", &count)]));
        ui.add(Label::new(lang.tr(failure.message_key())).wrap());
        if !failure.detail.is_empty() {
            let detail = widgets::small_text(ui, &failure.detail);
            ui.add(Label::new(detail).truncate());
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let retry = lang.tr("banner.retry");
            if widgets::button(ui, ButtonStyle::Outline, Some(Icon::Sync), retry).clicked() {
                out.push(Action::RetryWrites);
            }
            let discard = lang.tr("banner.discard");
            if widgets::button(ui, ButtonStyle::Quiet, None, discard).clicked() {
                out.push(Action::AskDiscardUnwritten);
            }
        });
    }

    /// Rappel permanent que l'on n'est pas dans la version principale. Renvoie la place restante.
    pub(super) fn transaction_strip(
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
        let (strip, rest) = rect.split_top_bottom_at_y(rect.top() + TRANSACTION_STRIP_HEIGHT);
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
            let review =
                widgets::button_with(ui, ButtonStyle::Accent, Some(Icon::Check), review, false);
            if review.clicked() {
                out.push(Action::Review(open.id));
            }
            let back = lang.tr("version.back_to_main");
            let back =
                widgets::button_with(ui, ButtonStyle::Quiet, Some(Icon::ArrowLeft), back, compact);
            if back.clicked() {
                out.push(Action::SwitchVersion(None));
            }
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            ui.with_layout(layout, |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                transaction_tag(ui, palette, lang.tr("version.transaction"));
                let title = title_or_untitled(&open.signature.message, lang);
                ui.add(Label::new(semibold_text(title)).truncate());
                if ui.available_width() > 240.0 {
                    let help = widgets::small_text(ui, lang.tr("version.in_transaction_help"));
                    ui.add(Label::new(help).truncate());
                }
            });
        });
        rest
    }
}

fn semibold_text(text: &str) -> RichText {
    RichText::new(text).font(FontId::new(14.0, semibold_font()))
}

/// Titre d'un bandeau, lu aussitôt par un lecteur d'écran : l'utilisateur doit savoir sans attendre
/// que ce qu'il fait n'est pas gardé.
fn banner_title(ui: &mut Ui, title: &str) {
    let title = ui.add(Label::new(semibold_text(title)).wrap());
    ui.ctx().accesskit_node_builder(title.id, |node| {
        node.set_live(egui::accesskit::Live::Assertive);
    });
}

/// Pastille « Transaction ».
fn transaction_tag(ui: &mut Ui, palette: &Palette, text: &str) {
    let font = FontId::new(12.0, semibold_font());
    let text = (ui.painter()).layout_no_wrap(text.to_owned(), font, palette.text);
    let size = text.size() + vec2(26.0, 8.0);
    let (pill, _) = ui.allocate_exact_size(size, Sense::hover());
    let fill = palette.panel.lerp_to_gamma(palette.modified, 0.16);
    ui.painter().rect_filled(pill, pill.height() / 2.0, fill);
    let dot = pos2(pill.left() + 10.0, pill.center().y);
    ui.painter().circle_filled(dot, 3.5, palette.modified);
    let at = pos2(pill.left() + 18.0, pill.center().y - text.size().y / 2.0);
    ui.painter().galley(at, text, palette.text);
}
