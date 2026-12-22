//! Lignes des listes d'attributs, de méthodes et de paramètres.

use super::View;
use crate::{
    draft::{FieldKey, Slot, system_of, with_type_spec},
    text_field::{Field, Label},
    type_field::TypeField,
    widgets::{self, CONTROL},
};
use archibald_core::{ClassKind, Entity, EntityId, Method, TypeSpec};
use egui::{Align, Layout, TextStyle, Ui, vec2};

impl View<'_> {
    /// Attribut ou paramètre : nom et type sur une ligne ; passage et description dépliés.
    pub(super) fn typed_member(&mut self, ui: &mut Ui, ids: &[EntityId], index: usize) {
        let target = ids[index];
        let (name, description, comment, spec) = match self.project.get(target) {
            Some(Entity::Attribute(a)) => (a.name, a.description, a.comment, a.spec),
            Some(Entity::Parameter(p)) => (p.name, p.description, p.comment, p.spec),
            Some(Entity::IoValue(v)) => (v.name, v.description, v.comment, v.spec),
            _ => return,
        };
        // La donnée associée d'une variante est facultative : le champ le dit.
        let variant = matches!(target, EntityId::Attribute(a)
            if self.project.attribute(a).and_then(|a| self.project.class(a.class))
                .is_some_and(|c| c.kind == ClassKind::Enumeration));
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
                    let (key, hint) = match variant {
                        true => ("inspecting.data_of", "inspecting.associated_data"),
                        false => ("inspector.type_of", "common.type"),
                    };
                    let label = view.lang.tr_with(key, &[("name", &shown)]);
                    view.type_field(ui, target, &spec, &label, view.tr(hint));
                    open
                },
                |view, ui| {
                    widgets::more_menu(ui, &more, |ui| view.list_menu(ui, ids, index));
                },
            );
            self.unfold(ui, target, open, |view, ui| {
                view.spec_details(ui, target, &spec, &description, &shown);
                view.member_comment(ui, target, &comment, &shown);
            });
        });
    }

    fn type_field(
        &mut self,
        ui: &mut Ui,
        target: EntityId,
        spec: &TypeSpec,
        name: &str,
        hint: &str,
    ) {
        let Some(from) = system_of(self.project, target) else {
            return;
        };
        TypeField {
            key: FieldKey::new(target, Slot::Type),
            value: &spec.ty,
            from,
            name,
            hint,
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
            if !open {
                widgets::small_row(ui, |ui| {
                    ui.add_space(34.0);
                    let text = widgets::small(ui, self.signature(method));
                    let text = text.text_style(TextStyle::Monospace).size(12.0);
                    ui.add(egui::Label::new(text).truncate());
                });
                ui.add_space(6.0);
            }
            self.unfold(ui, target, open, |view, ui| view.method_details(ui, method));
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
        let shown = self.name(&method.name);
        self.member_comment(ui, target, &method.comment, &shown);
        ui.add_space(8.0);
        widgets::field_label(ui, self.tr("inspector.parameters"));
        let parameters = self.project.parameters_of(method.id);
        let ids: Vec<_> = parameters
            .iter()
            .map(|p| EntityId::Parameter(p.id))
            .collect();
        for index in 0..ids.len() {
            self.typed_member(ui, &ids, index);
        }
        self.quick_add(ui, target, Slot::NewParameter, "inspector.add_parameter");

        ui.add_space(8.0);
        let result = EntityId::ReturnValue(method.id);
        let label = self.tr("common.return_value");
        widgets::field_label(ui, label);
        let value = self.project.return_value(method.id).cloned();
        let (spec, description, comment) =
            value.map_or_else(Default::default, |v| (v.spec, v.description, v.comment));
        ui.push_id("return", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.add_space(CONTROL - 2.0);
                self.type_field(ui, result, &spec, label, self.tr("common.type"));
            });
            // Passage et description n'ont de sens qu'une fois un retour décrit.
            if self.project.return_value(method.id).is_some() {
                let owner = self
                    .lang
                    .tr_with("inspector.return_of", &[("name", &self.name(&method.name))]);
                self.indented(ui, |view, ui| {
                    view.spec_details(ui, result, &spec, &description, &owner);
                    view.member_comment(ui, result, &comment, &owner);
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
