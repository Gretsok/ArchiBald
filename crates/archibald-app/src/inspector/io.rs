//! Actions, points d'entrée et de sortie : méthode et route, quand et répétition, destination,
//! entrée et sortie.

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

/// Les mots d'une section d'entrée ou de sortie : un point de sortie envoie, il ne reçoit pas.
struct IoWords {
    title: &'static str,
    /// Nom du champ de texte libre.
    free: &'static str,
    hint: &'static str,
    /// Nom du champ d'ajout d'une valeur typée.
    add: &'static str,
}

impl IoWords {
    fn of(kind: SystemKind, direction: IoDirection) -> Self {
        let (title, free, hint, add) = match (kind, direction) {
            (SystemKind::HttpCall, IoDirection::Input) => (
                "inspecting.sent",
                "inspecting.sent_text",
                "inspecting.sent_hint",
                "inspecting.add_sent",
            ),
            (SystemKind::HttpCall, IoDirection::Output) => (
                "inspecting.answer",
                "inspecting.answer_text",
                "inspecting.answer_hint",
                "inspecting.add_answer",
            ),
            (kind, IoDirection::Input) if kind.has_destination() => (
                "inspecting.content",
                "inspecting.content_text",
                "inspecting.content_hint",
                "inspecting.add_content",
            ),
            (_, IoDirection::Input) => (
                "inspecting.input",
                "inspecting.input_text",
                "inspecting.io_hint",
                "inspecting.add_input",
            ),
            (_, IoDirection::Output) => (
                "inspecting.output",
                "inspecting.output_text",
                "inspecting.io_hint",
                "inspecting.add_output",
            ),
        };
        Self {
            title,
            free,
            hint,
            add,
        }
    }
}

impl View<'_> {
    fn method_choice(&mut self, ui: &mut Ui, system: &System, label: &str) {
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
        combo.response.accessible_name(label);
        if chosen != system.http_method {
            let mut changed = system.clone();
            changed.http_method = chosen;
            self.update(changed);
        }
    }

    fn route_field(&mut self, ui: &mut Ui, system: &System, label: egui::Id, hint: &str) {
        let key = FieldKey::new(EntityId::System(system.id), Slot::Route);
        Field::new(key, &system.route, Label::Visible(label))
            .hint(hint)
            .font(FontSelection::Style(TextStyle::Monospace))
            .show(ui, &mut self.fields);
    }

    /// Ce qui situe un point d'entrée ou de sortie : méthode et route ou adresse, quand et
    /// répétition, ou destination.
    pub(super) fn boundary_details(&mut self, ui: &mut Ui, system: &System) {
        let target = EntityId::System(system.id);
        match system.kind {
            SystemKind::HttpEndpoint | SystemKind::HttpCall => {
                let (label, hint) = match system.kind {
                    SystemKind::HttpCall => ("inspecting.address", "inspecting.address_hint"),
                    _ => ("inspecting.route", "inspecting.route_hint"),
                };
                ui.add_space(8.0);
                let method_label = self.tr("inspecting.http_method");
                let route_label = widgets::field_label(ui, self.tr(label));
                let hint = self.tr(hint);
                match system.kind {
                    // Une adresse complète ne tient pas à côté de la méthode : elle a sa ligne.
                    SystemKind::HttpCall => {
                        self.route_field(ui, system, route_label, hint);
                        ui.add_space(8.0);
                        widgets::field_label(ui, method_label);
                        self.method_choice(ui, system, method_label);
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            self.method_choice(ui, system, method_label);
                            self.route_field(ui, system, route_label, hint);
                        });
                    }
                }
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
            SystemKind::File | SystemKind::Message | SystemKind::Notification => {
                let (label, hint) = match system.kind {
                    SystemKind::File => ("inspecting.file_path", "inspecting.file_path_hint"),
                    SystemKind::Message => ("inspecting.channel", "inspecting.channel_hint"),
                    _ => ("inspecting.recipient", "inspecting.recipient_hint"),
                };
                ui.add_space(8.0);
                let label = widgets::field_label(ui, self.tr(label));
                let field = Field::new(
                    FieldKey::new(target, Slot::Destination),
                    &system.destination,
                    Label::Visible(label),
                )
                .hint(self.tr(hint));
                // Un chemin et un canal s'écrivent comme du code ; un destinataire, en mots.
                let field = match system.kind {
                    SystemKind::Notification => field,
                    _ => field.font(FontSelection::Style(TextStyle::Monospace)),
                };
                field.show(ui, &mut self.fields);
            }
            SystemKind::Standard
            | SystemKind::Application
            | SystemKind::External
            | SystemKind::Action
            | SystemKind::Reference => {}
        }
    }

    /// Entrée ou sortie : texte libre, puis valeurs typées comme les paramètres d'une méthode.
    pub(super) fn io_section(&mut self, ui: &mut Ui, system: &System, direction: IoDirection) {
        let target = EntityId::System(system.id);
        let (text, slot) = match direction {
            IoDirection::Input => (&system.input, Slot::Input),
            IoDirection::Output => (&system.output, Slot::Output),
        };
        let words = IoWords::of(system.kind, direction);
        widgets::section(ui, self.tr(words.title));
        Field::new(
            FieldKey::new(target, slot),
            text,
            Label::Named(self.tr(words.free)),
        )
        .hint(self.tr(words.hint))
        .multiline()
        .show(ui, &mut self.fields);
        ui.add_space(6.0);
        let values = self.project.io_values(system.id, direction);
        let ids: Vec<_> = values.iter().map(|v| EntityId::IoValue(v.id)).collect();
        for index in 0..ids.len() {
            self.typed_member(ui, &ids, index);
        }
        let name = self.tr(words.add);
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
