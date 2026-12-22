//! Barre du haut : où l'on est, et les actions principales. Le reste est dans le menu « ⋯ ».

use crate::motion;
use crate::{
    action::{Action, PickerPurpose},
    icons::Icon,
    session::Session,
    settings::{
        Effects, LiveChanges, Motion, Settings, ThemeChoice, UI_SCALES, VOLUMES, Wheel,
        system_lang, timbre_key,
    },
    shortcuts::keys,
    widgets::{self, Look},
};
use archibald_canvas::{
    DraggedNodes, NewNode, creatable, move_into,
    theme::{self, Palette, motion::QUICK},
};
use archibald_core::{ClassKind, EntityId, Project, SystemId, SystemKind};
use archibald_export::display_name;
use archibald_i18n::Lang;
use archibald_sound::Timbre;
use egui::{
    Align, FontId, Layout, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, WidgetText, pos2,
    vec2,
};

pub const HEIGHT: f32 = 56.0;
/// Hauteur de la pastille du fil d'Ariane.
const TRACK: f32 = 36.0;
/// Écart entre la pastille et ses segments.
const INSET: f32 = 3.0;
const SEPARATOR: f32 = 16.0;
const MORE: f32 = 30.0;

pub struct TopBar<'a> {
    pub session: &'a Session,
    /// Le projet que montre le graphe.
    pub project: &'a Project,
    pub graph: SystemId,
    pub lang: Lang,
    pub settings: &'a Settings,
    pub inspector_open: bool,
    /// Démarrée par un lanceur : les versions se gèrent d'ici.
    pub versions: bool,
    /// Des changements reçus d'ailleurs peuvent être relus.
    pub has_changes: bool,
}

impl TopBar<'_> {
    pub fn show(&self, ui: &mut Ui, rect: Rect, out: &mut Vec<Action>) {
        let palette = Palette::of(ui.ctx());
        ui.painter().rect_filled(rect, 0.0, palette.panel);
        let line = Stroke::new(1.0, palette.rule);
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 0.5, line);

        let inner = rect
            .with_min_x(rect.left() + 16.0)
            .with_max_x(rect.right() - 12.0);
        // Les libellés disparaissent avant que le fil d'Ariane ne devienne illisible.
        let compact = rect.width() < 980.0;
        // Largeur des actions mesurée à l'image précédente : elle dépend de la langue.
        let id = ui.scope_id().with(("actions_width", compact));
        let width: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(300.0);
        let (crumbs, actions) = inner.split_left_right_at_x(inner.right() - width);
        let crumbs = crumbs.with_max_x(crumbs.right() - 16.0);
        // Place sans limite à droite, pour mesurer les libellés entiers.
        let actions = actions.with_max_x(actions.left() + 2000.0);
        let layout = Layout::left_to_right(Align::Center);
        ui.scope_builder(UiBuilder::new().max_rect(crumbs).layout(layout), |ui| {
            // Rien ne déborde sur les actions, même dans une fenêtre très étroite.
            ui.set_clip_rect(crumbs.expand2(vec2(0.0, 8.0)).intersect(ui.clip_rect()));
            if crumbs.width() > 180.0 {
                let wordmark = crumbs.width() > 520.0;
                widgets::brand(ui, 28.0, wordmark).on_hover_text("ArchiBald");
                ui.add_space(14.0);
            }
            let room = ui.available_rect_before_wrap();
            self.breadcrumb(ui, palette, room, out);
        });
        ui.scope_builder(UiBuilder::new().max_rect(actions).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            self.actions(ui, palette, compact, out);
            let used = ui.min_rect().right() - actions.left();
            if (used - width).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(id, used));
                ui.ctx().request_discard("top bar width changed");
            }
        });
    }

    /// Le chemin du système ouvert, en pastille : chaque ancêtre est un segment, celui qu'on
    /// regarde est une carte blanche posée dessus. Des nœuds tirés du graphe et lâchés sur un
    /// ancêtre y remontent.
    fn breadcrumb(&self, ui: &mut Ui, palette: &Palette, room: Rect, out: &mut Vec<Action>) {
        let project = self.project;
        let mut path: Vec<_> = project
            .ancestors_or_self(self.graph)
            .map(|s| (s.id, display_name(self.lang, &s.name)))
            .collect();
        path.reverse();

        let font = FontId::new(13.5, theme::medium());
        let current_font = FontId::new(13.5, theme::semibold());
        let last = path.len() - 1;
        let galleys: Vec<_> = path
            .iter()
            .enumerate()
            .map(|(index, (_, name))| {
                let font = if index == last {
                    current_font.clone()
                } else {
                    font.clone()
                };
                ui.painter().layout_no_wrap(name.clone(), font, palette.ink)
            })
            .collect();
        let segment = |index: usize| galleys[index].size().x.min(200.0) + 22.0;

        // Garder le premier et les derniers ; ce qui manque de place passe dans un menu.
        let room_width = room.width() - 2.0 * INSET;
        let width_from = |first_shown: usize| {
            let hidden = if first_shown > 1 {
                SEPARATOR + MORE
            } else {
                0.0
            };
            let shown: f32 = (first_shown.max(1)..path.len())
                .map(|i| SEPARATOR + segment(i))
                .sum();
            segment(0) + hidden + shown
        };
        let first_shown = (1..=path.len())
            .find(|first| *first == path.len() || width_from(*first) <= room_width)
            .unwrap_or(path.len());
        // Même le dernier ne tient pas : il est coupé plutôt que caché.
        let overflow = (width_from(first_shown) - room_width).max(0.0);

        let track_width = (width_from(first_shown) - overflow + 2.0 * INSET).min(room.width());
        let (track, _) = ui.allocate_exact_size(vec2(track_width, TRACK), Sense::hover());
        ui.painter()
            .rect_filled(track, theme::RADIUS_CONTROL, palette.table);
        let mut x = track.left() + INSET;
        let height = TRACK - 2.0 * INSET;
        for (index, (id, name)) in path.iter().enumerate() {
            let hidden = index > 0 && index < first_shown;
            if hidden && index > 1 {
                continue;
            }
            if index > 0 {
                let chevron = Rect::from_center_size(
                    pos2(x + SEPARATOR / 2.0, track.center().y),
                    vec2(10.0, 10.0),
                );
                Icon::ChevronRight.paint(ui.painter(), chevron, palette.ink_soft);
                x += SEPARATOR;
            }
            if hidden {
                let rect = Rect::from_min_size(pos2(x, track.top() + INSET), vec2(MORE, height));
                x += MORE;
                let more = self.lang.tr("bar.hidden_path");
                ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                    ui.spacing_mut().interact_size.y = height;
                    widgets::more_menu(ui, more, |ui| {
                        for (id, name) in &path[1..first_shown] {
                            if widgets::menu_item(ui, name, None, true) {
                                out.push(Action::OpenGraph(*id));
                            }
                        }
                    });
                });
                continue;
            }
            let current = index == last;
            let width = if current {
                (segment(index) - overflow).max(48.0_f32.min(room_width))
            } else {
                segment(index)
            };
            let rect = Rect::from_min_size(pos2(x, track.top() + INSET), vec2(width, height));
            x += width;
            let response = crumb(ui, rect, name, &galleys[index], current, palette);
            if !current && let Some(dragged) = response.dnd_release_payload::<DraggedNodes>() {
                out.push(Action::Execute(move_into(project, &dragged.0, *id)));
            }
            if response.clicked() {
                out.push(if current {
                    Action::Reveal(EntityId::System(project.root()))
                } else {
                    Action::OpenGraph(*id)
                });
            }
        }
    }

    fn actions(&self, ui: &mut Ui, palette: &Palette, compact: bool, out: &mut Vec<Action>) {
        let tr = |key| self.lang.tr(key);
        let mut main = |ui: &mut Ui, look, icon, name, shortcut, action| {
            let response = widgets::button_with(ui, look, Some(icon), tr(name), compact);
            if response
                .on_hover_text(keys(ui.ctx(), self.lang, shortcut))
                .clicked()
            {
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
        self.new_node_menu(ui, out);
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
            (
                Icon::Swap,
                "boundary.title",
                "boundary.keys",
                true,
                Action::ShowBoundary,
            ),
        ] {
            let name = format!("{} ({})", tr(name), keys(ui.ctx(), self.lang, shortcut));
            let response = ui
                .add_enabled_ui(enabled, |ui| widgets::icon_button(ui, icon, &name))
                .inner;
            if response.clicked() {
                out.push(action);
            }
        }
        separator(ui, palette);
        self.refresh_button(ui, palette, compact, out);
        let mut main = |ui: &mut Ui, look, icon, name, shortcut, action| {
            let response = widgets::button_with(ui, look, Some(icon), tr(name), compact);
            if response
                .on_hover_text(keys(ui.ctx(), self.lang, shortcut))
                .clicked()
            {
                out.push(action);
            }
        };
        main(
            ui,
            Look::Ink,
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

    /// Les autres genres de nœuds permis dans le graphe ouvert : la liste, l'ordre et les mots du
    /// menu du graphe (`creatable`), sans les deux qui ont leur bouton.
    fn new_node_menu(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        let others: Vec<NewNode> = creatable(self.project, self.graph)
            .into_iter()
            .filter(|new| {
                !matches!(
                    new,
                    NewNode::System(SystemKind::Standard) | NewNode::Class(ClassKind::Class)
                )
            })
            .collect();
        let name = self.lang.tr("node.menu_other");
        ui.add_enabled_ui(!others.is_empty(), |ui| {
            widgets::menu_below(ui, Icon::ChevronDown, name, |ui| {
                // Une douzaine de genres : à 200 % ou en petite fenêtre, la liste défile au lieu de
                // sortir de l'écran.
                let room = ui.ctx().content_rect().height() - 90.0;
                let list = egui::ScrollArea::vertical().max_height(room.max(120.0));
                list.show(ui, |ui| {
                    for new in others {
                        if widgets::menu_item(ui, self.lang.tr(new.name_key()), None, true) {
                            out.push(Action::NewNode(new));
                        }
                    }
                });
            });
        });
    }

    /// « Rafraîchir » : relit la base tout de suite. Pendant la lecture, désactivé et dit en
    /// toutes lettres ; quand la session sait déjà que la base a avancé, une pastille le signale.
    fn refresh_button(&self, ui: &mut Ui, palette: &Palette, compact: bool, out: &mut Vec<Action>) {
        let lang = self.lang;
        let running = self.session.is_refreshing();
        let count = self.session.newer_count().filter(|_| !running);
        let newer = count.is_some();
        let text = lang.tr(if running {
            "refresh.running"
        } else {
            "refresh.button"
        });
        let response = ui
            .add_enabled_ui(!running, |ui| {
                widgets::button_with(ui, Look::Outline, Some(Icon::Sync), text, compact)
            })
            .inner;
        let n = count.unwrap_or_default().to_string();
        let newer_text = lang.tr_with("refresh.newer", &[("n", &n)]);
        if newer {
            // La pastille ne dit rien seule : le nom lu et l'infobulle le disent aussi.
            let name = newer_text.clone();
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_label(name));
            let font = FontId::new(10.5, theme::semibold());
            let galley = ui.painter().layout_no_wrap(n.clone(), font, palette.panel);
            let size = vec2((galley.size().x + 8.0).max(16.0), 16.0);
            let center = pos2(response.rect.right() - 2.0, response.rect.top() + 2.0);
            let pill = Rect::from_center_size(center, size);
            ui.painter().rect(
                pill,
                8,
                palette.pencil,
                Stroke::new(1.5, palette.panel),
                egui::StrokeKind::Outside,
            );
            ui.painter()
                .galley(pill.center() - galley.size() / 2.0, galley, palette.panel);
        }
        let help = if self.session.transaction().is_some() {
            "refresh.help_transaction"
        } else {
            "refresh.help"
        };
        let keys = keys(ui.ctx(), lang, "refresh.keys");
        let mut tip = format!("{} ({keys})\n{}", lang.tr("refresh.button"), lang.tr(help));
        if newer {
            tip = format!("{newer_text}\n{tip}");
        }
        if response.on_hover_text(tip).clicked() {
            out.push(Action::Refresh);
        }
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
        if self.has_changes && widgets::menu_item(ui, tr("live.recent"), None, true) {
            out.push(Action::ToggleChanges);
        }
        ui.separator();
        preferences_menu(ui, self.lang, self.settings, self.versions, out);
        let help = keys(ui.ctx(), self.lang, "keys.help");
        if widgets::menu_item(ui, tr("shortcuts.title"), Some(&help), true) {
            out.push(Action::ShowShortcuts);
        }
        ui.separator();
        let open = keys(ui.ctx(), self.lang, "keys.open");
        if widgets::menu_item(ui, tr("bar.open_other"), Some(&open), true) {
            out.push(Action::AskOpenProject);
        }
        if widgets::menu_item(ui, tr("bar.close_project"), None, true) {
            out.push(Action::CloseProject);
        }
    }
}

/// Un segment du fil d'Ariane.
fn crumb(
    ui: &mut Ui,
    rect: Rect,
    name: &str,
    galley: &std::sync::Arc<egui::Galley>,
    current: bool,
    palette: &Palette,
) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(("crumb", name)), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let radius = theme::RADIUS_CONTROL - 2;
    // Des nœuds tirés du graphe passent au-dessus : ce segment peut les recevoir.
    let target = !current && response.dnd_hover_payload::<DraggedNodes>().is_some();
    let hover = motion::toggle(
        ui.ctx(),
        response.id.with("hover"),
        response.hovered(),
        QUICK,
    );
    if current {
        // Où l'on est : une carte posée sur la pastille.
        ui.painter()
            .add(palette.soft_shadow(0.3).as_shape(rect, radius));
        ui.painter().rect_filled(rect, radius, palette.sheet);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_selected(true));
    } else if hover > 0.0 {
        let fill = palette.sheet.gamma_multiply(0.6 * hover);
        ui.painter().rect_filled(rect, radius, fill);
    }
    if response.has_focus() {
        widgets::focus_ring_inside(ui, rect, radius);
    }
    if target {
        ui.painter().rect_filled(rect, radius, palette.sheet);
        let ring = Stroke::new(2.0, palette.accent);
        ui.painter()
            .rect_stroke(rect, radius, ring, egui::StrokeKind::Inside);
    }
    let color = if current {
        palette.ink
    } else {
        palette.ink_soft.lerp_to_gamma(palette.ink, hover)
    };
    let text = rect.shrink2(vec2(11.0, 0.0));
    let shown = if galley.size().x > text.width() {
        // Trop long : coupé, le nom entier en infobulle.
        let font = galley
            .job
            .sections
            .first()
            .map(|s| s.format.font_id.clone());
        let font = font.unwrap_or_default();
        let wrapped = WidgetText::from(name).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            text.width(),
            font,
        );
        response.clone().on_hover_text(name);
        wrapped
    } else {
        galley.clone()
    };
    let at = pos2(text.left(), rect.center().y - shown.size().y / 2.0);
    ui.painter().galley(at, shown, color);
    response
}

fn separator(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 22.0), Sense::hover());
    let stroke = Stroke::new(1.0, palette.rule);
    ui.painter().vline(rect.center().x, rect.y_range(), stroke);
}

/// Thème, langue, taille de l'interface, animations, effets, changements en direct, sons et molette.
pub fn preferences_menu(
    ui: &mut Ui,
    lang: Lang,
    settings: &Settings,
    versions: bool,
    out: &mut Vec<Action>,
) {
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
    ui.menu_button(lang.tr("app.motion"), |ui| {
        for motion in Motion::ALL {
            let selected = settings.motion == motion;
            if widgets::menu_choice(ui, lang.tr(motion.label_key()), selected) {
                out.push(Action::SetMotion(motion));
            }
        }
    });
    ui.menu_button(lang.tr("app.effects"), |ui| {
        let on = settings.motion.is_on();
        if !on {
            // Sinon, choisir « Généreux » sans rien voir changer passerait pour une panne.
            widgets::menu_heading(ui, lang.tr("app.effects_reduced"));
        }
        ui.add_enabled_ui(on, |ui| {
            for effects in Effects::ALL {
                let selected = settings.effects == effects;
                if widgets::menu_choice(ui, lang.tr(effects.label_key()), selected) {
                    out.push(Action::SetEffects(effects));
                }
            }
        });
    });
    ui.menu_button(lang.tr("app.live"), |ui| {
        let on = settings.motion.is_on();
        if !on {
            widgets::menu_heading(ui, lang.tr("app.live_reduced"));
        }
        ui.add_enabled_ui(on, |ui| {
            for live in LiveChanges::ALL {
                let selected = settings.live == live;
                if widgets::menu_choice(ui, lang.tr(live.label_key()), selected) {
                    out.push(Action::SetLive(live));
                }
            }
        });
        ui.separator();
        let follows = settings.follow_ai;
        if widgets::menu_choice(ui, lang.tr("app.follow_ai"), follows) {
            out.push(Action::SetFollowAi(!follows));
        }
    });
    ui.menu_button(lang.tr("app.sounds"), |ui| {
        if widgets::menu_choice(ui, lang.tr("app.sounds_off"), !settings.sound) {
            out.push(Action::SetVolume(None));
        }
        for volume in VOLUMES {
            let text = lang.tr_with("block.percent", &[("n", &volume.to_string())]);
            let selected = settings.sound && settings.volume == volume;
            if widgets::menu_choice(ui, &text, selected) {
                out.push(Action::SetVolume(Some(volume)));
            }
        }
        ui.separator();
        widgets::menu_heading(ui, lang.tr("app.timbre"));
        // Son coupé, un timbre ne se jugerait pas.
        ui.add_enabled_ui(settings.sound, |ui| {
            for timbre in Timbre::ALL {
                let selected = settings.timbre == timbre;
                if widgets::menu_choice(ui, lang.tr(timbre_key(timbre)), selected) {
                    out.push(Action::SetTimbre(timbre));
                }
            }
        });
    });
    ui.menu_button(lang.tr("app.wheel"), |ui| {
        for wheel in Wheel::ALL {
            let selected = settings.wheel == wheel;
            if widgets::menu_choice(ui, lang.tr(wheel.label_key()), selected) {
                out.push(Action::SetWheel(wheel));
            }
        }
    });
    if versions && widgets::menu_item(ui, lang.tr("versions.menu"), None, true) {
        out.push(Action::ShowVersions);
    }
}
