//! Dessin des petits effets : ondes, éclats, trame éclairée, cartes qui s'en vont. Quand et où
//! ils ont lieu se décide dans `effects`.

use crate::{
    anim::CardLook,
    content::NodeKind,
    effects::{BURST_TIME, Burst, GestureEffects, Sparks},
    paint::{GraphPainter, Highlight, fade_all, scale_shapes},
    text::FontMeasure,
    theme::motion::ease_out,
};
use egui::{Color32, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

/// En dessous, les effets ne se verraient plus : on ne les dessine pas.
pub const EFFECT_ZOOM: f32 = 0.35;
/// Pas des points éclairés, celui de la trame.
const DOT_STEP: f32 = 32.0;
/// Jusqu'où la trame s'éclaire autour de la carte, en unités du graphe.
const DOT_REACH: f32 = 112.0;
/// Points éclairés au plus : le pas double autour d'une très grande carte.
const MAX_DOTS: f32 = 500.0;
/// Freinage des éclats dans l'air.
const DRAG: f32 = 3.4;

impl GraphPainter<'_> {
    pub fn draw_gesture_effects(&self, effects: &GestureEffects, out: &mut Vec<Shape>) {
        if self.zoom() < EFFECT_ZOOM {
            return;
        }
        if let Some((rect, level)) = effects.glow() {
            self.draw_lit_grid(rect, level, out);
        }
        for (wave, t) in effects.waves() {
            let rect = self.rect(wave.rect);
            let grow = wave.reach * self.zoom() * ease_out(t);
            if !rect.expand(grow).intersects(self.view) {
                continue;
            }
            let rest = 1.0 - t;
            let ink = self.effect_color(wave.kind).gamma_multiply(0.7 * rest);
            let stroke = Stroke::new(0.4 + 2.2 * rest, ink);
            out.push(self.contour(rect, wave.kind, grow, stroke));
        }
        for (sparks, t) in effects.sparks() {
            if self.rect(sparks.rect).expand(80.0).intersects(self.view) {
                self.draw_sparks(sparks, t, out);
            }
        }
    }

    /// Couleur des effets d'une carte : la sienne si elle en a une.
    fn effect_color(&self, kind: NodeKind) -> Color32 {
        if kind.is_entry_point() {
            self.palette.entry
        } else if kind.is_exit_point() {
            self.palette.exit
        } else {
            self.palette.echo()
        }
    }

    fn draw_sparks(&self, sparks: &Sparks, t: f32, out: &mut Vec<Shape>) {
        let zoom = self.zoom();
        let color = self.effect_color(sparks.kind);
        let time = t * BURST_TIME as f32;
        // Distance parcourue par unité de vitesse, freinée par l'air.
        let flown = (1.0 - (-DRAG * time).exp()) / DRAG;
        for i in 0..sparks.count {
            let luck = |salt| chance(sparks.seed, i, salt);
            let (at, size, alpha) = match sparks.burst {
                Burst::Crown => {
                    let (from, dir) = around(sparks, i, luck(0));
                    let at = from + dir * (150.0 + 170.0 * luck(1)) * flown;
                    (at, 1.6 + 2.0 * luck(2), 1.0 - t)
                }
                Burst::Inward => {
                    let (from, dir) = around(sparks, i, luck(0));
                    let left = (1.0 - t) * (1.0 - t);
                    let center = sparks.rect.center();
                    let near = center + (from - center) * 0.35;
                    let far = from + dir * (10.0 + 24.0 * luck(1));
                    (near.lerp(far, left), 1.4 + 1.8 * luck(2), 1.0 - t)
                }
                Burst::Dust => {
                    let side = if i % 2 == 0 { -1.0 } else { 1.0 };
                    let rect = sparks.rect;
                    let from = pos2(rect.center().x + side * rect.width() / 2.0, rect.bottom());
                    let speed = vec2(side * (70.0 + 260.0 * luck(0)), -10.0 - 110.0 * luck(1));
                    // Plus brève que les éclats.
                    let alpha = (1.0 - 1.3 * t).max(0.0);
                    let at = from - vec2(side * 6.0, 4.0) + speed * flown;
                    (at, 1.4 + 1.8 * luck(2), alpha)
                }
            };
            let radius = size * zoom.clamp(0.6, 1.5) * (1.0 - 0.6 * t);
            let ink = color.gamma_multiply(0.85 * alpha);
            out.push(Shape::circle_filled(self.point(at), radius, ink));
        }
    }

    /// Points de la trame d'autant plus vifs qu'ils sont près de la carte.
    fn draw_lit_grid(&self, rect: Rect, level: f32, out: &mut Vec<Shape>) {
        let area = rect.expand(DOT_REACH);
        let mut step = DOT_STEP;
        while area.area() / (step * step) > MAX_DOTS {
            step *= 2.0;
        }
        let visible = self.camera.visible(self.view);
        let area = area.intersect(visible);
        if !area.is_positive() {
            return;
        }
        let ink = self.palette.grid_lit();
        let first = |v: f32| (v / step).ceil() as i32;
        let last = |v: f32| (v / step).floor() as i32;
        for x in first(area.left())..=last(area.right()) {
            for y in first(area.top())..=last(area.bottom()) {
                let at = pos2(x as f32 * step, y as f32 * step);
                let distance = rect.distance_to_pos(at);
                // Sous la carte, on ne les verrait pas.
                if distance <= 0.0 || distance >= DOT_REACH {
                    continue;
                }
                let near = (1.0 - distance / DOT_REACH) * level;
                let radius = (0.8 + 1.7 * near) * self.zoom().clamp(0.6, 1.4);
                let ink = ink.gamma_multiply(0.75 * near);
                out.push(Shape::circle_filled(self.point(at), radius, ink));
            }
        }
    }

    /// Cartes parties : elles se rétractent et s'effacent, ou filent dans le système qui les a
    /// reçues.
    pub fn draw_departed_cards(
        &self,
        effects: &mut GestureEffects,
        m: &mut FontMeasure<'_>,
        out: &mut Vec<Shape>,
    ) {
        let now = effects.now();
        let highlight = Highlight::default();
        for departed in effects.departed_mut() {
            let t = departed.progress(now);
            let gone = t * t;
            for card in &departed.cards {
                let rect = departed.scene.rects[card.rank];
                let mut look = CardLook {
                    pose: card.pose,
                    ..CardLook::still(false, false)
                };
                let (shrink, toward) = match card.goal {
                    Some(goal) => (0.85, (goal - rect.center()) * gone),
                    None => (0.4, Vec2::ZERO),
                };
                look.pose.offset += toward;
                let shown = self.rect(rect.translate(look.pose.offset));
                if !shown.intersects(self.view) {
                    continue;
                }
                let start = out.len();
                self.draw_card(&mut departed.scene, card.rank, &highlight, look, m, out);
                let scale = card.pose.scale * (1.0 - shrink * gone);
                scale_shapes(&mut out[start..], shown.center(), scale);
                fade_all(&mut out[start..], 1.0 - gone);
            }
        }
    }
}

/// Point du bord de la carte d'où part l'éclat `i` d'une couronne, et sa direction.
fn around(sparks: &Sparks, i: u32, luck: f32) -> (Pos2, Vec2) {
    let turn = (i as f32 + 0.7 * luck) / sparks.count.max(1) as f32;
    let dir = Vec2::angled(turn * std::f32::consts::TAU);
    let half = sparks.rect.size() / 2.0;
    let reach = (half.x / dir.x.abs().max(1e-3)).min(half.y / dir.y.abs().max(1e-3));
    (sparks.rect.center() + dir * reach, dir)
}

/// Hasard reproductible entre 0 et 1.
fn chance(seed: u32, i: u32, salt: u32) -> f32 {
    let mut x = seed
        .wrapping_mul(0x9E37_79B9)
        .wrapping_add(i.wrapping_mul(0x85EB_CA6B))
        .wrapping_add(salt.wrapping_mul(0xC2B2_AE35));
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 / (1 << 24) as f32
}
