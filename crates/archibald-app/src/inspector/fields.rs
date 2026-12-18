//! Champs de métadonnées qu'un système définit pour tous ses descendants.

use super::View;
use crate::{
    draft::{FieldKey, Slot, with_options},
    icons::Icon,
    text_field::{Field, Label},
    widgets,
};
use archibald_core::{EntityId, MetadataField, MetadataKind, MetadataOption, SystemId};
use egui::Ui;

impl View<'_> {
    pub(super) fn defined_fields(&mut self, ui: &mut Ui, owner: SystemId) {
        widgets::section(ui, self.tr("inspector.defined_fields"));
        widgets::hint(ui, self.tr("inspector.defined_fields_help"));
        ui.add_space(6.0);
        let fields = self.project.fields_defined_by(owner);
        let ids: Vec<_> = fields
            .iter()
            .map(|f| EntityId::MetadataField(f.id))
            .collect();
        for (index, field) in fields.iter().enumerate() {
            ui.push_id(field.id, |ui| self.defined_field(ui, field, &ids, index));
        }
        self.quick_add(
            ui,
            EntityId::System(owner),
            Slot::NewField,
            "inspector.add_field",
        );
    }

    fn defined_field(
        &mut self,
        ui: &mut Ui,
        field: &MetadataField,
        ids: &[EntityId],
        index: usize,
    ) {
        let target = ids[index];
        let name = self.name(&field.name);
        let more = self
            .lang
            .tr_with("inspector.more_about", &[("name", &name)]);
        let open = widgets::row(
            ui,
            self,
            widgets::CONTROL,
            |view, ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let open = view.disclosure(ui, target, &name);
                // Le nom seul ne dirait pas, dans la liste, de quel champ il s'agit.
                let label = view
                    .lang
                    .tr_with("inspector.field_name_of", &[("name", &name)]);
                Field::new(
                    FieldKey::new(target, Slot::Name),
                    &field.name,
                    Label::Named(&label),
                )
                .hint(view.tr("inspector.field_name"))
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
                widgets::hint(ui, &self.field_summary(field));
            });
            ui.add_space(6.0);
        }
        self.unfold(ui, target, open, |view, ui| {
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
        let mut wants_list = is_list;
        let combo = widgets::combo("kind")
            .selected_text(kinds[usize::from(is_list)].1)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (value, text) in kinds {
                    if widgets::menu_choice(ui, text, wants_list == value) {
                        wants_list = value;
                    }
                }
            });
        combo.response.labelled_by(label);
        if wants_list != is_list {
            let mut field = field.clone();
            field.kind = if wants_list {
                MetadataKind::Enumeration(Vec::new())
            } else {
                MetadataKind::FreeText
            };
            self.update(field);
        }
        if let MetadataKind::Enumeration(options) = &field.kind {
            self.options(ui, options, target);
        }
        self.description_field(
            ui,
            target,
            &field.description,
            "common.description",
            "inspector.field_description_hint",
        );
        ui.add_space(2.0);
        let required = self.check(
            ui,
            field.required,
            self.tr("inspector.required"),
            self.tr("inspector.required_help"),
        );
        if let Some(required) = required {
            let mut field = field.clone();
            field.required = required;
            self.update(field);
        }
    }

    fn options(&mut self, ui: &mut Ui, options: &[MetadataOption], target: EntityId) {
        ui.add_space(8.0);
        widgets::field_label(ui, self.tr("inspector.options"));
        for option in options {
            ui.push_id(option.id, |ui| {
                let remove = self
                    .lang
                    .tr_with("inspector.remove_option", &[("name", &option.label)]);
                let shown = self.name(&option.label);
                let name = self
                    .lang
                    .tr_with("inspector.option_of", &[("name", &shown)]);
                let mut removed = false;
                widgets::row(
                    ui,
                    &mut self.fields,
                    widgets::CONTROL,
                    |fields, ui| {
                        Field::new(
                            FieldKey::new(target, Slot::Option(option.id)),
                            &option.label,
                            Label::Named(&name),
                        )
                        .show(ui, fields)
                    },
                    |_, ui| removed = widgets::icon_button(ui, Icon::Close, &remove).clicked(),
                );
                if removed {
                    let edit = |o: &mut Vec<MetadataOption>| o.retain(|o| o.id != option.id);
                    if let Some(command) = with_options(self.project, target, edit) {
                        self.execute(command);
                    }
                }
            });
        }
        self.quick_add(ui, target, Slot::NewOption, "inspector.add_option");
    }
}
