//! Champ de texte relié à un brouillon : une seule modification du projet par saisie.

use crate::{
    draft::{Drafts, FieldKey},
    widgets,
};
use egui::{
    Align, Id, Key, Response, TextEdit, Ui,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};

/// Ce dont un champ a besoin pour vivre : les saisies en cours et le champ qui attend le focus.
pub struct FieldEditing<'a> {
    pub drafts: &'a mut Drafts,
    pub focus: &'a mut Option<FieldKey>,
}

/// D'où vient le nom accessible du champ.
pub enum Label<'a> {
    /// Étiquette visible déjà affichée.
    Visible(Id),
    /// Aucune étiquette propre (cellule d'une liste) : nom lu par les lecteurs d'écran.
    Named(&'a str),
}

pub struct Field<'a> {
    key: FieldKey,
    value: &'a str,
    label: Label<'a>,
    hint: &'a str,
    multiline: bool,
    /// Garder le focus après Entrée, pour enchaîner les ajouts.
    repeat: bool,
    strong: bool,
    font: Option<egui::FontSelection>,
}

impl<'a> Field<'a> {
    pub fn new(key: FieldKey, value: &'a str, label: Label<'a>) -> Self {
        Self {
            key,
            value,
            label,
            hint: "",
            multiline: false,
            repeat: false,
            strong: false,
            font: None,
        }
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    /// Plusieurs lignes : Entrée valide, Maj+Entrée va à la ligne.
    pub fn multiline(mut self) -> Self {
        self.multiline = true;
        self
    }

    pub fn repeat(mut self) -> Self {
        self.repeat = true;
        self
    }

    /// Texte plus grand, pour le nom de l'élément affiché.
    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    /// Police du texte saisi (chasse fixe pour une route, un type).
    pub fn font(mut self, font: impl Into<egui::FontSelection>) -> Self {
        self.font = Some(font.into());
        self
    }

    pub fn show(self, ui: &mut Ui, state: &mut FieldEditing<'_>) -> Response {
        let key = self.key;
        let id = key.id();
        let mut text = state.drafts.text(key).unwrap_or(self.value).to_owned();

        let wanted = state.focus.take_if(|wanted| *wanted == key).is_some();
        if wanted {
            focus_and_select(ui, id, &text);
        }

        let focused = ui.memory(|m| m.has_focus(id));
        let enter = focused && ui.input(|i| i.modifiers.is_none() && i.key_pressed(Key::Enter));
        if self.multiline && enter {
            ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
            ui.memory_mut(|m| m.surrender_focus(id));
        }

        let mut edit = if self.multiline {
            let newline = egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::Enter);
            TextEdit::multiline(&mut text)
                .desired_rows(2)
                .return_key(newline)
        } else {
            TextEdit::singleline(&mut text)
        };
        if let Some(font) = self.font {
            edit = edit.font(font);
        }
        let margin = if self.strong {
            edit = edit.font(egui::FontId::new(
                18.0,
                archibald_canvas::theme::title_font(),
            ));
            egui::Margin::symmetric(10, 6)
        } else {
            widgets::field_margin()
        };
        let frame = widgets::field_frame(ui, id, margin);
        let response = ui.add(
            edit.id(id)
                .hint_text(self.hint)
                .desired_width(f32::INFINITY)
                .frame(frame),
        );
        let response = match self.label {
            Label::Visible(label) => response.labelled_by(label),
            Label::Named(name) => response.accessible_name(name),
        };
        if wanted {
            response.scroll_to_me(Some(Align::Center));
        }
        update_draft(ui, &response, key, text, state.drafts);
        if self.repeat && enter && response.lost_focus() {
            response.request_focus();
        }
        response
    }
}

/// Met à jour le brouillon d'après ce qui vient de se passer dans le champ.
pub fn update_draft(
    ui: &Ui,
    response: &Response,
    key: FieldKey,
    text: String,
    drafts: &mut Drafts,
) {
    if response.changed() {
        drafts.edit(key, text);
    }
    if response.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            drafts.cancel(key);
        } else if drafts.text(key).is_some() {
            drafts.validate();
        }
    }
}

/// Donne le focus et sélectionne tout : taper remplace.
pub fn focus_and_select(ui: &Ui, id: Id, text: &str) {
    ui.memory_mut(|m| m.request_focus(id));
    let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
    state.cursor.set_char_range(Some(all));
    state.store(ui.ctx(), id);
}

/// Valide le brouillon dont le champ n'est plus affiché ou n'a plus le focus.
pub fn validate_unfocused_draft(ctx: &egui::Context, drafts: &mut Drafts) {
    let orphan = drafts
        .active()
        .is_some_and(|d| !ctx.memory(|m| m.has_focus(d.key.id())));
    if orphan {
        drafts.validate();
    }
}
