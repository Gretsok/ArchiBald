//! Champs de métadonnées qu'un système définit : pour son contenu, ou pour lui seul.

use super::InspectorView;
use crate::{
    draft::{EditedProperty, FieldKey, with_options},
    icons::Icon,
    text_field::{Field, Label},
    widgets,
};
use archibald_core::{
    EntityId, MetadataField, MetadataKind, MetadataOption, MetadataScope, SystemId,
};
use egui::Ui;

impl InspectorView<'_> {
    /// Champs que `owner` transmet à tout son contenu.
    pub(super) fn transmitted_fields_section(&mut self, ui: &mut Ui, owner: SystemId) {
        widgets::section(ui, self.tr("inspector.defined_fields"));
        widgets::hint(ui, self.tr("inspector.defined_fields_help"));
        ui.add_space(6.0);
        self.field_list(ui, owner, MetadataScope::Descendants);
        let (target, add) = (EntityId::System(owner), "inspector.add_field");
        self.quick_add(ui, target, EditedProperty::NewField, add, add);
    }

    /// Champs propres à `owner`, chacun suivi de sa valeur : rien ne se transmet.
    pub(super) fn own_fields_section(&mut self, ui: &mut Ui, owner: SystemId) {
        widgets::section(ui, self.tr("inspector.own_metadata"));
        widgets::hint(ui, self.tr("inspector.own_metadata_help"));
        ui.add_space(6.0);
        self.field_list(ui, owner, MetadataScope::Own);
        let (target, add) = (EntityId::System(owner), "inspector.add_own_field");
        self.quick_add(ui, target, EditedProperty::NewOwnField, add, add);
    }

    fn field_list(&mut self, ui: &mut Ui, owner: SystemId, scope: MetadataScope) {
        let fields = self.project.fields_with_scope(owner, scope);
        let ids: Vec<_> = fields
            .iter()
            .map(|f| EntityId::MetadataField(f.id))
            .collect();
        for (index, field) in fields.iter().enumerate() {
            ui.push_id(field.id, |ui| self.field_row(ui, field, &ids, index));
        }
    }

    fn field_row(&mut self, ui: &mut Ui, field: &MetadataField, ids: &[EntityId], index: usize) {
        let target = ids[index];
        let name = self.shown_name(&field.name);
        let open = self.unfoldable_row(ui, (ids, index), &name, |view, ui| {
            // Le nom seul ne dirait pas, dans la liste, de quel champ il s'agit.
            let label = view.tr_about("inspector.field_name_of", &name);
            let texts = (&*label, "inspector.field_name");
            view.line_field(ui, target, EditedProperty::Name, &field.name, texts);
        });
        if field.scope == MetadataScope::Own {
            // Le nom est juste au-dessus ; le lecteur d'écran a besoin de le réentendre.
            let label = self.tr_about("inspector.own_value_of", &name);
            ui.horizontal(|ui| {
                ui.add_space(34.0);
                ui.vertical(|ui| {
                    self.value_field(ui, field.owner, field, Label::Named(&label));
                });
            });
        }
        if !open {
            widgets::small_row(ui, |ui| {
                ui.add_space(34.0);
                widgets::hint(ui, &self.field_summary(field));
            });
            ui.add_space(6.0);
        }
        self.unfolding_content(ui, target, open, |view, ui| {
            view.field_details(ui, field, target)
        });
    }

    fn field_summary(&self, field: &MetadataField) -> String {
        let kind = match &field.kind {
            MetadataKind::FreeText => self.tr("inspector.free_text").to_owned(),
            MetadataKind::Enumeration(options) if options.is_empty() => {
                self.tr("inspector.empty_choice").to_owned()
            }
            MetadataKind::Enumeration(options) => {
                let labels: Vec<_> = options.iter().map(|o| o.label.as_str()).collect();
                labels.join(", ")
            }
        };
        if field.required {
            format!("{kind} · {}", self.tr("inspector.required_short"))
        } else {
            kind
        }
    }

    fn field_details(&mut self, ui: &mut Ui, field: &MetadataField, target: EntityId) {
        let is_list = matches!(field.kind, MetadataKind::Enumeration(_));
        let label = widgets::field_label(ui, self.tr("inspector.field_kind"));
        let kinds = [
            (false, self.tr("inspector.free_text")),
            (true, self.tr("inspector.choice")),
        ];
        let combo = widgets::combo("kind")
            .selected_text(kinds[usize::from(is_list)].1)
            .width(ui.available_width());
        let (response, changed) = widgets::combo_choice(ui, combo, is_list, &kinds);
        response.labelled_by(label);
        if let Some(wants_list) = changed {
            self.update(field, |f| {
                f.kind = if wants_list {
                    MetadataKind::Enumeration(Vec::new())
                } else {
                    MetadataKind::FreeText
                };
            });
        }
        if let MetadataKind::Enumeration(options) = &field.kind {
            self.option_list(ui, options, target);
        }
        self.description_field(
            ui,
            target,
            &field.description,
            "common.description",
            "inspector.field_description_hint",
        );
        ui.add_space(2.0);
        let (text, help) = ("inspector.required", "inspector.required_help");
        if let Some(required) = self.changed_checkbox(ui, field.required, text, help) {
            self.update(field, |f| f.required = required);
        }
    }

    fn option_list(&mut self, ui: &mut Ui, options: &[MetadataOption], target: EntityId) {
        ui.add_space(8.0);
        widgets::field_label(ui, self.tr("inspector.options"));
        for option in options {
            ui.push_id(option.id, |ui| {
                let remove = self.tr_about("inspector.remove_option", &option.label);
                let shown = self.shown_name(&option.label);
                let name = self.tr_about("inspector.option_of", &shown);
                let mut removed = false;
                widgets::row_with_trailing_control(
                    ui,
                    &mut self.fields,
                    widgets::CONTROL_HEIGHT,
                    |fields, ui| {
                        Field::new(
                            FieldKey::new(target, EditedProperty::Option(option.id)),
                            &option.label,
                            Label::Named(&name),
                        )
                        .show(ui, fields)
                    },
                    |_, ui| removed = widgets::icon_button(ui, Icon::Close, &remove).clicked(),
                );
                if removed {
                    self.execute(with_options(self.project, target, |options| {
                        options.retain(|o| o.id != option.id);
                    }));
                }
            });
        }
        let add = "inspector.add_option";
        self.quick_add(ui, target, EditedProperty::NewOption, add, add);
    }
}
