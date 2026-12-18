//! Lignes des listes d'attributs, de méthodes et de paramètres.

use super::View;
use crate::{
    draft::{FieldKey, Slot, system_of, with_type_spec},
    text_field::{Field, Label},
    type_field::TypeField,
    widgets::{self, CONTROL},
};
use archibald_core::{Entity, EntityId, Method, TypeSpec};
use egui::{Align, Layout, TextStyle, Ui, vec2};

impl View<'_> {
    /// Attribut ou paramètre : nom et type sur une ligne ; passage et description dépliés.
    pub(super) fn typed_member(&mut self, ui: &mut Ui, ids: &[EntityId], index: usize) {
        let target = ids[index];
        let (name, description, spec) = match self.project.get(target) {
            Some(Entity::Attribute(a)) => (a.name, a.description, a.spec),
            Some(Entity::Parameter(p)) => (p.name, p.description, p.spec),
            _ => return,
        };
        ui.push_id(target, |ui| {
            let shown = self.name(&name);
            let more = self
                .lang
                .tr_with("inspector.more_about", &[("name", &shown)]);
            let open = widgets::row(
                ui,
                self,
                CONTROL,
                |view, ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let open = view.disclosure(ui, target, &shown);
                    let name_width = (ui.available_width() - 4.0) * 0.46;
                    sized(ui, name_width, |ui| {
                        let label = view.lang.tr_with("inspector.name_of", &[("name", &shown)]);
                        Field::new(
                            FieldKey::new(target, Slot::Name),
                            &name,
                            Label::Named(&label),
                        )
                        .hint(view.tr("common.name"))
                        .show(ui, &mut view.fields);
                    });
                    let label = view.lang.tr_with("inspector.type_of", &[("name", &shown)]);
                    view.type_field(ui, target, &spec, &label);
                    open
                },
                |view, ui| {
                    widgets::more_menu(ui, &more, |ui| view.list_menu(ui, ids, index));
                },
            );
            if open {
                self.indented(ui, |view, ui| {
                    view.spec_details(ui, target, &spec, &description, &shown);
                });
            }
        });
    }

    fn type_field(&mut self, ui: &mut Ui, target: EntityId, spec: &TypeSpec, name: &str) {
        let Some(from) = system_of(self.project, target) else {
            return;
        };
        TypeField {
            key: FieldKey::new(target, Slot::Type),
            value: &spec.ty,
            from,
            name,
            hint: self.tr("common.type"),
        }
        .show(ui, self.project, self.labels, &mut self.fields);
    }

    /// `owner` : nom de l'élément, pour distinguer au lecteur d'écran les lignes dépliées ensemble.
    fn spec_details(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        spec: &TypeSpec,
        description: &str,
        owner: &str,
    ) {
        let width = ui.available_width();
        widgets::field_label(ui, self.tr("inspector.passing"));
        let name = self
            .lang
            .tr_with("inspector.passing_of", &[("name", owner)]);
        if let Some(passing) = self.passing_choice(ui, target, spec.passing, &name, width) {
            let command = with_type_spec(self.project, target, |spec| spec.passing = passing);
            if let Some(command) = command {
                self.execute(command);
            }
        }
        self.member_description(ui, target, description, owner);
    }

    pub(super) fn method(&mut self, ui: &mut Ui, method: &Method, ids: &[EntityId], index: usize) {
        let target = ids[index];
        ui.push_id(target, |ui| {
            let shown = self.name(&method.name);
            let more = self
                .lang
                .tr_with("inspector.more_about", &[("name", &shown)]);
            let open = widgets::row(
                ui,
                self,
                CONTROL,
                |view, ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let open = view.disclosure(ui, target, &shown);
                    let label = view.lang.tr_with("inspector.name_of", &[("name", &shown)]);
                    Field::new(
                        FieldKey::new(target, Slot::Name),
                        &method.name,
                        Label::Named(&label),
                    )
                    .hint(view.tr("common.name"))
                    .show(ui, &mut view.fields);
                    open
                },
                |view, ui| {
                    widgets::more_menu(ui, &more, |ui| view.list_menu(ui, ids, index));
                },
            );
            if open {
                self.indented(ui, |view, ui| view.method_details(ui, method));
            } else {
                widgets::small_row(ui, |ui| {
                    ui.add_space(38.0);
                    let text = widgets::small(ui, self.signature(method));
                    let text = text.text_style(TextStyle::Monospace).size(12.0);
                    ui.add(egui::Label::new(text).truncate());
                });
                ui.add_space(4.0);
            }
        });
    }

    fn method_details(&mut self, ui: &mut Ui, method: &Method) {
        let target = EntityId::Method(method.id);
        self.description_field(
            ui,
            target,
            &method.description,
            "common.description",
            "inspector.method_hint",
        );
        ui.add_space(4.0);
        ui.label(widgets::small(ui, self.tr("inspector.parameters")));
        let parameters = self.project.parameters_of(method.id);
        let ids: Vec<_> = parameters
            .iter()
            .map(|p| EntityId::Parameter(p.id))
            .collect();
        for index in 0..ids.len() {
            self.typed_member(ui, &ids, index);
        }
        self.quick_add(ui, target, Slot::NewParameter, "inspector.add_parameter");

        ui.add_space(4.0);
        let result = EntityId::ReturnValue(method.id);
        let label = self.tr("common.return_value");
        ui.label(widgets::small(ui, label));
        let value = self.project.return_value(method.id).cloned();
        let (spec, description) = value.map_or_else(Default::default, |v| (v.spec, v.description));
        ui.push_id("return", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.add_space(CONTROL + 4.0);
                self.type_field(ui, result, &spec, label);
            });
            // Passage et description n'ont de sens qu'une fois un retour décrit.
            if self.project.return_value(method.id).is_some() {
                let owner = self
                    .lang
                    .tr_with("inspector.return_of", &[("name", &self.name(&method.name))]);
                self.indented(ui, |view, ui| {
                    view.spec_details(ui, result, &spec, &description, &owner);
                });
            }
        });
    }
}

fn sized(ui: &mut Ui, width: f32, content: impl FnOnce(&mut Ui)) {
    let layout = Layout::left_to_right(Align::Center);
    ui.allocate_ui_with_layout(vec2(width, CONTROL), layout, |ui| {
        ui.set_width(width);
        content(ui);
    });
}
