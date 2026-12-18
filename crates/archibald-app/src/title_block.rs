//! Le cartouche : comme au bas d'un plan d'architecte, il dit de quel projet il s'agit, ce qu'on
//! regarde, à quelle échelle, et dans quel état.

use crate::{
    action::Action,
    icons::Icon,
    review_dialog::byline,
    screens::editor::transaction_title,
    session::{Session, SyncStatus},
    time_text, widgets,
};
use archibald_canvas::theme::{self, Palette};
use archibald_core::{Diagnostic, Severity, SystemId};
use archibald_export::{describe, display_name};
use archibald_i18n::Lang;
use archibald_store::{Transaction, TransactionStatus};
use egui::{
    Align2, Button, Color32, FontFamily, FontId, Popup, Rect, Response, Role, ScrollArea, Sense,
    Stroke, TextWrapMode, Ui, WidgetInfo, WidgetText, pos2, vec2,
};

pub const HEIGHT: f32 = 46.0;
const ZOOMS: [f32; 4] = [0.5, 0.75, 1.0, 1.5];

pub struct TitleBlock<'a> {
    pub session: &'a Session,
    pub graph: SystemId,
    pub zoom: f32,
    /// `None` pendant le premier contrôle.
    pub diagnostics: Option<&'a [Diagnostic]>,
    pub lang: Lang,
    pub now_ms: i64,
}

impl TitleBlock<'_> {
    pub fn show(&self, ui: &mut Ui, rect: Rect, out: &mut Vec<Action>) {
        let palette = Palette::of(ui.ctx());
        ui.painter().rect_filled(rect, 0.0, palette.sheet);
        // Trait fort en tête, filet juste dessous : l'encadrement d'un plan.
        let top = rect.top();
        ui.painter()
            .hline(rect.x_range(), top + 1.0, Stroke::new(2.0, palette.ink));
        ui.painter()
            .hline(rect.x_range(), top + 4.5, Stroke::new(1.0, palette.rule));

        let area = rect.with_min_y(top + 5.0);
        let version = if area.width() < 620.0 { 150.0 } else { 210.0 };
        let (scale, sync, review) = (92.0, 196.0, 128.0);
        let fixed = version + scale + sync + review;
        let room = area.width() - fixed;
        // En fenêtre étroite, le fil d'Ariane dit déjà où l'on est.
        let (project, system) = match room {
            r if r >= 340.0 => (r * 0.45, r * 0.55),
            r if r >= 130.0 => (0.0, r),
            _ => (0.0, 0.0),
        };
        let mut x = area.left();
        let mut next = |width: f32| {
            let cell = Rect::from_min_max(pos2(x, area.top()), pos2(x + width, area.bottom()));
            x += width;
            cell
        };
        let tr = |key| self.lang.tr(key);
        let model = self.session.project();
        let mut cell = Cell {
            ui,
            palette,
            first: true,
        };
        if project > 0.0 {
            let name = display_name(self.lang, model.name());
            cell.text(next(project), tr("block.project"), &name);
        }
        if system > 0.0 {
            let name = model.system(self.graph).map_or("", |s| &s.name);
            let name = display_name(self.lang, name);
            cell.text(next(system), tr("block.system"), &name);
        }
        // Très étroite : les cellules utiles se partagent toute la largeur.
        let squeeze = if room < 0.0 {
            area.width() / fixed
        } else {
            1.0
        };
        let extra = if system == 0.0 { room.max(0.0) } else { 0.0 };

        self.version(&mut cell, next(version * squeeze), out);
        let zoom = percent(self.lang, self.zoom);
        let response = cell.button(next(scale * squeeze), tr("block.scale"), &zoom, None);
        self.zoom_menu(&response, out);
        self.sync(&mut cell, next(sync * squeeze + extra), out);
        self.review(&mut cell, next(review * squeeze), out);
    }

    /// Où l'on travaille : la version principale, ou une transaction.
    fn version(&self, cell: &mut Cell<'_>, rect: Rect, out: &mut Vec<Action>) {
        let tr = |key| self.lang.tr(key);
        let transactions = self.session.transactions();
        let submitted = |t: &&Transaction| t.status == TransactionStatus::Submitted;
        let waiting = transactions.iter().filter(submitted).count();
        let open = self.session.transaction();
        let (label, value) = match open {
            Some(open) => {
                let title = transaction_title(&open.signature.message, self.lang);
                (tr("version.transaction"), title)
            }
            None => (tr("version.version"), tr("version.main_short")),
        };
        let response = cell.badged(rect, label, value, waiting, &self.waiting_text(waiting));
        if open.is_some() {
            // Rappel en couleur de ce que le libellé dit en toutes lettres.
            let band = rect.with_max_y(rect.top() + 3.0);
            let fill = cell.palette.modified;
            cell.ui.painter().rect_filled(band, 0.0, fill);
        }
        widgets::show_menu(&response, |ui| {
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
                ui.label(widgets::small(ui, tr("version.open_transactions")));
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
                ui.add_space(22.0);
                ui.label(widgets::small(ui, by));
            });
        });
    }

    fn waiting_text(&self, count: usize) -> String {
        match count {
            0 => String::new(),
            1 => self.lang.tr("version.waiting_one").to_owned(),
            n => self
                .lang
                .tr_with("version.waiting_many", &[("n", &n.to_string())]),
        }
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

    fn sync(&self, cell: &mut Cell<'_>, rect: Rect, out: &mut Vec<Action>) {
        let updated = self.session.updated_at_ms();
        let ago = time_text::ago(self.lang, self.now_ms, updated);
        let palette = cell.palette;
        let (icon, color, text) = match self.session.status() {
            SyncStatus::Saved => {
                let text = self.lang.tr_with("block.saved", &[("ago", &ago)]);
                (Icon::Check, palette.ink_soft, text)
            }
            SyncStatus::Saving => {
                let text = self.lang.tr("block.saving").to_owned();
                (Icon::Sync, palette.ink_soft, text)
            }
            SyncStatus::Failed => {
                let text = self.lang.tr("block.failed").to_owned();
                (Icon::Warning, palette.error, text)
            }
            SyncStatus::Offline => {
                let text = self.lang.tr("block.offline").to_owned();
                (Icon::Warning, palette.warning, text)
            }
        };
        let label = self.lang.tr("block.sync");
        let response = cell.button(rect, label, &text, Some((icon, color)));
        widgets::show_menu(&response, |ui| {
            let details = self
                .session
                .failure()
                .or(self.session.offline())
                .map(|f| self.lang.tr(f.message_key()).to_owned());
            let location = self.session.location.display_name();
            ui.set_max_width(360.0);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            ui.label(widgets::small(ui, self.lang.tr("block.location")));
            ui.label(location);
            ui.label(widgets::small(ui, self.lang.tr("block.updated")));
            ui.label(&ago);
            if let Some(details) = details {
                ui.separator();
                ui.label(details);
            }
            if self.session.failure().is_some()
                && widgets::menu_item(ui, self.lang.tr("banner.retry"), None, true)
            {
                out.push(Action::RetryWrites);
            }
        });
    }

    fn review(&self, cell: &mut Cell<'_>, rect: Rect, out: &mut Vec<Action>) {
        let label = self.lang.tr("block.review");
        let Some(diagnostics) = self.diagnostics else {
            return cell.text(rect, label, self.lang.tr("block.review_pending"));
        };
        let count = diagnostics.len();
        let palette = cell.palette;
        let worst = diagnostics.iter().map(|d| d.severity).max();
        let icon = match worst {
            None => (Icon::Check, palette.ink_soft),
            Some(Severity::Info) => (Icon::Warning, palette.ink_soft),
            Some(Severity::Warning) => (Icon::Warning, palette.warning),
            Some(Severity::Error) => (Icon::Warning, palette.error),
        };
        let text = match count {
            0 => self.lang.tr("block.review_none").to_owned(),
            1 => self.lang.tr("block.review_one").to_owned(),
            n => self
                .lang
                .tr_with("block.review_many", &[("n", &n.to_string())]),
        };
        let response = cell.button(rect, label, &text, Some(icon));
        widgets::show_menu(&response, |ui| {
            ui.set_width(440.0_f32.min(ui.ctx().content_rect().width() - 40.0));
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            if count == 0 {
                ui.label(self.lang.tr("block.review_empty"));
                return;
            }
            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for diagnostic in diagnostics {
                    let text = describe(self.session.project(), diagnostic, self.lang);
                    let item = Button::new(text).wrap();
                    let item = item.min_size(vec2(ui.available_width(), 0.0));
                    if ui.add(item).clicked() {
                        out.push(Action::Reveal(diagnostic.target));
                        ui.close();
                    }
                }
            });
        });
    }
}

/// « 100 % », avec l'espace insécable du français.
fn percent(lang: Lang, zoom: f32) -> String {
    let n = format!("{:.0}", zoom * 100.0);
    lang.tr_with("block.percent", &[("n", &n)])
}

struct Cell<'a> {
    ui: &'a mut Ui,
    palette: &'a Palette,
    first: bool,
}

impl Cell<'_> {
    fn text(&mut self, rect: Rect, label: &str, value: &str) {
        let response = self
            .ui
            .interact(rect, self.ui.scope_id().with(label), Sense::hover());
        response
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{label}, {value}")));
        if self.paint(rect, label, value, None) {
            response.on_hover_text(value);
        }
    }

    /// Bouton de menu, avec une pastille qui compte ce qui attend.
    fn badged(
        &mut self,
        rect: Rect,
        label: &str,
        value: &str,
        count: usize,
        counted: &str,
    ) -> Response {
        let name = if count > 0 {
            format!("{label}, {value}, {counted}")
        } else {
            format!("{label}, {value}")
        };
        let reserved = if count > 0 { 36.0 } else { 14.0 };
        let area = self.control(rect, reserved, &name, label, value, None);
        let y = rect.bottom() - 12.0;
        let chevron = Rect::from_center_size(pos2(rect.right() - 14.0, y), vec2(12.0, 12.0));
        Icon::ChevronDown.paint(self.ui.painter(), chevron, self.palette.ink_soft);
        if count > 0 {
            let badge = Rect::from_center_size(pos2(rect.right() - 34.0, y), vec2(18.0, 17.0));
            let painter = self.ui.painter();
            painter.rect_filled(badge, 2.0, self.palette.accent);
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                count,
                FontId::new(11.5, theme::semibold()),
                self.palette.on_accent,
            );
            return area.on_hover_text(counted);
        }
        area
    }

    fn button(
        &mut self,
        rect: Rect,
        label: &str,
        value: &str,
        icon: Option<(Icon, Color32)>,
    ) -> Response {
        self.control(rect, 0.0, &format!("{label}, {value}"), label, value, icon)
    }

    /// `reserved` : place laissée libre à droite ; `name` : nom lu par les lecteurs d'écran.
    fn control(
        &mut self,
        rect: Rect,
        reserved: f32,
        name: &str,
        label: &str,
        value: &str,
        icon: Option<(Icon, Color32)>,
    ) -> Response {
        let id = self.ui.scope_id().with(label);
        let response = self.ui.interact(rect, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        let popup = Popup::default_response_id(&response);
        if response.hovered() || Popup::is_id_open(self.ui.ctx(), popup) {
            let fill = self.palette.sheet_alt;
            self.ui.painter().rect_filled(rect, 0.0, fill);
        }
        let text = rect.with_max_x(rect.right() - reserved);
        let elided = self.paint(text, label, value, icon);
        if response.has_focus() {
            widgets::focus_ring(self.ui, rect.shrink(2.0));
        }
        if elided {
            response.on_hover_text(value)
        } else {
            response
        }
    }

    /// Vrai si la valeur a été coupée.
    fn paint(
        &mut self,
        rect: Rect,
        label: &str,
        value: &str,
        icon: Option<(Icon, Color32)>,
    ) -> bool {
        let painter = self.ui.painter();
        if !std::mem::take(&mut self.first) {
            let stroke = Stroke::new(1.0, self.palette.rule);
            painter.vline(rect.left(), rect.y_range(), stroke);
        }
        let inner = rect.shrink2(vec2(12.0, 3.0));
        let small = FontId::new(11.0, FontFamily::Proportional);
        painter.with_clip_rect(rect).text(
            inner.left_top(),
            Align2::LEFT_TOP,
            label,
            small,
            self.palette.ink_soft,
        );
        let mut left = inner.left();
        let baseline = inner.bottom() - 9.0;
        if let Some((icon, color)) = icon {
            let center = pos2(left + 7.0, baseline);
            icon.paint(
                painter,
                Rect::from_center_size(center, vec2(14.0, 14.0)),
                color,
            );
            left += 20.0;
        }
        let galley = WidgetText::from(value).into_galley(
            self.ui,
            Some(TextWrapMode::Truncate),
            inner.right() - left,
            FontId::new(13.0, theme::medium()),
        );
        let elided = galley.elided;
        let at = pos2(left, baseline - galley.size().y / 2.0);
        self.ui.painter().galley(at, galley, self.palette.ink);
        elided
    }
}
