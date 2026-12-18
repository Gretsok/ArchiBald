//! Valeurs des métadonnées que les systèmes parents demandent à celui-ci.

use super::View;
use crate::{
    draft::{FieldKey, Slot},
    text_field::{Field, Label},
    widgets,
};
use archibald_core::{
    Command, EntityId, MetadataContent, MetadataField, MetadataKind, MetadataOption, SystemId,
};
use egui::{ComboBox, RichText, Ui};

impl View<'_> {
    pub(super) fn metadata_values(&mut self, ui: &mut Ui, system: SystemId) {
        let fields = self.project.fields_applicable_to(system);
        if fields.is_empty() {
            return;
        }
        widgets::section(ui, self.tr("common.metadata"));
        for field in fields {
            self.metadata_value(ui, system, field);
            ui.add_space(4.0);
        }
    }

    fn metadata_value(&mut self, ui: &mut Ui, system: SystemId, field: &MetadataField) {
        let name = self.name(&field.name);
        let value = self.project.metadata_value(system, field.id);
        let origin = self.lang.tr_with(
            "inspector.defined_by",
            &[("name", &self.system_name(field.owner))],
        );
        let label = widgets::small_row(ui, |ui| {
            let label = widgets::field_label(ui, &name);
            let text = RichText::new(origin).small().italics();
            ui.add(egui::Label::new(text.color(self.palette.ink_soft)).truncate());
            label
        });
        match &field.kind {
            MetadataKind::FreeText => {
                let text = match value.map(|v| &v.content) {
                    Some(MetadataContent::Text(text)) => text.as_str(),
                    _ => "",
                };
                let target = EntityId::MetadataValue(system, field.id);
                Field::new(
                    FieldKey::new(target, Slot::Value),
                    text,
                    Label::Visible(label),
                )
                .hint(&field.description)
                .show(ui, &mut self.fields);
            }
            MetadataKind::Enumeration(options) => {
                let current = match value.map(|v| &v.content) {
                    Some(MetadataContent::Option(id)) => options.iter().find(|o| o.id == *id),
                    _ => None,
                };
                if let Some(content) = self.option_choice(ui, field, options, current, label) {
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
    fn option_choice(
        &self,
        ui: &mut Ui,
        field: &MetadataField,
        options: &[MetadataOption],
        current: Option<&MetadataOption>,
        label: egui::Id,
    ) -> Option<Option<MetadataContent>> {
        let none = self.tr("inspector.no_value");
        let mut chosen = None;
        let combo = ComboBox::from_id_salt(("value", field.id))
            .selected_text(current.map_or(none, |o| &o.label))
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), none).clicked() {
                    chosen = Some(None);
                }
                for option in options {
                    let selected = current.is_some_and(|c| c.id == option.id);
                    if ui.selectable_label(selected, &option.label).clicked() {
                        chosen = Some(Some(MetadataContent::Option(option.id)));
                    }
                }
            });
        let response = combo.response.labelled_by(label);
        if !field.description.is_empty() {
            response.on_hover_text(&field.description);
        }
        chosen
    }
}
