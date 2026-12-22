//! Le cartouche, au bas de l'écran : de quel projet il s'agit, ce qu'on regarde, à quelle échelle,
//! et dans quel état. Une barre d'état légère, faite de pastilles qui ouvrent chacune son menu.

use crate::{
    action::Action,
    icons::Icon,
    motion,
    review_dialog::byline,
    screens::editor::transaction_title,
    session::{Session, SyncStatus},
    time_text, widgets,
};
use archibald_canvas::theme::{self, Palette, motion::QUICK};
use archibald_core::{Diagnostic, Project, Severity, SystemId};
use archibald_export::{describe, display_name};
use archibald_i18n::Lang;
use archibald_store::{Transaction, TransactionStatus};
use egui::{
    Color32, FontFamily, FontId, Galley, Popup, Rect, Response, Role, ScrollArea, Sense, Stroke,
    TextWrapMode, Ui, WidgetInfo, WidgetText, pos2, vec2,
};
use std::{f32::consts::PI, sync::Arc};

pub const HEIGHT: f32 = 40.0;
const ZOOMS: [f32; 4] = [0.5, 0.75, 1.0, 1.5];
/// Battement de la pastille quand une transaction arrive.
const PULSE: f32 = 0.9;
const PAD: f32 = 10.0;
const GAP: f32 = 6.0;

pub struct TitleBlock<'a> {
    pub session: &'a Session,
    /// Le projet que montre le graphe.
    pub shown: &'a Project,
    pub graph: SystemId,
    pub zoom: f32,
    /// `None` pendant le premier contrôle.
    pub diagnostics: Option<&'a [Diagnostic]>,
    pub lang: Lang,
    pub now_ms: i64,
}

/// Une pastille de la barre, mesurée avant d'être placée.
struct Chip {
    /// Libellé lu par les lecteurs d'écran ; affiché aussi, sauf si la valeur se suffit.
    label: String,
    shown_label: bool,
    value: String,
    /// Valeur affichée, quand elle dit plus que celle qui est lue.
    shown_value: Option<String>,
    icon: Option<(Icon, Color32)>,
    /// Point de couleur devant la valeur : il double ce que dit le texte.
    dot: Option<Color32>,
    /// Compte de ce qui attend, et son texte court.
    badge: Option<(usize, String)>,
    /// Ce compte en toutes lettres, pour les lecteurs d'écran.
    counted: Option<String>,
    menu: bool,
}

impl Chip {
    fn new(label: &str, value: impl Into<String>) -> Self {
        Self {
            label: label.to_owned(),
            shown_label: true,
            value: value.into(),
            shown_value: None,
            icon: None,
            dot: None,
            badge: None,
            counted: None,
            menu: false,
        }
    }

    fn shown(&self) -> &str {
        self.shown_value.as_deref().unwrap_or(&self.value)
    }

    fn name(&self) -> String {
        match &self.counted {
            Some(counted) => format!("{}, {}, {counted}", self.label, self.value),
            None => format!("{}, {}", self.label, self.value),
        }
    }
}

/// Polices de la barre.
fn label_font() -> FontId {
    FontId::new(12.5, FontFamily::Proportional)
}
fn value_font() -> FontId {
    FontId::new(13.0, theme::medium())
}
fn badge_font() -> FontId {
    FontId::new(11.5, theme::semibold())
}

struct Measured {
    label: Option<Arc<Galley>>,
    value_width: f32,
    badge: Option<Arc<Galley>>,
    /// Tout sauf la valeur.
    fixed: f32,
}

fn measure(ui: &Ui, chip: &Chip, palette: &Palette) -> Measured {
    let layout = |text: &str, font| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font, palette.ink)
    };
    let label = chip.shown_label.then(|| layout(&chip.label, label_font()));
    let badge = chip
        .badge
        .as_ref()
        .map(|(_, text)| layout(text, badge_font()));
    let value_width = layout(chip.shown(), value_font()).size().x;
    let mut fixed = 2.0 * PAD;
    fixed += label.as_ref().map_or(0.0, |l| l.size().x + GAP);
    fixed += chip.icon.map_or(0.0, |_| 14.0 + GAP);
    fixed += chip.dot.map_or(0.0, |_| 7.0 + GAP);
    fixed += badge.as_ref().map_or(0.0, |b| b.size().x + 14.0 + 8.0);
    fixed += if chip.menu { 10.0 + GAP } else { 0.0 };
    Measured {
        label,
        value_width,
        badge,
        fixed,
    }
}

impl TitleBlock<'_> {
    pub fn show(&self, ui: &mut Ui, rect: Rect, out: &mut Vec<Action>) {
        let palette = Palette::of(ui.ctx());
        ui.painter().rect_filled(rect, 0.0, palette.panel);
        ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, palette.rule),
        );

        let tr = |key| self.lang.tr(key);
        let model = self.session.project();
        let project = Chip::new(tr("block.project"), display_name(self.lang, model.name()));
        let system = self.shown.system(self.graph).map_or("", |s| &s.name);
        let system = Chip::new(tr("block.system"), display_name(self.lang, system));
        let version = self.version_chip(palette);
        let mut zoom = Chip::new(tr("block.scale"), percent(self.lang, self.zoom));
        zoom.menu = true;
        let sync = self.sync_chip(palette);
        let review = self.review_chip(palette);

        // Ce qui manque de place disparaît, le moins utile d'abord ; le fil d'Ariane dit déjà où
        // l'on est.
        let mut chips = [
            (Some(project), 5),
            (Some(system), 4),
            (Some(version), 0),
            (Some(zoom), 2),
            (Some(sync), 3),
            (Some(review), 1),
        ];
        let area = rect.shrink2(vec2(10.0, 4.0));
        let gap = 4.0;
        let measured = |chips: &[(Option<Chip>, u8)]| -> Vec<Option<Measured>> {
            chips
                .iter()
                .map(|(chip, _)| chip.as_ref().map(|c| measure(ui, c, palette)))
                .collect()
        };
        let total = |sizes: &[Option<Measured>]| -> f32 {
            sizes
                .iter()
                .flatten()
                .map(|m| m.fixed + m.value_width.min(220.0) + gap)
                .sum::<f32>()
                + 24.0
        };
        let mut sizes = measured(&chips);
        for drop in [5, 4, 3, 2] {
            if total(&sizes) <= area.width() {
                break;
            }
            if let Some(slot) = chips.iter_mut().find(|(_, rank)| *rank == drop) {
                slot.0 = None;
            }
            sizes = measured(&chips);
        }
        // Ce qui reste se partage la place : seules les valeurs les plus longues sont coupées, à
        // une même largeur, les courtes restent entières.
        let over = (total(&sizes) - area.width()).max(0.0);
        let widths: Vec<f32> = sizes
            .iter()
            .flatten()
            .map(|m| m.value_width.min(220.0))
            .collect();
        let cap = longest_cut(&widths, over);

        let mut left = area.left();
        let mut right = area.right();
        for (index, ((chip, _), size)) in chips.iter().zip(sizes).enumerate() {
            let (Some(chip), Some(size)) = (chip, size) else {
                continue;
            };
            // Arrondi au-dessus : un point de moins suffirait à couper la valeur.
            let value_width = size.value_width.min(220.0).min(cap).ceil() + 1.0;
            let width = size.fixed + value_width;
            // Les quatre premières à gauche, l'état à droite.
            let at = if index < 4 {
                let x = left;
                left += width + gap;
                Rect::from_min_size(pos2(x, area.top()), vec2(width, area.height()))
            } else {
                right -= width;
                let x = right;
                right -= gap;
                Rect::from_min_size(pos2(x, area.top()), vec2(width, area.height()))
            };
            let response = self.chip(ui, at, chip, size, palette);
            match index {
                2 => self.version_menu(&response, out),
                3 => self.zoom_menu(&response, out),
                4 => self.sync_menu(&response, out),
                5 => self.review_menu(&response, out),
                _ => {}
            }
        }
    }

    /// Dessine une pastille ; elle n'est un bouton que si elle ouvre un menu.
    fn chip(
        &self,
        ui: &mut Ui,
        rect: Rect,
        chip: &Chip,
        size: Measured,
        palette: &Palette,
    ) -> Response {
        let sense = if chip.menu {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(rect, ui.scope_id().with(("chip", &chip.label)), sense);
        let role = if chip.menu { Role::Button } else { Role::Label };
        let name = chip.name();
        response.widget_info(|| WidgetInfo::labeled(role, true, &name));
        let open = chip.menu && Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));
        let hot = chip.menu && (response.hovered() || open);
        let hover = motion::toggle(ui.ctx(), response.id.with("hover"), hot, QUICK);
        let body = rect.shrink2(vec2(0.0, 3.0));
        if hover > 0.0 {
            let fill = palette.sheet_alt.gamma_multiply(hover);
            ui.painter().rect_filled(body, 8, fill);
        }
        if response.has_focus() {
            widgets::focus_ring_inside(ui, body, 8);
        }
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let y = rect.center().y;
        let mut x = rect.left() + PAD;
        if let Some(label) = size.label {
            painter.galley(
                pos2(x, y - label.size().y / 2.0),
                label.clone(),
                palette.ink_soft,
            );
            x += label.size().x + GAP;
        }
        if let Some((icon, color)) = chip.icon {
            let place = Rect::from_center_size(pos2(x + 7.0, y), vec2(14.0, 14.0));
            icon.paint(&painter, place, color);
            x += 14.0 + GAP;
        }
        if let Some(color) = chip.dot {
            painter.circle_filled(pos2(x + 3.5, y), 3.5, color);
            x += 7.0 + GAP;
        }
        let room = rect.right() - x - (size.fixed - (x - rect.left()) - PAD) - PAD;
        let value = WidgetText::from(chip.shown()).into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            room.max(8.0),
            value_font(),
        );
        let elided = value.elided;
        painter.galley(
            pos2(x, y - value.size().y / 2.0),
            value.clone(),
            palette.ink,
        );
        x += value.size().x;
        if let (Some(badge), Some((count, _))) = (size.badge, &chip.badge) {
            x += 8.0;
            self.badge(ui, pos2(x, y), badge, *count, response.id, palette);
        }
        if chip.menu {
            let chevron =
                Rect::from_center_size(pos2(rect.right() - PAD - 5.0, y), vec2(10.0, 10.0));
            Icon::ChevronDown.paint(&painter, chevron, palette.ink_soft);
        }
        if elided || !chip.menu {
            let shown = chip.shown().to_owned();
            return response.on_hover_text(shown);
        }
        response
    }

    /// Ce qui attend une relecture : une pastille vermillon qui bat quand une nouvelle arrive.
    fn badge(
        &self,
        ui: &Ui,
        left_center: egui::Pos2,
        text: Arc<Galley>,
        count: usize,
        id: egui::Id,
        palette: &Palette,
    ) {
        let size = text.size() + vec2(14.0, 4.0);
        let rect = Rect::from_min_size(left_center - vec2(0.0, size.y / 2.0), size);
        let beat = motion::pulse(ui.ctx(), id.with("badge"), count, PULSE);
        let painter = ui.painter();
        if let Some(t) = beat {
            // Une onde qui s'éloigne et s'efface.
            let ring = rect.expand(10.0 * theme::motion::ease_out(t));
            let color = palette.accent.gamma_multiply(0.5 * (1.0 - t));
            painter.rect_stroke(
                ring,
                ring.height() / 2.0,
                Stroke::new(2.0, color),
                egui::StrokeKind::Middle,
            );
        }
        let scale = beat.map_or(1.0, |t| 1.0 + 0.22 * (PI * t).sin() * (1.0 - t));
        let start = painter.add(egui::Shape::Noop);
        painter.rect_filled(rect, rect.height() / 2.0, palette.accent);
        painter.galley(rect.center() - text.size() / 2.0, text, palette.on_accent);
        if (scale - 1.0).abs() > f32::EPSILON {
            let transform = motion::scaled_about(rect.center(), scale);
            ui.ctx().graphics_mut(|g| {
                let list = g.entry(ui.layer_id());
                let end = list.next_idx();
                list.transform_range(start, end, transform);
            });
        }
    }

    /// Où l'on travaille : la version principale, ou une transaction.
    fn version_chip(&self, palette: &Palette) -> Chip {
        let tr = |key| self.lang.tr(key);
        let transactions = self.session.transactions();
        let submitted = |t: &&Transaction| t.status == TransactionStatus::Submitted;
        let waiting = transactions.iter().filter(submitted).count();
        let open = self.session.transaction();
        let mut chip = match open {
            Some(open) => {
                let title = transaction_title(&open.signature.message, self.lang);
                Chip::new(tr("version.transaction"), title)
            }
            None => Chip::new(tr("version.version"), tr("version.main_short")),
        };
        chip.menu = true;
        if open.is_some() {
            // Rappel en couleur de ce que le libellé dit en toutes lettres.
            chip.dot = Some(palette.modified);
        }
        if waiting > 0 {
            let short = self
                .lang
                .tr_with("version.badge", &[("n", &waiting.to_string())]);
            chip.badge = Some((waiting, short));
            let counted = match waiting {
                1 => self.lang.tr("version.waiting_one").to_owned(),
                n => self
                    .lang
                    .tr_with("version.waiting_many", &[("n", &n.to_string())]),
            };
            chip.counted = Some(counted);
        }
        chip
    }

    fn version_menu(&self, response: &Response, out: &mut Vec<Action>) {
        let tr = |key| self.lang.tr(key);
        let transactions = self.session.transactions();
        let open = self.session.transaction();
        widgets::show_menu(response, |ui| {
            ui.set_max_width(400.0);
            if let Some(open) = open {
                if widgets::menu_item(ui, tr("version.review"), None, true) {
                    out.push(Action::Review(open.id));
                }
                ui.separator();
            }
            if widgets::menu_choice(ui, tr("version.main"), open.is_none()) {
                out.push(Action::GoTo(None));
            }
            if !transactions.is_empty() {
                ui.separator();
                menu_caption(ui, tr("version.open_transactions"));
                ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for transaction in transactions {
                        self.transaction_item(ui, transaction, out);
                    }
                });
            }
            ui.separator();
            if widgets::menu_item(ui, tr("version.new"), None, true) {
                out.push(Action::AskNewTransaction);
            }
            if widgets::menu_item(ui, tr("version.history"), None, true) {
                out.push(Action::ShowHistory);
            }
        });
    }

    fn transaction_item(&self, ui: &mut Ui, transaction: &Transaction, out: &mut Vec<Action>) {
        let here = self.session.transaction().map(|t| t.id);
        let title = transaction_title(&transaction.signature.message, self.lang);
        ui.push_id(transaction.id.0, |ui| {
            if widgets::menu_choice(ui, title, here == Some(transaction.id)) {
                out.push(Action::GoTo(Some(transaction.id)));
            }
            let updated = transaction.updated_at_ms;
            let ai = transaction.has_ai_commits;
            let mut by = byline(self.lang, &transaction.signature, ai, self.now_ms, updated);
            if transaction.status == TransactionStatus::Submitted {
                by = format!("{} · {by}", self.lang.tr("version.submitted"));
            }
            widgets::small_row(ui, |ui| {
                ui.add_space(34.0);
                ui.label(widgets::small(ui, by));
            });
            ui.add_space(4.0);
        });
    }

    fn zoom_menu(&self, response: &Response, out: &mut Vec<Action>) {
        widgets::show_menu(response, |ui| {
            for zoom in ZOOMS {
                let selected = (zoom - self.zoom).abs() < 0.005;
                if widgets::menu_choice(ui, &percent(self.lang, zoom), selected) {
                    out.push(Action::Zoom(zoom));
                }
            }
            ui.separator();
            if widgets::menu_item(ui, self.lang.tr("block.fit"), None, true) {
                out.push(Action::Fit);
            }
        });
    }

    fn sync_chip(&self, palette: &Palette) -> Chip {
        let updated = self.session.updated_at_ms();
        let ago = time_text::ago(self.lang, self.now_ms, updated);
        let mut chip = Chip::new(self.lang.tr("block.sync"), String::new());
        chip.shown_label = false;
        chip.menu = true;
        match self.session.status() {
            SyncStatus::Saved => {
                chip.value = self.lang.tr_with("block.saved", &[("ago", &ago)]);
                chip.dot = Some(palette.added);
            }
            SyncStatus::Saving => {
                chip.value = self.lang.tr("block.saving").to_owned();
                chip.icon = Some((Icon::Sync, palette.ink_soft));
            }
            SyncStatus::Failed => {
                chip.value = self.lang.tr("block.failed").to_owned();
                chip.icon = Some((Icon::Warning, palette.error));
            }
            SyncStatus::Offline => {
                chip.value = self.lang.tr("block.offline").to_owned();
                chip.icon = Some((Icon::Warning, palette.warning));
            }
        }
        chip
    }

    fn sync_menu(&self, response: &Response, out: &mut Vec<Action>) {
        let updated = self.session.updated_at_ms();
        let ago = time_text::ago(self.lang, self.now_ms, updated);
        widgets::show_menu(response, |ui| {
            let details = self
                .session
                .failure()
                .or(self.session.offline())
                .map(|f| self.lang.tr(f.message_key()).to_owned());
            let location = self.session.location.display_name();
            ui.set_max_width(360.0);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.label(widgets::small(ui, self.lang.tr("block.location")));
                    ui.label(location);
                    ui.add_space(4.0);
                    ui.label(widgets::small(ui, self.lang.tr("block.updated")));
                    ui.label(&ago);
                    if let Some(details) = details {
                        ui.add_space(4.0);
                        ui.label(details);
                    }
                });
            if self.session.failure().is_some()
                && widgets::menu_item(ui, self.lang.tr("banner.retry"), None, true)
            {
                out.push(Action::RetryWrites);
            }
        });
    }

    fn review_chip(&self, palette: &Palette) -> Chip {
        let label = self.lang.tr("block.review");
        let Some(diagnostics) = self.diagnostics else {
            let mut chip = Chip::new(label, self.lang.tr("block.review_pending"));
            chip.shown_label = false;
            chip.icon = Some((Icon::Sync, palette.ink_soft));
            return chip;
        };
        let count = diagnostics.len();
        let worst = diagnostics.iter().map(|d| d.severity).max();
        let icon = match worst {
            None => (Icon::Check, palette.ink_soft),
            Some(Severity::Info) => (Icon::Warning, palette.ink_soft),
            Some(Severity::Warning) => (Icon::Warning, palette.warning),
            Some(Severity::Error) => (Icon::Warning, palette.error),
        };
        let (value, shown) = match count {
            0 => (
                self.lang.tr("block.review_none").to_owned(),
                self.lang.tr("block.issues_none").to_owned(),
            ),
            1 => (
                self.lang.tr("block.review_one").to_owned(),
                self.lang.tr("block.issues_one").to_owned(),
            ),
            n => {
                let n = n.to_string();
                let n = [("n", n.as_str())];
                (
                    self.lang.tr_with("block.review_many", &n),
                    self.lang.tr_with("block.issues_many", &n),
                )
            }
        };
        // Lu : « À revoir, 6 points » ; vu : « 6 points à revoir ».
        let mut chip = Chip::new(label, value);
        chip.shown_label = false;
        chip.shown_value = Some(shown);
        chip.icon = Some(icon);
        chip.menu = true;
        chip
    }

    fn review_menu(&self, response: &Response, out: &mut Vec<Action>) {
        let Some(diagnostics) = self.diagnostics else {
            return;
        };
        let count = diagnostics.len();
        widgets::show_menu(response, |ui| {
            ui.set_width(440.0_f32.min(ui.ctx().content_rect().width() - 40.0));
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            if count == 0 {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| ui.label(self.lang.tr("block.review_empty")));
                return;
            }
            menu_caption(ui, self.lang.tr("block.review"));
            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for diagnostic in diagnostics {
                    let text = describe(self.session.project(), diagnostic, self.lang);
                    if diagnostic_row(ui, &text, diagnostic.severity).clicked() {
                        out.push(Action::Reveal(diagnostic.target));
                        ui.close();
                    }
                }
            });
        });
    }
}

/// Petit titre au-dessus d'un groupe d'entrées de menu.
fn menu_caption(ui: &mut Ui, text: &str) {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 10,
            right: 10,
            top: 4,
            bottom: 2,
        })
        .show(ui, |ui| {
            let palette = Palette::of(ui.ctx());
            let text = egui::RichText::new(text)
                .font(FontId::new(11.5, theme::semibold()))
                .color(palette.ink_soft);
            ui.label(text);
        });
}

/// Un point à revoir : son icône, son texte sur plusieurs lignes ; le choisir le montre.
fn diagnostic_row(ui: &mut Ui, text: &str, severity: Severity) -> Response {
    let palette = Palette::of(ui.ctx());
    let width = ui.available_width();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley =
        WidgetText::from(text).into_galley(ui, Some(TextWrapMode::Wrap), width - 44.0, font);
    let height = galley.size().y + 14.0;
    let response = ui.allocate_response(vec2(width, height), Sense::click());
    let rect = response.rect;
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let hover = motion::toggle(
        ui.ctx(),
        response.id.with("hover"),
        response.hovered(),
        QUICK,
    );
    let strength = if response.has_focus() { 1.0 } else { hover };
    if strength > 0.0 {
        let fill = palette.sheet_alt.gamma_multiply(strength);
        ui.painter().rect_filled(rect, 8, fill);
    }
    if response.has_focus() {
        widgets::focus_ring_inside(ui, rect, 8);
    }
    let color = match severity {
        Severity::Info => palette.ink_soft,
        Severity::Warning => palette.warning,
        Severity::Error => palette.error,
    };
    let icon = Rect::from_min_size(rect.min + vec2(10.0, 8.0), vec2(16.0, 16.0));
    Icon::Warning.paint(ui.painter(), icon, color);
    ui.painter()
        .galley(rect.min + vec2(34.0, 7.0), galley, palette.ink);
    response
}

/// Largeur au-delà de laquelle couper les valeurs pour en retirer `over` en tout ; l'infini si
/// rien n'est à retirer. Jamais moins de 24 points : on devine encore le début.
fn longest_cut(widths: &[f32], over: f32) -> f32 {
    if over <= 0.0 || widths.is_empty() {
        return f32::INFINITY;
    }
    let mut sorted = widths.to_vec();
    sorted.sort_by(|a, b| b.total_cmp(a));
    // Abaisser le plafond jusqu'à la valeur suivante, tant que cela ne suffit pas.
    let mut removed = 0.0;
    for (index, width) in sorted.iter().enumerate() {
        let next = sorted.get(index + 1).copied().unwrap_or(0.0);
        let count = (index + 1) as f32;
        let step = (width - next) * count;
        if removed + step >= over {
            return (width - (over - removed) / count).max(24.0);
        }
        removed += step;
    }
    24.0
}

/// « 100 % », avec l'espace insécable du français.
fn percent(lang: Lang, zoom: f32) -> String {
    let n = format!("{:.0}", zoom * 100.0);
    lang.tr_with("block.percent", &[("n", &n)])
}

#[cfg(test)]
mod tests {
    use super::longest_cut;

    #[test]
    fn only_the_longest_values_are_cut() {
        assert_eq!(longest_cut(&[200.0, 50.0, 40.0], 0.0), f32::INFINITY);
        assert!((longest_cut(&[200.0, 50.0, 40.0], 100.0) - 100.0).abs() < 1e-3);
        // Les deux plus longues ramenées ensemble.
        assert!((longest_cut(&[200.0, 120.0, 40.0], 200.0) - 60.0).abs() < 1e-3);
        assert!((longest_cut(&[30.0, 30.0], 500.0) - 24.0).abs() < 1e-3);
    }
}
