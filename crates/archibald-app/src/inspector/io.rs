//! Actions, points d'entrée et de sortie : méthode et route, quand et répétition, destination,
//! entrée et sortie.

use super::InspectorView;
use crate::{
    draft::{EditedProperty, FieldKey},
    text_field::{Field, Label},
    widgets,
};
use archibald_core::{EntityId, HttpMethod, IoDirection, System, SystemKind};
use egui::{FontSelection, Id, TextStyle, Ui};

const METHODS: [HttpMethod; 8] = [
    HttpMethod::Unspecified,
    HttpMethod::Get,
    HttpMethod::Post,
    HttpMethod::Put,
    HttpMethod::Patch,
    HttpMethod::Delete,
    HttpMethod::Head,
    HttpMethod::Options,
];

/// Les mots d'une section d'entrée ou de sortie : un point de sortie envoie, il ne reçoit pas.
struct IoWords {
    title: &'static str,
    /// Nom du champ de texte libre.
    free_text: &'static str,
    hint: &'static str,
    /// Nom du champ d'ajout d'une valeur typée.
    add: &'static str,
}

impl IoWords {
    fn of(kind: SystemKind, direction: IoDirection) -> Self {
        let (title, free_text, hint, add) = match (kind, direction) {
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
            free_text,
            hint,
            add,
        }
    }
}

impl InspectorView<'_> {
    fn method_choice(&mut self, ui: &mut Ui, system: &System, label: &str) {
        // Les méthodes s'écrivent comme dans le protocole : rien à traduire.
        let methods = METHODS.map(|method| {
            let text = match method {
                HttpMethod::Unspecified => self.tr("inspecting.no_method"),
                method => method.verb().unwrap_or_default(),
            };
            (method, text)
        });
        let current = methods.iter().find(|(m, _)| *m == system.http_method);
        let current = egui::RichText::new(current.map_or("", |(_, text)| text));
        let combo = widgets::combo(("http_method", system.id))
            .selected_text(current.monospace())
            .width(96.0)
            .height(f32::INFINITY);
        let (response, changed) = widgets::combo_choice(ui, combo, system.http_method, &methods);
        response.accessible_name(label);
        if let Some(method) = changed {
            self.update(system, |s| s.http_method = method);
        }
    }

    /// Champ d'une ligne sous son étiquette. `code` : ce qu'on y tape s'écrit à chasse fixe.
    fn labelled_field(
        &mut self,
        ui: &mut Ui,
        key: FieldKey,
        text: &str,
        (label, hint): (Id, &'static str),
        code: bool,
    ) {
        let mut field = Field::new(key, text, Label::Visible(label)).hint(self.tr(hint));
        if code {
            field = field.font(FontSelection::Style(TextStyle::Monospace));
        }
        field.show(ui, &mut self.fields);
    }

    /// Ce qui situe un point d'entrée ou de sortie : méthode et route ou adresse, quand et
    /// répétition, ou destination.
    pub(super) fn boundary_details(&mut self, ui: &mut Ui, system: &System) {
        let key = |slot| FieldKey::new(EntityId::System(system.id), slot);
        let method_label = self.tr("inspecting.http_method");
        let (slot, text, label, hint) = match system.kind {
            SystemKind::HttpEndpoint => {
                ui.add_space(8.0);
                let label = widgets::field_label(ui, self.tr("inspecting.route"));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    self.method_choice(ui, system, method_label);
                    let texts = (label, "inspecting.route_hint");
                    self.labelled_field(ui, key(EditedProperty::Route), &system.route, texts, true);
                });
                return;
            }
            SystemKind::Task => {
                for (slot, text, label, hint) in [
                    (
                        EditedProperty::Schedule,
                        &system.schedule,
                        "inspecting.schedule",
                        "inspecting.schedule_hint",
                    ),
                    (
                        EditedProperty::Recurrence,
                        &system.recurrence,
                        "inspecting.recurrence",
                        "inspecting.recurrence_hint",
                    ),
                ] {
                    ui.add_space(8.0);
                    let label = widgets::field_label(ui, self.tr(label));
                    self.labelled_field(ui, key(slot), text, (label, hint), false);
                }
                return;
            }
            SystemKind::HttpCall => (
                EditedProperty::Route,
                &system.route,
                "inspecting.address",
                "inspecting.address_hint",
            ),
            SystemKind::File => (
                EditedProperty::Destination,
                &system.destination,
                "inspecting.file_path",
                "inspecting.file_path_hint",
            ),
            SystemKind::Message => (
                EditedProperty::Destination,
                &system.destination,
                "inspecting.channel",
                "inspecting.channel_hint",
            ),
            SystemKind::Notification => (
                EditedProperty::Destination,
                &system.destination,
                "inspecting.recipient",
                "inspecting.recipient_hint",
            ),
            SystemKind::Standard
            | SystemKind::Application
            | SystemKind::External
            | SystemKind::Action
            | SystemKind::Reference => return,
        };
        ui.add_space(8.0);
        let label = widgets::field_label(ui, self.tr(label));
        // Une adresse, un chemin et un canal s'écrivent comme du code ; un destinataire, en mots.
        let code = system.kind != SystemKind::Notification;
        self.labelled_field(ui, key(slot), text, (label, hint), code);
        if system.kind == SystemKind::HttpCall {
            // Une adresse complète ne tient pas à côté de la méthode : chacune a sa ligne.
            ui.add_space(8.0);
            widgets::field_label(ui, method_label);
            self.method_choice(ui, system, method_label);
        }
    }

    /// Entrée ou sortie : texte libre, puis valeurs typées comme les paramètres d'une méthode.
    pub(super) fn io_section(&mut self, ui: &mut Ui, system: &System, direction: IoDirection) {
        let target = EntityId::System(system.id);
        let (text, slot) = match direction {
            IoDirection::Input => (&system.input, EditedProperty::Input),
            IoDirection::Output => (&system.output, EditedProperty::Output),
        };
        let words = IoWords::of(system.kind, direction);
        widgets::section(ui, self.tr(words.title));
        let label = Label::Named(self.tr(words.free_text));
        self.paragraph_field(ui, FieldKey::new(target, slot), text, label, words.hint);
        ui.add_space(6.0);
        let values = self.project.io_values(system.id, direction);
        let ids: Vec<_> = values.iter().map(|v| EntityId::IoValue(v.id)).collect();
        self.typed_member_list(ui, &ids);
        let slot = EditedProperty::NewIoValue(direction);
        self.quick_add(ui, target, slot, words.add, "inspector.add_parameter");
    }
}
