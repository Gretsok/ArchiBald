//! Messages brefs, posés au bas du graphe. Ils n'arrêtent jamais le travail et s'effacent seuls.

use crate::action::Action;
use archibald_canvas::theme::Palette;
use egui::{Align2, Area, Context, Frame, Id, Label, Margin, Order, Pos2, RichText, vec2};
use std::time::Duration;

const SHORT: f64 = 6.0;
const LONG: f64 = 14.0;

struct Notice {
    text: String,
    action: Option<(String, Action)>,
    /// Instant de disparition, fixé au premier affichage.
    until: Option<f64>,
    lasting: f64,
}

#[derive(Default)]
pub struct Notices(Vec<Notice>);

impl Notices {
    pub fn info(&mut self, text: impl Into<String>) {
        self.push(text.into(), None, SHORT);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push(text.into(), None, LONG);
    }

    pub fn with_action(&mut self, text: impl Into<String>, label: &str, action: Action) {
        self.push(text.into(), Some((label.to_owned(), action)), LONG);
    }

    fn push(&mut self, text: String, action: Option<(String, Action)>, lasting: f64) {
        self.0.retain(|n| n.text != text);
        // Au plus deux messages à la fois : au-delà, plus personne ne les lit.
        if self.0.len() >= 2 {
            self.0.remove(0);
        }
        self.0.push(Notice {
            text,
            action,
            until: None,
            lasting,
        });
    }

    /// Affiche les messages au-dessus de `bottom_left`.
    pub fn show(&mut self, ctx: &Context, bottom_left: Pos2, max_width: f32) -> Option<Action> {
        let now = ctx.input(|i| i.time);
        for notice in &mut self.0 {
            notice.until.get_or_insert(now + notice.lasting);
        }
        self.0.retain(|n| n.until.is_some_and(|until| until > now));
        let next = self.0.iter().filter_map(|n| n.until).reduce(f64::min)?;
        ctx.request_repaint_after(Duration::from_secs_f64((next - now).max(0.05)));

        let palette = Palette::of(ctx);
        let mut chosen = None;
        Area::new(Id::unique("notices"))
            .order(Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(bottom_left + vec2(12.0, -12.0))
            .show(ctx, |ui| {
                ui.set_max_width(max_width - 24.0);
                for notice in &self.0 {
                    // Couleurs inversées : se détache du graphe sans ombre ni cadre.
                    let frame = Frame::new()
                        .fill(palette.ink)
                        .corner_radius(2)
                        .inner_margin(Margin::symmetric(12, 7));
                    frame.show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let text = RichText::new(&notice.text).color(palette.sheet);
                            let label = ui.add(Label::new(text).wrap());
                            ctx.accesskit_node_builder(label.id, |node| {
                                node.set_live(egui::accesskit::Live::Polite);
                            });
                            if let Some((text, action)) = &notice.action {
                                let text = RichText::new(text).color(palette.sheet).underline();
                                let button = egui::Button::new(text).frame(false);
                                if ui.add(button).clicked() {
                                    chosen = Some(action.clone());
                                }
                            }
                        });
                    });
                }
            });
        if chosen.is_some() {
            self.0.clear();
        }
        chosen
    }
}
