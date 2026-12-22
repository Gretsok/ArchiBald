//! Plusieurs nœuds sélectionnés : leur liste et les actions qui valent pour tous.

use super::InspectorView;
use crate::{
    action::{Action, PickerPurpose},
    icons::Icon,
    widgets::{self, ButtonStyle},
};
use archibald_core::{EntityId, NodeId};
use egui::Ui;
use std::collections::BTreeSet;

impl InspectorView<'_> {
    pub(super) fn show_several_nodes(&mut self, ui: &mut Ui, nodes: &BTreeSet<NodeId>) {
        let all: Vec<_> = nodes.iter().copied().collect();
        self.show_header(
            ui,
            self.tr("inspector.selection"),
            Icon::Inspector,
            |view, ui| {
                view.node_menu(ui, &all);
            },
        );
        let count = all.len().to_string();
        let title = self.lang.tr_with("inspector.selected", &[("n", &count)]);
        widgets::title_text(ui, &title, 18.0);
        ui.add_space(10.0);
        let move_to = self.tr("inspector.move_to");
        if widgets::button(ui, ButtonStyle::Outline, Some(Icon::ArrowRight), move_to).clicked() {
            self.out
                .push(Action::Pick(PickerPurpose::Move { nodes: all.clone() }));
        }
        ui.add_space(14.0);
        for node in all {
            let (icon, name) = match node {
                NodeId::System(id) => (Icon::System, self.system_name(id)),
                NodeId::Class(id) => {
                    let name = self.project.class(id).map_or("", |c| &c.name);
                    (Icon::Class, self.shown_name(name))
                }
            };
            ui.push_id(node, |ui| {
                if widgets::tile_button(ui, icon, &name, None).clicked() {
                    self.out.push(Action::Reveal(EntityId::from(node)));
                }
            });
        }
    }
}
