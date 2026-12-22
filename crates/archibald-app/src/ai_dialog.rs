//! Fenêtre « Connecter une IA » : des textes à copier, rien n'est configuré à la place de
//! l'utilisateur.

use crate::{
    action::Action,
    ai_link::{Access, AiLink},
    dialog,
    widgets::{self, ButtonStyle},
};
use archibald_canvas::theme::Palette;
use archibald_i18n::Lang;
use archibald_store::{Location, PASSWORD_VARIABLE};
use egui::{Context, TextEdit, TextStyle, Ui};
use std::path::Path;

#[derive(Default)]
pub struct AiDialog {
    read_only: bool,
    allow_apply: bool,
}

impl AiDialog {
    /// Faux quand la fenêtre doit se fermer.
    pub fn show(
        &mut self,
        ctx: &Context,
        location: &Location,
        server: Option<&Path>,
        lang: Lang,
        out: &mut Vec<Action>,
    ) -> bool {
        let title = lang.tr("ai.title");
        let close = lang.tr("app.close");
        let ((), closed) = dialog::show_dialog(ctx, "ai", title, close, 620.0, |ui, opened| {
            ui.label(lang.tr("ai.intro"));
            ui.add_space(10.0);
            widgets::caution(ui, lang.tr("ai.trust"));
            ui.add_space(12.0);
            let Some(server) = server else {
                widgets::alert(ui, lang.tr("ai.no_server"));
                return;
            };
            if !server.is_file() {
                let path = server.display().to_string();
                widgets::alert(ui, &lang.tr_with("ai.missing_server", &[("path", &path)]));
                ui.add_space(4.0);
            }
            let read_only = widgets::checkbox(ui, &mut self.read_only, lang.tr("ai.read_only"))
                .on_hover_text(lang.tr("ai.read_only_help"));
            if opened.0 {
                read_only.request_focus();
            }
            // Sans droit d'écrire, il n'y a rien à appliquer.
            self.allow_apply &= !self.read_only;
            ui.add_enabled_ui(!self.read_only, |ui| {
                widgets::checkbox(ui, &mut self.allow_apply, lang.tr("ai.allow_apply"));
            });
            if self.allow_apply {
                widgets::hint(ui, lang.tr("ai.allow_apply_help"));
            } else if !self.read_only {
                widgets::hint(ui, lang.tr("ai.terminal_help"));
            }
            let access = match (self.read_only, self.allow_apply) {
                (true, _) => Access::ReadOnly,
                (false, true) => Access::Apply,
                (false, false) => Access::Propose,
            };
            let link = AiLink::new(server, location, access);
            let shell = lang.tr(if cfg!(windows) {
                "ai.powershell"
            } else {
                "ai.terminal"
            });
            let title = format!("Claude Code ({shell})");
            if let Some(command) = link.claude_code_command() {
                copyable_text(ui, lang, &title, "Claude Code", &command, out);
            } else {
                ui.add_space(10.0);
                ui.label(widgets::small_text(ui, title));
                widgets::alert(ui, lang.tr("ai.unsafe_path"));
            }
            let json = link.claude_desktop_json();
            copyable_text(ui, lang, "Claude Desktop", "Claude Desktop", &json, out);
            if matches!(location, Location::Postgres(_)) {
                ui.add_space(6.0);
                let variable = [("variable", PASSWORD_VARIABLE)];
                ui.label(lang.tr_with("ai.password", &variable));
            }
        });
        !closed
    }
}

/// Texte à copier tel quel : son titre, le bouton qui le copie, puis le texte en police fixe.
fn copyable_text(
    ui: &mut Ui,
    lang: Lang,
    title: &str,
    tool: &str,
    text: &str,
    out: &mut Vec<Action>,
) {
    ui.add_space(16.0);
    let palette = Palette::of(ui.ctx());
    let copy = lang.tr_with("ai.copy_for", &[("name", tool)]);
    let font = TextStyle::Button.resolve(ui.style());
    let width = ui
        .painter()
        .layout_no_wrap(copy.clone(), font, palette.text)
        .size()
        .x
        + 28.0;
    let label = widgets::row_with_trailing_control(
        ui,
        out,
        width,
        |_, ui| widgets::field_label(ui, title),
        |out, ui| {
            if widgets::button(ui, ButtonStyle::Outline, None, &copy).clicked() {
                out.push(Action::Copy(text.to_owned()));
            }
        },
    );
    ui.add_space(4.0);
    let mut shown = text;
    let edit = TextEdit::multiline(&mut shown)
        .font(TextStyle::Monospace)
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        .frame(
            egui::Frame::new()
                .fill(palette.field)
                .stroke(egui::Stroke::new(1.0, palette.separator))
                .corner_radius(archibald_canvas::theme::RADIUS_CONTROL)
                .inner_margin(egui::Margin::symmetric(12, 10)),
        );
    ui.add(edit).labelled_by(label);
}
