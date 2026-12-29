//! Lignes des listes d'attributs, de méthodes et de paramètres.

use super::InspectorView;
use crate::{
    draft::{EditedProperty, FieldKey, system_of, with_type_spec},
    type_field::TypeField,
    types::SuggestedClasses,
    widgets::{self, CONTROL_HEIGHT},
};
use archibald_core::{ClassKind, Entity, EntityId, Method, Passing, TypeSpec};
use egui::{Align, Layout, TextStyle, Ui, vec2};

impl InspectorView<'_> {
    /// Attributs, paramètres, ou valeurs d'entrée ou de sortie.
    pub(super) fn typed_member_list(&mut self, ui: &mut Ui, ids: &[EntityId]) {
        for index in 0..ids.len() {
            self.typed_member_row(ui, ids, index);
        }
    }

    /// Nom et type sur une ligne ; passage, description et commentaire dépliés.
    fn typed_member_row(&mut self, ui: &mut Ui, ids: &[EntityId], index: usize) {
        let target = ids[index];
        let (name, description, comment, spec) = match self.project.entity(target) {
            Some(Entity::Attribute(a)) => (a.name, a.description, a.comment, a.spec),
            Some(Entity::Parameter(p)) => (p.name, p.description, p.comment, p.spec),
            Some(Entity::IoValue(v)) => (v.name, v.description, v.comment, v.spec),
            _ => return,
        };
        // La donnée associée d'une variante est facultative : le champ le dit.
        let is_variant = matches!(target, EntityId::Attribute(a)
            if self.project.attribute(a).and_then(|a| self.project.class(a.class))
                .is_some_and(|c| c.kind == ClassKind::Enumeration));
        let (type_name, type_hint) = if is_variant {
            ("inspecting.data_of", "inspecting.associated_data")
        } else {
            ("inspector.type_of", "common.type")
        };
        ui.push_id(target, |ui| {
            let shown = self.shown_name(&name);
            let open = self.unfoldable_row(ui, (ids, index), &shown, |view, ui| {
                let name_width = (ui.available_width() - 4.0) * 0.46;
                fixed_width(ui, name_width, |ui| {
                    view.member_name_field(ui, target, &name, &shown);
                });
                let label = view.tr_about(type_name, &shown);
                view.type_field(ui, target, &spec, &label, view.tr(type_hint));
            });
            self.unfolding_content(ui, target, open, |view, ui| {
                view.passing_field(ui, target, spec.passing, &shown);
                view.member_texts(ui, target, (&description, &comment), &shown);
            });
        });
    }

    fn member_name_field(&mut self, ui: &mut Ui, target: EntityId, name: &str, shown: &str) {
        let label = self.tr_about("inspector.name_of", shown);
        self.line_field(
            ui,
            target,
            EditedProperty::Name,
            name,
            (&label, "common.name"),
        );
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
            key: FieldKey::new(target, EditedProperty::Type),
            value: &spec.ty,
            from,
            name,
            hint,
            suggested: SuggestedClasses::All,
        }
        .show(ui, self.project, self.labels, &mut self.fields);
    }

    /// Par copie ou par référence. `owner` : nom de l'élément, pour distinguer au lecteur d'écran
    /// les lignes dépliées ensemble.
    fn passing_field(&mut self, ui: &mut Ui, target: EntityId, passing: Passing, owner: &str) {
        widgets::field_label(ui, self.tr("inspector.passing"));
        let options = [
            (Passing::Unspecified, self.tr("inspector.passing_none")),
            (Passing::Copy, self.tr("common.copy")),
            (Passing::Reference, self.tr("common.reference")),
        ];
        let shown = options.iter().find(|(value, _)| *value == passing);
        let combo = widgets::combo(("passing", target))
            .selected_text(shown.map_or("", |(_, text)| text))
            .width(ui.available_width())
            .truncate();
        let (response, changed) = widgets::combo_choice(ui, combo, passing, &options);
        response.accessible_name(self.tr_about("inspector.passing_of", owner));
        if let Some(passing) = changed {
            self.execute(with_type_spec(self.project, target, |spec| {
                spec.passing = passing;
            }));
        }
    }

    pub(super) fn method_row(
        &mut self,
        ui: &mut Ui,
        method: &Method,
        ids: &[EntityId],
        index: usize,
    ) {
        let target = ids[index];
        ui.push_id(target, |ui| {
            let shown = self.shown_name(&method.name);
            let open = self.unfoldable_row(ui, (ids, index), &shown, |view, ui| {
                view.member_name_field(ui, target, &method.name, &shown);
            });
            if !open {
                widgets::small_row(ui, |ui| {
                    ui.add_space(34.0);
                    let text = widgets::small_text(
                        ui,
                        self.labels.signature(self.project, self.lang, method),
                    );
                    let text = text.text_style(TextStyle::Monospace).size(12.0);
                    ui.add(egui::Label::new(text).truncate());
                });
                ui.add_space(6.0);
            }
            self.unfolding_content(ui, target, open, |view, ui| view.method_details(ui, method));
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
        let shown = self.shown_name(&method.name);
        self.member_comment(ui, target, &method.comment, &shown);
        ui.add_space(8.0);
        widgets::field_label(ui, self.tr("inspector.parameters"));
        let parameters = self.project.parameters_of(method.id);
        let ids: Vec<_> = parameters
            .iter()
            .map(|p| EntityId::Parameter(p.id))
            .collect();
        self.typed_member_list(ui, &ids);
        let add = "inspector.add_parameter";
        self.quick_add(ui, target, EditedProperty::NewParameter, add, add);

        ui.add_space(8.0);
        let label = self.tr("common.return_value");
        widgets::field_label(ui, label);
        ui.push_id("return", |ui| self.return_value(ui, method, label));
    }

    fn return_value(&mut self, ui: &mut Ui, method: &Method, label: &str) {
        let target = EntityId::ReturnValue(method.id);
        let value = self.project.return_value(method.id);
        let spec = value.map(|v| v.spec.clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(CONTROL_HEIGHT - 2.0);
            self.type_field(ui, target, &spec, label, self.tr("common.type"));
        });
        // Passage et description n'ont de sens qu'une fois un retour décrit.
        if let Some(value) = value {
            let owner = self.tr_about("inspector.return_of", &self.shown_name(&method.name));
            self.indented(ui, |view, ui| {
                view.passing_field(ui, target, value.spec.passing, &owner);
                view.member_texts(ui, target, (&value.description, &value.comment), &owner);
            });
        }
    }
}

fn fixed_width(ui: &mut Ui, width: f32, content: impl FnOnce(&mut Ui)) {
    let layout = Layout::left_to_right(Align::Center);
    ui.allocate_ui_with_layout(vec2(width, CONTROL_HEIGHT), layout, |ui| {
        ui.set_width(width);
        content(ui);
    });
}
