//! Une dépendance entre deux systèmes.

use super::{InspectorView, dependencies::reverse_dependency};
use crate::{
    action::{Action, PickerPurpose},
    elements::Element,
    icons::Icon,
    widgets::{self, ButtonStyle},
};
use archibald_core::{Dependency, DependencyId, EntityId, SystemId};
use egui::Ui;

/// Usages montrés : entre deux gros systèmes, il peut y en avoir des milliers.
const MAX_SHOWN_USES: usize = 20;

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
        self.linked_elements(ui, link);
        self.uses_found(ui, link);
    }

    /// Ce que l'auteur du projet a relié à la dépendance.
    fn linked_elements(&mut self, ui: &mut Ui, link: &Dependency) {
        widgets::section(ui, self.tr("inspecting.linked"));
        widgets::hint(ui, self.tr("inspecting.linked_help"));
        ui.add_space(4.0);
        for id in &link.linked {
            let element = self.element(*id);
            let unlink = self.tr_about("inspecting.unlink", &element.name);
            ui.push_id(id, |ui| {
                widgets::row_with_trailing_control(
                    ui,
                    self,
                    widgets::CONTROL_HEIGHT,
                    |view, ui| view.element_tile(ui, &element, &element.name),
                    |view, ui| {
                        if widgets::icon_button(ui, Icon::Close, &unlink).clicked() {
                            view.update(link, |d| d.linked.retain(|other| other != id));
                        }
                    },
                );
            });
        }
        ui.add_space(4.0);
        let add = self.tr("inspecting.link_element");
        if widgets::button(ui, ButtonStyle::Outline, Some(Icon::Plus), add).clicked() {
            let purpose = PickerPurpose::LinkToDependency(link.id);
            self.out.push(Action::Pick(purpose));
        }
    }

    /// Ce que les types, les références et les dépendances plus précises disent déjà.
    fn uses_found(&mut self, ui: &mut Ui, link: &Dependency) {
        if self.uses.is_empty() {
            return;
        }
        ui.add_space(14.0);
        widgets::field_label(ui, self.tr("inspecting.uses_found"));
        widgets::hint(ui, self.tr("inspecting.uses_found_help"));
        ui.add_space(4.0);
        for found in self.uses.iter().take(MAX_SHOWN_USES) {
            let (by, of) = (self.element(found.by), self.element(found.of));
            let text = format!("{} → {}", by.name, of.name);
            let can_link = Dependency::accepts_link_to(by.id) && !link.linked.contains(&by.id);
            ui.push_id(found, |ui| {
                widgets::row_with_trailing_control(
                    ui,
                    self,
                    widgets::CONTROL_HEIGHT,
                    |view, ui| view.element_tile(ui, &by, &text),
                    |view, ui| {
                        let add = view.tr_about("inspecting.link_found", &by.name);
                        if can_link && widgets::icon_button(ui, Icon::Plus, &add).clicked() {
                            view.update(link, |d| d.linked.push(by.id));
                        }
                    },
                );
            });
        }
        let hidden = self.uses.len().saturating_sub(MAX_SHOWN_USES);
        if hidden > 0 {
            let (one, many) = ("inspecting.more_uses_one", "inspecting.more_uses_many");
            widgets::hint(ui, &widgets::count_text(self.lang, hidden, one, many));
        }
    }

    fn element(&self, id: EntityId) -> Element {
        Element::new(self.project, self.lang, id)
    }

    /// Un élément du projet, sur lequel on clique pour y aller.
    fn element_tile(&mut self, ui: &mut Ui, element: &Element, text: &str) {
        if element.tile(ui, text).clicked() {
            self.out.push(Action::Reveal(element.id));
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
