//! La barre de lecture, au bas du graphe, et la liste des changements qu'une IA ou un autre poste
//! a faits (voir [`crate::live`]).

use crate::{
    action::Action,
    icons::Icon,
    live::{Line, Live},
    motion,
    settings::Speed,
    shortcuts::keys,
    widgets::{self, Look},
};
use archibald_canvas::theme::{self, Palette, RADIUS_CARD, motion::ease_out};
use archibald_core::{EntityId, StepKind};
use archibald_i18n::Lang;
use egui::{
    Align2, Area, Context, FontId, Frame, Id, Label, Margin, Order, Pos2, Rect, RichText, Role,
    ScrollArea, Sense, Stroke, TextWrapMode, Ui, WidgetInfo, WidgetText, emath::TSTransform, pos2,
    vec2,
};

const WIDTH: f32 = 720.0;
/// En dessous, les boutons passent sous le texte.
const ONE_ROW: f32 = 700.0;
/// À partir de là, la liste s'ouvre d'elle-même : ailleurs, elle couvrirait ce qui se compose.
const ROOMY: f32 = 1100.0;
/// En dessous, les vitesses se rangent dans un menu.
const NARROW: f32 = 480.0;
/// Écart avec le bord du graphe.
const GAP: f32 = 16.0;
const LIST_WIDTH: f32 = 264.0;
/// Hauteur de la liste quand elle tient sous le graphe, en petite fenêtre.
const LOW_LIST: f32 = 150.0;
const ROW: f32 = 32.0;
/// Le titre de la liste et ses marges.
const HEAD: f32 = 60.0;
const ARRIVAL: f32 = 0.35;

/// Ce que l'utilisateur a choisi de voir.
#[derive(Default)]
pub struct Panels {
    /// Liste pendant une lecture ; `None` : selon la place.
    during: Option<bool>,
    /// Liste relue une fois la barre partie.
    after: bool,
    /// Ligne vers laquelle la liste a déjà défilé.
    scrolled: Option<usize>,
}

impl Panels {
    fn shows_list(&self, live: &Live, graph: Rect) -> bool {
        if live.lines().is_empty() {
            return false;
        }
        if live.has_bar() {
            self.during.unwrap_or(graph.width() >= ROOMY)
        } else {
            self.after
        }
    }

    pub fn toggle(&mut self, live: &Live, graph: Rect) {
        let shown = self.shows_list(live, graph);
        if live.has_bar() {
            self.during = Some(!shown);
        } else {
            self.after = !shown;
        }
        self.scrolled = None;
    }
}

fn is_wide(graph: Rect) -> bool {
    graph.width() >= ONE_ROW
}

/// Place laissée aux messages : leur milieu en bas, et leur largeur.
pub struct Room {
    pub bottom: Pos2,
    pub width: f32,
    /// Partie du graphe que rien ne recouvre, s'il y a quelque chose dessus.
    pub clear: Option<Rect>,
}

pub struct View<'a> {
    pub live: &'a Live,
    pub lang: Lang,
    /// Le graphe, qui porte la barre et la liste.
    pub graph: Rect,
    /// Cet élément peut être montré.
    pub exists: &'a dyn Fn(EntityId) -> bool,
}

impl View<'_> {
    pub fn show(&self, ctx: &Context, panels: &mut Panels, out: &mut Vec<Action>) -> Room {
        let mut floor = self.graph.bottom();
        if self.live.has_bar() {
            let bar = self.bar(ctx, panels, out);
            floor = bar.top();
        }
        let mut room = Room {
            bottom: pos2(self.graph.center().x, floor),
            width: self.graph.width(),
            clear: None,
        };
        let mut clear = self.graph.with_max_y(floor);
        if panels.shows_list(self.live, self.graph) {
            let list = if is_wide(self.graph) {
                let right = self.graph.right() - 14.0;
                room.width -= LIST_WIDTH + 14.0;
                room.bottom.x = self.graph.left() + room.width / 2.0;
                clear.max.x = right - LIST_WIDTH;
                let top = self.graph.top() + 14.0;
                let needed = HEAD + self.live.lines().len() as f32 * ROW;
                Rect::from_min_max(
                    pos2(right - LIST_WIDTH, top),
                    pos2(right, (floor - 12.0).min(top + needed)),
                )
            } else {
                let height = LOW_LIST.min(self.graph.height() * 0.4);
                let list = Rect::from_min_max(
                    pos2(self.graph.left() + 12.0, floor - 8.0 - height),
                    pos2(self.graph.right() - 12.0, floor - 8.0),
                );
                room.bottom.y = list.top();
                clear.max.y = list.top();
                list
            };
            self.list(ctx, list, panels, out);
        }
        room.clear = (clear != self.graph).then_some(clear);
        room
    }

    fn bar(&self, ctx: &Context, panels: &Panels, out: &mut Vec<Action>) -> Rect {
        let palette = Palette::of(ctx);
        let id = Id::unique("live-bar");
        let width = WIDTH.min(self.graph.width() - 24.0);
        let t = ease_out(motion::appear(ctx, id, ARRIVAL));
        let area = Area::new(id)
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            // Sans hauteur de départ, elle serait infinie, et la barre posée nulle part.
            .default_size(vec2(width, 80.0))
            .fixed_pos(self.graph.center_bottom() - vec2(0.0, GAP))
            .constrain(false);
        let shown = area.show(ctx, |ui| {
            ui.multiply_opacity(t);
            let rise = TSTransform::from_translation(vec2(0.0, 20.0 * (1.0 - t)));
            motion::painted(ui, rise, |ui| {
                card(palette)
                    .inner_margin(Margin {
                        left: 16,
                        right: 12,
                        top: 10,
                        bottom: 14,
                    })
                    .show(ui, |ui| {
                        ui.set_width(width - 28.0);
                        self.bar_content(ui, width, palette, panels, out);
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
        panels: &Panels,
        out: &mut Vec<Action>,
    ) {
        let whole = ui.max_rect();
        if width >= ONE_ROW {
            // Les boutons d'abord, à droite : le texte prend ce qui reste.
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(vec2(whole.width(), 40.0), layout, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                self.controls(ui, true, false, panels, out);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    self.text(ui, palette);
                });
            });
        } else {
            ui.horizontal(|ui| self.text(ui, palette));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                self.controls(ui, false, width < NARROW, panels, out);
            });
        }
        let bottom = ui.min_rect().bottom() + 7.0;
        let track = Rect::from_x_y_ranges(whole.x_range(), bottom..=bottom + 3.0);
        ui.painter().rect_filled(track, 1.5, palette.rule);
        let (done, all) = (self.live.done(), self.live.lines().len().max(1));
        let part = done as f32 / all as f32;
        let part = ui.ctx().animate_value_with_time(
            Id::unique("live-progress"),
            part,
            if motion::enabled(ui.ctx()) { 0.25 } else { 0.0 },
        );
        let filled = track.with_max_x(track.left() + track.width() * part);
        ui.painter().rect_filled(filled, 1.5, palette.accent);
    }

    fn text(&self, ui: &mut Ui, palette: &Palette) {
        let (live, lang) = (self.live, self.lang);
        let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter()
            .circle_filled(dot.center(), 5.0, palette.accent);
        ui.add_space(2.0);
        let current = live.lines().get(live.done()).filter(|_| live.is_playing());
        let ai = live.is_by_ai();
        let (title, spoken) = match current {
            Some(line) => {
                let (key, spoken) = if ai {
                    ("live.composing", "live.begins_ai")
                } else {
                    ("live.received", "live.begins")
                };
                let name = line.text(lang);
                (lang.tr_with(key, &[("name", &name)]), lang.tr(spoken))
            }
            None => {
                let text = lang.tr("live.up_to_date");
                (text.to_owned(), text)
            }
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let font = FontId::new(14.5, theme::semibold());
            let title = ui.add(Label::new(RichText::new(title).font(font)).truncate());
            // Le titre change à chaque étape : seuls le début et la fin sont annoncés.
            title.widget_info(|| WidgetInfo::labeled(Role::Label, true, spoken));
            ui.ctx().accesskit_node_builder(title.id, |node| {
                node.set_live(egui::accesskit::Live::Polite);
            });
            let all = live.lines().len();
            let mut text = if current.is_some() {
                let (n, total) = (live.done().to_string(), all.to_string());
                lang.tr_with("live.progress", &[("n", &n), ("total", &total)])
            } else {
                count(lang, all)
            };
            if live.is_paused() {
                text = lang.tr_with("live.paused", &[("progress", &text)]);
            }
            ui.add(Label::new(widgets::small(ui, text)).truncate());
        });
    }

    /// Les boutons, dans l'ordre de lecture ; `backwards` s'ils se posent de droite à gauche.
    fn controls(
        &self,
        ui: &mut Ui,
        backwards: bool,
        narrow: bool,
        panels: &Panels,
        out: &mut Vec<Action>,
    ) {
        let (live, lang) = (self.live, self.lang);
        let playing = live.is_playing();
        let mut order: Vec<Control> = Vec::new();
        if playing {
            order.push(Control::Pause);
            order.push(Control::Speed);
            if !live.is_following() {
                order.push(Control::Follow);
            }
        }
        order.push(Control::List);
        if playing {
            order.push(Control::Skip);
        }
        if backwards {
            order.reverse();
        }
        for control in order {
            match control {
                Control::Pause => {
                    let key = if live.is_paused() {
                        "live.resume"
                    } else {
                        "live.pause"
                    };
                    let shortcut = keys(ui.ctx(), lang, "keys.live_pause");
                    let pause = widgets::button(ui, Look::Outline, None, lang.tr(key));
                    if pause.on_hover_text(shortcut).clicked() {
                        out.push(Action::PauseLive);
                    }
                }
                Control::Speed if narrow => {
                    let name = lang.tr(live.speed().label_key());
                    let button = widgets::button(ui, Look::Outline, Some(Icon::ChevronDown), name);
                    let label = format!("{}, {name}", lang.tr("live.speed"));
                    ui.ctx()
                        .accesskit_node_builder(button.id, |node| node.set_label(label));
                    widgets::show_menu(&button, |ui| {
                        for speed in Speed::ALL {
                            let selected = live.speed() == speed;
                            if widgets::menu_choice(ui, lang.tr(speed.label_key()), selected) {
                                out.push(Action::SetSpeed(speed));
                                ui.close();
                            }
                        }
                    });
                }
                Control::Speed => {
                    let options = Speed::ALL.map(|speed| (speed, lang.tr(speed.label_key())));
                    let mut speed = live.speed();
                    let id = Id::unique("live-speed");
                    let (changed, _) = widgets::segmented(ui, id, &mut speed, &options);
                    if changed {
                        out.push(Action::SetSpeed(speed));
                    }
                }
                Control::Follow => {
                    let follow = widgets::button(ui, Look::Outline, None, lang.tr("live.follow"));
                    if follow.on_hover_text(lang.tr("live.follow_help")).clicked() {
                        out.push(Action::FollowLive);
                    }
                }
                Control::List => {
                    let open = panels.shows_list(live, self.graph);
                    let look = if open { Look::Ink } else { Look::Outline };
                    let list = widgets::button(ui, look, None, lang.tr("live.list"));
                    ui.ctx().accesskit_node_builder(list.id, |node| {
                        node.set_toggled(open.into());
                    });
                    if list.clicked() {
                        out.push(Action::ToggleChanges);
                    }
                }
                Control::Skip => {
                    let shortcut = keys(ui.ctx(), lang, "keys.live_skip");
                    let help = format!("{} ({shortcut})", lang.tr("live.skip_help"));
                    let skip = widgets::button(ui, Look::Accent, None, lang.tr("live.skip"));
                    if skip.on_hover_text(help).clicked() {
                        out.push(Action::SkipLive);
                    }
                }
            }
        }
    }

    fn list(&self, ctx: &Context, rect: Rect, panels: &mut Panels, out: &mut Vec<Action>) {
        if rect.height() < ROW * 2.0 {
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
                    let close = |ui: &mut Ui| {
                        let name = self.lang.tr("live.close_list");
                        widgets::icon_button(ui, Icon::Close, name).clicked()
                    };
                    let layout = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(layout, |ui| {
                        if close(ui) {
                            out.push(Action::ToggleChanges);
                        }
                        let layout = egui::Layout::left_to_right(egui::Align::Center);
                        ui.with_layout(layout, |ui| {
                            ui.add_space(6.0);
                            widgets::heading(ui, self.lang.tr("live.changes"));
                        });
                    });
                });
                self.rows(ui, palette, panels, out);
            });
        });
    }

    fn rows(&self, ui: &mut Ui, palette: &Palette, panels: &mut Panels, out: &mut Vec<Action>) {
        let lines = self.live.lines();
        let done = self.live.done();
        let playing = self.live.is_playing();
        ui.spacing_mut().item_spacing.y = 0.0;
        let height = ui.available_height();
        let mut scroll = ScrollArea::vertical()
            .id_salt("live-rows")
            .auto_shrink(false);
        // Suit l'étape en cours, sauf si l'on est en train de lire la liste.
        let reading = ui.rect_contains_pointer(ui.available_rect_before_wrap());
        if panels.scrolled != Some(done) && !reading {
            let offset = done as f32 * ROW - height / 2.0;
            let most = (lines.len() as f32 * ROW - height).max(0.0);
            scroll = scroll.vertical_scroll_offset(offset.clamp(0.0, most));
            panels.scrolled = Some(done);
        }
        scroll.show_rows(ui, ROW, lines.len(), |ui, range| {
            for index in range {
                let state = match index {
                    _ if index < done => State::Done,
                    _ if index == done && playing => State::Current,
                    _ => State::Coming,
                };
                let line = &lines[index];
                let clickable = state == State::Done && (self.exists)(line.subject);
                ui.push_id(index, |ui| {
                    if self.row(ui, palette, line, state, clickable) {
                        out.push(Action::Reveal(line.subject));
                    }
                });
            }
        });
    }

    fn row(
        &self,
        ui: &mut Ui,
        palette: &Palette,
        line: &Line,
        state: State,
        clickable: bool,
    ) -> bool {
        let lang = self.lang;
        let sense = if clickable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), sense);
        let name = line.text(lang);
        let kind = lang.tr(kind_key(line.kind));
        let role = if clickable { Role::Button } else { Role::Label };
        response.widget_info(|| {
            let state = lang.tr(state.key());
            WidgetInfo::labeled(role, true, format!("{name}, {kind}, {state}"))
        });
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let painter = ui.painter();
        if state == State::Current {
            painter.rect_filled(rect, 8, palette.halo());
        } else if clickable && response.hovered() {
            painter.rect_filled(rect, 8, palette.sheet_alt);
        }
        if response.has_focus() {
            widgets::focus_ring_inside(ui, rect, 8);
        }
        let ink = if state == State::Coming {
            palette.ink_soft
        } else {
            palette.ink
        };
        let mark =
            Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(12., 12.));
        match state {
            State::Done => Icon::Check.paint(painter, mark, ink),
            State::Current => Icon::ChevronRight.paint(painter, mark, ink),
            State::Coming => drop(painter.circle_filled(mark.center(), 1.75, ink)),
        }
        let kind = painter.layout_no_wrap(
            kind.to_owned(),
            FontId::proportional(12.0),
            palette.ink_soft,
        );
        let right = rect.right() - 8.0 - kind.size().x;
        let left = rect.left() + 28.0;
        let font = match state {
            State::Current => theme::semibold(),
            _ => theme::medium(),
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
        ui.painter()
            .galley(pos2(right, middle(kind.size().y)), kind, palette.ink_soft);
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
enum Control {
    Pause,
    Speed,
    Follow,
    List,
    Skip,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Done,
    Current,
    Coming,
}

impl State {
    fn key(self) -> &'static str {
        match self {
            Self::Done => "live.done",
            Self::Current => "live.current",
            Self::Coming => "live.coming",
        }
    }
}

fn kind_key(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Added => "live.added",
        StepKind::Modified => "live.modified",
        StepKind::Moved => "live.moved",
        StepKind::Removed => "live.removed",
    }
}

fn count(lang: Lang, n: usize) -> String {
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
        .stroke(Stroke::new(1.0, palette.rule))
        .corner_radius(RADIUS_CARD)
        .shadow(palette.soft_shadow(1.6))
}
