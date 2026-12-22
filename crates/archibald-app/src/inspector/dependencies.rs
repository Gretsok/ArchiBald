//! Dépendances d'un système, sortantes et entrantes.

use super::InspectorView;
use crate::{
    action::{Action, PickerPurpose},
    draft::EditedProperty,
    icons::Icon,
    widgets::{self, ButtonStyle},
};
use archibald_core::{Command, Dependency, EntityId, System};
use egui::Ui;

impl InspectorView<'_> {
    pub(super) fn dependencies_section(&mut self, ui: &mut Ui, system: &System) {
        widgets::section(ui, self.tr("inspector.dependencies"));
        let help = "inspector.strict_help";
        let strict = system.strict_dependencies;
        let changed = self.changed_checkbox(ui, strict, "inspector.strict", help);
        ui.horizontal(|ui| {
            ui.add_space(28.0);
            widgets::hint(ui, self.tr(help));
        });
        if let Some(strict) = changed {
            self.update(system, |s| s.strict_dependencies = strict);
        }
        ui.add_space(10.0);

        let project = self.project;
        let sorted = |outgoing: bool| {
            let mut found: Vec<_> = project
                .dependencies()
                .filter(|d| if outgoing { d.from } else { d.to } == system.id)
                .collect();
            let other = |d: &&Dependency| if outgoing { d.to } else { d.from };
            found.sort_by_cached_key(|d| {
                crate::rank::fold_case_and_accents(&self.system_name(other(d)))
            });
            found
        };
        let (outgoing, incoming) = (sorted(true), sorted(false));
        self.dependency_list(ui, &outgoing, true);
        ui.add_space(4.0);
        let add = self.tr("inspector.add_dependency");
        if widgets::button(ui, ButtonStyle::Outline, Some(Icon::Plus), add).clicked() {
            let from = system.id;
            self.out
                .push(Action::Pick(PickerPurpose::AddDependency { from }));
        }
        if !incoming.is_empty() {
            ui.add_space(14.0);
            self.dependency_list(ui, &incoming, false);
        }
    }

    fn dependency_list(&mut self, ui: &mut Ui, links: &[&Dependency], outgoing: bool) {
        let (title, icon) = if outgoing {
            ("inspector.outgoing", Icon::ArrowRight)
        } else {
            ("inspector.incoming", Icon::ArrowLeft)
        };
        widgets::field_label(ui, self.tr(title));
        if links.is_empty() {
            ui.label(widgets::small_text(ui, self.tr("inspector.no_dependency")));
        }
        for link in links {
            let other = if outgoing { link.to } else { link.from };
            let name = self.system_name(other);
            let more = self.tr_about("inspector.more_about", &name);
            let go = self.tr_about("inspector.go_to", &name);
            ui.push_id(link.id, |ui| {
                let clicked = widgets::row_with_trailing_control(
                    ui,
                    self,
                    widgets::CONTROL_HEIGHT,
                    |_, ui| {
                        widgets::tile_button(ui, icon, &name, None)
                            .on_hover_text(go)
                            .clicked()
                    },
                    |view, ui| {
                        widgets::more_menu(ui, &more, |ui| view.dependency_menu(ui, link, true));
                    },
                );
                if clicked {
                    self.out.push(Action::Reveal(EntityId::System(other)));
                }
                let label = self.tr_about("inspector.dependency_description", &name);
                let target = EntityId::Dependency(link.id);
                ui.horizontal(|ui| {
                    // Sous le nom, alignée sur lui : la raison appartient à cette ligne.
                    ui.add_space(37.0);
                    let texts = (&*label, "inspector.why");
                    self.line_field(
                        ui,
                        target,
                        EditedProperty::Description,
                        &link.description,
                        texts,
                    );
                });
                ui.add_space(6.0);
            });
        }
    }

    pub(super) fn dependency_menu(&mut self, ui: &mut Ui, link: &Dependency, reveal: bool) {
        let target = EntityId::Dependency(link.id);
        if reveal && widgets::menu_item(ui, self.tr("inspector.show_dependency"), None, true) {
            self.out.push(Action::Reveal(target));
        }
        if widgets::menu_item(ui, self.tr("inspector.reverse"), None, true) {
            self.execute(reverse_dependency(link));
        }
        ui.separator();
        if widgets::menu_item(ui, self.tr("inspector.delete"), None, true) {
            self.execute(Command::Delete(vec![target]));
        }
    }
}

pub(super) fn reverse_dependency(link: &Dependency) -> Command {
    let mut link = link.clone();
    std::mem::swap(&mut link.from, &mut link.to);
    Command::Update(link.into())
}
