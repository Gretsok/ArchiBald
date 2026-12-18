//! Dessin du graphe : trame, flèches et cartes (systèmes et classes).
//!
//! Une carte est posée sur la table par deux ombres douces ; un système se distingue d'une classe
//! sans la couleur : un feuillet dépasse sous lui (il en contient d'autres), une classe porte un
//! entête et la liste de ses membres. La sélection soulève la carte et l'entoure de l'accent.

use crate::{
    ChangeMark,
    anim::{Animations, Look},
    camera::Camera,
    content::{Body, EdgeKind},
    geometry::Side,
    layout::{BADGE, Mark, SYSTEM_NAME_LINE, SYSTEM_PAD, SYSTEM_TOP},
    routing::Route,
    scene::{LABEL_SIZE, Scene},
    text::{FontMeasure, step_zoom, zoom_step},
    theme::{self, Palette, RADIUS_CARD, motion},
};
use archibald_core::{EntityId, NodeId};
use egui::{
    Align, Color32, CornerRadius, FontId, Galley, Painter, Shape, Stroke, StrokeKind,
    emath::{Pos2, Rect, TSTransform, Vec2, pos2, vec2},
    epaint::{CircleShape, RectShape, Shadow, shape_transform::adjust_colors},
    text::LayoutJob,
};
use std::{collections::HashSet, sync::Arc};

/// En dessous, on ne dessine que les cartes et leurs noms.
pub const DETAIL_ZOOM: f32 = 0.55;
/// En dessous, ni flèches de type, ni signes sur les flèches, ni feuillet sous les systèmes.
const MARK_ZOOM: f32 = 0.2;
/// En dessous, les cartes n'ont plus d'ombre floue : imperceptible, et coûteuse par milliers.
const SHADOW_ZOOM: f32 = 0.3;
/// En dessous, l'ombre de contact disparaît : elle ne ferait plus qu'un demi-pixel.
const CONTACT_ZOOM: f32 = 0.75;
pub const HANDLE_OFFSET: f32 = 14.0;
/// Feuillet glissé sous un système, en unités du graphe : profondeur et retrait sur les côtés.
const STACK: f32 = 5.0;
const STACK_INSET: f32 = 10.0;
/// Soulèvement d'une carte sélectionnée, en points d'écran à 100 %.
const LIFT: f32 = 3.0;
/// Rayon des coudes des flèches à 100 %.
const BEND: f32 = 10.0;
/// Pas de la trame à 100 %, et écart le plus serré permis à l'écran.
const GRID_STEP: f32 = 32.0;
const GRID_MIN: f32 = 16.0;
/// Lignes de trame au plus par direction, même dans une fenêtre immense.
const MAX_LINES: f32 = 400.0;
/// Le pointillé d'une flèche ajoutée avance de tant de points par seconde.
const FLOW_SPEED: f64 = 20.0;
const FLOW_GAP: f32 = 7.0;
/// Contenu d'une carte retirée : atténué, encore lisible.
const REMOVED_INK: f32 = 0.78;
/// Carte en retrait : coupée, ou portée jusqu'au système qui la recevra.
const FADED_INK: f32 = 0.45;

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
    /// Nœuds en retrait : coupés et pas encore collés, ou portés au-dessus d'un système.
    pub faded: HashSet<NodeId>,
    /// Système qui recevra les nœuds portés : dessiné par-dessus eux, il reste lisible.
    pub target: Option<usize>,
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

    /// Échelle des signes et pastilles : ils suivent le zoom, sans devenir illisibles ni énormes.
    fn soft(&self) -> f32 {
        self.zoom().clamp(0.6, 1.25)
    }

    /// Arrondi des cartes à l'écran. Sous deux pixels et demi il ne se voit plus : un angle droit
    /// coûte bien moins cher à dessiner sur mille cartes vues de loin.
    fn radius(&self) -> f32 {
        let radius = f32::from(RADIUS_CARD) * self.zoom();
        if radius < 2.5 { 0.0 } else { radius }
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

    /// Hauteur dont une carte est soulevée, en points d'écran ; entière une fois posée.
    fn lift(&self, look: Look) -> f32 {
        let lift = LIFT * self.zoom().clamp(0.5, 1.0) * look.lift.max(0.0);
        if look.lift == 1.0 {
            let ppp = self.painter.pixels_per_point();
            (lift * ppp).round() / ppp
        } else {
            lift
        }
    }

    /// Profondeur visible du feuillet sous un système, s'il est dessiné à ce zoom.
    fn stack(&self) -> f32 {
        if self.zoom() < MARK_ZOOM {
            return 0.0;
        }
        let ppp = self.painter.pixels_per_point();
        ((STACK * self.zoom()).max(2.0) * ppp).round() / ppp
    }

    /// Lignes fines de la trame, sur des multiples du pas d'accroche. En dézoomant, le pas double
    /// et les lignes qui disparaissent s'effacent d'abord ; toute la trame s'éclaircit au loin.
    pub fn grid(&self) {
        let zoom = self.zoom();
        let mut step = GRID_STEP;
        while step * zoom < GRID_MIN {
            step *= 2.0;
        }
        let fine = ((step * zoom - GRID_MIN) / GRID_MIN).clamp(0.0, 1.0);
        let strength = (0.5 + 0.5 * (zoom - 0.25) / 0.75).clamp(0.5, 1.0);
        let p = self.palette;
        // Un seul pixel physique, même sur un écran dense : la trame reste un fond.
        let hair = 1.0 / self.painter.pixels_per_point();
        let ink = |alpha: f32| Stroke::new(hair, p.table.lerp_to_gamma(p.grid, alpha));
        let (major, minor) = (ink(strength), ink(strength * fine));
        let visible = self.camera.visible(self.view);
        let first = |v: f32| (v / step).floor();
        let count = |lo: f32, hi: f32| (first(hi) - first(lo)).clamp(0.0, MAX_LINES) as u16 + 1;
        let mut shapes = Vec::new();
        let (left, top) = (first(visible.left()), first(visible.top()));
        // Une ligne sur deux est « fine » : elle n'existe pas au pas suivant.
        let stroke = |k: f32| {
            if k.rem_euclid(2.0) == 0.0 {
                major
            } else {
                minor
            }
        };
        for i in 0..=count(visible.left(), visible.right()) {
            let k = left + f32::from(i);
            let x = self.crisp_line(self.point(pos2(k * step, 0.0)), hair).x;
            shapes.push(Shape::vline(x, self.view.y_range(), stroke(k)));
        }
        for j in 0..=count(visible.top(), visible.bottom()) {
            let k = top + f32::from(j);
            let y = self.crisp_line(self.point(pos2(0.0, k * step)), hair).y;
            shapes.push(Shape::hline(self.view.x_range(), y, stroke(k)));
        }
        self.painter.extend(shapes);
    }

    /// Dessine la scène. Vrai si un pointillé avance et demande une autre image.
    pub fn scene(
        &self,
        scene: &mut Scene,
        light: &Highlight,
        anim: &Animations,
        m: &mut FontMeasure<'_>,
    ) -> bool {
        let visible = self.camera.visible(self.view).expand(12.0 / self.zoom());
        let looks: Vec<Look> = (scene.content.nodes.iter().enumerate())
            .map(|(i, n)| {
                anim.look(
                    n.id,
                    light.selected.contains(&n.id),
                    light.hovered == Some(i),
                )
            })
            .collect();
        let mut out = Vec::new();
        let mut late = Vec::new();
        self.type_arrows(scene, light, &looks, visible, false, &mut out);
        let is_lit = |i: usize| light.hovered_edge == Some(i) || light.selected_edge == Some(i);
        let edges = scene.content.edges.len();
        if !self.flagged.is_empty() || scene.marks.any_edge() {
            let flagged = self.flagged;
            scene.place_signs(|kind| match kind {
                EdgeKind::Direct { id, .. } => flagged.contains(&EntityId::Dependency(*id)),
                EdgeKind::Grouped(_) => false,
            });
        }
        let mut flowing = false;
        // Les flèches mises en avant passent par-dessus les autres.
        for i in (0..edges)
            .filter(|i| !is_lit(*i))
            .chain((0..edges).filter(|i| is_lit(*i)))
        {
            flowing |= self.edge(scene, i, light, &looks, anim, visible, &mut out, &mut late);
        }
        out.append(&mut late);
        let is_top = |i: usize| {
            light.selected.contains(&scene.content.nodes[i].id)
                || light.hovered == Some(i)
                || light.focused == Some(i)
        };
        let is_target = |i: usize| light.target == Some(i);
        let nodes = 0..scene.rects.len();
        let order: Vec<usize> = nodes
            .clone()
            .filter(|i| !is_top(*i) && !is_target(*i))
            .chain(nodes.filter(|i| is_top(*i) && !is_target(*i)))
            .chain(light.target)
            .filter(|i| scene.rects[*i].expand(16.0).intersects(visible))
            .collect();
        for i in order {
            let start = out.len();
            self.node(scene, i, light, looks[i], m, &mut out);
            if light.faded.contains(&scene.content.nodes[i].id) {
                out[start..].iter_mut().for_each(|s| fade(s, FADED_INK));
            }
            let center = self.rect(scene.rects[i]).center();
            appear(&mut out[start..], center, looks[i].appear);
        }
        self.type_arrows(scene, light, &looks, visible, true, &mut out);
        self.handles(scene, light, &looks, &mut out);
        self.painter.extend(out);
        flowing
    }

    // --- Flèches ---

    /// Tracé d'écran aux coudes arrondis.
    fn bend(&self, points: &[Pos2]) -> Vec<Pos2> {
        let radius = BEND * self.zoom().min(1.0);
        let mut out = Vec::with_capacity(points.len() * 4);
        for (i, at) in points.iter().enumerate() {
            let before = i.checked_sub(1).map(|j| points[j]);
            let (Some(before), Some(after)) = (before, points.get(i + 1)) else {
                out.push(*at);
                continue;
            };
            let (back, ahead) = (before - *at, *after - *at);
            let cut = radius.min(back.length() / 2.0).min(ahead.length() / 2.0);
            // Un arrondi de moins d'un pixel et demi ne se voit pas.
            if cut < 1.5 {
                out.push(*at);
                continue;
            }
            let from = *at + back.normalized() * cut;
            let to = *at + ahead.normalized() * cut;
            let steps = ((cut / 2.0).ceil() as usize).clamp(2, 6);
            out.extend((0..=steps).map(|k| quadratic(from, *at, to, k as f32 / steps as f32)));
        }
        out
    }

    /// Points d'écran d'un tracé, ses bouts suivant les cartes soulevées. Renvoie aussi le
    /// déplacement vertical de chaque segment, pour que le texte posé dessus le suive.
    fn lifted_route(&self, route: &Route, width: f32, lifts: (f32, f32)) -> (Vec<Pos2>, Vec<f32>) {
        let mut points: Vec<Pos2> = (route.points.iter())
            .map(|p| self.crisp_line(self.point(*p), width))
            .collect();
        let before: Vec<f32> = points.iter().map(|p| p.y).collect();
        let n = points.len();
        let (from, to) = lifts;
        if n >= 2 && (from != 0.0 || to != 0.0) {
            // Un bout sur un côté gauche ou droit glisse le long de ce côté avec le segment qui y
            // aboutit ; le segment voisin, vertical, absorbe le décalage.
            if n == 2 && route.from.is_vertical() && route.to.is_vertical() {
                let up = from.max(to);
                points.iter_mut().for_each(|p| p.y -= up);
            } else {
                let mut raise = |k: usize, by: f32| points[k].y -= by;
                raise(0, from);
                if route.from.is_vertical() {
                    raise(1, from);
                }
                raise(n - 1, to);
                if route.to.is_vertical() {
                    raise(n - 2, to);
                }
            }
        }
        let shifts = (points.windows(2).zip(before.windows(2)))
            .map(|(now, was)| {
                if now[0].y == now[1].y {
                    now[0].y - was[0]
                } else {
                    0.0
                }
            })
            .collect();
        (points, shifts)
    }

    /// Taille d'une pointe de flèche : longueur et demi-largeur.
    fn head_size(&self) -> (f32, f32) {
        // De loin, la pointe garde une taille lisible : c'est elle qui dit le sens.
        let scale = self.zoom().clamp(0.75, 1.25);
        (10.0 * scale, 5.0 * scale)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "une flèche dépend de tout ce qui l'entoure"
    )]
    fn edge(
        &self,
        scene: &Scene,
        i: usize,
        light: &Highlight,
        looks: &[Look],
        anim: &Animations,
        visible: Rect,
        out: &mut Vec<Shape>,
        late: &mut Vec<Shape>,
    ) -> bool {
        let route = scene.edge_route(i);
        if !bounds(&route.points).intersects(visible) {
            return false;
        }
        let (start, late_start) = (out.len(), late.len());
        let p = self.palette;
        let edge = &scene.content.edges[i];
        let selected = light.selected_edge == Some(i);
        let hovered = light.hovered_edge == Some(i);
        let mark = scene.marks.of_edge(i);
        let grouped = matches!(edge.kind, EdgeKind::Grouped(_));
        let width = if selected {
            self.weight(2.5)
        } else {
            self.edge_weight()
        };
        let lifts = (self.lift(looks[edge.from]), self.lift(looks[edge.to]));
        let (mut points, shifts) = self.lifted_route(route, width, lifts);

        // La pointe touche la carte, sous le feuillet d'un système si elle arrive par-dessous.
        let n = route.to.normal();
        let mut gap = 0.5;
        if route.to == Side::Bottom && scene.content.nodes[edge.to].system().is_some() {
            gap += self.stack();
        }
        let (length, half) = self.head_size();
        let Some(&end) = points.last() else {
            return false;
        };
        let tip = end + n * gap;
        shorten_end(&mut points, gap + length * 0.6);
        let path = self.bend(&points);

        let color = match (selected, mark) {
            (true, _) => p.accent,
            (_, Some(ChangeMark::Removed)) => p.removed.gamma_multiply(REMOVED_INK),
            (_, Some(mark)) => p.mark(mark),
            _ if hovered => p.ink_soft,
            _ => p.control,
        };
        if light.focused_edge == Some(i) {
            out.push(Shape::line(
                path.clone(),
                Stroke::new(width + 8.0, p.pencil),
            ));
            out.push(Shape::line(path.clone(), Stroke::new(width + 4.0, p.table)));
        }
        if selected {
            out.push(Shape::line(
                path.clone(),
                Stroke::new(width + 7.0, p.halo()),
            ));
        }
        let stroke = Stroke::new(width, color);
        let mut flowing = false;
        match mark {
            // Pointillé serré, distinct du tireté des dépendances regroupées.
            Some(ChangeMark::Removed) => self.dashes(&path, stroke, 4.0, 4.0, 0.0, out),
            Some(ChangeMark::Added) if !selected => {
                let offset = if anim.motion() {
                    flowing = true;
                    (anim.now() * FLOW_SPEED) as f32
                } else {
                    0.0
                };
                flowing &= self.dots(&path, color, width * 0.75, offset, out);
            }
            _ if grouped => self.dashes(&path, stroke, 8.0, 5.0, 0.0, out),
            _ => out.push(Shape::line(path, stroke)),
        }
        let round = if self.zoom() < SHADOW_ZOOM { 0.0 } else { 1.6 };
        out.push(head(tip, n, length, half, round, color));

        if self.detailed()
            && let Some(label) = &scene.labels[i]
        {
            // La pastille déborde d'un point en haut et en bas : la place réservée l'y autorise.
            let screen = self.rect(label.rect).expand2(vec2(0.0, 1.0));
            // Le texte suit son segment quand une carte soulevée l'a déplacé.
            let dy = (points.windows(2).zip(&shifts))
                .find(|(w, _)| distance_to_segment(screen.center(), w[0], w[1]) < 1.5)
                .map_or(0.0, |(_, dy)| *dy);
            let rect = screen.translate(vec2(0.0, dy));
            self.label(&label.text, rect, selected, hovered, late);
            let mut aside = rect.left_center();
            if let Some(mark) = mark {
                let size = pill_size(self.soft());
                let at = aside - vec2(size.x / 2.0 + 5.0, 0.0);
                self.mark_pill(at, mark, late);
                aside.x -= size.x + 5.0;
            }
            if self.edge_flagged(scene, i) {
                self.alert(
                    aside - vec2(11.0 * self.soft(), 0.0),
                    14.0 * self.soft(),
                    late,
                );
            }
        } else if self.zoom() >= MARK_ZOOM {
            let middle = scene.sign_place(i);
            if visible.contains(middle) {
                let at = self.point(middle);
                if let Some(mark) = mark {
                    self.mark_pill(at, mark, late);
                }
                if self.edge_flagged(scene, i) {
                    let aside = if mark.is_some() { 22.0 } else { 0.0 } * self.soft();
                    self.alert(at - vec2(aside, 0.0), 14.0 * self.soft(), late);
                }
            }
        }
        // Une flèche apparaît avec la moins avancée de ses deux cartes.
        let shown = looks[edge.from].appear.min(looks[edge.to].appear);
        if shown < 1.0 {
            let alpha = motion::ease_out(shown);
            out[start..].iter_mut().for_each(|s| fade(s, alpha));
            late[late_start..].iter_mut().for_each(|s| fade(s, alpha));
        }
        flowing
    }

    fn edge_flagged(&self, scene: &Scene, i: usize) -> bool {
        match &scene.content.edges[i].kind {
            EdgeKind::Direct { id, .. } => self.flagged.contains(&EntityId::Dependency(*id)),
            EdgeKind::Grouped(_) => false,
        }
    }

    /// Texte d'une flèche, dans une pastille qui interrompt son trait.
    fn label(&self, text: &str, rect: Rect, selected: bool, hovered: bool, out: &mut Vec<Shape>) {
        let p = self.palette;
        let radius = (rect.height() / 2.0).min(10.0 * self.zoom().min(1.0));
        let (fill, ring, ink) = if selected {
            (p.accent, Stroke::NONE, p.on_accent)
        } else if hovered {
            (p.sheet, Stroke::new(1.0, p.control), p.ink)
        } else {
            (p.sheet, Stroke::new(1.0, p.rule), p.ink_soft)
        };
        out.push(Shape::Rect(RectShape::new(
            rect,
            radius,
            fill,
            ring,
            StrokeKind::Inside,
        )));
        let size = LABEL_SIZE * step_zoom(zoom_step(self.zoom()));
        let font = FontId::new(size, theme::medium());
        // Un texte sur deux lignes : chacune centrée sur la flèche.
        let mut job = LayoutJob::simple(text.to_owned(), font, ink, f32::INFINITY);
        job.halign = Align::Center;
        let galley = self.painter.layout_job(job);
        // Le bord gauche calé sur le pixel, comme pour tout texte : l'ancre d'un texte centré est
        // son milieu.
        let half = vec2(galley.size().x / 2.0, 0.0);
        let corner = rect.center() - galley.size() / 2.0;
        out.push(Shape::galley(self.crisp(corner) + half, galley, ink));
    }

    /// Tireté limité à la partie visible du tracé : une flèche peut être immense.
    fn dashes(
        &self,
        path: &[Pos2],
        stroke: Stroke,
        on: f32,
        off: f32,
        offset: f32,
        out: &mut Vec<Shape>,
    ) {
        self.pattern(path, on + off, offset, |from, dir, at, length| {
            let (start, end) = (at.max(0.0), (at + on).min(length));
            if end > start {
                out.push(Shape::line_segment(
                    [from + dir * start, from + dir * end],
                    stroke,
                ));
            }
        });
    }

    /// Pointillé de points ronds. Vrai si au moins un point est visible.
    fn dots(
        &self,
        path: &[Pos2],
        color: Color32,
        radius: f32,
        offset: f32,
        out: &mut Vec<Shape>,
    ) -> bool {
        let mut any = false;
        self.pattern(path, FLOW_GAP, offset, |from, dir, at, length| {
            if (0.0..=length).contains(&at) {
                out.push(Shape::circle_filled(from + dir * at, radius, color));
                any = true;
            }
        });
        any
    }

    /// Parcourt les motifs de période `period` le long de la partie visible du tracé, décalés de
    /// `offset` vers son arrivée. `visit` reçoit le départ et la direction du segment, la position
    /// du motif sur ce segment et sa longueur.
    fn pattern(
        &self,
        path: &[Pos2],
        period: f32,
        offset: f32,
        mut visit: impl FnMut(Pos2, Vec2, f32, f32),
    ) {
        let seen = self.view.expand(8.0);
        let mut phase = (period - offset.rem_euclid(period)) % period;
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
                visit(from, dir, (skipped + k as f32) * period - phase, length);
            }
            phase = (phase + length) % period;
        }
    }

    fn type_arrows(
        &self,
        scene: &Scene,
        light: &Highlight,
        looks: &[Look],
        visible: Rect,
        lit: bool,
        out: &mut Vec<Shape>,
    ) {
        if self.zoom() < MARK_ZOOM {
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
            let start = out.len();
            let color = if lit {
                self.palette.pencil
            } else {
                self.palette.pencil_faint()
            };
            let stroke = Stroke::new(1.0, color);
            let lifts = (self.lift(looks[arrow.from]), self.lift(looks[arrow.to]));
            let (points, _) = self.lifted_route(route, 1.0, lifts);
            out.push(Shape::line(self.bend(&points), stroke));
            if let (Some(first), Some(last)) = (points.first(), points.last()) {
                let n = route.to.normal();
                let size = (7.0 * self.zoom()).clamp(3.0, 9.0);
                let wing = n.rot90() * size * 0.55;
                let tip = *last + n * 0.5;
                out.push(Shape::line(
                    vec![tip + n * size + wing, tip, tip + n * size - wing],
                    Stroke::new(self.weight(1.5), color),
                ));
                let dot = (2.2 * self.zoom()).clamp(1.2, 3.0);
                out.push(Shape::circle_filled(*first, dot, color));
            }
            let shown = looks[arrow.from].appear.min(looks[arrow.to].appear);
            if shown < 1.0 {
                let alpha = motion::ease_out(shown);
                out[start..].iter_mut().for_each(|s| fade(s, alpha));
            }
        }
    }

    // --- Cartes ---

    fn node(
        &self,
        scene: &mut Scene,
        i: usize,
        light: &Highlight,
        look: Look,
        m: &mut FontMeasure<'_>,
        out: &mut Vec<Shape>,
    ) {
        let p = self.palette;
        let id = scene.content.nodes[i].id;
        let is_system = matches!(id, NodeId::System(_));
        let mark = scene.marks.of_node(id);
        let removed = mark == Some(ChangeMark::Removed);
        let rect = self
            .rect(scene.rects[i])
            .translate(vec2(0.0, -self.lift(look)));
        let radius = self.radius();
        let lift = look.lift.max(0.0);
        let zoom = self.zoom();

        // Halo de la sélection, sous la carte : il ne déborde que dehors.
        if lift > 0.0 {
            let halo = Stroke::new(5.0 * lift, p.halo());
            out.push(Shape::Rect(RectShape::stroke(
                rect.expand(2.0),
                radius + 2.0,
                halo,
                StrokeKind::Outside,
            )));
        }
        if !removed && zoom >= SHADOW_ZOOM {
            // L'ombre de contact tient dans un pixel : de loin, le contour suffit à la remplacer.
            if zoom >= CONTACT_ZOOM {
                out.push(self.shadow(rect, radius, p.contact_shadow()));
            }
            let strength = 1.0 + 0.6 * look.hover + 1.2 * lift;
            out.push(self.shadow(rect, radius, p.soft_shadow(strength)));
        }
        let outline = p.rule.lerp_to_gamma(p.control, 0.6 * look.hover);
        let stack = if is_system { self.stack() } else { 0.0 };
        if stack > 0.0 {
            let inset = STACK_INSET * zoom;
            let under = Rect::from_min_max(
                pos2(rect.left() + inset, rect.top() + stack),
                pos2(rect.right() - inset, rect.bottom() + stack),
            );
            // Un ton sous la carte : le feuillet est derrière elle.
            let fill = p.sheet.lerp_to_gamma(p.table, 0.6);
            if removed {
                out.push(Shape::Rect(RectShape::filled(under, radius, fill)));
                let stroke = Stroke::new(1.0, p.removed.gamma_multiply(REMOVED_INK));
                let outline = rounded_outline(under.shrink(0.5), radius);
                self.dashes(&outline, stroke, 6.0, 4.0, 0.0, out);
            } else {
                let ink = Stroke::new(1.0, outline);
                out.push(Shape::Rect(RectShape::new(
                    under,
                    radius,
                    fill,
                    ink,
                    StrokeKind::Inside,
                )));
            }
        }
        let fill = match mark {
            Some(ChangeMark::Added) => p.sheet.lerp_to_gamma(p.added, 0.05),
            _ => p.sheet,
        };
        // De loin, rien ne touche le bord : fond et contour se dessinent d'un seul trait.
        let ringed = mark.is_none() && !self.detailed();
        let ring = if ringed {
            Stroke::new(1.0, outline)
        } else {
            Stroke::NONE
        };
        out.push(Shape::Rect(RectShape::new(
            rect,
            radius,
            fill,
            ring,
            StrokeKind::Inside,
        )));

        let content = out.len();
        if self.detailed() {
            self.node_detail(scene, i, rect, out);
        } else {
            let pad = 4.0 + radius * 0.3;
            let room = (rect.size() - Vec2::splat(2.0 * pad)).max(Vec2::ZERO);
            let step = zoom_step(zoom);
            let name = &scene.content.nodes[i].name;
            scene.texts[i].name(m, name, step, room, p.ink);
            if let Some(galley) = scene.texts[i].galleys.first() {
                let top = rect.center().y - galley.size().y / 2.0;
                let at = self.crisp(pos2(rect.center().x, top));
                out.push(Shape::galley(at, galley.clone(), p.ink));
            }
        }
        if removed {
            out[content..].iter_mut().for_each(|s| fade(s, REMOVED_INK));
        }

        match mark {
            Some(ChangeMark::Removed) => {
                let stroke = Stroke::new(self.weight(1.5), p.removed);
                let outline = rounded_outline(rect.shrink(stroke.width / 2.0), radius);
                self.dashes(&outline, stroke, 6.0, 4.0, 0.0, out);
            }
            Some(mark) => {
                let stroke = Stroke::new(self.weight(1.5), p.mark(mark));
                let ring = RectShape::stroke(rect, radius, stroke, StrokeKind::Inside);
                out.push(Shape::Rect(ring));
            }
            None if !ringed => {
                let ring = RectShape::stroke(rect, radius, (1.0, outline), StrokeKind::Inside);
                out.push(Shape::Rect(ring));
            }
            None => {}
        }
        if lift > 0.0 {
            let ink = Stroke::new(2.0, p.accent.gamma_multiply(lift.min(1.0)));
            let ring = RectShape::stroke(rect, radius, ink, StrokeKind::Outside);
            out.push(Shape::Rect(ring));
        }
        if light.focused == Some(i) {
            let gap = if light.selected.contains(&id) {
                9.0
            } else {
                3.0
            };
            let ink = Stroke::new(2.0, p.pencil);
            let ring = RectShape::stroke(rect.expand(gap), radius + gap, ink, StrokeKind::Outside);
            out.push(Shape::Rect(ring));
        }

        let soft = self.soft();
        if let Some(mark) = mark {
            // Pastille à cheval sur le bord supérieur, côté droit.
            let at = pos2(rect.right() - 22.0 * soft, rect.top());
            self.mark_pill(at, mark, out);
        }
        let inside = scene.marks.inside(id);
        if inside > 0 {
            // Pastille creuse sur le bord inférieur : le changement est à l'intérieur.
            let at = pos2(rect.right() - 26.0 * soft, rect.bottom());
            self.inside_pill(at, inside, out);
        }
        let content = &scene.content.nodes[i];
        let flagged = !self.flagged.is_empty()
            && (self.flagged.contains(&id.into())
                || content.members().iter().any(|m| self.flagged.contains(m)));
        if flagged {
            // À cheval sur le bord supérieur, côté gauche : le nom reste lisible.
            let at = pos2(rect.left() + 20.0 * soft, rect.top() - 1.0);
            self.alert(at, 16.0 * soft, out);
        }
    }

    /// Ombre posée sous une carte, à l'échelle du graphe.
    fn shadow(&self, rect: Rect, radius: f32, shadow: Shadow) -> Shape {
        let zoom = self.zoom();
        let offset = vec2(f32::from(shadow.offset[0]), f32::from(shadow.offset[1])) * zoom;
        let rect = rect
            .translate(offset)
            .expand(f32::from(shadow.spread) * zoom);
        let blur = f32::from(shadow.blur) * zoom;
        Shape::Rect(RectShape::filled(rect, radius, shadow.color).with_blur_width(blur))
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
            // Entête teinté, arrondi comme la carte.
            let header = Rect::from_min_max(rect.min, pos2(rect.right(), row(layout.header)));
            let r = self.radius().round().clamp(0.0, 255.0) as u8;
            let corners = CornerRadius {
                nw: r,
                ne: r,
                sw: 0,
                se: 0,
            };
            out.push(Shape::Rect(RectShape::filled(header, corners, p.sheet_alt)));
            let rule = Stroke::new(1.0, p.rule);
            out.push(Shape::hline(rect.x_range(), row(layout.header), rule));
        }
        let bands = scene.marks.bands(scene.content.nodes[i].id, layout);
        for &(top, bottom, mark) in &bands {
            let band = Rect::from_x_y_ranges(rect.x_range().shrink(1.0), row(top)..=row(bottom));
            let tint = p.sheet.lerp_to_gamma(p.mark(mark), 0.12);
            out.push(Shape::rect_filled(band, 0, tint));
            let at = pos2(rect.left() + 7.0 * zoom, rect.top() + (top + 9.0) * zoom);
            sign(at, 3.0 * zoom, mark, p.mark(mark), out);
        }
        for mark in &layout.marks {
            match *mark {
                Mark::Rule(y) => {
                    let inset = if is_system { SYSTEM_PAD * zoom } else { 0.0 };
                    let range = rect.x_range().shrink(inset);
                    out.push(Shape::hline(range, row(y), Stroke::new(1.0, p.rule)));
                }
                // La liste est close : un trait plein, arrêté par deux butées.
                Mark::Closed(y) => {
                    let range = rect.x_range().shrink(14.0 * zoom);
                    let y = row(y);
                    let stroke = Stroke::new(self.weight(1.5), p.control);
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
                        let margin = 7.0 * zoom;
                        let x = if marked {
                            rect.right() - margin
                        } else {
                            rect.left() + margin
                        };
                        let at = pos2(x, rect.top() + (top + 9.0) * zoom);
                        self.alert(at, 10.0 * zoom, out);
                    }
                }
            }
            Body::Class(_) => {}
        }
    }

    /// Emplacement du cadenas, en haut à droite d'un système affiché en `rect`, à hauteur de la
    /// première ligne du nom.
    pub fn badge(&self, rect: Rect) -> Rect {
        let zoom = self.zoom();
        let size = Vec2::splat(BADGE * zoom);
        let top = SYSTEM_TOP + (SYSTEM_NAME_LINE - BADGE) / 2.0;
        Rect::from_min_size(
            pos2(
                rect.right() - SYSTEM_PAD * zoom - size.x,
                rect.top() + top * zoom,
            ),
            size,
        )
    }

    /// Cadenas : seules les dépendances déclarées sont permises.
    fn padlock(&self, rect: Rect, out: &mut Vec<Shape>) {
        let p = self.palette;
        let u = rect.width() / 14.0;
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * u;
        let body = Rect::from_min_max(at(2.0, 6.0), at(12.0, 13.5));
        out.push(Shape::rect_filled(body, 2.0 * u, p.ink_soft));
        let shackle = vec![
            at(4.2, 6.0),
            at(4.2, 3.6),
            at(5.4, 1.4),
            at(7.0, 0.9),
            at(8.6, 1.4),
            at(9.8, 3.6),
            at(9.8, 6.0),
        ];
        out.push(Shape::line(shackle, Stroke::new(1.6 * u, p.ink_soft)));
        out.push(Shape::circle_filled(at(7.0, 9.6), 1.3 * u, p.sheet));
    }

    /// Triangle d'alerte arrondi portant un « ! » : élément signalé par un diagnostic.
    fn alert(&self, center: Pos2, size: f32, out: &mut Vec<Shape>) {
        let p = self.palette;
        let corners = |grow: f32| {
            let (h, w) = (size + grow, (size + grow) * 1.16);
            [
                center + vec2(0.0, -0.58 * h),
                center + vec2(w / 2.0, 0.42 * h),
                center + vec2(-w / 2.0, 0.42 * h),
            ]
        };
        let round = size * 0.14;
        // Liseré du fond : le signe se détache de ce qu'il chevauche.
        let outline = rounded_polygon(&corners(3.5), round + 1.0);
        out.push(Shape::convex_polygon(outline, p.sheet, Stroke::NONE));
        let body = rounded_polygon(&corners(0.0), round);
        out.push(Shape::convex_polygon(body, p.warning, Stroke::NONE));
        let at = |y: f32| center + vec2(0.0, y * size);
        let bar = Stroke::new((size * 0.13).max(1.0), p.sheet);
        out.push(Shape::line_segment([at(-0.2), at(0.1)], bar));
        out.push(Shape::circle_filled(
            at(0.26),
            (size * 0.075).max(0.7),
            p.sheet,
        ));
    }

    /// Pastille pleine portant le signe d'un changement.
    fn mark_pill(&self, center: Pos2, mark: ChangeMark, out: &mut Vec<Shape>) {
        let p = self.palette;
        let size = pill_size(self.soft());
        let rect = Rect::from_center_size(center, size);
        let rect = Rect::from_min_max(self.crisp(rect.min), self.crisp(rect.max));
        let radius = size.y / 2.0;
        out.push(Shape::Rect(RectShape::filled(
            rect.expand(1.5),
            radius + 1.5,
            p.sheet,
        )));
        out.push(Shape::Rect(RectShape::filled(rect, radius, p.mark(mark))));
        sign(rect.center(), size.y * 0.24, mark, p.sheet, out);
    }

    /// Pastille creuse « ~ n » : autant de changements plus profonds que le graphe.
    fn inside_pill(&self, center: Pos2, count: usize, out: &mut Vec<Shape>) {
        let p = self.palette;
        let soft = self.soft();
        let font = FontId::new(11.0 * soft, theme::semibold());
        let galley = self
            .painter
            .layout_no_wrap(count.to_string(), font, p.modified);
        let height = pill_size(soft).y;
        let size = vec2(height * 1.1 + galley.size().x + 6.0 * soft, height);
        let rect = Rect::from_center_size(center, size);
        let rect = Rect::from_min_max(self.crisp(rect.min), self.crisp(rect.max));
        let ring = Stroke::new(self.weight(1.5), p.modified);
        out.push(Shape::Rect(RectShape::new(
            rect,
            height / 2.0,
            p.sheet,
            ring,
            StrokeKind::Inside,
        )));
        let sign_at = pos2(rect.left() + height * 0.62, rect.center().y);
        sign(
            sign_at,
            height * 0.22,
            ChangeMark::Modified,
            p.modified,
            out,
        );
        let text_at = pos2(
            rect.right() - 5.0 * soft - galley.size().x,
            rect.center().y - galley.size().y / 2.0,
        );
        out.push(Shape::galley(self.crisp(text_at), galley, p.modified));
    }

    // --- Création de lien ---

    pub fn handle_at(&self, rect: Rect, side: Side) -> Pos2 {
        let rect = self.rect(rect);
        side.at(rect, side.middle_along(rect)) + side.normal() * HANDLE_OFFSET
    }

    fn handles(&self, scene: &Scene, light: &Highlight, looks: &[Look], out: &mut Vec<Shape>) {
        let Some(i) = light.handles else { return };
        let p = self.palette;
        let up = vec2(0.0, -self.lift(looks[i]));
        for side in Side::ALL {
            let at = self.handle_at(scene.rects[i], side) + up;
            let active = light.hovered_handle == Some(side);
            let radius = if active { 9.0 } else { 7.0 };
            let (fill, ring, ink) = if active {
                (p.accent, Stroke::NONE, p.on_accent)
            } else {
                (p.sheet, Stroke::new(1.0, p.control), p.ink_soft)
            };
            out.push(Shape::circle_filled(
                at + vec2(0.0, 1.0),
                radius + 1.0,
                p.contact_shadow().color,
            ));
            out.push(Shape::Circle(CircleShape {
                center: at,
                radius,
                fill,
                stroke: ring,
            }));
            let n = side.normal();
            out.push(head(
                at + n * radius * 0.5,
                -n,
                radius * 0.95,
                radius * 0.5,
                1.0,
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
        let color = if valid { p.accent } else { p.error };
        let stroke = Stroke::new(2.0, color);
        let n = -along.normalized();
        let mut out = Vec::new();
        if valid {
            out.push(Shape::line_segment([start, to + n * 8.0], stroke));
            out.push(head(to, n, 12.0, 6.0, 1.6, color));
        } else {
            self.dashes(&[start, to + n * 9.0], stroke, 6.0, 4.0, 0.0, &mut out);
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
        let rect = self.rect(rect);
        let radius = self.radius();
        if valid {
            let halo = Stroke::new(5.0, p.halo());
            self.painter.add(RectShape::stroke(
                rect.expand(2.0),
                radius + 2.0,
                halo,
                StrokeKind::Outside,
            ));
            let ring = Stroke::new(2.0, p.accent);
            self.painter
                .add(RectShape::stroke(rect, radius, ring, StrokeKind::Outside));
        } else {
            let ring = rect.expand(4.0);
            let outline = rounded_outline(ring, radius + 4.0);
            let mut out = Vec::new();
            let stroke = Stroke::new(2.0, p.error);
            self.dashes(&outline, stroke, 6.0, 4.0, 0.0, &mut out);
            self.painter.extend(out);
        }
    }

    pub fn marquee(&self, rect: Rect) {
        let p = self.palette;
        let stroke = Stroke::new(1.0, p.accent);
        let fill = p.accent.gamma_multiply(0.1);
        self.painter
            .add(RectShape::new(rect, 4.0, fill, stroke, StrokeKind::Inside));
    }

    /// Consigne affichée en bas du graphe pendant une action au clavier ou un lien.
    pub fn hint(&self, text: &str, problem: bool) -> Rect {
        let p = self.palette;
        let color = if problem { p.error } else { p.ink };
        let font = FontId::new(13.0, theme::medium());
        let width = (self.view.width() - 64.0).max(80.0);
        let galley = self.painter.layout(text.to_owned(), font, color, width);
        let size = galley.size() + vec2(32.0, 16.0);
        // Posée sur le bas, quel que soit son nombre de lignes.
        let middle = self.view.bottom() - 20.0 - size.y / 2.0;
        let center = pos2(self.view.center().x, middle);
        let rect = Rect::from_center_size(center, size);
        let rect = Rect::from_min_max(self.crisp(rect.min), self.crisp(rect.max));
        let radius = (size.y / 2.0).min(f32::from(RADIUS_CARD));
        let shadow = p.soft_shadow(1.6);
        let offset = vec2(0.0, f32::from(shadow.offset[1]));
        self.painter.add(
            RectShape::filled(rect.translate(offset), radius, shadow.color)
                .with_blur_width(f32::from(shadow.blur)),
        );
        let ring = if problem {
            Stroke::new(1.5, p.error)
        } else {
            Stroke::new(1.0, p.rule)
        };
        self.painter.add(RectShape::new(
            rect,
            radius,
            p.panel,
            ring,
            StrokeKind::Inside,
        ));
        let at = rect.min + vec2(16.0, 8.0);
        self.painter.galley(at, galley, color);
        rect
    }
}

/// Fait apparaître des formes : fondu et légère mise à l'échelle autour de `center`, en ressort.
fn appear(shapes: &mut [Shape], center: Pos2, progress: f32) {
    if progress >= 1.0 {
        return;
    }
    let scale = 0.92 + 0.08 * motion::spring(progress);
    let alpha = motion::ease_out(progress);
    let transform = TSTransform::new(center.to_vec2() * (1.0 - scale), scale);
    for shape in shapes {
        shape.transform(transform);
        fade(shape, alpha);
    }
}

/// Rend une forme plus transparente, texte compris.
fn fade(shape: &mut Shape, alpha: f32) {
    if let Shape::Text(text) = shape {
        // Sans recopier la mise en forme du texte.
        text.opacity_factor *= alpha;
        return;
    }
    adjust_colors(shape, move |color| *color = color.gamma_multiply(alpha));
}

fn pill_size(soft: f32) -> Vec2 {
    vec2(24.0, 16.0) * soft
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

/// Pointe pleine aux angles arrondis, de sommet `tip`, tournée vers `back`.
fn head(tip: Pos2, back: Vec2, length: f32, half: f32, round: f32, color: Color32) -> Shape {
    let wing = back.rot90() * half;
    let corners = [tip, tip + back * length + wing, tip + back * length - wing];
    let points = if round > 0.0 {
        rounded_polygon(&corners, round)
    } else {
        corners.to_vec()
    };
    Shape::convex_polygon(points, color, Stroke::NONE)
}

fn quadratic(a: Pos2, control: Pos2, b: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    (a.to_vec2() * (u * u) + control.to_vec2() * (2.0 * u * t) + b.to_vec2() * (t * t)).to_pos2()
}

/// Polygone convexe aux angles adoucis.
fn rounded_polygon(corners: &[Pos2], round: f32) -> Vec<Pos2> {
    let n = corners.len();
    let mut out = Vec::with_capacity(n * 4);
    for i in 0..n {
        let (before, at, after) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
        let cut = round
            .min(at.distance(before) / 3.0)
            .min(at.distance(after) / 3.0);
        let from = at + (before - at).normalized() * cut;
        let to = at + (after - at).normalized() * cut;
        out.extend((0..=3).map(|k| quadratic(from, at, to, k as f32 / 3.0)));
    }
    out
}

/// Contour fermé d'un rectangle aux coins arrondis, pour le tracer en tireté.
fn rounded_outline(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    let steps = ((r / 3.0).ceil() as usize).clamp(1, 6);
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -90.0_f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    let mut out = Vec::with_capacity(4 * (steps + 1) + 1);
    for (center, start) in corners {
        for k in 0..=steps {
            let angle = (start + 90.0 * k as f32 / steps as f32).to_radians();
            out.push(center + vec2(angle.cos(), angle.sin()) * r);
        }
    }
    if let Some(first) = out.first().copied() {
        out.push(first);
    }
    out
}

/// Raccourcit le dernier segment de `by`, sans le retourner.
fn shorten_end(points: &mut [Pos2], by: f32) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let (before, end) = (points[n - 2], points[n - 1]);
    let length = before.distance(end);
    let by = by.min(length - 0.5).max(0.0);
    if length > 0.0 {
        points[n - 1] = end + (before - end) / length * by;
    }
}

fn distance_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bends_are_rounded_but_keep_their_ends() {
        let a = [pos2(0.0, 0.0), pos2(100.0, 0.0), pos2(100.0, 80.0)];
        let ctx = egui::Context::default();
        let pencil = Pencil {
            painter: Painter::new(ctx, egui::LayerId::background(), Rect::EVERYTHING),
            view: Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0)),
            camera: Camera::default(),
            palette: &Palette::LIGHT,
            flagged: &HashSet::new(),
        };
        let path = pencil.bend(&a);
        assert_eq!(path.first(), a.first());
        assert_eq!(path.last(), a.last());
        assert!(path.len() > a.len());
        // Le coude ne passe plus par l'angle, mais tout près.
        assert!(!path.contains(&a[1]));
        let closest = path
            .iter()
            .map(|p| p.distance(a[1]))
            .fold(f32::MAX, f32::min);
        assert!(closest < BEND && closest > 1.0, "{closest}");
    }

    #[test]
    fn rounded_shapes_close_on_themselves() {
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(80.0, 40.0));
        let outline = rounded_outline(rect, 12.0);
        assert_eq!(outline.first(), outline.last());
        assert!(outline.iter().all(|p| rect.expand(0.01).contains(*p)));
        let triangle = [pos2(0.0, 0.0), pos2(10.0, 5.0), pos2(0.0, 10.0)];
        let soft = rounded_polygon(&triangle, 1.5);
        assert!(soft.iter().all(|p| p.x >= -0.01 && p.x <= 10.01));
    }

    #[test]
    fn appearing_shapes_grow_from_their_center_and_fade_in() {
        let rect = Rect::from_center_size(pos2(50.0, 50.0), vec2(20.0, 20.0));
        let mut shapes = [Shape::rect_filled(rect, 0, Color32::WHITE)];
        appear(&mut shapes, rect.center(), 0.0);
        let Shape::Rect(shape) = &shapes[0] else {
            panic!("rectangle")
        };
        assert!(shape.rect.width() < 20.0);
        assert_eq!(shape.rect.center(), rect.center());
        assert_eq!(shape.fill.a(), 0);
    }
}
