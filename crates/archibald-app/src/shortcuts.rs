//! Raccourcis clavier : lecture et liste affichée par F1.

use crate::{
    action::{Action, PickerPurpose},
    dialog, widgets,
};
use archibald_canvas::theme::{self, Palette};
use archibald_i18n::Lang;
use egui::{
    Context, FontId, Grid, Key, KeyboardShortcut, Label, Modifiers, RichText, Role, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo, vec2,
};

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

/// Où se trouve l'utilisateur, pour n'activer que ce qui a un sens.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShortcutScope {
    Home,
    Editor {
        /// Une saisie est en cours : annuler et rétablir appartiennent au champ.
        typing: bool,
    },
}

/// Actions demandées au clavier. Les touches reconnues sont retirées de l'entrée ; aucune n'est une
/// frappe de texte, un champ actif ne perd donc rien.
pub fn take_shortcut_actions(ctx: &Context, place: ShortcutScope) -> Vec<Action> {
    let mut out = Vec::new();
    ctx.input_mut(|i| {
        // Touche tenue : le son, ou la lecture, ne doit pas s'arrêter et reprendre sans fin.
        let held = i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: Key::M | Key::L,
                    repeat: true,
                    ..
                }
            )
        });
        let mut on = |modifiers, key, action: Action| {
            if i.consume_shortcut(&KeyboardShortcut::new(modifiers, key)) {
                out.push(action);
            }
        };
        on(Modifiers::NONE, Key::F1, Action::ShowShortcuts);
        on(CTRL, Key::O, Action::AskOpenProject);
        match place {
            ShortcutScope::Home => on(CTRL, Key::N, Action::AskNewProject),
            ShortcutScope::Editor { typing } => {
                if !typing {
                    // Le plus précis d'abord : Ctrl+Z accepterait aussi Ctrl+Maj+Z.
                    on(CTRL_SHIFT, Key::Z, Action::Redo);
                    on(CTRL, Key::Z, Action::Undo);
                    on(CTRL, Key::Y, Action::Redo);
                }
                on(CTRL_SHIFT, Key::N, Action::NewClass);
                on(CTRL, Key::N, Action::NewSystem);
                // Avant Ctrl+E, qui accepterait aussi Ctrl+Maj+E.
                on(CTRL_SHIFT, Key::E, Action::ShowBoundary);
                on(CTRL, Key::E, Action::ShowExport);
                on(CTRL_SHIFT, Key::D, Action::ShowModels);
                on(Modifiers::NONE, Key::F5, Action::Refresh);
                on(CTRL, Key::P, Action::Pick(PickerPurpose::Search));
                on(CTRL, Key::F, Action::Pick(PickerPurpose::Search));
                on(CTRL_SHIFT, Key::M, Action::ToggleSound);
                on(CTRL_SHIFT, Key::L, Action::ToggleReplayPause);
                on(CTRL_SHIFT, Key::R, Action::SkipReplay);
            }
        }
        if held {
            out.retain(|action| !matches!(action, Action::ToggleSound | Action::ToggleReplayPause));
        }
    });
    out
}

/// Nom traduit d'une combinaison (`Ctrl+Maj+Z`), avec la touche Commande sur Mac.
pub fn shortcut_text(ctx: &egui::Context, lang: Lang, key: &'static str) -> String {
    archibald_canvas::shortcut_text_for_os(ctx.os(), lang.tr(key))
}

const PROJECT_SHORTCUTS: [(&str, &str); 15] = [
    ("keys.new_system", "bar.new_system"),
    ("keys.new_class", "bar.new_class"),
    ("keys.undo", "bar.undo"),
    ("keys.redo", "bar.redo"),
    ("keys.search", "bar.search"),
    ("keys.export", "bar.export"),
    ("boundary.keys", "boundary.title"),
    ("models.keys", "models.title"),
    ("refresh.keys", "refresh.button"),
    ("keys.open", "home.open"),
    ("keys.new_project", "shortcuts.new_project"),
    ("keys.live_pause", "shortcuts.live_pause"),
    ("keys.live_skip", "shortcuts.live_skip"),
    ("keys.sound", "shortcuts.sound"),
    ("keys.help", "shortcuts.title"),
];

const GRAPH_SHORTCUTS: [(&str, &str); 15] = [
    ("keys.arrows", "shortcuts.arrows"),
    ("keys.nudge", "shortcuts.nudge"),
    ("keys.enter", "shortcuts.enter"),
    ("keys.rename", "shortcuts.rename"),
    ("keys.parent", "shortcuts.parent"),
    ("keys.link", "shortcuts.link"),
    ("keys.edges", "shortcuts.edges"),
    ("keys.delete", "shortcuts.delete"),
    ("keys.copy", "shortcuts.copy"),
    ("keys.cut", "shortcuts.cut"),
    ("keys.paste", "shortcuts.paste"),
    ("keys.drop", "shortcuts.drop"),
    ("keys.pan", "shortcuts.pan"),
    ("keys.zoom", "shortcuts.zoom"),
    ("keys.fit", "shortcuts.fit"),
];

const TYPING_SHORTCUTS: [(&str, &str); 3] = [
    ("keys.enter", "shortcuts.validate"),
    ("keys.newline", "shortcuts.newline"),
    ("keys.escape", "shortcuts.cancel"),
];

/// Faux quand la fenêtre doit se fermer.
pub fn show_shortcuts_dialog(ctx: &Context, lang: Lang) -> bool {
    let title = lang.tr("shortcuts.title");
    let close = lang.tr("app.close");
    let ((), closed) = dialog::show_dialog(ctx, "shortcuts", title, close, 520.0, |ui, _| {
        let groups: [(&'static str, &[(&'static str, &'static str)]); 3] = [
            ("shortcuts.in_project", &PROJECT_SHORTCUTS),
            ("shortcuts.in_graph", &GRAPH_SHORTCUTS),
            ("shortcuts.in_field", &TYPING_SHORTCUTS),
        ];
        for (index, (title, lines)) in groups.into_iter().enumerate() {
            if index > 0 {
                widgets::section(ui, lang.tr(title));
            } else {
                widgets::heading(ui, lang.tr(title));
            }
            ui.add_space(4.0);
            // Des lignes à la hauteur des touches, pas des boutons.
            ui.spacing_mut().interact_size.y = 26.0;
            Grid::new(title)
                .num_columns(2)
                .min_col_width(170.0)
                .min_row_height(26.0)
                .spacing([16.0, 4.0])
                .show(ui, |ui| {
                    for (shortcut, text) in lines {
                        let shortcut = shortcut_text(ui.ctx(), lang, shortcut);
                        ui.horizontal(|ui| show_keycaps(ui, &shortcut))
                            .response
                            .widget_info(|| WidgetInfo::labeled(Role::Label, true, &shortcut));
                        ui.add(Label::new(lang.tr(text)).wrap());
                        ui.end_row();
                    }
                });
        }
    });
    !closed
}

/// Une combinaison dessinée en touches de clavier. Une description (« + et -, Ctrl+molette »)
/// reste en toutes lettres.
fn show_keycaps(ui: &mut Ui, text: &str) {
    let palette = Palette::of(ui.ctx());
    let parts: Vec<_> = text.split('+').collect();
    let described = parts.iter().any(|p| p.trim().is_empty() || p.contains(','));
    if described {
        let text = RichText::new(text).font(FontId::new(13.0, theme::medium_font()));
        ui.label(text.color(palette.text));
        return;
    }
    ui.spacing_mut().item_spacing.x = 4.0;
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            ui.label(RichText::new("+").color(palette.secondary_text).size(12.0));
        }
        let font = FontId::new(12.5, theme::medium_font());
        let galley = ui
            .painter()
            .layout_no_wrap((*part).to_owned(), font, palette.text);
        let size = vec2((galley.size().x + 14.0).max(24.0), 24.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        // Le bord inférieur plus épais donne le relief d'une touche.
        let base = rect.translate(vec2(0.0, 1.5));
        ui.painter().rect_filled(base, 6, palette.separator);
        let border = Stroke::new(1.0, palette.separator);
        ui.painter()
            .rect(rect, 6, palette.card_background, border, StrokeKind::Inside);
        let at = rect.center() - galley.size() / 2.0;
        ui.painter().galley(at, galley, palette.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(place: ShortcutScope, modifiers: Modifiers, key: Key) -> Vec<Action> {
        let ctx = Context::default();
        let event = egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let input = egui::RawInput {
            events: vec![egui::Event::ModifiersChanged(modifiers), event],
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            out.extend(take_shortcut_actions(ui.ctx(), place))
        });
        output.textures_delta.clear();
        out
    }

    #[test]
    fn undo_and_redo_are_told_apart() {
        let editor = ShortcutScope::Editor { typing: false };
        assert_eq!(press(editor, CTRL, Key::Z), [Action::Undo]);
        assert_eq!(press(editor, CTRL_SHIFT, Key::Z), [Action::Redo]);
        assert_eq!(press(editor, CTRL, Key::Y), [Action::Redo]);
        assert_eq!(press(editor, CTRL_SHIFT, Key::N), [Action::NewClass]);
    }

    #[test]
    fn a_field_keeps_its_own_undo_and_every_letter() {
        let typing = ShortcutScope::Editor { typing: true };
        assert_eq!(press(typing, CTRL, Key::Z), []);
        assert_eq!(press(typing, Modifiers::NONE, Key::N), []);
        assert_eq!(press(typing, CTRL, Key::E), [Action::ShowExport]);
    }

    #[test]
    fn the_sound_is_cut_at_any_time_in_a_project() {
        for typing in [false, true] {
            let editor = ShortcutScope::Editor { typing };
            assert_eq!(press(editor, CTRL_SHIFT, Key::M), [Action::ToggleSound]);
            assert_eq!(press(editor, CTRL, Key::M), []);
        }
        assert_eq!(press(ShortcutScope::Home, CTRL_SHIFT, Key::M), []);
    }

    #[test]
    fn a_replay_is_paused_or_skipped_at_any_time() {
        for typing in [false, true] {
            let editor = ShortcutScope::Editor { typing };
            assert_eq!(
                press(editor, CTRL_SHIFT, Key::L),
                [Action::ToggleReplayPause]
            );
            assert_eq!(press(editor, CTRL_SHIFT, Key::R), [Action::SkipReplay]);
        }
        assert_eq!(press(ShortcutScope::Home, CTRL_SHIFT, Key::R), []);
    }

    #[test]
    fn home_creates_projects_and_the_editor_systems() {
        assert_eq!(
            press(ShortcutScope::Home, CTRL, Key::N),
            [Action::AskNewProject]
        );
        assert_eq!(press(ShortcutScope::Home, CTRL, Key::Z), []);
    }

    #[test]
    fn entries_and_exits_and_refresh_have_their_own_keys() {
        let editor = ShortcutScope::Editor { typing: false };
        assert_eq!(press(editor, CTRL_SHIFT, Key::E), [Action::ShowBoundary]);
        assert_eq!(press(editor, CTRL_SHIFT, Key::D), [Action::ShowModels]);
        assert_eq!(press(editor, CTRL, Key::E), [Action::ShowExport]);
        assert_eq!(press(editor, Modifiers::NONE, Key::F5), [Action::Refresh]);
        let typing = ShortcutScope::Editor { typing: true };
        assert_eq!(press(typing, Modifiers::NONE, Key::F5), [Action::Refresh]);
        assert_eq!(press(ShortcutScope::Home, Modifiers::NONE, Key::F5), []);
    }
}
