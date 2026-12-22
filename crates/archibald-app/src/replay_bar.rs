//! La barre de lecture, au bas du graphe, et la liste des changements qu'une IA ou un autre poste
//! a faits (voir [`crate::replay`]).

use crate::{
    action::Action,
    icons::Icon,
    motion,
    replay::{ListedChange, Replay},
    settings::ReplaySpeed,
    shortcuts::shortcut_text,
    widgets::{self, ButtonStyle},
};
use archibald_canvas::theme::{self, Palette, RADIUS_CARD, motion::ease_out};
use archibald_core::{EntityId, StoryStepKind};
use archibald_i18n::Lang;
use egui::{
    Align2, Area, Context, FontId, Frame, Id, Label, Margin, Order, Pos2, Rect, RichText, Role,
    ScrollArea, Sense, Stroke, TextWrapMode, Ui, WidgetInfo, WidgetText, emath::TSTransform, pos2,
    vec2,
};

const MAX_BAR_WIDTH: f32 = 720.0;
/// En dessous, les boutons passent sous le texte.
const ONE_ROW_MIN_WIDTH: f32 = 700.0;
/// À partir de là, la liste s'ouvre d'elle-même : ailleurs, elle couvrirait ce qui se compose.
const AUTO_LIST_MIN_WIDTH: f32 = 1100.0;
/// En dessous, les vitesses se rangent dans un menu.
const SPEED_MENU_MAX_WIDTH: f32 = 480.0;
/// Écart avec le bord du graphe.
const BOTTOM_GAP: f32 = 16.0;
const LIST_WIDTH: f32 = 264.0;
/// Hauteur de la liste quand elle tient sous le graphe, en petite fenêtre.
const STACKED_LIST_HEIGHT: f32 = 150.0;
const ROW_HEIGHT: f32 = 32.0;
/// Le titre de la liste et ses marges.
const LIST_HEADER_HEIGHT: f32 = 60.0;
const ARRIVAL_DURATION: f32 = 0.35;

/// Ce que l'utilisateur a choisi de voir.
#[derive(Default)]
pub struct ChangeListVisibility {
    /// Liste pendant une lecture ; `None` : selon la place.
    during_replay: Option<bool>,
    /// Liste relue une fois la barre partie.
    after_replay: bool,
    /// Ligne vers laquelle la liste a déjà défilé.
    scrolled_to: Option<usize>,
}

impl ChangeListVisibility {
    fn shows_list(&self, replay: &Replay, graph: Rect) -> bool {
        if replay.changes().is_empty() {
            return false;
        }
        if replay.shows_bar() {
            self.during_replay
                .unwrap_or(graph.width() >= AUTO_LIST_MIN_WIDTH)
        } else {
            self.after_replay
        }
    }

    pub fn toggle(&mut self, replay: &Replay, graph: Rect) {
        let shown = self.shows_list(replay, graph);
        if replay.shows_bar() {
            self.during_replay = Some(!shown);
        } else {
            self.after_replay = !shown;
        }
        self.scrolled_to = None;
    }
}

/// Place laissée aux messages : leur milieu en bas, et leur largeur.
pub struct FreeSpace {
    pub notice_bottom: Pos2,
    pub notice_width: f32,
    /// Partie du graphe que rien ne recouvre, s'il y a quelque chose dessus.
    pub uncovered: Option<Rect>,
}

pub struct ReplayBar<'a> {
    pub replay: &'a Replay,
    pub lang: Lang,
    /// Le graphe, qui porte la barre et la liste.
    pub graph: Rect,
    /// Cet élément peut être montré.
    pub exists: &'a dyn Fn(EntityId) -> bool,
}

impl ReplayBar<'_> {
    pub fn show(
        &self,
        ctx: &Context,
        list_visibility: &mut ChangeListVisibility,
        out: &mut Vec<Action>,
    ) -> FreeSpace {
        let mut floor = self.graph.bottom();
        if self.replay.shows_bar() {
            let bar = self.bar(ctx, list_visibility, out);
            floor = bar.top();
        }
        let mut free = FreeSpace {
            notice_bottom: pos2(self.graph.center().x, floor),
            notice_width: self.graph.width(),
            uncovered: None,
        };
        let mut uncovered = self.graph.with_max_y(floor);
        if list_visibility.shows_list(self.replay, self.graph) {
            let list = if self.graph.width() >= ONE_ROW_MIN_WIDTH {
                let right = self.graph.right() - 14.0;
                free.notice_width -= LIST_WIDTH + 14.0;
                free.notice_bottom.x = self.graph.left() + free.notice_width / 2.0;
                uncovered.max.x = right - LIST_WIDTH;
                let top = self.graph.top() + 14.0;
                let needed = LIST_HEADER_HEIGHT + self.replay.changes().len() as f32 * ROW_HEIGHT;
                Rect::from_min_max(
                    pos2(right - LIST_WIDTH, top),
                    pos2(right, (floor - 12.0).min(top + needed)),
                )
            } else {
                let height = STACKED_LIST_HEIGHT.min(self.graph.height() * 0.4);
                let list = Rect::from_min_max(
                    pos2(self.graph.left() + 12.0, floor - 8.0 - height),
                    pos2(self.graph.right() - 12.0, floor - 8.0),
                );
                free.notice_bottom.y = list.top();
                uncovered.max.y = list.top();
                list
            };
            self.change_list(ctx, list, list_visibility, out);
        }
        free.uncovered = (uncovered != self.graph).then_some(uncovered);
        free
    }

    fn bar(
        &self,
        ctx: &Context,
        list_visibility: &ChangeListVisibility,
        out: &mut Vec<Action>,
    ) -> Rect {
        let palette = Palette::of(ctx);
        let id = Id::unique("live-bar");
        let width = MAX_BAR_WIDTH.min(self.graph.width() - 24.0);
        let t = ease_out(motion::appearance_progress(ctx, id, ARRIVAL_DURATION));
        let area = Area::new(id)
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            // Sans hauteur de départ, elle serait infinie, et la barre posée nulle part.
            .default_size(vec2(width, 80.0))
            .fixed_pos(self.graph.center_bottom() - vec2(0.0, BOTTOM_GAP))
            .constrain(false);
        let shown = area.show(ctx, |ui| {
            ui.multiply_opacity(t);
            let rise = TSTransform::from_translation(vec2(0.0, 20.0 * (1.0 - t)));
            motion::paint_transformed(ui, rise, |ui| {
                card(palette)
                    .inner_margin(Margin {
                        left: 16,
                        right: 12,
                        top: 10,
                        bottom: 14,
                    })
                    .show(ui, |ui| {
                        ui.set_width(width - 28.0);
                        self.bar_content(ui, width, palette, list_visibility, out);
                    });
            });
        });
        shown.response.rect
    }

    fn bar_content(
        &self,
        ui: &mut Ui,
        width: f32,
        palette: &Palette,
        list_visibility: &ChangeListVisibility,
        out: &mut Vec<Action>,
    ) {
        let whole = ui.max_rect();
        if width >= ONE_ROW_MIN_WIDTH {
            // Les boutons d'abord, à droite : le texte prend ce qui reste.
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(vec2(whole.width(), 40.0), layout, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                self.buttons(ui, true, false, list_visibility, out);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    self.progress_text(ui, palette);
                });
            });
        } else {
            ui.horizontal(|ui| self.progress_text(ui, palette));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                self.buttons(
                    ui,
                    false,
                    width < SPEED_MENU_MAX_WIDTH,
                    list_visibility,
                    out,
                );
            });
        }
        let bottom = ui.min_rect().bottom() + 7.0;
        let track = Rect::from_x_y_ranges(whole.x_range(), bottom..=bottom + 3.0);
        ui.painter().rect_filled(track, 1.5, palette.separator);
        let (played, all) = (
            self.replay.played_count(),
            self.replay.changes().len().max(1),
        );
        let part = played as f32 / all as f32;
        let part = ui.ctx().animate_value_with_time(
            Id::unique("live-progress"),
            part,
            if motion::are_animations_enabled(ui.ctx()) {
                0.25
            } else {
                0.0
            },
        );
        let filled = track.with_max_x(track.left() + track.width() * part);
        ui.painter().rect_filled(filled, 1.5, palette.accent);
    }

    fn progress_text(&self, ui: &mut Ui, palette: &Palette) {
        let (replay, lang) = (self.replay, self.lang);
        let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter()
            .circle_filled(dot.center(), 5.0, palette.accent);
        ui.add_space(2.0);
        let current = replay
            .changes()
            .get(replay.played_count())
            .filter(|_| replay.is_playing());
        let ai = replay.is_by_ai();
        let (title, spoken) = match current {
            Some(change) => {
                let (key, spoken) = if ai {
                    ("live.composing", "live.begins_ai")
                } else {
                    ("live.received", "live.begins")
                };
                let name = change.display_name(lang);
                (lang.tr_with(key, &[("name", &name)]), lang.tr(spoken))
            }
            None => {
                let text = lang.tr("live.up_to_date");
                (text.to_owned(), text)
            }
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let font = FontId::new(14.5, theme::semibold_font());
            let title = ui.add(Label::new(RichText::new(title).font(font)).truncate());
            // Le titre change à chaque étape : seuls le début et la fin sont annoncés.
            title.widget_info(|| WidgetInfo::labeled(Role::Label, true, spoken));
            ui.ctx().accesskit_node_builder(title.id, |node| {
                node.set_live(egui::accesskit::Live::Polite);
            });
            let all = replay.changes().len();
            let mut text = if current.is_some() {
                let (n, total) = (replay.played_count().to_string(), all.to_string());
                lang.tr_with("live.progress", &[("n", &n), ("total", &total)])
            } else {
                changes_count_text(lang, all)
            };
            if replay.is_paused() {
                text = lang.tr_with("live.paused", &[("progress", &text)]);
            }
            ui.add(Label::new(widgets::small_text(ui, text)).truncate());
        });
    }

    /// Les boutons, dans l'ordre de lecture ; `backwards` s'ils se posent de droite à gauche.
    fn buttons(
        &self,
        ui: &mut Ui,
        backwards: bool,
        narrow: bool,
        list_visibility: &ChangeListVisibility,
        out: &mut Vec<Action>,
    ) {
        let (replay, lang) = (self.replay, self.lang);
        let playing = replay.is_playing();
        let mut order: Vec<BarButton> = Vec::new();
        if playing {
            order.push(BarButton::Pause);
            order.push(BarButton::Speed);
            if !replay.is_following() {
                order.push(BarButton::Follow);
            }
        }
        order.push(BarButton::List);
        if playing {
            order.push(BarButton::Skip);
        }
        if backwards {
            order.reverse();
        }
        for control in order {
            match control {
                BarButton::Pause => {
                    let key = if replay.is_paused() {
                        "live.resume"
                    } else {
                        "live.pause"
                    };
                    let shortcut = shortcut_text(ui.ctx(), lang, "keys.live_pause");
                    let pause = widgets::button(ui, ButtonStyle::Outline, None, lang.tr(key));
                    if pause.on_hover_text(shortcut).clicked() {
                        out.push(Action::ToggleReplayPause);
                    }
                }
                BarButton::Speed if narrow => {
                    let name = lang.tr(replay.speed().label_key());
                    let button =
                        widgets::button(ui, ButtonStyle::Outline, Some(Icon::ChevronDown), name);
                    let label = format!("{}, {name}", lang.tr("live.speed"));
                    ui.ctx()
                        .accesskit_node_builder(button.id, |node| node.set_label(label));
                    widgets::show_menu(&button, |ui| {
                        for speed in ReplaySpeed::ALL {
                            let selected = replay.speed() == speed;
                            if widgets::menu_choice(ui, lang.tr(speed.label_key()), selected) {
                                out.push(Action::SetReplaySpeed(speed));
                                ui.close();
                            }
                        }
                    });
                }
                BarButton::Speed => {
                    let options = ReplaySpeed::ALL.map(|speed| (speed, lang.tr(speed.label_key())));
                    let mut speed = replay.speed();
                    let id = Id::unique("live-speed");
                    let (changed, _) = widgets::segmented(ui, id, &mut speed, &options);
                    if changed {
                        out.push(Action::SetReplaySpeed(speed));
                    }
                }
                BarButton::Follow => {
                    let follow =
                        widgets::button(ui, ButtonStyle::Outline, None, lang.tr("live.follow"));
                    if follow.on_hover_text(lang.tr("live.follow_help")).clicked() {
                        out.push(Action::FollowReplay);
                    }
                }
                BarButton::List => {
                    let open = list_visibility.shows_list(replay, self.graph);
                    let look = if open {
                        ButtonStyle::Ink
                    } else {
                        ButtonStyle::Outline
                    };
                    let list = widgets::button(ui, look, None, lang.tr("live.list"));
                    ui.ctx().accesskit_node_builder(list.id, |node| {
                        node.set_toggled(open.into());
                    });
                    if list.clicked() {
                        out.push(Action::ToggleChangeList);
                    }
                }
                BarButton::Skip => {
                    let shortcut = shortcut_text(ui.ctx(), lang, "keys.live_skip");
                    let help = format!("{} ({shortcut})", lang.tr("live.skip_help"));
                    let skip = widgets::button(ui, ButtonStyle::Accent, None, lang.tr("live.skip"));
                    if skip.on_hover_text(help).clicked() {
                        out.push(Action::SkipReplay);
                    }
                }
            }
        }
    }

    fn change_list(
        &self,
        ctx: &Context,
        rect: Rect,
        list_visibility: &mut ChangeListVisibility,
        out: &mut Vec<Action>,
    ) {
        if rect.height() < ROW_HEIGHT * 2.0 {
            return;
        }
        let palette = Palette::of(ctx);
        let area = Area::new(Id::unique("live-list"))
            .order(Order::Middle)
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .constrain(false);
        area.show(ctx, |ui| {
            card(palette).inner_margin(8).show(ui, |ui| {
                let size = rect.size() - vec2(18.0, 18.0);
                ui.set_min_size(size);
                ui.set_max_size(size);
                ui.horizontal(|ui| {
                    let layout = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(layout, |ui| {
                        let close = self.lang.tr("live.close_list");
                        if widgets::icon_button(ui, Icon::Close, close).clicked() {
                            out.push(Action::ToggleChangeList);
                        }
                        let layout = egui::Layout::left_to_right(egui::Align::Center);
                        ui.with_layout(layout, |ui| {
                            ui.add_space(6.0);
                            widgets::heading(ui, self.lang.tr("live.changes"));
                        });
                    });
                });
                self.change_rows(ui, palette, list_visibility, out);
            });
        });
    }

    fn change_rows(
        &self,
        ui: &mut Ui,
        palette: &Palette,
        list_visibility: &mut ChangeListVisibility,
        out: &mut Vec<Action>,
    ) {
        let changes = self.replay.changes();
        let played = self.replay.played_count();
        let playing = self.replay.is_playing();
        ui.spacing_mut().item_spacing.y = 0.0;
        let height = ui.available_height();
        let mut scroll = ScrollArea::vertical()
            .id_salt("live-rows")
            .auto_shrink(false);
        // Suit l'étape en cours, sauf si l'on est en train de lire la liste.
        let reading = ui.rect_contains_pointer(ui.available_rect_before_wrap());
        if list_visibility.scrolled_to != Some(played) && !reading {
            let offset = played as f32 * ROW_HEIGHT - height / 2.0;
            let most = (changes.len() as f32 * ROW_HEIGHT - height).max(0.0);
            scroll = scroll.vertical_scroll_offset(offset.clamp(0.0, most));
            list_visibility.scrolled_to = Some(played);
        }
        scroll.show_rows(ui, ROW_HEIGHT, changes.len(), |ui, range| {
            for index in range {
                let progress = match index {
                    _ if index < played => ChangeProgress::Done,
                    _ if index == played && playing => ChangeProgress::Current,
                    _ => ChangeProgress::Coming,
                };
                let change = &changes[index];
                let clickable = progress == ChangeProgress::Done && (self.exists)(change.subject);
                ui.push_id(index, |ui| {
                    if self.change_row(ui, palette, change, progress, clickable) {
                        out.push(Action::Reveal(change.subject));
                    }
                });
            }
        });
    }

    fn change_row(
        &self,
        ui: &mut Ui,
        palette: &Palette,
        change: &ListedChange,
        progress: ChangeProgress,
        clickable: bool,
    ) -> bool {
        let lang = self.lang;
        let sense = if clickable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), sense);
        let name = change.display_name(lang);
        let kind = lang.tr(step_kind_key(change.kind));
        let role = if clickable { Role::Button } else { Role::Label };
        response.widget_info(|| {
            let progress = lang.tr(progress.label_key());
            WidgetInfo::labeled(role, true, format!("{name}, {kind}, {progress}"))
        });
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let painter = ui.painter();
        if progress == ChangeProgress::Current {
            painter.rect_filled(rect, 8, palette.selection_halo());
        } else if clickable && response.hovered() {
            painter.rect_filled(rect, 8, palette.alternate_card_background);
        }
        if response.has_focus() {
            widgets::focus_ring_inside(ui, rect, 8);
        }
        let ink = if progress == ChangeProgress::Coming {
            palette.secondary_text
        } else {
            palette.text
        };
        let mark =
            Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(12., 12.));
        match progress {
            ChangeProgress::Done => Icon::Check.paint(painter, mark, ink),
            ChangeProgress::Current => Icon::ChevronRight.paint(painter, mark, ink),
            ChangeProgress::Coming => drop(painter.circle_filled(mark.center(), 1.75, ink)),
        }
        let kind = painter.layout_no_wrap(
            kind.to_owned(),
            FontId::proportional(12.0),
            palette.secondary_text,
        );
        let right = rect.right() - 8.0 - kind.size().x;
        let left = rect.left() + 28.0;
        let font = match progress {
            ChangeProgress::Current => theme::semibold_font(),
            _ => theme::medium_font(),
        };
        let room = (right - 8.0 - left).max(20.0);
        let text = WidgetText::from(name.as_str()).into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            room,
            FontId::new(13.5, font),
        );
        let middle = |height: f32| rect.center().y - height / 2.0;
        let elided = text.elided;
        ui.painter().galley(
            pos2(right, middle(kind.size().y)),
            kind,
            palette.secondary_text,
        );
        ui.painter()
            .galley(pos2(left, middle(text.size().y)), text, ink);
        let clicked = response.clicked();
        if elided {
            response.on_hover_text(name);
        }
        clicked
    }
}

#[derive(Clone, Copy)]
enum BarButton {
    Pause,
    Speed,
    Follow,
    List,
    Skip,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChangeProgress {
    Done,
    Current,
    Coming,
}

impl ChangeProgress {
    fn label_key(self) -> &'static str {
        match self {
            Self::Done => "live.done",
            Self::Current => "live.current",
            Self::Coming => "live.coming",
        }
    }
}

fn step_kind_key(kind: StoryStepKind) -> &'static str {
    match kind {
        StoryStepKind::Added => "live.added",
        StoryStepKind::Modified => "live.modified",
        StoryStepKind::Moved => "live.moved",
        StoryStepKind::Removed => "live.removed",
    }
}

fn changes_count_text(lang: Lang, n: usize) -> String {
    let key = if n == 1 {
        "live.count_one"
    } else {
        "live.count_many"
    };
    lang.tr_with(key, &[("n", &n.to_string())])
}

fn card(palette: &Palette) -> Frame {
    Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.separator))
        .corner_radius(RADIUS_CARD)
        .shadow(palette.soft_shadow(1.6))
}
