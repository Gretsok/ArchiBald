//! Dessin du graphe : trame, flèches, pièces (systèmes) et fiches (classes).

use crate::{
    ChangeMark,
    camera::Camera,
    content::{Body, EdgeKind},
    geometry::Side,
    layout::{BADGE, Mark, WALL},
    routing::Route,
    scene::{Door, LABEL_SIZE, Scene},
    text::{FontMeasure, step_zoom, zoom_step},
    theme::{self, Palette},
};
use archibald_core::{EntityId, NodeId};
use egui::{
    Align, Color32, FontId, Galley, Painter, Shape, Stroke, StrokeKind,
    emath::{Pos2, Rect, Vec2, pos2, vec2},
    text::LayoutJob,
};
use std::{collections::HashSet, sync::Arc};

/// En dessous, on ne dessine que les pièces et leurs noms.
pub const DETAIL_ZOOM: f32 = 0.55;
const DOOR_ZOOM: f32 = 0.2;
pub const HANDLE_OFFSET: f32 = 14.0;
/// Croix de la trame par ligne ou par colonne.
const MAX_CROSSES: f32 = 400.0;

/// Ce qui change l'aspect d'un élément sans changer la scène.
#[derive(Default)]
pub struct Highlight {
    pub selected: HashSet<NodeId>,
    pub hovered: Option<usize>,
    pub focused: Option<usize>,
    pub hovered_edge: Option<usize>,
    pub selected_edge: Option<usize>,
    pub focused_edge: Option<usize>,
    /// Système dont on montre les poignées de liaison.
    pub handles: Option<usize>,
    pub hovered_handle: Option<Side>,
}

pub struct Pencil<'a> {
    pub painter: Painter,
    pub view: Rect,
    pub camera: Camera,
    pub palette: &'a Palette,
    pub flagged: &'a HashSet<EntityId>,
}

impl Pencil<'_> {
    fn zoom(&self) -> f32 {
        self.camera.zoom
    }

    fn detailed(&self) -> bool {
        self.zoom() >= DETAIL_ZOOM
    }

    fn point(&self, p: Pos2) -> Pos2 {
        self.camera.to_screen(self.view, p)
    }

    /// Rectangle d'écran calé sur les pixels, pour des traits nets.
    pub fn rect(&self, r: Rect) -> Rect {
        let r = self.camera.rect_to_screen(self.view, r);
        Rect::from_min_max(self.crisp(r.min), self.crisp(r.max))
    }

    fn crisp(&self, p: Pos2) -> Pos2 {
        let ppp = self.painter.pixels_per_point();
        pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp)
    }

    /// Épaisseur en nombre entier de pixels : un trait net, sans bord grisé.
    fn weight(&self, width: f32) -> f32 {
        let ppp = self.painter.pixels_per_point();
        (width * ppp).round().max(1.0) / ppp
    }

    /// Épaisseur des flèches de dépendance.
    fn edge_weight(&self) -> f32 {
        self.weight(if self.zoom() < 0.3 { 1.0 } else { 1.5 })
    }

    /// Centre d'un trait d'épaisseur impaire : au milieu d'un pixel.
    fn crisp_line(&self, p: Pos2, width: f32) -> Pos2 {
        let ppp = self.painter.pixels_per_point();
        let odd = ((width * ppp).round() as i32) % 2 == 1;
        let shift = if odd { 0.5 } else { 0.0 };
        let snap = |v: f32| ((v * ppp - shift).round() + shift) / ppp;
        pos2(snap(p.x), snap(p.y))
    }

    /// Croix de repère discrètes, sur des multiples de la trame d'accroche.
    pub fn grid(&self) {
        let mut step = 64.0;
        while step * self.zoom() < 44.0 {
            step *= 2.0;
        }
        while step * self.zoom() > 120.0 {
            step /= 2.0;
        }
        let visible = self.camera.visible(self.view);
        let stroke = Stroke::new(1.0, self.palette.grid);
        let mut shapes = Vec::new();
        // Compté depuis la première croix : même très loin ou dans une fenêtre immense, leur nombre
        // reste borné.
        let first = |v: f32| (v / step).floor();
        let count = |lo: f32, hi: f32| (first(hi) - first(lo)).clamp(0.0, MAX_CROSSES) as u16 + 1;
        let (left, top) = (first(visible.left()), first(visible.top()));
        for i in 0..=count(visible.left(), visible.right()) {
            for j in 0..=count(visible.top(), visible.bottom()) {
                let (i, j) = (left + f32::from(i), top + f32::from(j));
                let p = self.crisp_line(self.point(pos2(i, j) * step), 1.0);
                shapes.push(Shape::hline(p.x - 3.5..=p.x + 3.5, p.y, stroke));
                shapes.push(Shape::vline(p.x, p.y - 3.5..=p.y + 3.5, stroke));
            }
        }
        self.painter.extend(shapes);
    }

    pub fn scene(&self, scene: &mut Scene, light: &Highlight, m: &mut FontMeasure<'_>) {
        let visible = self.camera.visible(self.view).expand(12.0 / self.zoom());
        let mut out = Vec::new();
        self.type_arrows(scene, light, visible, false, &mut out);
        let is_lit = |i: usize| light.hovered_edge == Some(i) || light.selected_edge == Some(i);
        let edges = scene.content.edges.len();
        if !self.flagged.is_empty() || scene.marks.any_edge() {
            let flagged = self.flagged;
            scene.place_signs(|kind| match kind {
                EdgeKind::Direct { id, .. } => flagged.contains(&EntityId::Dependency(*id)),
                EdgeKind::Grouped(_) => false,
            });
        }
        // Les flèches mises en avant passent par-dessus les autres.
        for i in (0..edges)
            .filter(|i| !is_lit(*i))
            .chain((0..edges).filter(|i| is_lit(*i)))
        {
            self.edge(scene, i, light, visible, &mut out);
        }
        for i in 0..edges {
            self.edge_mark(scene, i, visible, &mut out);
        }
        let is_top = |i: usize| {
            light.selected.contains(&scene.content.nodes[i].id)
                || light.hovered == Some(i)
                || light.focused == Some(i)
        };
        let nodes = 0..scene.rects.len();
        let order: Vec<usize> = nodes
            .clone()
            .filter(|i| !is_top(*i))
            .chain(nodes.filter(|i| is_top(*i)))
            .filter(|i| scene.rects[*i].expand(16.0).intersects(visible))
            .collect();
        for i in order {
            self.node(scene, i, light, m, &mut out);
            // Avec leur nœud : celles d'un nœud recouvert restent cachées.
            self.doors(scene, i, visible, &mut out);
        }
        self.type_arrows(scene, light, visible, true, &mut out);
        self.handles(scene, light, &mut out);
        self.painter.extend(out);
    }

    // --- Flèches ---

    /// Points d'écran du tracé, angles coupés à 45°.
    fn path(&self, points: &[Pos2], width: f32) -> Vec<Pos2> {
        let chamfer = 7.0 * self.zoom().min(1.0);
        let p: Vec<Pos2> = points
            .iter()
            .map(|p| self.crisp_line(self.point(*p), width))
            .collect();
        let mut out = Vec::with_capacity(p.len() * 2);
        for (i, at) in p.iter().enumerate() {
            let (Some(before), Some(after)) = (i.checked_sub(1).map(|j| p[j]), p.get(i + 1)) else {
                out.push(*at);
                continue;
            };
            let (back, ahead) = (before - *at, *after - *at);
            let cut = chamfer.min(back.length() / 2.0).min(ahead.length() / 2.0);
            out.push(*at + back.normalized() * cut);
            out.push(*at + ahead.normalized() * cut);
        }
        out
    }

    fn edge(
        &self,
        scene: &Scene,
        i: usize,
        light: &Highlight,
        visible: Rect,
        out: &mut Vec<Shape>,
    ) {
        let route = scene.edge_route(i);
        if !bounds(&route.points).intersects(visible) {
            return;
        }
        let p = self.palette;
        let selected = light.selected_edge == Some(i);
        let hovered = light.hovered_edge == Some(i);
        let base = self.edge_weight();
        let width = if selected || hovered {
            base + 1.0
        } else {
            base
        };
        let path = self.path(&route.points, width);
        if light.focused_edge == Some(i) {
            out.push(Shape::line(
                path.clone(),
                Stroke::new(width + 9.0, p.pencil),
            ));
            out.push(Shape::line(path.clone(), Stroke::new(width + 5.0, p.table)));
        }
        if selected {
            out.push(Shape::line(
                path.clone(),
                Stroke::new(width + 5.0, p.accent),
            ));
        }
        let mark = scene.marks.of_edge(i);
        let stroke = Stroke::new(width, mark.map_or(p.ink, |m| p.mark(m)));
        let grouped = matches!(scene.content.edges[i].kind, EdgeKind::Grouped(_));
        if mark == Some(ChangeMark::Removed) {
            // Pointillé serré, distinct du tireté des dépendances regroupées.
            self.dashes(&path, stroke, 2.5, 3.5, out);
        } else if grouped {
            self.dashes(&path, stroke, 7.0, 4.0, out);
        } else {
            out.push(Shape::line(path, stroke));
        }
        if selected {
            // Poignées carrées aux angles, comme sur un nœud sélectionné.
            for corner in &route.points[1..route.points.len() - 1] {
                self.grip(self.crisp(self.point(*corner)), out);
            }
        }
        if !self.detailed() {
            return;
        }
        if let Some(label) = &scene.labels[i] {
            let rect = self.rect(label.rect);
            let back = if selected { p.accent } else { p.table };
            let color = if selected { p.on_accent } else { p.ink };
            out.push(Shape::rect_filled(rect, 0, back));
            let size = LABEL_SIZE * step_zoom(zoom_step(self.zoom()));
            let font = FontId::proportional(size);
            // Un texte sur deux lignes : chacune centrée sur la flèche.
            let mut job = LayoutJob::simple(label.text.clone(), font, color, f32::INFINITY);
            job.halign = Align::Center;
            let galley = self.painter.layout_job(job);
            // Le bord gauche calé sur le pixel, comme pour tout texte : l'ancre d'un texte centré
            // est son milieu.
            let half = vec2(galley.size().x / 2.0, 0.0);
            let corner = rect.center() - galley.size() / 2.0;
            out.push(Shape::galley(self.crisp(corner) + half, galley, color));
        }
        let flagged = match &scene.content.edges[i].kind {
            EdgeKind::Direct { id, .. } => self.flagged.contains(&EntityId::Dependency(*id)),
            EdgeKind::Grouped(_) => false,
        };
        if flagged {
            let at = match &scene.labels[i] {
                Some(label) => self.rect(label.rect).left_center() - vec2(9.0, 0.0),
                None => self.point(scene.sign_place(i)),
            };
            let aside = if mark.is_some() { 16.0 } else { 0.0 };
            self.warning(at - vec2(aside, 0.0), 7.0, out);
        }
    }

    /// Signe d'un changement, à côté du texte de la flèche ou en son milieu.
    fn edge_mark(&self, scene: &Scene, i: usize, visible: Rect, out: &mut Vec<Shape>) {
        let Some(mark) = scene.marks.of_edge(i).filter(|_| self.zoom() >= DOOR_ZOOM) else {
            return;
        };
        let label = scene.labels[i].as_ref().filter(|_| self.detailed());
        let middle = scene.sign_place(i);
        if !visible.contains(middle) {
            return;
        }
        let at = match label {
            Some(label) => self.rect(label.rect).left_center() - vec2(5.0, 0.0),
            None => self.point(middle),
        };
        self.mark_tab(at, 14.0 * self.zoom().clamp(0.7, 1.3), mark, out);
    }

    /// Tireté limité à la partie visible du tracé : une flèche peut être immense.
    fn dashes(&self, path: &[Pos2], stroke: Stroke, on: f32, off: f32, out: &mut Vec<Shape>) {
        let seen = self.view.expand(8.0);
        let period = on + off;
        let mut phase = 0.0_f32;
        for w in path.windows(2) {
            let (from, along) = (w[0], w[1] - w[0]);
            let length = along.length();
            if length < 0.01 {
                continue;
            }
            let dir = along / length;
            // Partie du segment dans la vue, par intersection de bandes.
            let (mut near, mut far) = (0.0_f32, length);
            for axis in [0, 1] {
                let (lo, hi) = (seen.min[axis] - from[axis], seen.max[axis] - from[axis]);
                if dir[axis].abs() > 1e-4 {
                    let (a, b) = (lo / dir[axis], hi / dir[axis]);
                    near = near.max(a.min(b));
                    far = far.min(a.max(b));
                } else if lo > 0.0 || hi < 0.0 {
                    far = -1.0;
                }
            }
            let skipped = ((near + phase) / period).floor().max(0.0);
            let count = ((far - near) / period).ceil().clamp(-1.0, 10_000.0) as i32;
            for k in 0..=count {
                let at = (skipped + k as f32) * period - phase;
                let (start, end) = (at.max(0.0), (at + on).min(length));
                if end > start {
                    out.push(Shape::line_segment(
                        [from + dir * start, from + dir * end],
                        stroke,
                    ));
                }
            }
            phase = (phase + length) % period;
        }
    }

    /// Ouvre le mur d'un système là où passent ses dépendances.
    fn doors(&self, scene: &Scene, node: usize, visible: Rect, out: &mut Vec<Shape>) {
        let doors = &scene.doors[node];
        if self.zoom() < DOOR_ZOOM || doors.is_empty() {
            return;
        }
        let grown = visible.expand(16.0);
        let wall = self.wall();
        let (widest, narrowest) = ((6.5 * self.zoom()).max(2.5), (4.0 * self.zoom()).max(2.5));
        let end = |door: &Door| {
            let route = scene.edge_route(door.edge);
            if door.arriving {
                (route.points[route.points.len() - 1], route.to)
            } else {
                (route.points[0], route.from)
            }
        };
        let rect = scene.rects[node];
        for side in Side::ALL {
            let mut openings: Vec<f32> = doors
                .iter()
                .map(end)
                .filter(|(p, s)| *s == side && grown.contains(*p))
                .map(|(p, _)| if side.is_vertical() { p.y } else { p.x })
                .collect();
            openings.sort_by(f32::total_cmp);
            // Serrées, les portes rétrécissent pour garder un bout de mur entre elles.
            let tightest = openings.windows(2).map(|w| w[1] - w[0]);
            let tightest = tightest.fold(f32::INFINITY, f32::min) * self.zoom();
            let half = widest.min((tightest - 3.0) / 2.0).max(narrowest);
            let mut first = 0;
            for i in 0..openings.len() {
                // Entre deux portes serrées, un éclat de mur ne se lit plus : une seule ouverture.
                let joined = |next: &f32| (next - openings[i]) * self.zoom() < 2.0 * half + 1.5;
                if openings.get(i + 1).is_some_and(joined) {
                    continue;
                }
                let from = self.point(side.at(rect, openings[first]));
                let to = self.point(side.at(rect, openings[i]));
                first = i + 1;
                let across = if side.is_vertical() {
                    vec2(0.0, half)
                } else {
                    vec2(half, 0.0)
                };
                let (outside, inward) = (side.normal() * 0.75, -side.normal() * (wall + 0.5));
                let gap = Rect::from_two_pos(from - across + outside, to + across + inward);
                out.push(Shape::rect_filled(gap, 0, self.palette.sheet));
            }
        }
        for door in doors {
            let (world, side) = end(door);
            if !grown.contains(world) {
                continue;
            }
            let (at, n) = (self.point(world), side.normal());
            let width = self.edge_weight();
            let mark = scene.marks.of_edge(door.edge);
            let color = mark.map_or(self.palette.ink, |m| self.palette.mark(m));
            let stroke = Stroke::new(width, color);
            if door.arriving {
                // La flèche finit à l'intérieur de la pièce.
                let size = (9.0 * self.zoom()).clamp(6.0, 13.0);
                let tip = self.crisp_line(at - n * (wall + 2.0 * self.zoom()), width);
                let neck = tip + n * size * 0.8;
                out.push(Shape::line_segment([neck, at + n * 2.0], stroke));
                out.push(arrow_head(tip, n, size, size * 0.42, color));
            } else {
                let inside = at - n * (wall + 3.0 * self.zoom());
                let ends = [inside, at + n * 2.0];
                out.push(Shape::line_segment(
                    ends.map(|e| self.crisp_line(e, width)),
                    stroke,
                ));
            }
        }
    }

    fn type_arrows(
        &self,
        scene: &Scene,
        light: &Highlight,
        visible: Rect,
        lit: bool,
        out: &mut Vec<Shape>,
    ) {
        if self.zoom() < DOOR_ZOOM {
            return;
        }
        let is_lit = |i: usize| {
            light.hovered == Some(i)
                || light.focused == Some(i)
                || light.selected.contains(&scene.content.nodes[i].id)
        };
        for (i, arrow) in scene.types.iter().enumerate() {
            let route: &Route = scene.type_route(i);
            let shown = bounds(&route.points).intersects(visible);
            if !shown || (is_lit(arrow.from) || is_lit(arrow.to)) != lit {
                continue;
            }
            let color = if lit {
                self.palette.pencil
            } else {
                self.palette.pencil_faint()
            };
            let stroke = Stroke::new(1.0, color);
            out.push(Shape::line(self.path(&route.points, 1.0), stroke));
            if let (Some(first), Some(last)) = (route.points.first(), route.points.last()) {
                let n = route.to.normal();
                let tip = self.crisp_line(self.point(*last), 1.0);
                let size = (7.0 * self.zoom()).clamp(3.0, 10.0);
                let wing = n.rot90() * size * 0.5;
                out.push(Shape::line(
                    vec![tip + n * size + wing, tip, tip + n * size - wing],
                    stroke,
                ));
                let start = self.crisp_line(self.point(*first), 1.0);
                out.push(Shape::circle_filled(
                    start,
                    (2.2 * self.zoom()).clamp(1.2, 3.0),
                    color,
                ));
            }
        }
    }

    // --- Nœuds ---

    /// Épaisseur du mur à l'écran : jamais assez fine pour qu'une pièce ressemble à une fiche.
    fn wall(&self) -> f32 {
        let ppp = self.painter.pixels_per_point();
        ((WALL * self.zoom()).max(3.0) * ppp).round() / ppp
    }

    fn node(
        &self,
        scene: &mut Scene,
        i: usize,
        light: &Highlight,
        m: &mut FontMeasure<'_>,
        out: &mut Vec<Shape>,
    ) {
        let p = self.palette;
        let rect = self.rect(scene.rects[i]);
        let id = scene.content.nodes[i].id;
        let is_system = matches!(id, NodeId::System(_));
        let selected = light.selected.contains(&id);
        if selected {
            let outer = rect.expand(4.0);
            out.push(Shape::rect_filled(outer, 0, p.accent));
            let thin = Stroke::new(1.0, p.ink);
            out.push(Shape::rect_stroke(outer, 0, thin, StrokeKind::Outside));
        }
        if light.focused == Some(i) {
            let ring = rect.expand(if selected { 8.0 } else { 4.0 });
            let stroke = Stroke::new(2.0, p.pencil);
            out.push(Shape::rect_stroke(ring, 0, stroke, StrokeKind::Middle));
        }
        let hovered = light.hovered == Some(i);
        let paper = if hovered && !self.detailed() {
            p.sheet_alt
        } else {
            p.sheet
        };
        let mark = scene.marks.of_node(id);
        let removed = mark == Some(ChangeMark::Removed);
        if is_system && removed {
            // Mur démoli : ses deux faces en tireté.
            out.push(Shape::rect_filled(rect, 0, paper));
            self.dashed_rect(rect, p.removed, out);
            self.dashed_rect(rect.shrink(self.wall()), p.removed, out);
        } else if is_system {
            out.push(Shape::rect_filled(rect, 0, p.ink));
            out.push(Shape::rect_filled(rect.shrink(self.wall()), 0, paper));
        } else {
            out.push(Shape::rect_filled(rect, 0, paper));
        }
        if self.detailed() {
            self.node_detail(scene, i, rect, out);
        } else {
            let pad = if is_system { self.wall() + 2.0 } else { 3.0 };
            let room = (rect.size() - Vec2::splat(2.0 * pad)).max(Vec2::ZERO);
            let step = zoom_step(self.zoom());
            let name = &scene.content.nodes[i].name;
            scene.texts[i].name(m, name, step, room, p.ink);
            if let Some(galley) = scene.texts[i].galleys.first() {
                let top = rect.center().y - galley.size().y / 2.0;
                let at = self.crisp(pos2(rect.center().x, top));
                out.push(Shape::galley(at, galley.clone(), p.ink));
            }
        }
        if !is_system && removed {
            self.dashed_rect(rect, p.removed, out);
        } else if !is_system {
            let width = if hovered { 1.5 } else { 1.0 };
            let stroke = Stroke::new(width, p.ink);
            out.push(Shape::rect_stroke(rect, 0, stroke, StrokeKind::Inside));
        }
        if selected {
            let outer = rect.expand(4.5);
            for corner in [
                outer.left_top(),
                outer.right_top(),
                outer.left_bottom(),
                outer.right_bottom(),
            ] {
                self.grip(corner, out);
            }
        }
        let side = 16.0 * self.zoom().clamp(0.6, 1.3);
        if let Some(mark) = mark {
            // Languette d'onglet, posée sur le bord supérieur.
            let at = rect.right_top() + vec2(-side * 0.6, -side * 0.5);
            self.mark_tab(at, side, mark, out);
        }
        if scene.marks.inside(id) > 0 {
            // Languette creuse, sous la pièce : le changement est à l'intérieur.
            let at = rect.right_bottom() + vec2(-side * 0.6, side * 0.4);
            let tab = Rect::from_center_size(at, vec2(side * 1.2, side * 0.8));
            let tab = Rect::from_min_max(self.crisp(tab.min), self.crisp(tab.max));
            out.push(Shape::rect_filled(tab, 0, p.sheet));
            let stroke = Stroke::new(1.0, p.modified);
            out.push(Shape::rect_stroke(tab, 0, stroke, StrokeKind::Inside));
            sign(
                tab.center(),
                side * 0.28,
                ChangeMark::Modified,
                p.modified,
                out,
            );
        }
        let content = &scene.content.nodes[i];
        let flagged = !self.flagged.is_empty()
            && (self.flagged.contains(&id.into())
                || content.members().iter().any(|m| self.flagged.contains(m)));
        if flagged {
            let scale = self.zoom().clamp(0.6, 1.4);
            // De très loin, le signe s'écarte de l'angle pour ne pas couvrir la pièce.
            let at = if self.zoom() < 0.3 {
                rect.left_top() - Vec2::splat(2.0)
            } else {
                rect.left_top() + vec2(18.0, 0.0) * self.zoom().max(0.5)
            };
            self.warning(at, 8.0 * scale, out);
        }
    }

    fn node_detail(&self, scene: &mut Scene, i: usize, rect: Rect, out: &mut Vec<Shape>) {
        let p = self.palette;
        let zoom = self.zoom();
        let layout = &scene.layouts[i];
        let is_system = scene.content.nodes[i].system().is_some();
        let row = |y: f32| {
            self.crisp_line(pos2(rect.left(), rect.top() + y * zoom), 1.0)
                .y
        };
        if !is_system {
            let header = Rect::from_min_max(rect.min, pos2(rect.right(), row(layout.header)));
            out.push(Shape::rect_filled(header, 0, p.sheet_alt));
            let ink = Stroke::new(1.0, p.ink);
            out.push(Shape::hline(rect.x_range(), row(layout.header), ink));
        }
        let bands = scene.marks.bands(scene.content.nodes[i].id, layout);
        for &(top, bottom, mark) in &bands {
            let band = Rect::from_x_y_ranges(rect.x_range(), row(top)..=row(bottom));
            let tint = p.sheet.lerp_to_gamma(p.mark(mark), 0.12);
            out.push(Shape::rect_filled(band, 0, tint));
            let at = pos2(rect.left() + 5.5 * zoom, rect.top() + (top + 8.5) * zoom);
            sign(at, 2.8 * zoom, mark, p.mark(mark), out);
        }
        for mark in &layout.marks {
            match *mark {
                Mark::Rule(y) => {
                    let inset = if is_system { (WALL + 12.0) * zoom } else { 0.0 };
                    let range = rect.x_range().shrink(inset);
                    let color = if is_system { p.rule } else { p.control };
                    out.push(Shape::hline(range, row(y), Stroke::new(1.0, color)));
                }
                // La liste est close : un trait plein, arrêté par deux butées.
                Mark::Closed(y) => {
                    let range = rect.x_range().shrink(12.0 * zoom);
                    let y = row(y);
                    let stroke = Stroke::new(self.weight(1.5), p.ink);
                    let stop = 3.0 * zoom;
                    out.push(Shape::hline(range, y, stroke));
                    for x in [range.min, range.max] {
                        out.push(Shape::vline(x, y - stop..=y + stop, stroke));
                    }
                }
            }
        }
        let step = zoom_step(zoom);
        scene.texts[i].full(self.painter.ctx(), &scene.layouts[i], step, p);
        for (line, galley) in scene.layouts[i].lines.iter().zip(&scene.texts[i].galleys) {
            let slack = (line.height * zoom - galley.size().y) / 2.0;
            let at = rect.min + vec2(line.x * zoom, line.y * zoom + slack);
            out.push(Shape::galley(
                self.crisp(at),
                Arc::<Galley>::clone(galley),
                p.ink,
            ));
        }
        // Un membre retiré est barré, comme sur un plan corrigé.
        for (line, galley) in scene.layouts[i].lines.iter().zip(&scene.texts[i].galleys) {
            let middle = line.y + line.height / 2.0;
            let cut = |(top, bottom, mark): &(f32, f32, ChangeMark)| {
                *mark == ChangeMark::Removed && (*top..*bottom).contains(&middle)
            };
            if bands.iter().any(cut) {
                let left = rect.left() + line.x * zoom;
                let stroke = Stroke::new(1.0, p.removed);
                let range = left..=left + galley.size().x;
                out.push(Shape::hline(range, row(middle), stroke));
            }
        }
        match &scene.content.nodes[i].body {
            Body::System(system) => {
                if system.strict {
                    self.padlock(self.badge(rect), out);
                }
            }
            Body::Class(_) if !self.flagged.is_empty() => {
                for (id, top, bottom) in &scene.layouts[i].rows {
                    let flagged = self.flagged.contains(id)
                        || scene.layouts[i]
                            .anchors
                            .iter()
                            .any(|(a, y)| (*top..*bottom).contains(y) && self.flagged.contains(a));
                    if flagged {
                        // La marge gauche est prise par le signe d'un changement.
                        let marked = bands.iter().any(|(t, b, _)| t < bottom && b > top);
                        let margin = 6.5 * zoom;
                        let x = if marked {
                            rect.right() - margin
                        } else {
                            rect.left() + margin
                        };
                        let at = pos2(x, rect.top() + (top + 8.5) * zoom);
                        self.warning(at, 4.0 * zoom, out);
                    }
                }
            }
            Body::Class(_) => {}
        }
    }

    /// Emplacement du cadenas, dans l'angle haut droit d'un système affiché en `rect`.
    pub fn badge(&self, rect: Rect) -> Rect {
        let size = Vec2::splat(BADGE * self.zoom());
        let inset = (WALL + 11.0) * self.zoom();
        Rect::from_min_size(
            pos2(rect.right() - inset - size.x, rect.top() + inset),
            size,
        )
    }

    /// Cadenas : seules les dépendances déclarées sont permises.
    fn padlock(&self, rect: Rect, out: &mut Vec<Shape>) {
        let p = self.palette;
        let u = rect.width() / 14.0;
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * u;
        let body = Rect::from_min_max(at(2.0, 6.5), at(12.0, 13.5));
        out.push(Shape::rect_filled(body, 0, p.ink));
        let shackle = vec![
            at(4.0, 6.5),
            at(4.0, 3.2),
            at(5.6, 1.2),
            at(8.4, 1.2),
            at(10.0, 3.2),
            at(10.0, 6.5),
        ];
        out.push(Shape::line(shackle, Stroke::new(1.5 * u, p.ink)));
        out.push(Shape::circle_filled(at(7.0, 10.0), 1.3 * u, p.sheet));
    }

    /// Triangle « ! » : élément signalé par un diagnostic.
    fn warning(&self, center: Pos2, radius: f32, out: &mut Vec<Shape>) {
        let p = self.palette;
        let at = |x: f32, y: f32| center + vec2(x, y) * radius;
        let triangle = vec![at(0.0, -1.0), at(1.05, 0.8), at(-1.05, 0.8)];
        let stroke = Stroke::new((radius * 0.22).max(1.0), p.warning);
        out.push(Shape::convex_polygon(triangle, p.sheet, stroke));
        let bar = [at(0.0, -0.4), at(0.0, 0.2)];
        out.push(Shape::line_segment(
            bar,
            Stroke::new(radius * 0.22, p.warning),
        ));
        out.push(Shape::circle_filled(at(0.0, 0.5), radius * 0.14, p.warning));
    }

    /// Languette pleine portant le signe d'un changement.
    fn mark_tab(&self, center: Pos2, side: f32, mark: ChangeMark, out: &mut Vec<Shape>) {
        let p = self.palette;
        let tab = Rect::from_center_size(center, vec2(side * 1.2, side));
        let tab = Rect::from_min_max(self.crisp(tab.min), self.crisp(tab.max));
        out.push(Shape::rect_filled(tab, 0, p.mark(mark)));
        sign(tab.center(), side * 0.3, mark, p.sheet, out);
    }

    fn dashed_rect(&self, rect: Rect, color: Color32, out: &mut Vec<Shape>) {
        let r = rect.shrink(0.5);
        let corners = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        let stroke = Stroke::new(1.0, color);
        for side in corners.windows(2) {
            out.extend(Shape::dashed_line(side, stroke, 6.0, 4.0));
        }
    }

    fn grip(&self, center: Pos2, out: &mut Vec<Shape>) {
        let p = self.palette;
        let square = Rect::from_center_size(center, Vec2::splat(7.0));
        out.push(Shape::rect_filled(square, 0, p.ink));
        out.push(Shape::rect_filled(square.shrink(1.0), 0, p.accent));
    }

    // --- Création de lien ---

    pub fn handle_at(&self, rect: Rect, side: Side) -> Pos2 {
        let rect = self.rect(rect);
        side.at(rect, side.middle_along(rect)) + side.normal() * HANDLE_OFFSET
    }

    fn handles(&self, scene: &Scene, light: &Highlight, out: &mut Vec<Shape>) {
        let Some(i) = light.handles else { return };
        let p = self.palette;
        for side in Side::ALL {
            let at = self.handle_at(scene.rects[i], side);
            let active = light.hovered_handle == Some(side);
            let radius = if active { 8.0 } else { 6.0 };
            let fill = if active { p.accent } else { p.sheet };
            let ink = if active { p.on_accent } else { p.ink };
            out.push(Shape::circle_filled(at, radius + 1.0, p.ink));
            out.push(Shape::circle_filled(at, radius, fill));
            let n = side.normal();
            out.push(arrow_head(
                at + n * radius * 0.55,
                -n,
                radius * 0.95,
                radius * 0.5,
                ink,
            ));
        }
    }

    /// Le lien en cours de création, du système de départ vers `to`.
    pub fn rubber_band(&self, from: Rect, to: Pos2, valid: bool) {
        let p = self.palette;
        let rect = self.rect(from);
        let start = Side::ALL
            .into_iter()
            .map(|side| side.at(rect, side.middle_along(rect)))
            .min_by(|a, b| a.distance(to).total_cmp(&b.distance(to)))
            .unwrap_or(rect.center());
        let along = to - start;
        if along.length() < 4.0 {
            return;
        }
        let color = if valid { p.ink } else { p.error };
        let stroke = Stroke::new(2.0, color);
        let n = -along.normalized();
        let mut out = Vec::new();
        if valid {
            out.push(Shape::line_segment([start, to + n * 8.0], stroke));
            out.push(arrow_head(to, n, 11.0, 5.0, color));
        } else {
            out.extend(Shape::dashed_line(&[start, to + n * 9.0], stroke, 6.0, 4.0));
            // Sens interdit, lisible sans la couleur.
            out.push(Shape::circle_filled(to, 9.0, p.sheet));
            out.push(Shape::circle_stroke(to, 8.0, stroke));
            let d = vec2(5.6, 5.6);
            out.push(Shape::line_segment([to - d, to + d], stroke));
        }
        self.painter.extend(out);
    }

    /// Contour du système visé par le lien en cours.
    pub fn target(&self, rect: Rect, valid: bool) {
        let p = self.palette;
        let ring = self.rect(rect).expand(6.0);
        if valid {
            let stroke = Stroke::new(3.0, p.accent);
            self.painter
                .rect_stroke(ring, 0, stroke, StrokeKind::Inside);
            let thin = Stroke::new(1.0, p.ink);
            self.painter.rect_stroke(ring, 0, thin, StrokeKind::Outside);
        } else {
            let corners = [
                ring.left_top(),
                ring.right_top(),
                ring.right_bottom(),
                ring.left_bottom(),
                ring.left_top(),
            ];
            let stroke = Stroke::new(2.0, p.error);
            self.painter
                .extend(Shape::dashed_line(&corners, stroke, 6.0, 4.0));
        }
    }

    pub fn marquee(&self, rect: Rect) {
        let p = self.palette;
        self.painter
            .rect_filled(rect, 0, p.accent.gamma_multiply(0.15));
        let stroke = Stroke::new(1.0, p.ink);
        self.painter
            .rect_stroke(rect, 0, stroke, StrokeKind::Inside);
    }

    /// Consigne affichée en bas du graphe pendant une action au clavier ou un lien.
    pub fn hint(&self, text: &str, problem: bool) -> Rect {
        let p = self.palette;
        let color = if problem { p.error } else { p.ink };
        let font = FontId::new(13.0, theme::medium());
        let width = (self.view.width() - 64.0).max(80.0);
        let galley = self.painter.layout(text.to_owned(), font, color, width);
        let size = galley.size() + vec2(24.0, 14.0);
        // Posée sur le bas, quel que soit son nombre de lignes.
        let middle = self.view.bottom() - 16.0 - size.y / 2.0;
        let center = pos2(self.view.center().x, middle);
        let rect = Rect::from_center_size(center, size);
        let rect = Rect::from_min_max(self.crisp(rect.min), self.crisp(rect.max));
        self.painter.rect_filled(rect, 0, p.sheet);
        let stroke = Stroke::new(1.0, color);
        self.painter
            .rect_stroke(rect, 0, stroke, StrokeKind::Inside);
        let at = rect.min + vec2(12.0, 7.0);
        self.painter.galley(at, galley, color);
        rect
    }
}

/// « + », « ~ » ou « − », dessiné pour rester net à toute taille.
fn sign(center: Pos2, radius: f32, mark: ChangeMark, color: Color32, out: &mut Vec<Shape>) {
    let stroke = Stroke::new((radius * 0.42).max(1.0), color);
    let at = |x: f32, y: f32| center + vec2(x, y) * radius;
    match mark {
        ChangeMark::Added => {
            out.push(Shape::line_segment([at(-1.0, 0.0), at(1.0, 0.0)], stroke));
            out.push(Shape::line_segment([at(0.0, -1.0), at(0.0, 1.0)], stroke));
        }
        ChangeMark::Modified => {
            let wave = [(-1.1, 0.3), (-0.75, -0.2), (-0.4, -0.35), (0.0, 0.0)];
            let mirrored = wave.iter().rev().skip(1).map(|(x, y)| (-x, -y));
            let points = wave.iter().copied().chain(mirrored);
            out.push(Shape::line(points.map(|(x, y)| at(x, y)).collect(), stroke));
        }
        ChangeMark::Removed => {
            out.push(Shape::line_segment([at(-1.0, 0.0), at(1.0, 0.0)], stroke));
        }
    }
}

fn arrow_head(tip: Pos2, back: Vec2, length: f32, half: f32, color: Color32) -> Shape {
    let wing = back.rot90() * half;
    let points = vec![tip, tip + back * length + wing, tip + back * length - wing];
    Shape::convex_polygon(points, color, Stroke::NONE)
}

pub fn bounds(points: &[Pos2]) -> Rect {
    Rect::from_points(points)
}

/// Milieu du plus long segment.
pub fn longest_middle(points: &[Pos2]) -> Pos2 {
    points
        .windows(2)
        .max_by(|a, b| a[0].distance(a[1]).total_cmp(&b[0].distance(b[1])))
        .map_or(Pos2::ZERO, |w| w[0].lerp(w[1], 0.5))
}
