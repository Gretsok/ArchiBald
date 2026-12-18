//! Un système : identité, métadonnées héritées et propres, dépendances, métadonnées transmises.

use super::View;
use crate::{action::Action, icons::Icon, widgets};
use archibald_core::{EntityId, NodeId, SystemId};
use egui::Ui;

impl View<'_> {
    pub(super) fn system(&mut self, ui: &mut Ui, id: SystemId, open: bool) {
        let Some(system) = self.project.system(id) else {
            return;
        };
        let is_root = id == self.project.root();
        let kind = match (is_root, open) {
            (true, _) => "inspector.project",
            (false, true) => "inspector.open_system",
            (false, false) => "common.system",
        };
        self.header(ui, self.tr(kind), Icon::System, |view, ui| {
            if !open && widgets::menu_item(ui, view.tr("inspector.open"), None, true) {
                view.out.push(Action::OpenGraph(id));
            }
            if is_root {
                if widgets::menu_item(ui, view.tr("bar.export"), None, true) {
                    view.out.push(Action::ShowExport);
                }
            } else {
                view.node_menu(ui, &[NodeId::System(id)]);
            }
        });
        let target = EntityId::System(id);
        self.name_field(ui, target, &system.name);
        self.description_field(
            ui,
            target,
            &system.description,
            "inspector.responsibility",
            "inspector.responsibility_hint",
        );
        if !is_root {
            self.inherited_metadata(ui, id);
        }
        self.own_metadata(ui, id);
        if !is_root {
            self.links(ui, system);
        }
        self.defined_fields(ui, id);
    }
}
