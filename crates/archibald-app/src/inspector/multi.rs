//! Plusieurs nœuds sélectionnés : leur liste et les actions qui valent pour tous.

use super::View;
use crate::{
    action::{Action, PickerPurpose},
    icons::Icon,
    widgets::{self, Look},
};
use archibald_core::{EntityId, NodeId};
use egui::Ui;
use std::collections::BTreeSet;

impl View<'_> {
    pub(super) fn several(&mut self, ui: &mut Ui, nodes: &BTreeSet<NodeId>) {
        let all: Vec<_> = nodes.iter().copied().collect();
        self.header(ui, self.tr("inspector.selection"), |view, ui| {
            view.node_menu(ui, &all);
        });
        let count = all.len().to_string();
        let title = self.lang.tr_with("inspector.selected", &[("n", &count)]);
        widgets::heading(ui, &title);
        ui.add_space(6.0);
        let move_to = self.tr("inspector.move_to");
        if widgets::button(ui, Look::Outline, Some(Icon::ArrowRight), move_to).clicked() {
            self.out
                .push(Action::Pick(PickerPurpose::Move { nodes: all.clone() }));
        }
        ui.add_space(8.0);
        widgets::rule(ui);
        for node in all {
            let (icon, name) = match node {
                NodeId::System(id) => (Icon::System, self.system_name(id)),
                NodeId::Class(id) => {
                    let name = self.project.class(id).map_or("", |c| &c.name);
                    (Icon::Class, self.name(name))
                }
            };
            ui.push_id(node, |ui| {
                if widgets::button(ui, Look::Quiet, Some(icon), &name).clicked() {
                    self.out.push(Action::Reveal(EntityId::from(node)));
                }
            });
        }
    }
}
