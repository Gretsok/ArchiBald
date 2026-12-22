//! Messages brefs, posés au bas du graphe. Ils n'arrêtent jamais le travail et s'effacent seuls.
//! Une pilule d'encre qui monte en ressort depuis le bas : elle se voit sans masquer le plan.

use crate::{action::Action, icons::Icon, motion, widgets};
use archibald_canvas::theme::{
    Palette,
    motion::{ease_out, spring},
};
use egui::{
    Align, Align2, Area, Context, Frame, Id, Label, Layout, Margin, Order, Pos2, Rect, RichText,
    Sense, Stroke, Vec2, emath::TSTransform, vec2,
};
use std::time::Duration;

const SHORT_DURATION: f64 = 6.0;
const LONG_DURATION: f64 = 14.0;
/// Montée d'un message qui arrive.
const ARRIVAL_DURATION: f32 = 0.55;
/// Éclosion de la coche d'une réussite.
const SUCCESS_DURATION: f32 = 0.8;

struct Notice {
    /// Distingue deux messages successifs au même texte, pour rejouer l'arrivée.
    serial: u64,
    text: String,
    action: Option<(String, Action)>,
    /// Une coche au lieu du point.
    success: bool,
    /// Instant de disparition, fixé au premier affichage.
    expires_at: Option<f64>,
    duration: f64,
}

#[derive(Default)]
pub struct Notices {
    shown: Vec<Notice>,
    serial: u64,
    refused: bool,
}

impl Notices {
    pub fn info(&mut self, text: impl Into<String>) {
        self.push(text.into(), None, SHORT_DURATION);
    }

    /// Retire ce message, qui n'est plus vrai.
    pub fn remove(&mut self, text: &str) {
        self.shown.retain(|n| n.text != text);
    }

    /// Prend la place du message `old`, que celui-ci dément.
    pub fn replace(&mut self, old: &str, text: impl Into<String>) {
        self.remove(old);
        self.info(text);
    }

    /// Quelque chose d'important vient d'aboutir : une coche éclot dans le message.
    pub fn success(&mut self, text: impl Into<String>) {
        self.push(text.into(), None, SHORT_DURATION);
        if let Some(notice) = self.shown.last_mut() {
            notice.success = true;
        }
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.refused = true;
        self.important(text);
    }

    /// Ce que l'utilisateur vient de demander n'est pas possible ici.
    pub fn refuse(&mut self, text: impl Into<String>) {
        self.refused = true;
        self.info(text);
    }

    /// Reste affiché aussi longtemps qu'une erreur, sans le son d'un refus : c'est décidé ailleurs,
    /// l'utilisateur n'a rien fait.
    pub fn important(&mut self, text: impl Into<String>) {
        self.push(text.into(), None, LONG_DURATION);
    }

    /// Vrai si un geste a été refusé, ou a échoué, depuis le dernier appel.
    pub fn take_refusal(&mut self) -> bool {
        std::mem::take(&mut self.refused)
    }

    pub fn with_action(&mut self, text: impl Into<String>, label: &str, action: Action) {
        self.push(text.into(), Some((label.to_owned(), action)), LONG_DURATION);
    }

    fn push(&mut self, text: String, action: Option<(String, Action)>, duration: f64) {
        self.remove(&text);
        // Au plus deux messages à la fois : au-delà, plus personne ne les lit.
        if self.shown.len() >= 2 {
            self.shown.remove(0);
        }
        self.serial += 1;
        self.shown.push(Notice {
            serial: self.serial,
            text,
            action,
            success: false,
            expires_at: None,
            duration,
        });
    }

    /// Affiche les messages, centrés au-dessus de `bottom`.
    pub fn show(&mut self, ctx: &Context, bottom: Pos2, max_width: f32) -> Option<Action> {
        let now = ctx.input(|i| i.time);
        for notice in &mut self.shown {
            notice.expires_at.get_or_insert(now + notice.duration);
        }
        self.shown
            .retain(|n| n.expires_at.is_some_and(|expires_at| expires_at > now));
        let next = self
            .shown
            .iter()
            .filter_map(|n| n.expires_at)
            .reduce(f64::min)?;
        ctx.request_repaint_after(Duration::from_secs_f64((next - now).max(0.05)));

        let palette = Palette::of(ctx);
        let mut clicked_action = None;
        Area::new(Id::unique("notices"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(bottom + vec2(0.0, -20.0))
            .show(ctx, |ui| {
                ui.set_max_width((max_width - 48.0).max(200.0));
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for notice in &self.shown {
                        let id = Id::unique(("notice", notice.serial));
                        let t = motion::appearance_progress(ctx, id, ARRIVAL_DURATION);
                        ui.scope(|ui| {
                            ui.multiply_opacity((t * 4.0).min(1.0));
                            let rise = 28.0 * (1.0 - spring(t));
                            let lift = TSTransform::from_translation(vec2(0.0, rise));
                            motion::paint_transformed(ui, lift, |ui| {
                                if let Some(action) = notice_pill(ui, palette, notice, id) {
                                    clicked_action = Some(action);
                                }
                            });
                        });
                    }
                });
            });
        if clicked_action.is_some() {
            self.shown.clear();
        }
        clicked_action
    }
}

/// Le message : un point d'accent (une coche pour une réussite), le texte, et son action s'il en
/// a une.
fn notice_pill(ui: &mut egui::Ui, palette: &Palette, notice: &Notice, id: Id) -> Option<Action> {
    let right = if notice.action.is_some() { 6 } else { 18 };
    let frame = Frame::new()
        .fill(palette.text)
        .corner_radius(22)
        .shadow(palette.soft_shadow(2.2))
        .inner_margin(Margin {
            left: 16,
            right,
            top: 6,
            bottom: 6,
        });
    let mut clicked_action = None;
    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.set_min_height(32.0);
            if notice.success {
                success_mark(ui, palette, id);
            } else {
                let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                ui.painter()
                    .circle_filled(dot.center(), 4.0, palette.accent);
            }
            let text = RichText::new(&notice.text).color(palette.panel);
            let label = ui.add(Label::new(text).wrap());
            ui.ctx().accesskit_node_builder(label.id, |node| {
                node.set_live(egui::accesskit::Live::Polite);
            });
            if let Some((text, action)) = &notice.action
                && widgets::pill_button(ui, text).clicked()
            {
                clicked_action = Some(action.clone());
            }
        });
    });
    clicked_action
}

/// Une coche qui éclot en ressort, et une onde qui s'en échappe une fois.
fn success_mark(ui: &mut egui::Ui, palette: &Palette, id: Id) {
    const RADIUS: f32 = 10.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(2.0 * RADIUS), Sense::hover());
    let center = rect.center();
    let t = motion::appearance_progress(ui.ctx(), id.with("success"), SUCCESS_DURATION);
    let painter = ui.painter();
    let spread = ease_out(t);
    if spread < 1.0 {
        let ring = Stroke::new(1.5, palette.accent.gamma_multiply(1.0 - spread));
        painter.circle_stroke(center, RADIUS + 9.0 * spread, ring);
    }
    let grown = spring(t * 1.6);
    painter.circle_filled(center, RADIUS * grown, palette.accent);
    let check = Rect::from_center_size(center, Vec2::splat(12.0 * grown));
    Icon::Check.paint(painter, check, palette.on_accent);
}
