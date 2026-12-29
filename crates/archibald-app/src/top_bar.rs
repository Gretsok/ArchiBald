//! Barre du haut : où l'on est, et les actions principales. Le reste est dans le menu « ⋯ ».

use crate::{
    action::{Action, PickerPurpose},
    icons::Icon,
    motion,
    session::Session,
    settings::{
        Effects, Motion, OutsideChangesDisplay, Settings, ThemeChoice, UI_SCALES, VOLUMES,
        WheelAction, system_lang, timbre_label_key,
    },
    shortcuts::shortcut_text,
    widgets::{self, ButtonStyle},
};
use archibald_canvas::{
    DraggedNodes, NewNode, creatable_nodes, move_into_system_command,
    theme::{self, Palette},
};
use archibald_core::{ClassKind, EntityId, Project, SystemId, SystemKind};
use archibald_export::display_name;
use archibald_i18n::Lang;
use archibald_sound::Timbre;
use egui::{
    Align, FontId, Layout, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

pub const TOP_BAR_HEIGHT: f32 = 56.0;
/// Hauteur de la pastille du fil d'Ariane.
const TRACK: f32 = 36.0;
/// Écart entre la pastille et ses segments.
const INSET: f32 = 3.0;
const SEPARATOR: f32 = 16.0;
const MORE: f32 = 30.0;

/// Un outil de la barre : icône, nom, raccourci, s'il sert en ce moment, et ce qu'il fait.
type Tool = (Icon, &'static str, &'static str, bool, Action);

/// Combien d'outils gardent leur bouton : les autres passent dans le menu « … », plutôt que de
/// pousser « Nouveau système » hors de la fenêtre.
fn tools_on_the_bar(width: f32) -> usize {
    match width {
        w if w < 460.0 => 0,
        w if w < 640.0 => 2,
        _ => usize::MAX,
    }
}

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
        let line = Stroke::new(1.0, palette.separator);
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 0.5, line);

        let inner = rect
            .with_min_x(rect.left() + 16.0)
            .with_max_x(rect.right() - 12.0);
        // Les libellés disparaissent avant que le fil d'Ariane ne devienne illisible.
        let compact = rect.width() < 980.0;
        // Largeur des actions mesurée à l'image précédente : elle dépend de la langue.
        let on_the_bar = tools_on_the_bar(rect.width());
        let id = ui.scope_id().with(("actions_width", compact, on_the_bar));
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
                widgets::show_brand(ui, 28.0, wordmark).on_hover_text("ArchiBald");
                ui.add_space(14.0);
            }
            let room = ui.available_rect_before_wrap();
            self.show_breadcrumb(ui, palette, room, out);
        });
        ui.scope_builder(UiBuilder::new().max_rect(actions).layout(layout), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            self.show_actions(ui, palette, (compact, on_the_bar), out);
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
    fn show_breadcrumb(&self, ui: &mut Ui, palette: &Palette, room: Rect, out: &mut Vec<Action>) {
        let project = self.project;
        let mut path: Vec<_> = project
            .ancestors_or_self(self.graph)
            .map(|s| (s.id, display_name(self.lang, &s.name)))
            .collect();
        path.reverse();

        let font = FontId::new(13.5, theme::medium_font());
        let current_font = FontId::new(13.5, theme::semibold_font());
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
                ui.painter()
                    .layout_no_wrap(name.clone(), font, palette.text)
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
            .rect_filled(track, theme::RADIUS_CONTROL, palette.canvas_background);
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
                Icon::ChevronRight.paint(ui.painter(), chevron, palette.secondary_text);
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
            let response = breadcrumb_segment(ui, rect, name, &galleys[index], current, palette);
            if !current && let Some(dragged) = response.dnd_release_payload::<DraggedNodes>() {
                out.push(Action::Execute(move_into_system_command(
                    project, &dragged.0, *id,
                )));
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

    /// Bouton d'une action principale, son raccourci en infobulle. Vrai s'il vient d'être pressé.
    fn action_button(
        &self,
        ui: &mut Ui,
        compact: bool,
        (look, icon): (ButtonStyle, Icon),
        (name, shortcut): (&'static str, &'static str),
    ) -> bool {
        let text = self.lang.tr(name);
        let response = widgets::button_with(ui, look, Some(icon), text, compact);
        let shortcut = shortcut_text(ui.ctx(), self.lang, shortcut);
        response.on_hover_text(shortcut).clicked()
    }

    fn tools(&self) -> [Tool; 5] {
        [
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
            (
                Icon::Struct,
                "models.title",
                "models.keys",
                true,
                Action::ShowModels,
            ),
        ]
    }

    fn show_actions(
        &self,
        ui: &mut Ui,
        palette: &Palette,
        (compact, on_the_bar): (bool, usize),
        out: &mut Vec<Action>,
    ) {
        let tr = |key| self.lang.tr(key);
        // Dans une transaction, l'action principale est de la relire.
        let look = if self.session.transaction().is_some() {
            ButtonStyle::Outline
        } else {
            ButtonStyle::Accent
        };
        let names = ("bar.new_system", "keys.new_system");
        if self.action_button(ui, compact, (look, Icon::System), names) {
            out.push(Action::NewSystem);
        }
        let names = ("bar.new_class", "keys.new_class");
        if self.action_button(ui, compact, (ButtonStyle::Outline, Icon::Class), names) {
            out.push(Action::NewClass);
        }
        self.new_node_menu(ui, out);
        separator(ui, palette);
        for (icon, name, shortcut, enabled, action) in self.tools().into_iter().take(on_the_bar) {
            let name = format!(
                "{} ({})",
                tr(name),
                shortcut_text(ui.ctx(), self.lang, shortcut)
            );
            let response = ui
                .add_enabled_ui(enabled, |ui| widgets::icon_button(ui, icon, &name))
                .inner;
            if response.clicked() {
                out.push(action);
            }
        }
        if on_the_bar > 0 {
            separator(ui, palette);
        }
        self.refresh_button(ui, palette, compact, out);
        let names = ("bar.export", "keys.export");
        if self.action_button(ui, compact, (ButtonStyle::Ink, Icon::Export), names) {
            out.push(Action::ShowExport);
        }
        let inspector = if self.inspector_open {
            "bar.hide_inspector"
        } else {
            "bar.show_inspector"
        };
        if widgets::icon_button(ui, Icon::Inspector, tr(inspector)).clicked() {
            out.push(Action::ToggleInspector);
        }
        widgets::more_menu(ui, tr("bar.more"), |ui| {
            // Une petite fenêtre y range aussi ses outils : la liste défile au lieu d'en sortir.
            let room = ui.ctx().content_rect().height() - 90.0;
            let list = egui::ScrollArea::vertical().max_height(room.max(120.0));
            list.show(ui, |ui| self.show_more_menu(ui, on_the_bar, out));
        });
    }

    /// Les autres genres de nœuds permis dans le graphe ouvert : la liste, l'ordre et les mots du
    /// menu du graphe (`creatable_nodes`), sans les deux qui ont leur bouton.
    fn new_node_menu(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        let others: Vec<NewNode> = creatable_nodes(self.project, self.graph)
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
        let count = self.session.unread_change_count().filter(|_| !running);
        let newer = count.is_some();
        let text = lang.tr(if running {
            "refresh.running"
        } else {
            "refresh.button"
        });
        let response = ui
            .add_enabled_ui(!running, |ui| {
                widgets::button_with(ui, ButtonStyle::Outline, Some(Icon::Sync), text, compact)
            })
            .inner;
        let n = count.unwrap_or_default().to_string();
        let newer_text = lang.tr_with("refresh.newer", &[("n", &n)]);
        if newer {
            // La pastille ne dit rien seule : le nom lu et l'infobulle le disent aussi.
            let name = newer_text.clone();
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_label(name));
            let font = FontId::new(10.5, theme::semibold_font());
            let galley = ui.painter().layout_no_wrap(n.clone(), font, palette.panel);
            let size = vec2((galley.size().x + 8.0).max(16.0), 16.0);
            let center = pos2(response.rect.right() - 2.0, response.rect.top() + 2.0);
            let pill = Rect::from_center_size(center, size);
            ui.painter().rect(
                pill,
                8,
                palette.project_type,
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
        let keys = shortcut_text(ui.ctx(), lang, "refresh.keys");
        let mut tip = format!("{} ({keys})\n{}", lang.tr("refresh.button"), lang.tr(help));
        if newer {
            tip = format!("{newer_text}\n{tip}");
        }
        if response.on_hover_text(tip).clicked() {
            out.push(Action::Refresh);
        }
    }

    fn show_more_menu(&self, ui: &mut Ui, on_the_bar: usize, out: &mut Vec<Action>) {
        let tr = |key| self.lang.tr(key);
        let tools = self.tools();
        let hidden = tools.into_iter().skip(on_the_bar);
        if hidden.len() > 0 {
            for (_, name, shortcut, enabled, action) in hidden {
                let shortcut = shortcut_text(ui.ctx(), self.lang, shortcut);
                if widgets::menu_item(ui, tr(name), Some(&shortcut), enabled) {
                    out.push(action);
                }
            }
            ui.separator();
        }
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
            out.push(Action::ToggleChangeList);
        }
        ui.separator();
        show_preferences_menu(ui, self.lang, self.settings, self.versions, out);
        let help = shortcut_text(ui.ctx(), self.lang, "keys.help");
        if widgets::menu_item(ui, tr("shortcuts.title"), Some(&help), true) {
            out.push(Action::ShowShortcuts);
        }
        ui.separator();
        let open = shortcut_text(ui.ctx(), self.lang, "keys.open");
        if widgets::menu_item(ui, tr("bar.open_other"), Some(&open), true) {
            out.push(Action::AskOpenProject);
        }
        if widgets::menu_item(ui, tr("bar.close_project"), None, true) {
            out.push(Action::CloseProject);
        }
    }
}

/// Un segment du fil d'Ariane.
fn breadcrumb_segment(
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
    let hover = motion::hover_progress(&response);
    if current {
        // Où l'on est : une carte posée sur la pastille.
        ui.painter()
            .add(palette.soft_shadow(0.3).as_shape(rect, radius));
        ui.painter()
            .rect_filled(rect, radius, palette.card_background);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_selected(true));
    } else if hover > 0.0 {
        let fill = palette.card_background.gamma_multiply(0.6 * hover);
        ui.painter().rect_filled(rect, radius, fill);
    }
    if response.has_focus() {
        widgets::focus_ring_inside(ui, rect, radius);
    }
    if target {
        ui.painter()
            .rect_filled(rect, radius, palette.card_background);
        let ring = Stroke::new(2.0, palette.accent);
        ui.painter()
            .rect_stroke(rect, radius, ring, egui::StrokeKind::Inside);
    }
    let color = if current {
        palette.text
    } else {
        palette.secondary_text.lerp_to_gamma(palette.text, hover)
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
        let elided = widgets::elided_line(ui, name, text.width(), font);
        response.clone().on_hover_text(name);
        elided
    } else {
        galley.clone()
    };
    let at = pos2(text.left(), rect.center().y - shown.size().y / 2.0);
    ui.painter().galley(at, shown, color);
    response
}

fn separator(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 22.0), Sense::hover());
    let stroke = Stroke::new(1.0, palette.separator);
    ui.painter().vline(rect.center().x, rect.y_range(), stroke);
}

/// Un choix exclusif en entrées de menu ; renvoie celle qu'on vient de choisir.
fn show_choices<T: PartialEq, S: AsRef<str>>(
    ui: &mut Ui,
    current: &T,
    options: impl IntoIterator<Item = (T, S)>,
) -> Option<T> {
    let mut chosen = None;
    for (value, text) in options {
        if widgets::menu_choice(ui, text.as_ref(), value == *current) {
            chosen = Some(value);
        }
    }
    chosen
}

/// Choix sans effet tant que les animations sont réduites : `reduced` dit alors pourquoi, sinon
/// choisir sans rien voir changer passerait pour une panne.
fn show_motion_choices<T: PartialEq, S: AsRef<str>>(
    ui: &mut Ui,
    motion: Motion,
    reduced: &str,
    current: &T,
    options: impl IntoIterator<Item = (T, S)>,
) -> Option<T> {
    if !motion.is_on() {
        widgets::menu_heading(ui, reduced);
    }
    ui.add_enabled_ui(motion.is_on(), |ui| show_choices(ui, current, options))
        .inner
}

/// Thème, langue, taille de l'interface, animations, effets, changements en direct, sons et molette.
pub fn show_preferences_menu(
    ui: &mut Ui,
    lang: Lang,
    settings: &Settings,
    versions: bool,
    out: &mut Vec<Action>,
) {
    let percent = |n: &str| lang.tr_with("block.percent", &[("n", n)]);
    ui.menu_button(lang.tr("app.theme"), |ui| {
        let themes = ThemeChoice::ALL.map(|t| (t, lang.tr(t.label_key())));
        out.extend(show_choices(ui, &settings.theme, themes).map(Action::SetTheme));
    });
    ui.menu_button(lang.tr("app.language"), |ui| {
        let system = lang.tr_with("app.lang_system", &[("name", system_lang().native_name())]);
        let langs = Lang::ALL.map(|l| (Some(l), l.native_name().to_owned()));
        let langs = std::iter::once((None, system)).chain(langs);
        out.extend(show_choices(ui, &settings.lang, langs).map(Action::SetLang));
    });
    ui.menu_button(lang.tr("app.ui_scale"), |ui| {
        let scales = UI_SCALES.map(|scale| (scale, percent(&scale.to_string())));
        out.extend(show_choices(ui, &settings.ui_scale, scales).map(Action::SetUiScale));
    });
    ui.menu_button(lang.tr("app.motion"), |ui| {
        let motions = Motion::ALL.map(|m| (m, lang.tr(m.label_key())));
        out.extend(show_choices(ui, &settings.motion, motions).map(Action::SetMotion));
    });
    ui.menu_button(lang.tr("app.effects"), |ui| {
        let reduced = lang.tr("app.effects_reduced");
        let effects = Effects::ALL.map(|e| (e, lang.tr(e.label_key())));
        let chosen = show_motion_choices(ui, settings.motion, reduced, &settings.effects, effects);
        out.extend(chosen.map(Action::SetEffects));
    });
    ui.menu_button(lang.tr("app.live"), |ui| {
        let reduced = lang.tr("app.live_reduced");
        let lives = OutsideChangesDisplay::ALL.map(|l| (l, lang.tr(l.label_key())));
        let chosen = show_motion_choices(ui, settings.motion, reduced, &settings.live, lives);
        out.extend(chosen.map(Action::SetOutsideChangesDisplay));
        ui.separator();
        let follows = settings.follow_ai;
        if widgets::menu_choice(ui, lang.tr("app.follow_ai"), follows) {
            out.push(Action::SetFollowAi(!follows));
        }
    });
    ui.menu_button(lang.tr("app.sounds"), |ui| {
        let volumes = VOLUMES.map(|volume| (Some(volume), percent(&volume.to_string())));
        let off = (None, lang.tr("app.sounds_off").to_owned());
        let current = settings.sound.then_some(settings.volume);
        let chosen = show_choices(ui, &current, std::iter::once(off).chain(volumes));
        out.extend(chosen.map(Action::SetVolume));
        ui.separator();
        widgets::menu_heading(ui, lang.tr("app.timbre"));
        // Son coupé, un timbre ne se jugerait pas.
        ui.add_enabled_ui(settings.sound, |ui| {
            let timbres = Timbre::ALL.map(|t| (t, lang.tr(timbre_label_key(t))));
            out.extend(show_choices(ui, &settings.timbre, timbres).map(Action::SetTimbre));
        });
    });
    ui.menu_button(lang.tr("app.wheel"), |ui| {
        let wheels = WheelAction::ALL.map(|w| (w, lang.tr(w.label_key())));
        out.extend(show_choices(ui, &settings.wheel, wheels).map(Action::SetWheel));
    });
    if versions && widgets::menu_item(ui, lang.tr("versions.menu"), None, true) {
        out.push(Action::ShowVersions);
    }
    if widgets::menu_item(ui, lang.tr("crash.menu"), None, true) {
        out.push(Action::ShowJournals);
    }
}
