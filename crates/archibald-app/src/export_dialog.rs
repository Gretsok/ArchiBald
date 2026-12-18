//! Fenêtre d'export : ce que l'IA lira, avant de le copier ou de l'enregistrer.

use crate::{
    action::Action,
    dialog::{self, JustOpened},
    widgets::{self, Look},
};
use archibald_core::{Project, SystemId};
use archibald_export::{display_name, to_json, to_markdown};
use archibald_i18n::Lang;
use egui::{Context, ScrollArea, TextEdit, TextStyle, Ui};

/// Octets montrés dans l'aperçu : au-delà, afficher le texte bloquerait l'interface à chaque image.
const SHOWN: usize = 60_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Markdown,
    Json,
}

pub struct ExportDialog {
    /// Système ouvert quand la fenêtre a été demandée.
    open: SystemId,
    whole: bool,
    format: Format,
    /// Aperçu et ce dont il dépend : recalculé seulement si l'un d'eux change.
    preview: Option<((bool, Format, u64, Lang), String)>,
}

impl ExportDialog {
    pub fn new(open: SystemId) -> Self {
        Self {
            open,
            whole: true,
            format: Format::Markdown,
            preview: None,
        }
    }

    /// Faux quand la fenêtre doit se fermer.
    pub fn show(
        &mut self,
        ctx: &Context,
        project: &Project,
        epoch: u64,
        lang: Lang,
        out: &mut Vec<Action>,
    ) -> bool {
        let title = lang.tr("export_dialog.title");
        let close = lang.tr("app.close");
        let ((), closed) = dialog::show(ctx, "export", title, close, 760.0, |ui, opened| {
            self.content(ui, project, epoch, lang, opened, out);
        });
        !closed
    }

    fn content(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        epoch: u64,
        lang: Lang,
        JustOpened(just_opened): JustOpened,
        out: &mut Vec<Action>,
    ) {
        let can_scope = self.open != project.root() && project.system(self.open).is_some();
        if !can_scope {
            self.whole = true;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.label(widgets::small(ui, lang.tr("export_dialog.scope")));
            let whole = ui.radio_value(&mut self.whole, true, lang.tr("export_dialog.whole"));
            if just_opened {
                whole.request_focus();
            }
            if can_scope {
                let name = project.system(self.open).map_or("", |s| &s.name);
                ui.radio_value(&mut self.whole, false, display_name(lang, name));
            }
            ui.add_space(12.0);
            ui.label(widgets::small(ui, lang.tr("export_dialog.format")));
            ui.radio_value(&mut self.format, Format::Markdown, "Markdown");
            ui.radio_value(&mut self.format, Format::Json, "JSON");
        });
        ui.add_space(6.0);

        let scope = if self.whole {
            project.root()
        } else {
            self.open
        };
        let key = (self.whole, self.format, epoch, lang);
        if self.preview.as_ref().is_none_or(|(k, _)| *k != key) {
            let text = match self.format {
                Format::Markdown => to_markdown(project, scope, lang),
                Format::Json => to_json(project, scope),
            };
            self.preview = Some((key, text));
        }
        let text = self.preview.as_ref().map_or("", |(_, text)| text.as_str());

        let height = (ui.ctx().content_rect().height() - 260.0).clamp(120.0, 460.0);
        egui::Frame::new()
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .show(ui, |ui| {
                ScrollArea::both()
                    .id_salt("preview")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        // Lecture seule, mais sélectionnable et parcourable au clavier.
                        let mut text = beginning(text);
                        let edit = TextEdit::multiline(&mut text)
                            .font(TextStyle::Monospace)
                            .frame(egui::Frame::new().inner_margin(12))
                            .desired_width(f32::INFINITY);
                        ui.add(edit)
                            .accessible_name(lang.tr("export_dialog.preview"));
                    });
            });

        if beginning(text).len() < text.len() {
            ui.add_space(4.0);
            widgets::hint(ui, lang.tr("export_dialog.partial"));
        }
        dialog::buttons(ui, |ui| {
            if widgets::button(ui, Look::Accent, None, lang.tr("app.copy")).clicked() {
                out.push(Action::Copy(text.to_owned()));
            }
            if widgets::button(ui, Look::Outline, None, lang.tr("export_dialog.save")).clicked() {
                let name = project.system(scope).map_or("", |s| &s.name);
                let extension = match self.format {
                    Format::Markdown => "md",
                    Format::Json => "json",
                };
                out.push(Action::SaveText {
                    file_name: format!("{}.{extension}", file_stem(&display_name(lang, name))),
                    text: text.to_owned(),
                });
            }
        });
    }
}

/// Le début du texte, jusqu'à une fin de ligne si possible.
fn beginning(text: &str) -> &str {
    if text.len() <= SHOWN {
        return text;
    }
    let cut = text.floor_char_boundary(SHOWN);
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
        assert_eq!(beginning("a\nb"), "a\nb");
        let long = "é\n".repeat(SHOWN);
        let shown = beginning(&long);
        assert!(shown.len() <= SHOWN && shown.ends_with('é'));
        assert!(beginning(&"é".repeat(SHOWN)).len() <= SHOWN);
    }

    #[test]
    fn file_names_are_valid_everywhere() {
        assert_eq!(file_stem("Boutique en ligne"), "Boutique en ligne");
        assert_eq!(file_stem("A/B: \"C\"?"), "A-B- -C--");
        assert_eq!(file_stem(" .. "), "archibald");
    }
}
