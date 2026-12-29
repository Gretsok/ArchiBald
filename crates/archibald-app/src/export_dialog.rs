//! Fenêtre d'export : ce que l'IA lira, avant de le copier ou de l'enregistrer.

use crate::{
    action::Action,
    dialog::{self, JustOpened},
    icons::Icon,
    session::{
        Session,
        analysis::{ExportFormat, ExportSpec},
    },
    widgets::{self, ButtonStyle},
};
use archibald_core::SystemId;
use archibald_export::display_name;
use archibald_i18n::Lang;
use egui::{Context, ScrollArea, TextEdit, TextStyle, Ui};

/// Octets montrés dans l'aperçu : au-delà, afficher le texte bloquerait l'interface à chaque image.
const PREVIEW_BYTES: usize = 60_000;

pub struct ExportDialog {
    /// Système ouvert quand la fenêtre a été demandée.
    open: SystemId,
    whole_project: bool,
    format: ExportFormat,
    /// Dernier export demandé, et pour quelle époque du projet : il n'est redemandé que si l'un
    /// des deux change.
    asked: Option<(ExportSpec, u64)>,
}

impl ExportDialog {
    pub fn new(open: SystemId) -> Self {
        Self {
            open,
            whole_project: true,
            format: ExportFormat::Markdown,
            asked: None,
        }
    }

    /// Faux quand la fenêtre doit se fermer.
    pub fn show(
        &mut self,
        ctx: &Context,
        session: &mut Session,
        lang: Lang,
        out: &mut Vec<Action>,
    ) -> bool {
        let title = lang.tr("export_dialog.title");
        let close = lang.tr("app.close");
        let ((), closed) = dialog::show_dialog(ctx, "export", title, close, 760.0, |ui, opened| {
            self.show_content(ui, session, lang, opened, out);
        });
        !closed
    }

    fn show_content(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        lang: Lang,
        JustOpened(just_opened): JustOpened,
        out: &mut Vec<Action>,
    ) {
        let project = session.project();
        let can_scope = self.open != project.root() && project.system(self.open).is_some();
        if !can_scope {
            self.whole_project = true;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(24.0, 12.0);
            ui.vertical(|ui| {
                widgets::field_label(ui, lang.tr("export_dialog.scope"));
                let whole = lang.tr("export_dialog.whole");
                let name = project.system(self.open).map_or("", |s| &s.name);
                let name = display_name(lang, name);
                let mut options = vec![(true, whole)];
                if can_scope {
                    options.push((false, name.as_str()));
                }
                let id = ui.scope_id().with("scope");
                let (_, chosen) = widgets::segmented(ui, id, &mut self.whole_project, &options);
                if just_opened {
                    chosen.request_focus();
                }
            });
            ui.vertical(|ui| {
                widgets::field_label(ui, lang.tr("export_dialog.format"));
                let options = [
                    (ExportFormat::Markdown, "Markdown"),
                    (ExportFormat::Json, "JSON"),
                ];
                let id = ui.scope_id().with("format");
                widgets::segmented(ui, id, &mut self.format, &options);
            });
        });
        ui.add_space(14.0);

        let scope = if self.whole_project {
            project.root()
        } else {
            self.open
        };
        let name = project.system(scope).map_or("", |s| &s.name);
        let file_name = format!(
            "{}.{}",
            file_stem(&display_name(lang, name)),
            match self.format {
                ExportFormat::Markdown => "md",
                ExportFormat::Json => "json",
            }
        );
        let spec = ExportSpec {
            scope,
            format: self.format,
            lang,
        };
        // Écrit par le fil des contrôles : sur un grand projet, il y faut plusieurs images.
        let asked = (spec, session.epoch());
        if self.asked != Some(asked) {
            self.asked = Some(asked);
            // Déjà prêt si la fenêtre a été rouverte sans que rien ne change.
            if session.exported(spec).is_none() {
                session.ask_export(spec);
            }
        }
        // Rien plutôt qu'un texte qui ne décrit plus ce qui est demandé.
        let ready = session.exported(spec);
        let text = ready.unwrap_or_default();

        let is_partial = preview_text(text).len() < text.len();
        // Ce qui entoure l'aperçu : les boutons restent visibles dans une petite fenêtre.
        let around = if is_partial { 326.0 } else { 300.0 };
        let height = (ui.ctx().content_rect().height() - around).clamp(120.0, 460.0);
        let palette = archibald_canvas::theme::Palette::of(ui.ctx());
        egui::Frame::new()
            .fill(palette.field)
            .stroke(egui::Stroke::new(1.0, palette.separator))
            .corner_radius(archibald_canvas::theme::RADIUS_CARD)
            .inner_margin(4)
            .show(ui, |ui| {
                ScrollArea::both()
                    .id_salt("preview")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        if ready.is_none() {
                            let frame = egui::Frame::new().inner_margin(12);
                            frame.show(ui, |ui| {
                                widgets::busy(ui, lang.tr("export_dialog.preparing"));
                            });
                            return;
                        }
                        // Lecture seule, mais sélectionnable et parcourable au clavier.
                        let mut text = preview_text(text);
                        let edit = TextEdit::multiline(&mut text)
                            .font(TextStyle::Monospace)
                            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 10)))
                            .desired_width(f32::INFINITY);
                        ui.add(edit)
                            .accessible_name(lang.tr("export_dialog.preview"));
                    });
            });

        if is_partial {
            ui.add_space(6.0);
            widgets::hint(ui, lang.tr("export_dialog.partial"));
        }
        dialog::button_row(ui, |ui| {
            ui.add_enabled_ui(ready.is_some(), |ui| {
                let copy = lang.tr("app.copy");
                if widgets::button(ui, ButtonStyle::Accent, None, copy).clicked() {
                    out.push(Action::Copy(text.to_owned()));
                }
                let save = lang.tr("export_dialog.save");
                if widgets::button(ui, ButtonStyle::Outline, Some(Icon::Folder), save).clicked() {
                    out.push(Action::SaveText {
                        file_name,
                        text: text.to_owned(),
                    });
                }
            });
        });
    }
}

/// Le début du texte, jusqu'à une fin de ligne si possible.
fn preview_text(text: &str) -> &str {
    if text.len() <= PREVIEW_BYTES {
        return text;
    }
    let cut = text.floor_char_boundary(PREVIEW_BYTES);
    let line = text[..cut].rfind('\n');
    &text[..line.unwrap_or(cut)]
}

/// Nom de fichier accepté par tous les systèmes.
pub fn file_stem(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            let forbidden = c.is_control() || r#"<>:"/\|?*"#.contains(c);
            if forbidden { '-' } else { c }
        })
        .collect();
    let clean = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if clean.is_empty() {
        "archibald".to_owned()
    } else {
        clean.chars().take(80).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_preview_stops_at_the_end_of_a_line() {
        assert_eq!(preview_text("a\nb"), "a\nb");
        let long = "é\n".repeat(PREVIEW_BYTES);
        let shown = preview_text(&long);
        assert!(shown.len() <= PREVIEW_BYTES && shown.ends_with('é'));
        assert!(preview_text(&"é".repeat(PREVIEW_BYTES)).len() <= PREVIEW_BYTES);
    }

    #[test]
    fn file_names_are_valid_everywhere() {
        assert_eq!(file_stem("Boutique en ligne"), "Boutique en ligne");
        assert_eq!(file_stem("A/B: \"C\"?"), "A-B- -C--");
        assert_eq!(file_stem(" .. "), "archibald");
    }
}
