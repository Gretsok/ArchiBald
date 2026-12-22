//! « Nouveau renvoi… » : choisir le système visé. Les mêmes règles que le choix de cible de
//! l'inspecteur ; ce qui ne peut pas être visé reste visible, grisé, avec la raison.

use crate::{
    dialog::{self, JustOpened},
    inspector::{Refusal, refusal, refusal_key},
    rank, widgets,
};
use archibald_core::{Position, Project, SystemId};
use archibald_export::{display_name, path_label};
use archibald_i18n::Lang;
use egui::{Context, Id, Key, Modifiers, ScrollArea};

/// Au-delà, mieux vaut affiner le filtre que faire défiler.
const MAX_ROWS: usize = 40;

pub enum Outcome {
    Open,
    Closed,
    /// La cible choisie.
    Picked(SystemId),
}

/// Une ligne : un système, et pourquoi il ne peut pas être visé s'il ne le peut pas.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: SystemId,
    pub name: String,
    pub place: String,
    pub refused: Option<Refusal>,
}

pub struct ReferenceTargetDialog {
    /// Graphe où naîtra le renvoi, et l'endroit choisi sur le graphe.
    pub graph: SystemId,
    pub at: Position,
    filter: String,
    /// Tous les systèmes candidats ; filtrés à chaque frappe.
    all: Vec<(Row, String)>,
    /// Rang, parmi les lignes permises affichées, de celle que vise le clavier.
    designated: usize,
}

impl ReferenceTargetDialog {
    pub fn new(project: &Project, graph: SystemId, at: Position, lang: Lang) -> Self {
        let all = project
            .systems()
            .filter(|s| s.parent.is_some())
            .map(|s| {
                let row = Row {
                    id: s.id,
                    name: display_name(lang, &s.name),
                    place: s
                        .parent
                        .map(|p| path_label(project, p, lang))
                        .unwrap_or_default(),
                    refused: refusal(project, None, Some(graph), s),
                };
                (row, s.name.clone())
            })
            .collect();
        Self {
            graph,
            at,
            filter: String::new(),
            all,
            designated: 0,
        }
    }

    /// Lignes qui répondent au filtre : les cibles permises d'abord, les plus proches du texte
    /// en tête.
    pub fn rows(&self) -> Vec<Row> {
        let mut found: Vec<(u32, &Row, &str)> = self
            .all
            .iter()
            .filter_map(|(row, name)| Some((rank::rank(&self.filter, name)?, row, name.as_str())))
            .collect();
        found.sort_by_cached_key(|(score, row, name)| {
            (row.refused.is_some(), *score, rank::fold(name))
        });
        found
            .into_iter()
            .take(MAX_ROWS)
            .map(|(_, row, _)| row.clone())
            .collect()
    }

    pub fn show(&mut self, ctx: &Context, lang: Lang) -> Outcome {
        let title = lang.tr("nodes.reference_title");
        let close = lang.tr("app.close");
        let (picked, closed) = dialog::show(
            ctx,
            "reference_target",
            title,
            close,
            500.0,
            |ui, opened| {
                let JustOpened(just_opened) = opened;
                ui.add(egui::Label::new(lang.tr("inspecting.target_help")).wrap());
                ui.add_space(8.0);
                // Les flèches et Entrée vont à la liste, même pendant la saisie du filtre.
                let (down, up, enter) = ui.input_mut(|i| {
                    (
                        i.consume_key(Modifiers::NONE, Key::ArrowDown),
                        i.consume_key(Modifiers::NONE, Key::ArrowUp),
                        i.consume_key(Modifiers::NONE, Key::Enter),
                    )
                });
                let name = lang.tr("inspecting.target_filter");
                let edit = egui::TextEdit::singleline(&mut self.filter).hint_text(name);
                let id = Id::unique("reference_target_filter");
                let response = widgets::text_input(ui, id, edit).accessible_name(name);
                if just_opened {
                    response.request_focus();
                }
                if response.changed() {
                    self.designated = 0;
                }
                ui.add_space(8.0);
                let rows = self.rows();
                let allowed: Vec<SystemId> = rows
                    .iter()
                    .filter(|r| r.refused.is_none())
                    .map(|r| r.id)
                    .collect();
                if !allowed.is_empty() {
                    let count = allowed.len();
                    self.designated = self.designated.min(count - 1);
                    if down {
                        self.designated = (self.designated + 1) % count;
                    }
                    if up {
                        self.designated = (self.designated + count - 1) % count;
                    }
                }
                let mut picked = enter
                    .then(|| allowed.get(self.designated).copied())
                    .flatten();
                if rows.is_empty() {
                    widgets::hint(ui, lang.tr("inspecting.no_target_found"));
                }
                ScrollArea::vertical()
                    .id_salt("reference_target_rows")
                    .max_height(340.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for row in &rows {
                            ui.push_id(row.id, |ui| match row.refused {
                                None => {
                                    let designated = allowed.get(self.designated) == Some(&row.id);
                                    let text = format!("{} — {}", row.name, row.place);
                                    let response = widgets::list_row(ui, &text, designated);
                                    let label = lang.tr_with(
                                        "inspecting.choose_target",
                                        &[("name", &row.name)],
                                    );
                                    let label = format!("{label}, {}", row.place);
                                    ui.ctx().accesskit_node_builder(response.id, |node| {
                                        node.set_label(label)
                                    });
                                    if response.clicked() {
                                        picked = Some(row.id);
                                    }
                                }
                                Some(refused) => {
                                    // Grisé mais lisible : la raison dit pourquoi.
                                    let text =
                                        format!("{} — {}", row.name, lang.tr(refusal_key(refused)));
                                    ui.add_enabled_ui(false, |ui| {
                                        widgets::list_row(ui, &text, false);
                                    });
                                }
                            });
                        }
                    });
                picked
            },
        );
        match picked {
            Some(id) => Outcome::Picked(id),
            None if closed => Outcome::Closed,
            None => Outcome::Open,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archibald_core::{Change, ChangeSet, System};

    fn add(project: &mut Project, parent: SystemId, name: &str) -> SystemId {
        let system = System::new(Some(parent), name, Position::default());
        let id = system.id;
        project.apply(&ChangeSet(vec![Change::created(system)]));
        id
    }

    /// Les cibles refusées restent, après les permises, avec leur raison.
    #[test]
    fn refused_targets_stay_listed_with_their_reason() {
        let mut p = Project::new("P");
        let root = p.root();
        let a = add(&mut p, root, "A");
        let a1 = add(&mut p, a, "A1");
        let b = add(&mut p, root, "B");
        let b1 = add(&mut p, b, "B1");
        let dialog = ReferenceTargetDialog::new(&p, b, Position::default(), Lang::Fr);
        let rows = dialog.rows();
        let of = |id| rows.iter().find(|r| r.id == id).map(|r| r.refused);
        assert_eq!(of(a1), Some(None));
        assert_eq!(of(a), Some(None));
        assert_eq!(
            of(b1),
            Some(Some(Refusal::Above)),
            "B1 sits at B's own level"
        );
        assert_eq!(of(root), None, "the project itself is not offered");
        assert!(rows[0].refused.is_none(), "allowed first");
    }
}
