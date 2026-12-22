//! Géométrie pure du graphe : trame, côtés, collisions, voisinage et emplacements libres.

use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

use egui::emath::{Pos2, Rect, Vec2, pos2, vec2};

/// Pas de la trame sur laquelle s'accrochent les nœuds.
pub const GRID: f32 = 8.0;

pub fn snap(value: f32) -> f32 {
    (value / GRID).round() * GRID
}

pub fn snap_up(value: f32) -> f32 {
    (value / GRID).ceil() * GRID
}

/// Au-delà, les `f32` perdent la précision du pixel.
pub const LIMIT: f32 = 1.0e6;

/// Hachage d'une case de grille : celui de la bibliothèque standard, fait pour résister à des clés
/// hostiles, coûte plus que tout le reste de la recherche.
#[derive(Default)]
pub struct CellHasher(u64);

impl Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_i32(i32::from(*byte));
        }
    }

    fn write_i32(&mut self, v: i32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(v.cast_unsigned()))
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// Contenu rangé par case de grille.
pub type Cells<T> = HashMap<(i32, i32), T, BuildHasherDefault<CellHasher>>;

/// De combien le bord gauche de `rect` rentre à la hauteur `y`, s'il porte une encoche en V de
/// profondeur `depth`.
pub fn notch_depth(rect: Rect, depth: f32, y: f32) -> f32 {
    let away = (y - rect.center().y).abs() / (rect.height() / 2.0).max(1.0);
    depth * (1.0 - away).clamp(0.0, 1.0)
}

/// Position dessinable, quoi que contienne le projet : ni infinie, ni indéfinie, ni démesurée.
pub fn clamp_position(x: f32, y: f32) -> Pos2 {
    let axis = |v: f32| {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(-LIMIT, LIMIT)
        }
    };
    pos2(axis(x), axis(y))
}

pub fn snap_pos(p: Pos2) -> Pos2 {
    pos2(snap(p.x), snap(p.y))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Right, Self::Left, Self::Bottom, Self::Top];

    /// Direction vers l'extérieur du nœud.
    pub fn normal(self) -> Vec2 {
        match self {
            Self::Left => vec2(-1.0, 0.0),
            Self::Right => vec2(1.0, 0.0),
            Self::Top => vec2(0.0, -1.0),
            Self::Bottom => vec2(0.0, 1.0),
        }
    }

    /// Vrai si le côté est vertical : on s'y déplace selon y.
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    /// Étendue du côté dans la direction où les arrivées se répartissent.
    pub fn span(self, rect: Rect) -> (f32, f32) {
        if self.is_vertical() {
            (rect.top(), rect.bottom())
        } else {
            (rect.left(), rect.right())
        }
    }

    /// Point du côté à la coordonnée `along`.
    pub fn at(self, rect: Rect, along: f32) -> Pos2 {
        match self {
            Self::Left => pos2(rect.left(), along),
            Self::Right => pos2(rect.right(), along),
            Self::Top => pos2(along, rect.top()),
            Self::Bottom => pos2(along, rect.bottom()),
        }
    }

    /// Coordonnée du milieu du côté.
    pub fn middle_along(self, rect: Rect) -> f32 {
        let (lo, hi) = self.span(rect);
        (lo + hi) / 2.0
    }
}

/// Vrai si le segment horizontal ou vertical entre à l'intérieur strict de `rect`.
pub fn segment_hits(a: Pos2, b: Pos2, rect: Rect) -> bool {
    a.x.min(b.x) < rect.right()
        && a.x.max(b.x) > rect.left()
        && a.y.min(b.y) < rect.bottom()
        && a.y.max(b.y) > rect.top()
}

pub fn distance_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len = ab.length_sq();
    let t = if len > 0.0 {
        ((p - a).dot(ab) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

pub fn distance_to_polyline(p: Pos2, points: &[Pos2]) -> f32 {
    points
        .windows(2)
        .map(|w| distance_to_segment(p, w[0], w[1]))
        .fold(f32::INFINITY, f32::min)
}

/// Point d'une courbe de Bézier quadratique, de `a` (`t` = 0) à `b` (`t` = 1).
pub fn quadratic(a: Pos2, control: Pos2, b: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    (a.to_vec2() * (u * u) + control.to_vec2() * (2.0 * u * t) + b.to_vec2() * (t * t)).to_pos2()
}

/// Index spatial par cases : retrouve vite les rectangles proches d'un segment.
#[derive(Clone, Debug, Default)]
pub struct RectIndex {
    cells: Cells<Vec<u32>>,
}

impl RectIndex {
    const CELL: f32 = 320.0;

    pub fn new(rects: &[Rect]) -> Self {
        let mut index = Self::default();
        for (i, rect) in rects.iter().enumerate() {
            for cell in Self::cells_of(*rect) {
                index.cells.entry(cell).or_default().push(i as u32);
            }
        }
        index
    }

    fn cells_of(rect: Rect) -> impl Iterator<Item = (i32, i32)> {
        let cell = |v: f32| (v / Self::CELL).floor() as i32;
        let (x0, x1) = (cell(rect.left()), cell(rect.right()));
        let (y0, y1) = (cell(rect.top()), cell(rect.bottom()));
        (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
    }

    /// Contenu des cases touchées par `area`. Une zone immense coûte au plus le parcours de
    /// l'index, pas celui de toutes ses cases vides.
    fn lists(&self, area: Rect, mut visit: impl FnMut(&[u32])) {
        let cell = |v: f32| (v / Self::CELL).floor() as i32;
        let (x0, x1) = (cell(area.left()), cell(area.right()));
        let (y0, y1) = (cell(area.top()), cell(area.bottom()));
        let count = |lo: i32, hi: i32| i64::from(hi) - i64::from(lo) + 1;
        if count(x0, x1).saturating_mul(count(y0, y1)) > self.cells.len() as i64 {
            for ((x, y), list) in &self.cells {
                if (x0..=x1).contains(x) && (y0..=y1).contains(y) {
                    visit(list);
                }
            }
            return;
        }
        for at in Self::cells_of(area) {
            if let Some(list) = self.cells.get(&at) {
                visit(list);
            }
        }
    }

    /// Indices des rectangles dont une case touche `area`, sans doublon, triés.
    pub fn near(&self, area: Rect) -> Vec<usize> {
        let mut out = Vec::new();
        self.visit(area, |i| out.push(i));
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Appelle `visit` pour chaque rectangle d'une case touchée par `area` (doublons possibles).
    pub fn visit(&self, area: Rect, mut visit: impl FnMut(usize)) {
        self.lists(area, |list| {
            for i in list {
                visit(*i as usize);
            }
        });
    }
}

/// Le rectangle voisin de `from` dans la direction `dir` (une des quatre directions unitaires).
/// De préférence à peu près en face ; sinon n'importe où de ce côté, pour que tout soit atteint.
pub fn neighbor(
    rects: &[Rect],
    from: Rect,
    dir: Vec2,
    accept: impl Fn(usize) -> bool,
) -> Option<usize> {
    let across = vec2(dir.y.abs(), dir.x.abs());
    let mut best: Option<(bool, f32, usize)> = None;
    for (i, rect) in rects.iter().enumerate() {
        let delta = rect.center() - from.center();
        let ahead = delta.dot(dir);
        if ahead <= 1.0 || !accept(i) {
            continue;
        }
        // Écart latéral nul si les deux nœuds se font face.
        let half = (rect.size() + from.size()).dot(across) / 2.0;
        let drift = delta.dot(across).abs();
        let apart = (drift - half).max(0.0);
        let aside = apart > ahead;
        let score = ahead + 3.0 * apart + 0.5 * drift;
        if best.is_none_or(|(a, s, _)| (aside, score) < (a, s)) {
            best = Some((aside, score, i));
        }
    }
    best.map(|(.., i)| i)
}

/// Coin haut-gauche, sur la trame, d'un emplacement libre de taille `size` le plus près possible
/// de `center`.
pub fn free_spot(rects: &[Rect], size: Vec2, center: Pos2) -> Pos2 {
    const MARGIN: f32 = 32.0;
    const STEP: f32 = 40.0;
    let wanted = center - size / 2.0;
    let is_free = |p: Pos2| {
        let room = Rect::from_min_size(p, size).expand(MARGIN);
        !rects.iter().any(|r| r.intersects(room))
    };
    // Anneaux carrés de plus en plus larges ; au-delà, l'emplacement voulu convient encore.
    for ring in 0..200_i32 {
        let mut best: Option<(f32, Pos2)> = None;
        for x in -ring..=ring {
            let edge = x.abs() == ring;
            let ys: &mut dyn Iterator<Item = i32> = if edge {
                &mut (-ring..=ring)
            } else {
                &mut [-ring, ring].into_iter()
            };
            for y in ys {
                let offset = vec2(x as f32, y as f32) * STEP;
                let p = snap_pos(wanted + offset);
                if best.is_none_or(|(d, _)| offset.length() < d) && is_free(p) {
                    best = Some((offset.length(), p));
                }
            }
        }
        if let Some((_, p)) = best {
            return p;
        }
    }
    snap_pos(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(100.0, 60.0))
    }

    #[test]
    fn snapping_goes_to_the_nearest_grid_step() {
        assert_eq!(snap(11.0), 8.0);
        assert_eq!(snap(-5.0), -8.0);
        assert_eq!(snap_up(17.0), 24.0);
    }

    #[test]
    fn a_segment_along_a_border_does_not_hit() {
        let r = rect(0.0, 0.0);
        assert!(!segment_hits(pos2(-10.0, 0.0), pos2(200.0, 0.0), r));
        assert!(segment_hits(pos2(-10.0, 30.0), pos2(200.0, 30.0), r));
        assert!(!segment_hits(pos2(-10.0, 30.0), pos2(-1.0, 30.0), r));
    }

    #[test]
    fn neighbor_prefers_the_facing_node() {
        let rects = [
            rect(0.0, 0.0),
            rect(200.0, 10.0),
            rect(150.0, 150.0),
            rect(-300.0, 0.0),
        ];
        let next = |d| neighbor(&rects, rects[0], d, |_| true);
        assert_eq!(next(vec2(1.0, 0.0)), Some(1));
        assert_eq!(next(vec2(0.0, 1.0)), Some(2));
        assert_eq!(next(vec2(-1.0, 0.0)), Some(3));
        assert_eq!(next(vec2(0.0, -1.0)), None);
    }

    #[test]
    fn neighbor_skips_refused_nodes() {
        let rects = [rect(0.0, 0.0), rect(200.0, 0.0), rect(400.0, 0.0)];
        let next = neighbor(&rects, rects[0], vec2(1.0, 0.0), |i| i != 1);
        assert_eq!(next, Some(2));
    }

    #[test]
    fn every_node_can_be_reached_with_the_arrows() {
        let mut seed = 11_usize;
        let mut random = |n: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        for _ in 0..60 {
            let rects: Vec<Rect> = (0..14)
                .map(|_| rect(random(160) as f32 * 8.0, random(100) as f32 * 8.0))
                .collect();
            for start in 0..rects.len() {
                let mut seen = vec![start];
                let mut next = 0;
                while let Some(&at) = seen.get(next) {
                    next += 1;
                    for side in Side::ALL {
                        let found = neighbor(&rects, rects[at], side.normal(), |_| true);
                        seen.extend(found.filter(|i| !seen.contains(i)));
                    }
                }
                assert_eq!(seen.len(), rects.len(), "depuis {start} : {rects:?}");
            }
        }
    }

    #[test]
    fn wild_positions_are_tamed() {
        assert_eq!(clamp_position(f32::NAN, f32::INFINITY), pos2(0.0, LIMIT));
        assert_eq!(clamp_position(-1e30, 12.0), pos2(-LIMIT, 12.0));
    }

    #[test]
    fn looking_around_a_huge_area_is_quick() {
        let rects = [rect(-LIMIT, -LIMIT), rect(LIMIT, LIMIT)];
        let index = RectIndex::new(&rects);
        for _ in 0..1000 {
            assert_eq!(index.near(rects[0].union(rects[1])), [0, 1]);
        }
    }

    #[test]
    fn free_spot_is_the_center_when_nothing_is_there() {
        let p = free_spot(&[], vec2(160.0, 80.0), pos2(0.0, 0.0));
        assert_eq!(p, pos2(-80.0, -40.0));
    }

    #[test]
    fn free_spot_avoids_existing_nodes_and_stays_close() {
        let rects = [rect(-50.0, -30.0)];
        let size = vec2(160.0, 80.0);
        let p = free_spot(&rects, size, Pos2::ZERO);
        let placed = Rect::from_min_size(p, size);
        assert!(!placed.intersects(rects[0]));
        assert!(placed.center().distance(Pos2::ZERO) < 260.0);
        assert_eq!(snap_pos(p), p);
    }

    #[test]
    fn index_finds_the_rects_around() {
        let rects = [rect(0.0, 0.0), rect(2000.0, 0.0)];
        let index = RectIndex::new(&rects);
        assert_eq!(index.near(rect(10.0, 10.0)), vec![0]);
        assert_eq!(
            index.near(Rect::from_min_max(pos2(0.0, 0.0), pos2(2100.0, 1.0))),
            vec![0, 1]
        );
    }
}
