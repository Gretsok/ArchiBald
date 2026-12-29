//! Champ de type : texte libre, avec les classes du projet en suggestion.
//!
//! Entrée et Tab gardent le texte tel quel, sauf si une suggestion a été désignée avec les flèches :
//! taper `String` n'est jamais remplacé d'office par une classe au nom voisin.
//!
//! Dans une collection (`Map<String, Comm`), les suggestions portent sur le type en cours
//! d'écriture ; en choisir une referme les chevrons restés ouverts.

use crate::{
    draft::FieldKey,
    text_field::{FieldEditing, focus_and_select, update_draft},
    types::{ClassLabels, SuggestedClasses, close_brackets, type_being_typed},
    widgets,
};
use archibald_canvas::theme::Palette;
use archibald_core::{Project, SystemId, TypeRef};
use egui::{
    EventFilter, FontSelection, Id, Key, Modifiers, Popup, PopupCloseBehavior, Response,
    ScrollArea, TextEdit, TextStyle, Ui,
};

const MAX_SUGGESTIONS: usize = 40;

#[derive(Clone, Default)]
struct SuggestionList {
    open: bool,
    highlighted: Option<usize>,
    /// Texte pour lequel la liste est valable.
    text: String,
    /// Échap a fermé la liste jusqu'à la prochaine frappe.
    dismissed: bool,
}

pub struct TypeField<'a> {
    pub key: FieldKey,
    pub value: &'a TypeRef,
    pub from: SystemId,
    pub name: &'a str,
    pub hint: &'a str,
    pub suggested: SuggestedClasses,
}

impl TypeField<'_> {
    pub fn show(
        self,
        ui: &mut Ui,
        project: &Project,
        labels: &ClassLabels,
        state: &mut FieldEditing<'_>,
    ) -> Response {
        let Self {
            key,
            value,
            from,
            name,
            hint,
            suggested,
        } = self;
        let id = key.id();
        let mut text = match state.drafts.text(key) {
            Some(draft) => draft.to_owned(),
            None => labels.display(project, value, from),
        };
        let wanted = state.focus.take_if(|wanted| *wanted == key).is_some();
        if wanted {
            focus_and_select(ui, id, &text);
        }

        let list_id = id.with("list");
        let mut list: SuggestionList = ui.data(|d| d.get_temp(list_id)).unwrap_or_default();
        let mut chosen = None;
        if list.open {
            let count = labels
                .suggestions(type_being_typed(&list.text).1, suggested, MAX_SUGGESTIONS)
                .len();
            chosen = take_list_keys(ui, &mut list, count);
        }
        // Tab déplace déjà le focus ; Entrée et le clic le rendent.
        let leaves_by_tab = ui.input(|i| i.key_pressed(Key::Tab));

        // Une classe du projet, même au fond d'une collection, se lit au crayon.
        let is_class = !labels.parse(&text, from).classes().is_empty();
        let mut edit = TextEdit::singleline(&mut text)
            .id(id)
            .hint_text(hint)
            .font(FontSelection::Style(TextStyle::Monospace))
            .desired_width(f32::INFINITY)
            .frame(widgets::field_frame(ui, id, widgets::field_margin()))
            .event_filter(EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: list.open,
                tab: false,
            });
        if is_class {
            edit = edit.text_color(Palette::of(ui.ctx()).project_type);
        }
        let response = keep_focus_over_list(ui, list.open, list_id, |ui| ui.add(edit));
        let response = response.accessible_name(name);
        if wanted {
            response.scroll_to_me(Some(egui::Align::Center));
        }
        if response.changed() || list.text != text {
            list.highlighted = None;
            list.dismissed = false;
            list.text.clone_from(&text);
        }

        let (start, part) = type_being_typed(&text);
        let suggestions = labels.suggestions(part, suggested, MAX_SUGGESTIONS);
        list.open = response.has_focus()
            && (state.drafts.text(key).is_some() || response.changed())
            && !list.dismissed
            && !suggestions.is_empty();
        // Flèche bas : parcourir les classes sans rien taper.
        if response.has_focus() && !list.open && !suggestions.is_empty() {
            let down = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));
            if down {
                list.open = true;
                list.dismissed = false;
                state.drafts.edit(key, text.clone());
            }
        }
        let clicked = show_suggestions(&response, list_id, &list, &suggestions);

        if let Some(index) = chosen.or(clicked)
            && let Some((_, label)) = suggestions.get(index)
        {
            state
                .drafts
                .edit(key, close_brackets(&format!("{}{label}", &text[..start])));
            state.drafts.validate();
            list = SuggestionList::default();
            if !leaves_by_tab {
                ui.memory_mut(|m| m.surrender_focus(id));
            }
        } else {
            update_draft(ui, &response, key, text, state.drafts);
        }
        ui.data_mut(|d| d.insert_temp(list_id, list));
        response
    }
}

/// Touches destinées à la liste, retirées avant que le champ ne les voie. Renvoie la suggestion
/// validée.
fn take_list_keys(ui: &Ui, list: &mut SuggestionList, count: usize) -> Option<usize> {
    ui.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            list.open = false;
            list.dismissed = true;
            list.highlighted = None;
        }
        if count == 0 {
            return None;
        }
        if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
            list.highlighted = Some(list.highlighted.map_or(0, |n| (n + 1) % count));
        }
        if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
            let previous = list.highlighted.unwrap_or(0);
            list.highlighted = Some((previous + count - 1) % count);
        }
        let highlighted = list.highlighted?;
        // Tab n'est pas retirée : elle déplace aussi le focus.
        let accept = i.consume_key(Modifiers::NONE, Key::Enter) || i.key_pressed(Key::Tab);
        accept.then_some(highlighted)
    })
}

/// Presser la liste ne doit pas retirer le focus au champ : la liste se fermerait avant d'avoir
/// reçu le clic.
fn keep_focus_over_list<R>(
    ui: &mut Ui,
    open: bool,
    list_id: Id,
    show: impl FnOnce(&mut Ui) -> R,
) -> R {
    let layer = egui::LayerId::new(egui::PopupKind::Popup.order(), list_id.with("popup"));
    let ctx = ui.ctx().clone();
    let pointed = ctx.pointer_interact_pos().and_then(|p| ctx.layer_id_at(p));
    if !open || pointed != Some(layer) {
        return show(ui);
    }
    let policy = |policy| {
        ctx.options_mut(|o| std::mem::replace(&mut o.input_options.surrender_focus_on, policy))
    };
    let usual = policy(egui::SurrenderFocusOn::Never);
    let out = show(ui);
    policy(usual);
    out
}

fn show_suggestions(
    field: &Response,
    id: Id,
    list: &SuggestionList,
    suggestions: &[(archibald_core::ClassId, &str)],
) -> Option<usize> {
    let shown = Popup::from_response(field)
        .id(id.with("popup"))
        .open(list.open)
        .close_behavior(PopupCloseBehavior::IgnoreClicks)
        .width(field.rect.width().max(220.0))
        .gap(4.0)
        .frame(widgets::menu_frame(&field.ctx))
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    let mut clicked = None;
                    for (index, (_, label)) in suggestions.iter().enumerate() {
                        let selected = list.highlighted == Some(index);
                        let item = widgets::list_row(ui, label, selected);
                        if selected {
                            item.scroll_to_me(None);
                        }
                        // À l'appui et non au relâchement : le champ perd le focus entre les deux.
                        if item.is_pointer_button_down_on() || item.clicked() {
                            clicked = Some(index);
                        }
                    }
                    clicked
                })
                .inner
        });
    shown.and_then(|shown| shown.inner)
}
