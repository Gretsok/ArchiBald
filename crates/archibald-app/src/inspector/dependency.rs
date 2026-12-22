//! Une dépendance entre deux systèmes.

use super::{InspectorView, dependencies::reverse_dependency};
use crate::{
    action::Action,
    icons::Icon,
    widgets::{self, ButtonStyle},
};
use archibald_core::{DependencyId, EntityId, SystemId};
use egui::Ui;

impl InspectorView<'_> {
    pub(super) fn show_dependency(&mut self, ui: &mut Ui, id: DependencyId) {
        let Some(link) = self.project.dependency(id) else {
            return;
        };
        self.show_header(
            ui,
            self.tr("common.dependency"),
            Icon::ArrowRight,
            |view, ui| {
                view.dependency_menu(ui, link, false);
            },
        );
        self.dependency_end(ui, "inspector.from", link.from, Icon::System);
        ui.add_space(6.0);
        self.dependency_end(ui, "inspector.to", link.to, Icon::ArrowRight);
        self.description_field(
            ui,
            EntityId::Dependency(id),
            &link.description,
            "common.description",
            "inspector.why",
        );
        ui.add_space(12.0);
        let reverse = self.tr("inspector.reverse");
        if widgets::button(ui, ButtonStyle::Outline, Some(Icon::Swap), reverse).clicked() {
            self.execute(reverse_dependency(link));
        }
        let strict = self.project.system(link.from);
        if strict.is_some_and(|s| s.strict_dependencies) && link.description.is_empty() {
            ui.add_space(6.0);
            widgets::hint(ui, self.tr("inspector.strict_needs_description"));
        }
    }

    fn dependency_end(&mut self, ui: &mut Ui, label: &'static str, system: SystemId, icon: Icon) {
        widgets::field_label(ui, self.tr(label));
        let name = self.system_name(system);
        let path = archibald_export::path_label(self.project, system, self.lang);
        let response = widgets::tile_button(ui, icon, &name, None).on_hover_text(path);
        if response.clicked() {
            self.out.push(Action::Reveal(EntityId::System(system)));
        }
    }
}
