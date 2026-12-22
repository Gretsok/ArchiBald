//! « Références de X » : les renvois qui visent un système, chacun désigné par le chemin du graphe
//! où il se trouve. Choisir une ligne y mène.

use crate::{
    dialog::{self, ListKeys},
    widgets,
};
use archibald_core::{Project, SystemId};
use archibald_export::{display_name, path_label};
use archibald_i18n::Lang;
use egui::Context;

pub type Outcome = dialog::Outcome<SystemId>;

pub struct ReferencesDialog {
    name: String,
    /// Chaque renvoi et le chemin de son parent, dans l'ordre des chemins.
    rows: Vec<(SystemId, String)>,
    designated: usize,
}

impl ReferencesDialog {
    pub fn new(project: &Project, target: SystemId, lang: Lang) -> Self {
        let name = display_name(lang, project.system(target).map_or("", |s| &s.name));
        let mut rows: Vec<_> = project
            .references_to(target)
            .into_iter()
            .filter_map(|id| {
                let parent = project.system(id)?.parent?;
                Some((id, path_label(project, parent, lang)))
            })
            .collect();
        rows.sort_by(|a, b| a.1.cmp(&b.1));
        Self {
            name,
            rows,
            designated: 0,
        }
    }

    pub fn show(&mut self, ctx: &Context, lang: Lang) -> Outcome {
        let title = lang.tr_with("references.title", &[("name", &self.name)]);
        let close = lang.tr("app.close");
        Outcome::new(dialog::show_dialog(
            ctx,
            "references",
            &title,
            close,
            480.0,
            |ui, _| {
                if self.rows.is_empty() {
                    widgets::hint(ui, lang.tr("references.none"));
                    return None;
                }
                ui.add(egui::Label::new(lang.tr("references.help")).wrap());
                ui.add_space(10.0);
                let keys = ListKeys::take(ui);
                self.designated = keys.next_index(self.designated, self.rows.len());
                let mut picked = keys.enter.then(|| self.rows[self.designated].0);
                dialog::scrolled_list("reference_rows", 320.0).show(ui, |ui| {
                    for (index, (id, place)) in self.rows.iter().enumerate() {
                        let designated = index == self.designated;
                        let response = widgets::list_row(ui, place, designated);
                        // Le chemin seul ne dit pas ce que fait la ligne.
                        let name = lang.tr_with("references.go", &[("place", place)]);
                        ui.ctx()
                            .accesskit_node_builder(response.id, |node| node.set_label(name));
                        if response.clicked() {
                            picked = Some(*id);
                        }
                    }
                });
                picked
            },
        ))
    }
}
