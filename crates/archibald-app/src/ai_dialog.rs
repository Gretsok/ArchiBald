//! Fenêtre « Connecter une IA » : des textes à copier, rien n'est configuré à la place de
//! l'utilisateur.

use crate::{
    action::Action,
    ai_link::{Access, AiLink, PASSWORD_VARIABLE},
    dialog,
    widgets::{self, Look},
};
use archibald_i18n::Lang;
use archibald_store::Location;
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
        let ((), closed) = dialog::show(ctx, "ai", title, close, 620.0, |ui, opened| {
            ui.label(lang.tr("ai.intro"));
            ui.add_space(4.0);
            widgets::alert(ui, lang.tr("ai.trust"));
            ui.add_space(4.0);
            let Some(server) = server else {
                widgets::alert(ui, lang.tr("ai.no_server"));
                return;
            };
            if !server.is_file() {
                let path = server.display().to_string();
                widgets::alert(ui, &lang.tr_with("ai.missing_server", &[("path", &path)]));
                ui.add_space(4.0);
            }
            let read_only = ui
                .checkbox(&mut self.read_only, lang.tr("ai.read_only"))
                .on_hover_text(lang.tr("ai.read_only_help"));
            if opened.0 {
                read_only.request_focus();
            }
            // Sans droit d'écrire, il n'y a rien à appliquer.
            self.allow_apply &= !self.read_only;
            let apply = egui::Checkbox::new(&mut self.allow_apply, lang.tr("ai.allow_apply"));
            ui.add_enabled(!self.read_only, apply);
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
                block(ui, lang, &title, "Claude Code", &command, out);
            } else {
                ui.add_space(10.0);
                ui.label(widgets::small(ui, title));
                widgets::alert(ui, lang.tr("ai.unsafe_path"));
            }
            let json = link.claude_desktop_json();
            block(ui, lang, "Claude Desktop", "Claude Desktop", &json, out);
            if matches!(location, Location::Postgres(_)) {
                ui.add_space(6.0);
                let variable = [("variable", PASSWORD_VARIABLE)];
                ui.label(lang.tr_with("ai.password", &variable));
            }
        });
        !closed
    }
}

fn block(ui: &mut Ui, lang: Lang, title: &str, tool: &str, text: &str, out: &mut Vec<Action>) {
    ui.add_space(10.0);
    let label = widgets::field_label(ui, title);
    let mut shown = text;
    let edit = TextEdit::multiline(&mut shown)
        .font(TextStyle::Monospace)
        .desired_rows(1)
        .desired_width(f32::INFINITY);
    ui.add(edit).labelled_by(label);
    let copy = lang.tr_with("ai.copy_for", &[("name", tool)]);
    if widgets::button(ui, Look::Outline, None, &copy).clicked() {
        out.push(Action::Copy(text.to_owned()));
    }
}
