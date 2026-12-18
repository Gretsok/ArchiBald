//! Barre du haut : où l'on est, et les actions principales. Le reste est dans le menu « ⋯ ».

use crate::{
    action::{Action, PickerPurpose},
    icons::{self, Icon},
    session::Session,
    settings::{Settings, ThemeChoice, UI_SCALES, system_lang},
    shortcuts::keys,
    widgets::{self, Look},
};
use archibald_canvas::theme::Palette;
use archibald_core::{EntityId, SystemId};
use archibald_export::display_name;
use archibald_i18n::Lang;
use egui::{Align, Layout, Rect, Sense, Stroke, Ui, UiBuilder, vec2};

pub const HEIGHT: f32 = 44.0;

pub struct TopBar<'a> {
    pub session: &'a Session,
    pub graph: SystemId,
    pub lang: Lang,
    pub settings: &'a Settings,
    pub inspector_open: bool,
}

impl TopBar<'_> {
    pub fn show(&self, ui: &mut Ui, rect: Rect, out: &mut Vec<Action>) {
        let palette = Palette::of(ui.ctx());
        ui.painter().rect_filled(rect, 0.0, palette.panel);
        let line = Stroke::new(1.0, palette.rule);
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 0.5, line);

        let inner = rect.shrink2(vec2(12.0, 0.0));
        // Les libellés disparaissent avant que le fil d'Ariane ne devienne illisible.
        let compact = rect.width() < 860.0;
        // Largeur des actions mesurée à l'image précédente : elle dépend de la langue.
        let id = ui.scope_id().with(("actions_width", compact));
        let width: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(300.0);
        let (crumbs, actions) = inner.split_left_right_at_x(inner.right() - width);
        let crumbs = crumbs.with_max_x(crumbs.right() - 12.0);
        // Place sans limite à droite, pour mesurer les libellés entiers.
        let actions = actions.with_max_x(actions.left() + 2000.0);
        let layout = Layout::left_to_right(Align::Center);
        ui.scope_builder(UiBuilder::new().max_rect(crumbs).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            self.breadcrumb(ui, palette, crumbs, out);
        });
        ui.scope_builder(UiBuilder::new().max_rect(actions).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            self.actions(ui, palette, compact, out);
            let used = ui.min_rect().right() - actions.left();
            if (used - width).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(id, used));
                ui.ctx().request_discard("top bar width changed");
            }
        });
    }

    fn breadcrumb(&self, ui: &mut Ui, palette: &Palette, room: Rect, out: &mut Vec<Action>) {
        let (mark, response) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        icons::paint_mark(ui.painter(), mark, palette);
        response.on_hover_text("ArchiBald");
        ui.add_space(6.0);

        let project = self.session.project();
        let mut path: Vec<_> = project
            .ancestors_or_self(self.graph)
            .map(|s| (s.id, display_name(self.lang, &s.name)))
            .collect();
        path.reverse();

        // Garder le premier et les derniers ; ce qui manque de place passe dans un menu.
        let width = |text: &str| {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let galley = ui
                .painter()
                .layout_no_wrap(text.to_owned(), font, palette.ink);
            galley.size().x.min(200.0) + 40.0
        };
        let widths: Vec<_> = path.iter().map(|(_, name)| width(name)).collect();
        let mut left = room.width() - 40.0 - widths[0];
        let mut first_shown = path.len();
        for (index, width) in widths.iter().enumerate().skip(1).rev() {
            let reserve = if index > 1 { 40.0 } else { 0.0 };
            if *width + reserve > left && index + 1 < path.len() {
                break;
            }
            left -= width;
            first_shown = index;
        }

        for (index, (id, name)) in path.iter().enumerate() {
            let hidden = index > 0 && index < first_shown;
            if hidden && index > 1 {
                continue;
            }
            if index > 0 {
                let (rect, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                Icon::ChevronRight.paint(
                    ui.painter(),
                    rect.shrink2(vec2(0.0, 2.0)),
                    palette.ink_soft,
                );
            }
            if hidden {
                let more = self.lang.tr("bar.hidden_path");
                widgets::more_menu(ui, more, |ui| {
                    for (id, name) in &path[1..first_shown] {
                        if widgets::menu_item(ui, name, None, true) {
                            out.push(Action::OpenGraph(*id));
                        }
                    }
                });
                continue;
            }
            let current = index + 1 == path.len();
            ui.push_id(index, |ui| {
                ui.set_max_width(ui.available_width().min(220.0));
                let response = widgets::button(ui, Look::Quiet, None, name);
                if current {
                    // Où l'on est : souligné d'un trait, comme un onglet de classeur.
                    let rect = response.rect.shrink2(vec2(12.0, 2.0));
                    ui.painter().hline(
                        rect.x_range(),
                        rect.bottom(),
                        Stroke::new(1.5, palette.ink),
                    );
                    ui.ctx()
                        .accesskit_node_builder(response.id, |node| node.set_selected(true));
                }
                if response.clicked() {
                    out.push(if current {
                        Action::Reveal(EntityId::System(project.root()))
                    } else {
                        Action::OpenGraph(*id)
                    });
                }
            });
        }
    }

    fn actions(&self, ui: &mut Ui, palette: &Palette, compact: bool, out: &mut Vec<Action>) {
        let tr = |key| self.lang.tr(key);
        let mut main = |ui: &mut Ui, look, icon, name, shortcut, action| {
            let response = widgets::button_with(ui, look, Some(icon), tr(name), compact);
            if response.on_hover_text(keys(self.lang, shortcut)).clicked() {
                out.push(action);
            }
        };
        main(
            ui,
            // Dans une transaction, l'action principale est de la relire.
            if self.session.transaction().is_some() {
                Look::Outline
            } else {
                Look::Accent
            },
            Icon::System,
            "bar.new_system",
            "keys.new_system",
            Action::NewSystem,
        );
        main(
            ui,
            Look::Outline,
            Icon::Class,
            "bar.new_class",
            "keys.new_class",
            Action::NewClass,
        );
        separator(ui, palette);
        for (icon, name, shortcut, enabled, action) in [
            (
                Icon::Undo,
                "bar.undo",
                "keys.undo",
                self.session.can_undo(),
                Action::Undo,
            ),
            (
                Icon::Redo,
                "bar.redo",
                "keys.redo",
                self.session.can_redo(),
                Action::Redo,
            ),
            (
                Icon::Search,
                "bar.search",
                "keys.search",
                true,
                Action::Pick(PickerPurpose::Search),
            ),
        ] {
            let name = format!("{} ({})", tr(name), keys(self.lang, shortcut));
            let response = ui
                .add_enabled_ui(enabled, |ui| widgets::icon_button(ui, icon, &name))
                .inner;
            if response.clicked() {
                out.push(action);
            }
        }
        separator(ui, palette);
        let mut main = |ui: &mut Ui, look, icon, name, shortcut, action| {
            let response = widgets::button_with(ui, look, Some(icon), tr(name), compact);
            if response.on_hover_text(keys(self.lang, shortcut)).clicked() {
                out.push(action);
            }
        };
        main(
            ui,
            Look::Quiet,
            Icon::Export,
            "bar.export",
            "keys.export",
            Action::ShowExport,
        );
        let inspector = if self.inspector_open {
            "bar.hide_inspector"
        } else {
            "bar.show_inspector"
        };
        if widgets::icon_button(ui, Icon::Inspector, tr(inspector)).clicked() {
            out.push(Action::ToggleInspector);
        }
        widgets::more_menu(ui, tr("bar.more"), |ui| self.menu(ui, out));
    }

    fn menu(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        let tr = |key| self.lang.tr(key);
        if widgets::menu_item(ui, tr("bar.project_settings"), None, true) {
            out.push(Action::Reveal(EntityId::System(
                self.session.project().root(),
            )));
        }
        if widgets::menu_item(ui, tr("bar.connect_ai"), None, true) {
            out.push(Action::ShowAiLink);
        }
        if widgets::menu_item(ui, tr("version.history"), None, true) {
            out.push(Action::ShowHistory);
        }
        ui.separator();
        preferences_menu(ui, self.lang, self.settings, out);
        let help = keys(self.lang, "keys.help");
        if widgets::menu_item(ui, tr("shortcuts.title"), Some(&help), true) {
            out.push(Action::ShowShortcuts);
        }
        ui.separator();
        let open = keys(self.lang, "keys.open");
        if widgets::menu_item(ui, tr("bar.open_other"), Some(&open), true) {
            out.push(Action::AskOpenProject);
        }
        if widgets::menu_item(ui, tr("bar.close_project"), None, true) {
            out.push(Action::CloseProject);
        }
    }
}

fn separator(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(5.0, 20.0), Sense::hover());
    let stroke = Stroke::new(1.0, palette.rule);
    ui.painter().vline(rect.center().x, rect.y_range(), stroke);
}

/// Thème, langue et taille de l'interface.
pub fn preferences_menu(ui: &mut Ui, lang: Lang, settings: &Settings, out: &mut Vec<Action>) {
    ui.menu_button(lang.tr("app.theme"), |ui| {
        for theme in ThemeChoice::ALL {
            let selected = settings.theme == theme;
            if widgets::menu_choice(ui, lang.tr(theme.label_key()), selected) {
                out.push(Action::SetTheme(theme));
            }
        }
    });
    ui.menu_button(lang.tr("app.language"), |ui| {
        let system = lang.tr_with("app.lang_system", &[("name", system_lang().native_name())]);
        if widgets::menu_choice(ui, &system, settings.lang.is_none()) {
            out.push(Action::SetLang(None));
        }
        for choice in Lang::ALL {
            let selected = settings.lang == Some(choice);
            if widgets::menu_choice(ui, choice.native_name(), selected) {
                out.push(Action::SetLang(Some(choice)));
            }
        }
    });
    ui.menu_button(lang.tr("app.ui_scale"), |ui| {
        for scale in UI_SCALES {
            let text = lang.tr_with("block.percent", &[("n", &scale.to_string())]);
            if widgets::menu_choice(ui, &text, settings.ui_scale == scale) {
                out.push(Action::SetUiScale(scale));
            }
        }
    });
}
