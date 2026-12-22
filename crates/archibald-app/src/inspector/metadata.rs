//! Valeurs des métadonnées d'un système : celles qu'il hérite de ses ancêtres, puis les siennes.

use super::InspectorView;
use crate::{
    draft::{EditedProperty, FieldKey},
    text_field::{Field, Label},
    widgets,
};
use archibald_core::{
    Command, EntityId, MetadataContent, MetadataField, MetadataKind, MetadataOption, SystemId,
};
use egui::{RichText, Ui};

impl InspectorView<'_> {
    /// Champs que les ancêtres transmettent à `system`, chacun avec son origine.
    pub(super) fn inherited_values_section(&mut self, ui: &mut Ui, system: SystemId) {
        let fields = self.project.fields_inherited_by(system);
        if fields.is_empty() {
            return;
        }
        widgets::section(ui, self.tr("inspector.inherited_metadata"));
        for field in fields {
            self.inherited_value(ui, system, field);
            ui.add_space(4.0);
        }
    }

    fn inherited_value(&mut self, ui: &mut Ui, system: SystemId, field: &MetadataField) {
        let name = self.shown_name(&field.name);
        let origin = self.tr_about("inspector.defined_by", &self.system_name(field.owner));
        let label = widgets::small_row(ui, |ui| {
            let label = widgets::field_label(ui, &name);
            let text = RichText::new(origin).small().italics();
            ui.add(egui::Label::new(text.color(self.palette.secondary_text)).truncate());
            label
        });
        self.value_field(ui, system, field, Label::Visible(label));
    }

    /// Saisie de la valeur de `field` pour `system`, et l'avertissement s'il manque.
    pub(super) fn value_field(
        &mut self,
        ui: &mut Ui,
        system: SystemId,
        field: &MetadataField,
        label: Label<'_>,
    ) {
        let value = self.project.metadata_value(system, field.id);
        match &field.kind {
            MetadataKind::FreeText => {
                let text = match value.map(|v| &v.content) {
                    Some(MetadataContent::Text(text)) => text.as_str(),
                    _ => "",
                };
                let target = EntityId::MetadataValue(system, field.id);
                Field::new(FieldKey::new(target, EditedProperty::Value), text, label)
                    .hint(&field.description)
                    .show(ui, &mut self.fields);
            }
            MetadataKind::Enumeration(options) => {
                let current = match value.map(|v| &v.content) {
                    Some(MetadataContent::Option(id)) => options.iter().find(|o| o.id == *id),
                    _ => None,
                };
                if let Some(content) = self.changed_option(ui, field, options, current, label) {
                    self.execute(Command::SetMetadata {
                        system,
                        field: field.id,
                        content,
                    });
                }
            }
        }
        if field.required && value.is_none() {
            let text = RichText::new(self.tr("inspector.required_missing")).small();
            ui.label(text.color(self.palette.warning));
        }
    }

    /// Renvoie le nouveau contenu si le choix a changé (`None` intérieur : effacé).
    fn changed_option(
        &self,
        ui: &mut Ui,
        field: &MetadataField,
        options: &[MetadataOption],
        current: Option<&MetadataOption>,
        label: Label<'_>,
    ) -> Option<Option<MetadataContent>> {
        let none = self.tr("inspector.no_value");
        let mut chosen = None;
        let combo = widgets::combo(("value", field.id))
            .selected_text(current.map_or(none, |o| &o.label))
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                if widgets::menu_choice(ui, none, current.is_none()) {
                    chosen = Some(None);
                }
                for option in options {
                    let selected = current.is_some_and(|c| c.id == option.id);
                    if widgets::menu_choice(ui, &option.label, selected) {
                        chosen = Some(Some(MetadataContent::Option(option.id)));
                    }
                }
            });
        let response = match label {
            Label::Visible(label) => combo.response.labelled_by(label),
            Label::Named(name) => combo.response.accessible_name(name),
        };
        if !field.description.is_empty() {
            response.on_hover_text(&field.description);
        }
        chosen
    }
}
