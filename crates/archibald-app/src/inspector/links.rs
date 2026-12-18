//! Dépendances d'un système, sortantes et entrantes.

use super::View;
use crate::{
    action::{Action, PickerPurpose},
    draft::{FieldKey, Slot},
    icons::Icon,
    text_field::{Field, Label},
    widgets::{self, Look},
};
use archibald_core::{Command, Dependency, EntityId, System};
use egui::Ui;

impl View<'_> {
    pub(super) fn links(&mut self, ui: &mut Ui, system: &System) {
        widgets::section(ui, self.tr("inspector.dependencies"));
        let explanation = self.tr("inspector.strict_help");
        let strict = self.check(
            ui,
            system.strict_dependencies,
            self.tr("inspector.strict"),
            explanation,
        );
        ui.horizontal(|ui| {
            ui.add_space(28.0);
            widgets::hint(ui, explanation);
        });
        if let Some(strict) = strict {
            let mut system = system.clone();
            system.strict_dependencies = strict;
            self.update(system);
        }
        ui.add_space(10.0);

        let project = self.project;
        let sorted = |outgoing: bool| {
            let mut v: Vec<_> = project
                .dependencies()
                .filter(|d| if outgoing { d.from } else { d.to } == system.id)
                .collect();
            let other = |d: &&Dependency| if outgoing { d.to } else { d.from };
            v.sort_by_cached_key(|d| crate::rank::fold(&self.system_name(other(d))));
            v
        };
        let (outgoing, incoming) = (sorted(true), sorted(false));
        self.link_list(ui, &outgoing, true);
        ui.add_space(4.0);
        let add = self.tr("inspector.add_dependency");
        if widgets::button(ui, Look::Outline, Some(Icon::Plus), add).clicked() {
            let from = system.id;
            self.out
                .push(Action::Pick(PickerPurpose::AddDependency { from }));
        }
        if !incoming.is_empty() {
            ui.add_space(14.0);
            self.link_list(ui, &incoming, false);
        }
    }

    fn link_list(&mut self, ui: &mut Ui, links: &[&Dependency], outgoing: bool) {
        let (title, icon) = if outgoing {
            ("inspector.outgoing", Icon::ArrowRight)
        } else {
            ("inspector.incoming", Icon::ArrowLeft)
        };
        widgets::field_label(ui, self.tr(title));
        if links.is_empty() {
            ui.label(widgets::small(ui, self.tr("inspector.no_dependency")));
        }
        for link in links {
            let other = if outgoing { link.to } else { link.from };
            let name = self.system_name(other);
            let more = self
                .lang
                .tr_with("inspector.more_about", &[("name", &name)]);
            let go = self.lang.tr_with("inspector.go_to", &[("name", &name)]);
            ui.push_id(link.id, |ui| {
                let clicked = widgets::row(
                    ui,
                    self,
                    widgets::CONTROL,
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
                let label = self
                    .lang
                    .tr_with("inspector.dependency_description", &[("name", &name)]);
                let key = FieldKey::new(EntityId::Dependency(link.id), Slot::Description);
                ui.horizontal(|ui| {
                    // Sous le nom, alignée sur lui : la raison appartient à cette ligne.
                    ui.add_space(37.0);
                    Field::new(key, &link.description, Label::Named(&label))
                        .hint(self.tr("inspector.why"))
                        .show(ui, &mut self.fields);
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
            self.execute(reversed(link));
        }
        ui.separator();
        if widgets::menu_item(ui, self.tr("inspector.delete"), None, true) {
            self.execute(Command::Delete(vec![target]));
        }
    }
}

pub(super) fn reversed(link: &Dependency) -> Command {
    let mut link = link.clone();
    std::mem::swap(&mut link.from, &mut link.to);
    Command::Update(link.into())
}
