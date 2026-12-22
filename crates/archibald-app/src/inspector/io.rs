//! Actions et points d'entrée : méthode et route, quand et répétition, entrée et sortie.

use super::View;
use crate::{
    draft::{FieldKey, Slot},
    text_field::{Field, Label},
    widgets,
};
use archibald_core::{EntityId, HttpMethod, IoDirection, System, SystemKind};
use egui::{FontSelection, TextStyle, Ui};

pub(super) const METHODS: [HttpMethod; 8] = [
    HttpMethod::Unspecified,
    HttpMethod::Get,
    HttpMethod::Post,
    HttpMethod::Put,
    HttpMethod::Patch,
    HttpMethod::Delete,
    HttpMethod::Head,
    HttpMethod::Options,
];

/// Les méthodes s'écrivent comme dans le protocole : rien à traduire.
pub(super) fn method_text(method: HttpMethod) -> Option<&'static str> {
    Some(match method {
        HttpMethod::Unspecified => return None,
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
        HttpMethod::Put => "PUT",
        HttpMethod::Patch => "PATCH",
        HttpMethod::Delete => "DELETE",
        HttpMethod::Head => "HEAD",
        HttpMethod::Options => "OPTIONS",
    })
}

impl View<'_> {
    /// Ce qui situe un point d'entrée : méthode et route, ou quand et répétition.
    pub(super) fn entry_details(&mut self, ui: &mut Ui, system: &System) {
        let target = EntityId::System(system.id);
        match system.kind {
            SystemKind::HttpEndpoint => {
                ui.add_space(8.0);
                let method_label = self.tr("inspecting.http_method");
                let route_label = widgets::field_label(ui, self.tr("inspecting.route"));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let none = self.tr("inspecting.no_method");
                    let text = |m| method_text(m).unwrap_or(none);
                    let mut chosen = system.http_method;
                    let combo = widgets::combo(("http_method", system.id))
                        .selected_text(egui::RichText::new(text(chosen)).monospace())
                        .width(96.0)
                        .height(f32::INFINITY)
                        .show_ui(ui, |ui| {
                            for method in METHODS {
                                if widgets::menu_choice(ui, text(method), chosen == method) {
                                    chosen = method;
                                }
                            }
                        });
                    combo.response.accessible_name(method_label);
                    if chosen != system.http_method {
                        let mut changed = system.clone();
                        changed.http_method = chosen;
                        self.update(changed);
                    }
                    Field::new(
                        FieldKey::new(target, Slot::Route),
                        &system.route,
                        Label::Visible(route_label),
                    )
                    .hint(self.tr("inspecting.route_hint"))
                    .font(FontSelection::Style(TextStyle::Monospace))
                    .show(ui, &mut self.fields);
                });
            }
            SystemKind::Task => {
                for (slot, text, label, hint) in [
                    (
                        Slot::Schedule,
                        &system.schedule,
                        "inspecting.schedule",
                        "inspecting.schedule_hint",
                    ),
                    (
                        Slot::Recurrence,
                        &system.recurrence,
                        "inspecting.recurrence",
                        "inspecting.recurrence_hint",
                    ),
                ] {
                    ui.add_space(8.0);
                    let label = widgets::field_label(ui, self.tr(label));
                    Field::new(FieldKey::new(target, slot), text, Label::Visible(label))
                        .hint(self.tr(hint))
                        .show(ui, &mut self.fields);
                }
            }
            _ => {}
        }
    }

    /// Entrée ou sortie : texte libre, puis valeurs typées comme les paramètres d'une méthode.
    pub(super) fn io_section(&mut self, ui: &mut Ui, system: &System, direction: IoDirection) {
        let target = EntityId::System(system.id);
        let (title, text, slot, free) = match direction {
            IoDirection::Input => (
                "inspecting.input",
                &system.input,
                Slot::Input,
                "inspecting.input_text",
            ),
            IoDirection::Output => (
                "inspecting.output",
                &system.output,
                Slot::Output,
                "inspecting.output_text",
            ),
        };
        widgets::section(ui, self.tr(title));
        Field::new(
            FieldKey::new(target, slot),
            text,
            Label::Named(self.tr(free)),
        )
        .hint(self.tr("inspecting.io_hint"))
        .multiline()
        .show(ui, &mut self.fields);
        ui.add_space(6.0);
        let values = self.project.io_values(system.id, direction);
        let ids: Vec<_> = values.iter().map(|v| EntityId::IoValue(v.id)).collect();
        for index in 0..ids.len() {
            self.typed_member(ui, &ids, index);
        }
        let add = match direction {
            IoDirection::Input => "inspecting.add_input",
            IoDirection::Output => "inspecting.add_output",
        };
        let name = self.tr(add);
        Field::new(
            FieldKey::new(target, Slot::NewIoValue(direction)),
            "",
            Label::Named(name),
        )
        .hint(self.tr("inspector.add_parameter"))
        .repeat()
        .show(ui, &mut self.fields);
    }
}
