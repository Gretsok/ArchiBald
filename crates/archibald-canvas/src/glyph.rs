//! Icônes vectorielles en traits, sur une grille de 16 × 16 : elles restent nettes à toute taille
//! et prennent la couleur qu'on leur donne. Publiques : l'inspecteur et les fenêtres de
//! l'application dessinent les mêmes.

use egui::{
    Color32, Shape, Stroke,
    emath::{Pos2, Rect, Vec2, pos2, vec2},
};
use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

/// Épaisseur du trait à l'échelle de la grille (16 unités).
const WEIGHT: f32 = 1.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// « Exécuter » : une action.
    Action,
    /// « Fenêtre » : une application.
    Application,
    /// « Nuage » : un système externe.
    External,
    /// « Renvoi » : une référence vers un autre graphe.
    Reference,
    /// « Horloge » : une tâche.
    Task,
    /// « Entrer » : un endpoint HTTP.
    Endpoint,
    /// « Sortir » : un appel HTTP.
    HttpCall,
    /// « Page cornée » : un fichier écrit.
    File,
    /// « Enveloppe » : un message publié.
    Message,
    /// « Cloche » : une notification.
    Notification,
    /// « Accolades » : une structure.
    Struct,
    /// « Liste à puces » : une énumération.
    Enum,
    /// « Prise » : une interface, à laquelle d'autres se branchent.
    Interface,
    /// « Anneaux mêlés » : un trait, comportement que plusieurs partagent.
    Trait,
    /// « Bulle » : un commentaire.
    Comment,
    /// « Maillon » : des liens de contexte.
    Link,
    /// Quand une tâche se lance.
    Calendar,
    /// Répétition d'une tâche.
    Loop,
    /// Lien web.
    Globe,
    /// Chemin local.
    Folder,
    /// Rafraîchir.
    Refresh,
}

/// Formes de l'icône dans le carré `rect`, d'un trait proportionnel à sa taille. Le trait peut
/// être épaissi (`weight` = 1 : épaisseur normale), par exemple sur une pastille pleine.
pub fn icon_shapes(icon: Icon, rect: Rect, color: Color32, weight: f32) -> Vec<Shape> {
    let u = rect.width().min(rect.height()) / 16.0;
    let origin = rect.center() - Vec2::splat(8.0 * u);
    let pen = Pen {
        origin,
        u,
        stroke: Stroke::new((WEIGHT * weight * u).max(0.8), color),
    };
    let mut out = Vec::new();
    pen.draw(icon, &mut out);
    out
}

struct Pen {
    origin: Pos2,
    u: f32,
    stroke: Stroke,
}

impl Pen {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.u
    }

    fn line(&self, points: &[(f32, f32)], out: &mut Vec<Shape>) {
        let points = points.iter().map(|(x, y)| self.at(*x, *y)).collect();
        out.push(Shape::line(points, self.stroke));
    }

    fn polygon(&self, points: &[(f32, f32)], out: &mut Vec<Shape>) {
        self.closed(points.iter().map(|(x, y)| self.at(*x, *y)).collect(), out);
    }

    fn closed(&self, points: Vec<Pos2>, out: &mut Vec<Shape>) {
        out.push(Shape::closed_line(points, self.stroke));
    }

    fn dot(&self, x: f32, y: f32, r: f32, out: &mut Vec<Shape>) {
        out.push(Shape::circle_filled(
            self.at(x, y),
            r * self.u,
            self.stroke.color,
        ));
    }

    /// Rectangle arrondi fermé, en unités de la grille.
    fn rounded(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<Pos2> {
        let mut out = Vec::new();
        let corners = [
            (x + w - r, y + r, -90.0_f32),
            (x + w - r, y + h - r, 0.0),
            (x + r, y + h - r, 90.0),
            (x + r, y + r, 180.0),
        ];
        for (cx, cy, start) in corners {
            for k in 0..=4 {
                let a = (start + 90.0 * k as f32 / 4.0).to_radians();
                out.push(self.at(cx + a.cos() * r, cy + a.sin() * r));
            }
        }
        out
    }

    /// Arc de centre (cx, cy), d'un angle à l'autre (radians, y vers le bas).
    fn arc(&self, c: (f32, f32), r: f32, from: f32, to: f32, out: &mut Vec<Pos2>) {
        let steps = (((to - from).abs() / (PI / 10.0)).ceil() as usize).max(2);
        for k in 0..=steps {
            let a = from + (to - from) * k as f32 / steps as f32;
            out.push(self.at(c.0 + a.cos() * r, c.1 + a.sin() * r));
        }
    }

    /// Arc qui va de `from` à `to` (points de la grille) autour de `c`, en tournant dans le sens
    /// des angles décroissants.
    fn arc_back(
        &self,
        c: (f32, f32),
        r: f32,
        from: (f32, f32),
        to: (f32, f32),
        out: &mut Vec<Pos2>,
    ) {
        let a0 = (from.1 - c.1).atan2(from.0 - c.0);
        let mut a1 = (to.1 - c.1).atan2(to.0 - c.0);
        while a1 > a0 {
            a1 -= TAU;
        }
        self.arc(c, r, a0, a1, out);
    }

    /// Pointe ouverte en `tip`, tournée vers `dir`.
    fn chevron(&self, tip: Pos2, dir: Vec2, size: f32, out: &mut Vec<Shape>) {
        let back = -dir.normalized() * size * self.u;
        let wing = back.rot90();
        out.push(Shape::line(
            vec![tip + back + wing, tip, tip + back - wing],
            self.stroke,
        ));
    }

    /// Maillon : gélule le long de `dir`, de demi-longueur `half` et de rayon `r`.
    fn capsule(&self, c: (f32, f32), dir: Vec2, half: f32, r: f32) -> Vec<Pos2> {
        let mut out = Vec::new();
        let angle = dir.y.atan2(dir.x);
        let ends = [(half, angle - PI / 2.0), (-half, angle + PI / 2.0)];
        for (along, start) in ends {
            let center = (c.0 + dir.x * along, c.1 + dir.y * along);
            self.arc(center, r, start, start + PI, &mut out);
        }
        out
    }

    fn draw(&self, icon: Icon, out: &mut Vec<Shape>) {
        match icon {
            Icon::Action => {
                self.line(&[(2.0, 8.0), (9.0, 8.0)], out);
                self.line(&[(6.0, 5.0), (9.0, 8.0), (6.0, 11.0)], out);
                self.line(&[(13.0, 3.0), (13.0, 13.0)], out);
            }
            Icon::Application => {
                self.closed(self.rounded(1.75, 2.75, 12.5, 10.5, 2.0), out);
                self.line(&[(1.75, 6.0), (14.25, 6.0)], out);
                self.dot(4.0, 4.4, 0.7, out);
                self.dot(5.8, 4.4, 0.7, out);
            }
            Icon::External => {
                let mut cloud = vec![self.at(4.5, 12.5)];
                self.arc((12.0, 9.7), 2.8, PI / 2.0, -PI / 2.0, &mut cloud);
                self.arc_back((8.31, 8.43), 4.0, (12.0, 6.9), (4.4, 7.6), &mut cloud);
                self.arc_back((4.94, 10.05), 2.5, (4.4, 7.6), (4.5, 12.5), &mut cloud);
                self.closed(cloud, out);
            }
            Icon::Reference => {
                let curve = (0..=8)
                    .map(|k| {
                        let t = k as f32 / 8.0;
                        let q = quadratic((3.0, 13.0), (3.0, 6.0), (11.0, 6.0), t);
                        self.at(q.0, q.1)
                    })
                    .collect();
                out.push(Shape::line(curve, self.stroke));
                self.line(&[(8.5, 3.0), (11.5, 6.0), (8.5, 9.0)], out);
            }
            Icon::Task => {
                out.push(Shape::circle_stroke(
                    self.at(8.0, 8.0),
                    5.5 * self.u,
                    self.stroke,
                ));
                self.line(&[(8.0, 5.0), (8.0, 8.0), (10.0, 9.5)], out);
            }
            Icon::Endpoint => {
                self.line(&[(2.0, 8.0), (10.0, 8.0)], out);
                self.line(&[(7.0, 5.0), (10.0, 8.0), (7.0, 11.0)], out);
                self.line(&[(11.0, 3.0), (13.5, 3.0), (13.5, 13.0), (11.0, 13.0)], out);
            }
            Icon::HttpCall => {
                self.line(&[(5.0, 3.0), (2.5, 3.0), (2.5, 13.0), (5.0, 13.0)], out);
                self.line(&[(6.0, 8.0), (14.0, 8.0)], out);
                self.line(&[(11.0, 5.0), (14.0, 8.0), (11.0, 11.0)], out);
            }
            Icon::File => {
                let page = [
                    (4.0, 2.0),
                    (9.5, 2.0),
                    (12.5, 5.0),
                    (12.5, 14.0),
                    (4.0, 14.0),
                ];
                self.polygon(&page, out);
                self.line(&[(9.5, 2.0), (9.5, 5.0), (12.5, 5.0)], out);
                self.line(&[(6.5, 8.5), (10.0, 8.5)], out);
                self.line(&[(6.5, 11.0), (10.0, 11.0)], out);
            }
            Icon::Message => {
                let envelope = [(2.5, 4.0), (13.5, 4.0), (13.5, 12.0), (2.5, 12.0)];
                self.polygon(&envelope, out);
                self.line(&[(2.5, 4.5), (8.0, 9.0), (13.5, 4.5)], out);
            }
            Icon::Notification => {
                let mut bell = vec![self.at(2.8, 12.0), self.at(4.0, 11.0)];
                self.arc((8.0, 7.5), 4.0, PI, TAU, &mut bell);
                bell.extend([self.at(12.0, 11.0), self.at(13.2, 12.0)]);
                self.closed(bell, out);
                self.line(&[(6.8, 14.0), (9.2, 14.0)], out);
                self.line(&[(8.0, 2.2), (8.0, 3.4)], out);
            }
            Icon::Struct => {
                let left = [
                    (6.0, 2.5),
                    (4.4, 3.4),
                    (4.4, 7.0),
                    (2.5, 8.0),
                    (4.4, 9.0),
                    (4.4, 12.6),
                    (6.0, 13.5),
                ];
                self.line(&left, out);
                let right: Vec<(f32, f32)> = left.iter().map(|(x, y)| (16.0 - x, *y)).collect();
                self.line(&right, out);
            }
            Icon::Enum => {
                for y in [4.0, 8.0, 12.0] {
                    self.line(&[(6.5, y), (13.5, y)], out);
                    self.dot(3.0, y, 1.0, out);
                }
            }
            Icon::Interface => {
                self.line(&[(1.5, 8.0), (6.5, 8.0)], out);
                let ring = Shape::circle_stroke(self.at(10.25, 8.0), 3.75 * self.u, self.stroke);
                out.push(ring);
            }
            Icon::Trait => {
                for x in [5.75, 10.25] {
                    let ring = Shape::circle_stroke(self.at(x, 8.0), 3.75 * self.u, self.stroke);
                    out.push(ring);
                }
            }
            Icon::Comment => {
                let bubble = [
                    (2.5, 3.5),
                    (13.5, 3.5),
                    (13.5, 10.5),
                    (8.0, 10.5),
                    (5.0, 13.0),
                    (5.0, 10.5),
                    (2.5, 10.5),
                ];
                self.polygon(&bubble, out);
            }
            Icon::Link => {
                let dir = vec2(FRAC_1_SQRT_2, -FRAC_1_SQRT_2);
                self.closed(self.capsule((5.2, 10.8), dir, 2.0, 2.2), out);
                self.closed(self.capsule((10.8, 5.2), dir, 2.0, 2.2), out);
                self.line(&[(6.4, 9.6), (9.6, 6.4)], out);
            }
            Icon::Calendar => {
                self.closed(self.rounded(2.5, 3.5, 11.0, 10.0, 2.0), out);
                self.line(&[(2.5, 7.0), (13.5, 7.0)], out);
                self.line(&[(5.5, 2.0), (5.5, 4.5)], out);
                self.line(&[(10.5, 2.0), (10.5, 4.5)], out);
            }
            Icon::Loop => {
                // Deux demi-cercles opposés, chacun terminé par une pointe : « recommence ».
                for (from, to) in [(-0.85 * PI, -0.1 * PI), (0.15 * PI, 0.9 * PI)] {
                    let mut arc = Vec::new();
                    self.arc((8.0, 8.0), 5.0, from, to, &mut arc);
                    let tip = arc.last().copied().unwrap_or(self.at(8.0, 8.0));
                    let dir = vec2(-to.sin(), to.cos());
                    out.push(Shape::line(arc, self.stroke));
                    self.chevron(tip, dir, 2.2, out);
                }
            }
            Icon::Globe => {
                let c = self.at(8.0, 8.0);
                out.push(Shape::circle_stroke(c, 6.0 * self.u, self.stroke));
                self.line(&[(2.0, 8.0), (14.0, 8.0)], out);
                let mut meridian = Vec::new();
                self.arc((8.0, 8.0), 6.0, -PI / 2.0, PI / 2.0, &mut meridian);
                let squeeze = |p: Pos2, k: f32| pos2(c.x + (p.x - c.x) * k, p.y);
                for k in [0.45, -0.45] {
                    let points = meridian.iter().map(|p| squeeze(*p, k)).collect();
                    out.push(Shape::line(points, self.stroke));
                }
            }
            Icon::Folder => {
                let folder = [
                    (2.0, 4.0),
                    (6.0, 4.0),
                    (7.5, 5.5),
                    (14.0, 5.5),
                    (14.0, 12.5),
                    (2.0, 12.5),
                ];
                self.polygon(&folder, out);
            }
            Icon::Refresh => {
                let mut arc = Vec::new();
                self.arc((8.0, 8.0), 5.0, -0.35 * PI, 1.45 * PI, &mut arc);
                let tip = arc.first().copied().unwrap_or(self.at(8.0, 8.0));
                let a = -0.35 * PI;
                out.push(Shape::line(arc, self.stroke));
                self.chevron(tip, vec2(a.sin(), -a.cos()), 2.2, out);
            }
        }
    }
}

fn quadratic(a: (f32, f32), c: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    (
        a.0 * u * u + c.0 * 2.0 * u * t + b.0 * t * t,
        a.1 * u * u + c.1 * 2.0 * u * t + b.1 * t * t,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Icon; 21] = [
        Icon::Action,
        Icon::Application,
        Icon::External,
        Icon::Reference,
        Icon::Task,
        Icon::Endpoint,
        Icon::HttpCall,
        Icon::File,
        Icon::Message,
        Icon::Notification,
        Icon::Struct,
        Icon::Enum,
        Icon::Interface,
        Icon::Trait,
        Icon::Comment,
        Icon::Link,
        Icon::Calendar,
        Icon::Loop,
        Icon::Globe,
        Icon::Folder,
        Icon::Refresh,
    ];

    /// Chaque icône se dessine, et tient dans son carré (à l'épaisseur du trait près).
    #[test]
    fn every_icon_stays_inside_its_square() {
        let rect = Rect::from_min_size(pos2(100.0, 50.0), Vec2::splat(32.0));
        for icon in ALL {
            let shapes = icon_shapes(icon, rect, Color32::BLACK, 1.0);
            assert!(!shapes.is_empty(), "{icon:?}");
            for shape in shapes {
                let bounds = shape.visual_bounding_rect();
                assert!(
                    rect.expand(3.0).contains_rect(bounds),
                    "{icon:?} {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn the_stroke_follows_the_size() {
        let width = |size: f32| {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(size));
            match &icon_shapes(Icon::Action, rect, Color32::BLACK, 1.0)[0] {
                Shape::Path(path) => path.stroke.width,
                other => panic!("{other:?}"),
            }
        };
        assert!(width(32.0) > width(16.0));
    }
}
