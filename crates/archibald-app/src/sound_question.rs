//! Au premier projet ouvert : garder les sons, ou les couper. Tout le monde n'aime pas qu'une
//! application fasse du bruit sans prévenir.

use crate::{
    action::Action,
    dialog,
    widgets::{self, ButtonStyle},
};
use archibald_i18n::Lang;
use egui::Context;

/// Fermer sans choisir garde les sons, et vaut réponse : on ne demande qu'une fois.
pub fn show_sound_question(ctx: &Context, lang: Lang, out: &mut Vec<Action>) {
    let title = lang.tr("sound_question.title");
    let close = lang.tr("app.close");
    let ((), closed) = dialog::show_dialog(ctx, "sound", title, close, 440.0, |ui, opened| {
        ui.label(lang.tr("sound_question.text"));
        let shortcut = [("key", lang.tr("keys.sound"))];
        widgets::hint(ui, &lang.tr_with("sound_question.later", &shortcut));
        dialog::button_row(ui, |ui| {
            let keep = lang.tr("sound_question.keep");
            let keep = widgets::button(ui, ButtonStyle::Accent, None, keep);
            if opened.0 {
                keep.request_focus();
            }
            if keep.clicked() {
                out.push(Action::AnswerSoundQuestion { keep: true });
            }
            let mute = lang.tr("sound_question.mute");
            if widgets::button(ui, ButtonStyle::Outline, None, mute).clicked() {
                out.push(Action::AnswerSoundQuestion { keep: false });
            }
        });
    });
    if closed {
        out.push(Action::AnswerSoundQuestion { keep: true });
    }
}
