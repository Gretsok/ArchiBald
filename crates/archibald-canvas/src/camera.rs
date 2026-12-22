//! Caméra d'un graphe : point du graphe au centre de la vue et facteur de zoom borné.

use egui::emath::{Pos2, Rect, Vec2};

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub center: Pos2,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            center: Pos2::ZERO,
            zoom: 1.0,
        }
    }
}

impl Camera {
    pub fn to_screen(self, view: Rect, p: Pos2) -> Pos2 {
        view.center() + (p - self.center) * self.zoom
    }

    pub fn to_world(self, view: Rect, p: Pos2) -> Pos2 {
        self.center + (p - view.center()) / self.zoom
    }

    pub fn rect_to_screen(self, view: Rect, r: Rect) -> Rect {
        Rect::from_min_max(self.to_screen(view, r.min), self.to_screen(view, r.max))
    }

    /// Partie du graphe visible dans `view`.
    pub fn visible(self, view: Rect) -> Rect {
        Rect::from_min_max(self.to_world(view, view.min), self.to_world(view, view.max))
    }

    pub fn pan(&mut self, screen_delta: Vec2) {
        self.center -= screen_delta / self.zoom;
    }

    /// Change le zoom en gardant immobile le point du graphe sous `anchor`.
    pub fn zoom_at(&mut self, view: Rect, anchor: Pos2, zoom: f32) {
        let fixed = self.to_world(view, anchor);
        self.zoom = clamp_zoom(zoom);
        self.center = fixed - (anchor - view.center()) / self.zoom;
    }

    /// Cadre `bounds` avec une marge, sans jamais grossir au-delà de 100 %.
    pub fn fit(view: Rect, bounds: Rect) -> Self {
        const MARGIN: f32 = 48.0;
        let room = (view.size() - Vec2::splat(2.0 * MARGIN)).max(Vec2::splat(1.0));
        let size = bounds.size().max(Vec2::splat(1.0));
        let zoom = (room.x / size.x).min(room.y / size.y).min(1.0);
        Self {
            center: bounds.center(),
            zoom: clamp_zoom(zoom),
        }
    }

    /// Déplacement minimal pour que `target` soit entièrement visible.
    pub fn bring_into_view(&mut self, view: Rect, target: Rect) {
        let margin = (32.0 / self.zoom).min(view.width().min(view.height()) / self.zoom / 4.0);
        let visible = self.visible(view).shrink(margin);
        let shift = |lo: f32, hi: f32, vlo: f32, vhi: f32| {
            if hi - lo > vhi - vlo || lo < vlo {
                lo - vlo
            } else if hi > vhi {
                hi - vhi
            } else {
                0.0
            }
        };
        self.center.x += shift(
            target.left(),
            target.right(),
            visible.left(),
            visible.right(),
        );
        self.center.y += shift(
            target.top(),
            target.bottom(),
            visible.top(),
            visible.bottom(),
        );
    }

    /// Caméra d'où `target` se voit en entier : celle-ci si elle convient ; sinon `whole`, qui
    /// montre tout le graphe, tant qu'elle reste lisible ; sinon le plus petit déplacement.
    pub fn moved_to_show(self, view: Rect, target: Rect, whole: Self, readable: f32) -> Self {
        if self.visible(view).contains_rect(target) {
            return self;
        }
        let back = Self {
            zoom: whole.zoom.min(self.zoom),
            ..whole
        };
        if back.zoom >= readable && back.visible(view).contains_rect(target) {
            return back;
        }
        let mut near = self;
        near.bring_into_view(view, target);
        near
    }

    /// La même vue, décrite depuis le centre de `to` au lieu de celui de `from`.
    pub fn recentered(self, from: Rect, to: Rect) -> Self {
        Self {
            center: self.center + (to.center() - from.center()) / self.zoom,
            ..self
        }
    }

    /// Entre cette caméra (`t` = 0) et `to` (`t` = 1).
    pub fn interpolated(self, to: Self, t: f32) -> Self {
        if t >= 1.0 {
            return to;
        }
        Self {
            center: self.center + (to.center - self.center) * t,
            zoom: self.zoom + (to.zoom - self.zoom) * t,
        }
    }
}

pub fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::emath::{pos2, vec2};

    const VIEW: Rect = Rect::from_min_max(pos2(100.0, 50.0), pos2(900.0, 650.0));

    #[test]
    fn screen_and_world_are_inverse() {
        let c = Camera {
            center: pos2(12.0, -7.0),
            zoom: 0.75,
        };
        let p = pos2(33.0, 44.0);
        assert!(c.to_world(VIEW, c.to_screen(VIEW, p)).distance(p) < 1e-3);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor() {
        let mut c = Camera::default();
        let cursor = pos2(700.0, 120.0);
        let before = c.to_world(VIEW, cursor);
        c.zoom_at(VIEW, cursor, 1.7);
        assert!(c.to_world(VIEW, cursor).distance(before) < 1e-3);
    }

    #[test]
    fn zoom_is_bounded() {
        let mut c = Camera::default();
        c.zoom_at(VIEW, VIEW.center(), 50.0);
        assert_eq!(c.zoom, MAX_ZOOM);
        c.zoom_at(VIEW, VIEW.center(), 0.0001);
        assert_eq!(c.zoom, MIN_ZOOM);
        assert_eq!(clamp_zoom(f32::NAN), 1.0);
    }

    #[test]
    fn fit_shows_everything_without_enlarging() {
        let small = Rect::from_min_size(pos2(500.0, 500.0), vec2(100.0, 50.0));
        assert_eq!(Camera::fit(VIEW, small).zoom, 1.0);
        let large = Rect::from_min_size(pos2(0.0, 0.0), vec2(3000.0, 1000.0));
        let c = Camera::fit(VIEW, large);
        assert!(c.visible(VIEW).contains_rect(large));
    }

    #[test]
    fn bringing_into_view_moves_only_when_needed() {
        let mut c = Camera::default();
        c.bring_into_view(VIEW, Rect::from_min_size(Pos2::ZERO, vec2(100.0, 50.0)));
        assert_eq!(c.center, Pos2::ZERO);
        let far = Rect::from_min_size(pos2(900.0, 0.0), vec2(100.0, 50.0));
        c.bring_into_view(VIEW, far);
        assert!(c.visible(VIEW).contains_rect(far));
        assert_eq!(c.center.y, 0.0);
    }
}
