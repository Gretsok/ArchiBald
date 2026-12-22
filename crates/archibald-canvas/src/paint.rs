//! Dessin du graphe : trame, flèches et cartes (systèmes et classes).
//!
//! Une carte est posée sur la table par deux ombres douces ; un système se distingue d'une classe
//! sans la couleur : un feuillet dépasse sous lui (il en contient d'autres), une classe porte un
//! entête et la liste de ses membres. La sélection soulève la carte et l'entoure de l'accent.

use crate::{
    ChangeMark,
    anim::{Animations, Look},
    camera::Camera,
    content::{Body, EdgeKind, Kind, NodeContent},
    effects::Flourishes,
    geometry::Side,
    glyph::icon_shapes,
    layout::{
        ARROW_DEPTH, BADGE, BAND, Face, Mark, NOTCH_DEPTH, SYSTEM_NAME_LINE, SYSTEM_PAD,
        SYSTEM_TOP, Tone, class_icon, method_text, system_icon,
    },
    routing::Route,
    scene::{LABEL_SIZE, Scene},
    text::{self, FontMeasure, step_zoom, zoom_step},
    theme::{self, Palette, RADIUS_CARD, motion},
};
use archibald_core::{EntityId, NodeId, SystemKind};
use egui::{
    Align, Color32, CornerRadius, FontId, Galley, Painter, Shape, Stroke, StrokeKind,
    emath::{Pos2, Rect, TSTransform, Vec2, pos2, vec2},
    epaint::{CircleShape, RectShape, Shadow, shape_transform::adjust_colors},
    text::LayoutJob,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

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
/// Hauteur en plus pour une carte tenue.
const HELD_LIFT: f32 = 4.0;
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
    /// Animations décoratives permises.
    pub motion: bool,
    /// Flèches nouvelles, par rang, et la part déjà tracée.
    pub traced: HashMap<usize, f32>,
}

/// Silhouette d'une carte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// Rectangle arrondi.
    Sheet,
    /// Bord droit en pointe : un point d'entrée pousse vers la droite.
    Arrow,
    /// Bord gauche entaillé, où les flèches viennent se loger : un point de sortie reçoit.
    Notch,
}

impl Form {
    fn of(kind: Kind) -> Self {
        if kind.is_entry_point() {
            Self::Arrow
        } else if kind.is_exit_point() {
            Self::Notch
        } else {
            Self::Sheet
        }
    }
}

/// Apparence d'une carte, selon son genre.
#[derive(Clone, Copy)]
struct Card {
    form: Form,
    /// Rayon à l'écran.
    radius: f32,
    fill: Color32,
    /// Contour au repos, et vers quoi il tend au survol.
    rest: Color32,
    hovered: Color32,
    width: f32,
    /// Ombre douce, ombre de contact, feuillet glissé dessous.
    soft: bool,
    contact: bool,
    stack: bool,
    /// Contour en tirets (référence), double contour (application).
    dashed: bool,
    double: bool,
}

impl Card {
    /// Fond et contour peuvent se dessiner d'un seul trait.
    fn plain(&self) -> bool {
        !self.dashed && !self.double
    }
}

/// Le contour d'une carte à l'écran.
struct Silhouette {
    form: Form,
    radius: f32,
    /// Profondeur de la pointe ou de l'encoche.
    depth: f32,
    /// Avancée de la pointe au survol.
    advance: f32,
}

impl Silhouette {
    fn new(kind: Kind, zoom: f32, radius: f32, advance: f32) -> Self {
        let form = Form::of(kind);
        let depth = match form {
            Form::Notch => NOTCH_DEPTH,
            Form::Arrow | Form::Sheet => ARROW_DEPTH,
        };
        Self {
            form,
            radius,
            depth: depth * zoom,
            advance,
        }
    }

    /// Un rectangle arrondi se dessine sans polygone, à moindre coût.
    fn is_sheet(&self) -> bool {
        self.form == Form::Sheet
    }

    /// Polygone de la silhouette, élargi de `grow` (négatif : rétréci). Il se remplit en éventail
    /// depuis son premier point.
    fn points(&self, rect: Rect, grow: f32) -> Vec<Pos2> {
        match self.form {
            Form::Notch => self.notch(rect, grow),
            Form::Arrow | Form::Sheet => self.arrow(rect, grow),
        }
    }

    /// Forme à encoche. Elle n'est pas convexe, or egui remplit un polygone en éventail depuis son
    /// premier point : celui-ci est au milieu du bord droit, d'où l'on voit tout le contour. Les
    /// triangles couvrent alors la forme exactement. Le sens horaire compte : egui retournerait
    /// la liste, et changerait de premier point.
    fn notch(&self, rect: Rect, grow: f32) -> Vec<Pos2> {
        let r = rect.expand(grow);
        let round = (self.radius + grow).max(0.0);
        let joint = 3.0 * (self.depth / NOTCH_DEPTH).min(1.0);
        let corners = [
            r.right_center(),
            r.right_bottom(),
            r.left_bottom(),
            pos2(r.left() + self.depth, r.center().y),
            r.left_top(),
            r.right_top(),
        ];
        rounded_corners(&corners, &[0.0, round, joint, joint, joint, round])
    }

    /// Flèche, convexe.
    fn arrow(&self, rect: Rect, grow: f32) -> Vec<Pos2> {
        let r = rect.expand(grow);
        let tip_x = r.right() - self.depth * 0.05 + self.advance;
        let shoulder = r.right() - self.depth;
        let corners = [
            r.left_top(),
            pos2(shoulder, r.top()),
            pos2(tip_x, r.center().y),
            pos2(shoulder, r.bottom()),
            r.left_bottom(),
        ];
        let round = (self.radius + grow).max(0.0);
        let joint = 3.0 * (self.depth / ARROW_DEPTH).min(1.0);
        rounded_corners(&corners, &[round, joint, joint, joint, round])
    }

    /// Contour fermé, pour le tracer en tirets.
    fn outline(&self, rect: Rect, grow: f32) -> Vec<Pos2> {
        if self.is_sheet() {
            return rounded_outline(rect.expand(grow), (self.radius + grow).max(0.0));
        }
        let mut points = self.points(rect, grow);
        points.extend(points.first().copied());
        points
    }
}

pub struct Pencil<'a> {
    pub painter: Painter,
    pub view: Rect,
    pub camera: Camera,
    pub palette: &'a Palette,
    pub flagged: &'a HashSet<EntityId>,
}

impl Pencil<'_> {
    pub(crate) fn zoom(&self) -> f32 {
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

    pub(crate) fn point(&self, p: Pos2) -> Pos2 {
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
        let held = look.pose.held;
        let height = LIFT * look.lift.max(0.0) + HELD_LIFT * held;
        let lift = height * self.zoom().clamp(0.5, 1.0);
        if look.lift == 1.0 && (held == 0.0 || held == 1.0) {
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
        play: &mut Flourishes,
        m: &mut FontMeasure<'_>,
    ) -> bool {
        let visible = self.camera.visible(self.view).expand(12.0 / self.zoom());
        let looks: Vec<Look> = (scene.content.nodes.iter().enumerate())
            .map(|(i, n)| Look {
                pose: play.pose(n.id),
                ..anim.look(
                    n.id,
                    light.selected.contains(&n.id),
                    light.hovered == Some(i),
                )
            })
            .collect();
        let mut out = Vec::new();
        // Sous les flèches et les cartes : un effet ne cache jamais rien.
        self.flourishes(play, &mut out);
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
            .filter(|i| {
                let rect = scene.rects[*i].translate(looks[*i].pose.offset);
                rect.expand(16.0).intersects(visible)
            })
            .collect();
        self.ghosts(play, m, &mut out);
        for i in order {
            let start = out.len();
            self.node(scene, i, light, looks[i], m, &mut out);
            if light.faded.contains(&scene.content.nodes[i].id) {
                out[start..].iter_mut().for_each(|s| fade(s, FADED_INK));
            }
            let center = self.rect(scene.rects[i]).center();
            let scale = looks[i].pose.scale;
            // Une carte qui jaillit prend corps deux fois plus vite.
            let hurry = if scale == 1.0 { 1.0 } else { 2.0 };
            appear(&mut out[start..], center, looks[i].appear * hurry);
            if scale != 1.0 {
                let center = center + self.drift(looks[i]);
                resize(&mut out[start..], center, scale);
            }
        }
        self.type_arrows(scene, light, &looks, visible, true, &mut out);
        self.handles(scene, light, &looks, &mut out);
        self.painter.extend(out);
        flowing
    }

    /// Écart d'une carte à sa place, à l'écran, sans son soulèvement.
    fn drift(&self, look: Look) -> Vec2 {
        look.pose.offset * self.zoom()
    }

    /// Contour d'une carte de ce genre, élargi de `grow`.
    pub(crate) fn contour(&self, rect: Rect, kind: Kind, grow: f32, stroke: Stroke) -> Shape {
        let radius = self.card(kind).radius;
        let shape = Silhouette::new(kind, self.zoom(), radius, 0.0);
        if shape.is_sheet() {
            Shape::Rect(RectShape::stroke(
                rect.expand(grow),
                radius + grow,
                stroke,
                StrokeKind::Middle,
            ))
        } else {
            Shape::closed_line(shape.points(rect, grow), stroke)
        }
    }

    // --- Flèches ---

    /// De combien le bout `at` d'une flèche suit sa carte, déplacée ou agrandie à l'écran.
    fn pull(&self, rect: Rect, look: Look, at: Option<&Pos2>) -> Vec2 {
        let pose = look.pose;
        match at {
            Some(at) if pose.offset != Vec2::ZERO || pose.scale != 1.0 => {
                (pose.offset + (*at - rect.center()) * (pose.scale - 1.0)) * self.zoom()
            }
            _ => Vec2::ZERO,
        }
    }

    /// Fait suivre leurs cartes aux deux bouts d'un tracé. Vide si rien ne bouge ; sinon le
    /// déplacement de chaque point.
    fn follow(
        &self,
        scene: &Scene,
        looks: &[Look],
        (from, to): (usize, usize),
        route: &Route,
        points: &mut [Pos2],
    ) -> Vec<Vec2> {
        let start = self.pull(scene.rects[from], looks[from], route.points.first());
        let end = self.pull(scene.rects[to], looks[to], route.points.last());
        if start == Vec2::ZERO && end == Vec2::ZERO {
            return Vec::new();
        }
        let shifts = spread(points, start, end);
        for (point, shift) in points.iter_mut().zip(&shifts) {
            *point += *shift;
        }
        shifts
    }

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
    /// `notches` : de combien chaque bout s'avance dans une encoche, en unités du graphe.
    fn lifted_route(
        &self,
        route: &Route,
        width: f32,
        lifts: (f32, f32),
        notches: (f32, f32),
    ) -> (Vec<Pos2>, Vec<f32>) {
        let mut points: Vec<Pos2> = (route.points.iter())
            .map(|p| self.crisp_line(self.point(*p), width))
            .collect();
        let before: Vec<f32> = points.iter().map(|p| p.y).collect();
        let n = points.len();
        // Une encoche n'est qu'à gauche : le bout, horizontal, s'y prolonge vers la droite.
        if let [first, .., last] = &mut points[..] {
            first.x += notches.0 * self.zoom();
            last.x += notches.1 * self.zoom();
        }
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
        let (mut points, shifts) = self.lifted_route(route, width, lifts, scene.edge_notches(i));
        let ends = (edge.from, edge.to);
        let pulled = self.follow(scene, looks, ends, route, &mut points);

        // La pointe touche la carte, sous le feuillet d'un système si elle arrive par-dessous.
        let n = route.to.normal();
        let mut gap = 0.5;
        if route.to == Side::Bottom && self.card(scene.content.nodes[edge.to].kind()).stack {
            gap += self.stack();
        }
        let (length, half) = self.head_size();
        let Some(&end) = points.last() else {
            return false;
        };
        let mut tip = end + n * gap;
        shorten_end(&mut points, gap + length * 0.6);
        let mut path = self.bend(&points);
        // Une flèche nouvelle se trace, sa pointe en tête.
        let mut back = n;
        let traced = light.traced.get(&i).copied();
        if let Some(part) = traced {
            let Some(dir) = cut_path(&mut path, part) else {
                return false;
            };
            back = -dir;
            tip = path.last().copied().unwrap_or(tip) + dir * length * 0.6;
        }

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
        out.push(head(tip, back, length, half, round, color));

        if self.detailed()
            && let Some(label) = &scene.labels[i]
        {
            // La pastille déborde d'un point en haut et en bas : la place réservée l'y autorise.
            let screen = self.rect(label.rect).expand2(vec2(0.0, 1.0));
            // Le texte suit son segment quand une carte soulevée l'a déplacé.
            let base = |k: usize| points[k] - pulled.get(k).copied().unwrap_or_default();
            let on = |k: &usize| distance_to_segment(screen.center(), base(*k), base(k + 1)) < 1.5;
            let segment = (0..points.len() - 1).find(on);
            let dy = segment.map_or(0.0, |k| shifts[k]);
            let pull = match (&pulled[..], segment) {
                ([], _) => Vec2::ZERO,
                (pulled, Some(k)) => (pulled[k] + pulled[k + 1]) / 2.0,
                // Segment introuvable : le texte suit le milieu de la flèche.
                (pulled, None) => pulled[pulled.len() / 2],
            };
            let rect = screen.translate(vec2(0.0, dy) + pull);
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
        if let Some(part) = traced {
            late[late_start..].iter_mut().for_each(|s| fade(s, part));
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
            let (mut points, _) = self.lifted_route(route, 1.0, lifts, scene.type_notches(i));
            self.follow(scene, looks, (arrow.from, arrow.to), route, &mut points);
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

    pub(crate) fn node(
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
        let kind = scene.content.nodes[i].kind();
        let card = self.card(kind);
        let mark = scene.marks.of_node(id);
        let removed = mark == Some(ChangeMark::Removed);
        let rect = self
            .rect(scene.rects[i])
            .translate(self.drift(look) - vec2(0.0, self.lift(look)));
        let radius = card.radius;
        let lift = look.lift.max(0.0);
        let zoom = self.zoom();
        // La pointe d'un point d'entrée s'avance au survol ; rien ne bouge sans animations. Une
        // encoche reste en place : les flèches y sont logées.
        let advance = if card.form == Form::Arrow && light.motion {
            3.0 * zoom.min(1.0) * look.hover
        } else {
            0.0
        };
        let shape = Silhouette::new(kind, zoom, radius, advance);

        // Halo de la sélection, sous la carte : il ne déborde que dehors.
        if lift > 0.0 {
            let halo = Stroke::new(5.0 * lift, p.halo());
            if !shape.is_sheet() {
                let points = shape.points(rect, 2.0 + 2.5 * lift);
                out.push(Shape::closed_line(points, halo));
            } else {
                out.push(Shape::Rect(RectShape::stroke(
                    rect.expand(2.0),
                    radius + 2.0,
                    halo,
                    StrokeKind::Outside,
                )));
            }
        }
        if !removed && zoom >= SHADOW_ZOOM {
            // Sous une flèche, l'ombre d'un rectangle qui s'arrête avant la pointe ; sous une
            // encoche, d'un rectangle qui commence dedans.
            let under = match shape.form {
                Form::Arrow => rect.with_max_x(rect.right() - shape.depth * 0.7),
                Form::Notch => rect.with_min_x(rect.left() + shape.depth * 0.7),
                Form::Sheet => rect,
            };
            // L'ombre de contact tient dans un pixel : de loin, le contour suffit à la remplacer.
            if zoom >= CONTACT_ZOOM && card.contact {
                out.push(self.shadow(under, radius, p.contact_shadow()));
            }
            if card.soft {
                let strength = 1.0 + 0.6 * look.hover + 1.2 * lift + 0.8 * look.pose.held;
                out.push(self.shadow(under, radius, p.soft_shadow(strength)));
            }
        }
        let outline = card.rest.lerp_to_gamma(card.hovered, 0.6 * look.hover);
        let stack = if card.stack { self.stack() } else { 0.0 };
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
            Some(ChangeMark::Added) => card.fill.lerp_to_gamma(p.added, 0.05),
            _ => card.fill,
        };
        // De loin, rien ne touche le bord : fond et contour se dessinent d'un seul trait.
        let ringed = mark.is_none() && !self.detailed() && card.plain();
        let ring = if ringed {
            Stroke::new(self.weight(card.width), outline)
        } else {
            Stroke::NONE
        };
        if !shape.is_sheet() {
            let inset = if ringed { ring.width / 2.0 } else { 0.0 };
            out.push(Shape::convex_polygon(
                shape.points(rect, -inset),
                fill,
                ring,
            ));
        } else {
            out.push(Shape::Rect(RectShape::new(
                rect,
                radius,
                fill,
                ring,
                StrokeKind::Inside,
            )));
        }
        if kind == Kind::System(SystemKind::External) && zoom >= SHADOW_ZOOM {
            self.band(rect, radius, out);
        }

        let content = out.len();
        if self.detailed() {
            self.node_detail(scene, i, rect, out);
        } else {
            self.far_node(scene, i, rect, m, out);
        }
        if removed {
            out[content..].iter_mut().for_each(|s| fade(s, REMOVED_INK));
        }

        match mark {
            Some(ChangeMark::Removed) => {
                let stroke = Stroke::new(self.weight(1.5), p.removed);
                let outline = shape.outline(rect, -stroke.width / 2.0);
                self.dashes(&outline, stroke, 6.0, 4.0, 0.0, out);
            }
            Some(mark) => {
                let stroke = Stroke::new(self.weight(1.5), p.mark(mark));
                if !shape.is_sheet() {
                    let points = shape.points(rect, -stroke.width / 2.0);
                    out.push(Shape::closed_line(points, stroke));
                } else {
                    let ring = RectShape::stroke(rect, radius, stroke, StrokeKind::Inside);
                    out.push(Shape::Rect(ring));
                }
            }
            None if !ringed => self.outline(rect, &card, &shape, outline, out),
            None => {}
        }
        if lift > 0.0 {
            let ink = Stroke::new(2.0, p.accent.gamma_multiply(lift.min(1.0)));
            if !shape.is_sheet() {
                out.push(Shape::closed_line(shape.points(rect, 1.0), ink));
            } else {
                let ring = RectShape::stroke(rect, radius, ink, StrokeKind::Outside);
                out.push(Shape::Rect(ring));
            }
        }
        if light.focused == Some(i) {
            let gap = if light.selected.contains(&id) {
                9.0
            } else {
                3.0
            };
            let ink = Stroke::new(2.0, p.pencil);
            if !shape.is_sheet() {
                out.push(Shape::closed_line(shape.points(rect, gap + 1.0), ink));
            } else {
                let ring =
                    RectShape::stroke(rect.expand(gap), radius + gap, ink, StrokeKind::Outside);
                out.push(Shape::Rect(ring));
            }
        }
        if !shape.is_sheet() && light.motion && look.pulse < 1.0 && self.detailed() {
            self.pulse(scene, i, rect, look.pulse, out);
        }

        let soft = self.soft();
        if let Some(mark) = mark {
            // Pastille à cheval sur le bord supérieur, côté droit (avant la pointe d'une flèche).
            let shift = match shape.form {
                Form::Arrow => shape.depth,
                Form::Notch | Form::Sheet => 0.0,
            };
            let at = pos2(rect.right() - 22.0 * soft - shift, rect.top());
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

    /// Apparence d'une carte selon son genre. Le système classique est la référence ; tout ce
    /// qui s'en écarte le désigne comme « autre chose », jamais par la couleur seule.
    fn card(&self, kind: Kind) -> Card {
        let p = self.palette;
        let mut card = Card {
            form: Form::of(kind),
            radius: self.radius(),
            fill: p.sheet,
            rest: p.rule,
            hovered: p.control,
            width: 1.0,
            soft: true,
            contact: true,
            stack: false,
            dashed: false,
            double: false,
        };
        let marked = Card {
            rest: p.control,
            hovered: p.ink_soft,
            ..card
        };
        match kind {
            Kind::Class(_) => {}
            Kind::System(SystemKind::Standard) => card.stack = true,
            Kind::System(SystemKind::Application) => {
                card = Card {
                    stack: true,
                    double: true,
                    ..marked
                };
            }
            Kind::System(SystemKind::External) => {
                card = Card {
                    fill: p.sheet_alt,
                    soft: false,
                    ..marked
                };
            }
            Kind::System(SystemKind::Action) => {
                let radius = f32::from(theme::RADIUS_CONTROL) * self.zoom();
                card = Card {
                    radius: if radius < 2.5 { 0.0 } else { radius },
                    ..marked
                };
            }
            Kind::System(SystemKind::Task | SystemKind::HttpEndpoint) => {
                card = Card {
                    rest: p.entry,
                    hovered: p.entry,
                    width: 1.5,
                    ..card
                };
            }
            Kind::System(
                SystemKind::HttpCall
                | SystemKind::File
                | SystemKind::Message
                | SystemKind::Notification,
            ) => {
                card = Card {
                    rest: p.exit,
                    hovered: p.exit,
                    width: 1.5,
                    ..card
                };
            }
            Kind::System(SystemKind::Reference) => {
                card = Card {
                    fill: p.reference_fill(),
                    width: 1.5,
                    soft: false,
                    contact: false,
                    dashed: true,
                    ..marked
                };
            }
        }
        card
    }

    /// Contour d'une carte au repos ou survolée.
    fn outline(
        &self,
        rect: Rect,
        card: &Card,
        shape: &Silhouette,
        color: Color32,
        out: &mut Vec<Shape>,
    ) {
        let stroke = Stroke::new(self.weight(card.width), color);
        let radius = card.radius;
        if card.dashed {
            // Tirets d'au moins un pixel : on lit encore « ce n'est pas ici » de loin.
            let scale = self.zoom().clamp(0.5, 1.0);
            let outline = shape.outline(rect, -stroke.width / 2.0);
            self.dashes(&outline, stroke, 6.0 * scale, 4.0 * scale, 0.0, out);
        } else if !shape.is_sheet() {
            out.push(Shape::closed_line(
                shape.points(rect, -stroke.width / 2.0),
                stroke,
            ));
        } else {
            let ring = RectShape::stroke(rect, radius, stroke, StrokeKind::Inside);
            out.push(Shape::Rect(ring));
        }
        if card.double {
            let gap = 3.0 * self.zoom();
            if gap >= 1.5 {
                let inner = Stroke::new(1.0, self.palette.rule);
                let ring = RectShape::stroke(
                    rect.shrink(gap),
                    (radius - gap).max(0.0),
                    inner,
                    StrokeKind::Inside,
                );
                out.push(Shape::Rect(ring));
            }
        }
    }

    /// Bande en tête d'un système externe : hachurée de près, pleine de loin.
    fn band(&self, rect: Rect, radius: f32, out: &mut Vec<Shape>) {
        let p = self.palette;
        let zoom = self.zoom();
        let r = radius.round().clamp(0.0, 255.0) as u8;
        let corners = CornerRadius {
            nw: r,
            ne: r,
            sw: 0,
            se: 0,
        };
        if !self.detailed() {
            let height = (6.0 * zoom.max(0.5)).max(3.0);
            let band = Rect::from_min_size(rect.min, vec2(rect.width(), height));
            out.push(Shape::Rect(RectShape::filled(band, corners, p.hatch())));
            return;
        }
        let height = BAND * zoom;
        let band = Rect::from_min_size(rect.min, vec2(rect.width(), height));
        let stroke = Stroke::new(1.5 * zoom.min(1.0), p.hatch());
        let step = 7.0 * zoom;
        // Traits à 135° découpés à la bande, coins arrondis compris.
        // La carte, prolongée sous la bande : seuls ses coins du haut découpent les traits.
        // Rentrée d'un demi-trait : l'épaisseur du trait ne dépasse pas non plus du bord.
        let card = Rect::from_min_max(band.min, band.max + vec2(0.0, radius));
        let half = stroke.width / 2.0 + 0.5;
        let inside = |q: Pos2| inside_rounded(q, card.shrink(half), (radius - half).max(0.0));
        let mut x = band.left() - height;
        while x < band.right() {
            let (from, to) = (pos2(x, band.bottom()), pos2(x + height, band.top()));
            const PIECES: usize = 16;
            for k in 0..PIECES {
                let a = from.lerp(to, k as f32 / PIECES as f32);
                let b = from.lerp(to, (k + 1) as f32 / PIECES as f32);
                let a = pos2(a.x.max(band.left()), a.y);
                let b = pos2(b.x.min(band.right()), b.y);
                if a.x < b.x && inside(a) && inside(b) {
                    out.push(Shape::line_segment([a, b], stroke));
                }
            }
            x += step;
        }
        let rule = Stroke::new(1.0, p.rule);
        let y = self.crisp_line(pos2(0.0, band.bottom()), 1.0).y;
        out.push(Shape::hline(rect.x_range(), y, rule));
    }

    /// Anneau qui part de la pastille d'un point d'entrée ou de sortie quand on le survole, une fois.
    fn pulse(&self, scene: &Scene, i: usize, rect: Rect, progress: f32, out: &mut Vec<Shape>) {
        let Some(pill) = scene.layouts[i].pill else {
            return;
        };
        let zoom = self.zoom();
        let t = motion::ease_out(progress);
        let center = rect.min + pill.center.to_vec2() * zoom;
        let radius = (pill.radius + 8.0 * t) * zoom;
        let color = self.tone(pill.tone).gamma_multiply(0.5 * (1.0 - t));
        out.push(Shape::circle_stroke(
            center,
            radius,
            Stroke::new(1.5, color),
        ));
    }

    /// De loin : silhouette, contour et icône ; le nom seul, centré.
    fn far_node(
        &self,
        scene: &mut Scene,
        i: usize,
        rect: Rect,
        m: &mut FontMeasure<'_>,
        out: &mut Vec<Shape>,
    ) {
        let p = self.palette;
        let zoom = self.zoom();
        let node = &scene.content.nodes[i];
        let kind = node.kind();
        // Encore plus loin, formes et contours seulement.
        let icon = (zoom >= SHADOW_ZOOM)
            .then(|| match kind {
                Kind::System(k) => system_icon(k),
                Kind::Class(k) => class_icon(k),
            })
            .flatten();
        let form = Form::of(kind);
        let pill = form != Form::Sheet;
        let mark = match (icon, pill) {
            (Some(_), true) => 20.0,
            (Some(_), false) => 14.0,
            (None, _) => 0.0,
        };
        let radius = if kind == Kind::System(SystemKind::Action) {
            f32::from(theme::RADIUS_CONTROL) * zoom
        } else {
            self.radius()
        };
        let pad = 4.0 + radius * 0.3;
        let mut room = (rect.size() - Vec2::splat(2.0 * pad)).max(Vec2::ZERO);
        let mut center_x = rect.center().x;
        match form {
            Form::Arrow => {
                room.x -= ARROW_DEPTH * zoom;
                center_x -= ARROW_DEPTH * zoom / 2.0;
            }
            Form::Notch => {
                room.x -= NOTCH_DEPTH * zoom;
                center_x += NOTCH_DEPTH * zoom / 2.0;
            }
            Form::Sheet => {}
        }
        // L'icône prend sa place d'un seul côté : le nom garde le reste, sur deux lignes s'il le
        // faut, comme celui d'un système.
        if mark > 0.0 {
            let side = mark + 4.0;
            room.x = (room.x - side).max(0.0);
            center_x += side / 2.0;
        }
        let step = zoom_step(zoom);
        if !scene.texts[i].named_at(step) {
            let (text, face) = far_text(node, room, step, m);
            scene.texts[i].name(m, &text, face, step, room, p.ink);
        }
        let Some(galley) = scene.texts[i].galleys.first() else {
            return;
        };
        let top = rect.center().y - galley.size().y / 2.0;
        let at = self.crisp(pos2(center_x, top));
        out.push(Shape::galley(at, galley.clone(), p.ink));
        let Some(icon) = icon else { return };
        let x = center_x - galley.size().x / 2.0 - 4.0 - mark / 2.0;
        let square = Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(mark));
        if pill {
            let (fill, ink) = match form {
                Form::Notch => (p.exit, p.on_exit),
                Form::Arrow | Form::Sheet => (p.entry, p.on_entry),
            };
            out.push(Shape::circle_filled(square.center(), mark / 2.0, fill));
            let glyph = Rect::from_center_size(square.center(), Vec2::splat(mark * 0.6));
            out.extend(icon_shapes(icon, glyph, ink, 1.25));
        } else {
            let color = match kind {
                Kind::System(SystemKind::Reference) => p.ink_soft,
                _ => p.ink,
            };
            out.extend(icon_shapes(icon, square, color, 1.0));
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
        let kind = scene.content.nodes[i].kind();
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
                Mark::Dashed(y) => {
                    let range = rect.x_range().shrink(16.0 * zoom);
                    let y = row(y);
                    let line = [pos2(range.min, y), pos2(range.max, y)];
                    let (on, off) = (6.0 * zoom.min(1.0), 4.0 * zoom.min(1.0));
                    self.dashes(&line, Stroke::new(1.0, p.rule), on, off, 0.0, out);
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
        self.decorations(&scene.layouts[i], rect, out);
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
                    let band = kind == Kind::System(SystemKind::External);
                    self.padlock(self.badge(rect, band), out);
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

    /// Icônes, pastille et puce posées par la mise en page.
    fn decorations(&self, layout: &crate::layout::NodeLayout, rect: Rect, out: &mut Vec<Shape>) {
        let p = self.palette;
        let zoom = self.zoom();
        let place =
            |r: Rect| Rect::from_min_size(rect.min + r.min.to_vec2() * zoom, r.size() * zoom);
        if let Some(chip) = layout.chip {
            let stroke = Stroke::new(self.weight(1.5), p.ink);
            let chip = RectShape::stroke(place(chip), 6.0 * zoom, stroke, StrokeKind::Inside);
            out.push(Shape::Rect(chip));
        }
        if let Some(pill) = layout.pill {
            let center = rect.min + pill.center.to_vec2() * zoom;
            out.push(Shape::circle_filled(
                center,
                pill.radius * zoom,
                self.tone(pill.tone),
            ));
            let glyph = Rect::from_center_size(center, Vec2::splat(14.0 * zoom));
            let ink = match pill.tone {
                Tone::Exit => p.on_exit,
                _ => p.on_entry,
            };
            out.extend(icon_shapes(pill.icon, glyph, ink, 1.25));
        }
        for glyph in &layout.glyphs {
            let color = self.tone(glyph.tone);
            out.extend(icon_shapes(glyph.icon, place(glyph.rect), color, 1.0));
        }
    }

    fn tone(&self, tone: Tone) -> Color32 {
        tone_color(self.palette, tone)
    }

    /// Emplacement du cadenas, en haut à droite d'un système affiché en `rect`, à hauteur de la
    /// première ligne du nom ; plus bas sous la bande d'un système externe.
    pub fn badge(&self, rect: Rect, band: bool) -> Rect {
        let zoom = self.zoom();
        let size = Vec2::splat(BADGE * zoom);
        let band = if band { BAND } else { 0.0 };
        let top = SYSTEM_TOP + band + (SYSTEM_NAME_LINE - BADGE) / 2.0;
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

    /// Milieu d'un côté d'une carte, à l'écran : là où part un lien. À gauche d'un point de
    /// sortie, c'est le fond de l'encoche.
    fn anchor_at(&self, rect: Rect, side: Side, kind: Kind) -> Pos2 {
        let rect = self.rect(rect);
        let notch = match (side, Form::of(kind)) {
            (Side::Left, Form::Notch) => NOTCH_DEPTH * self.zoom(),
            _ => 0.0,
        };
        side.at(rect, side.middle_along(rect)) + vec2(notch, 0.0)
    }

    pub fn handle_at(&self, rect: Rect, side: Side, kind: Kind) -> Pos2 {
        self.anchor_at(rect, side, kind) + side.normal() * HANDLE_OFFSET
    }

    fn handles(&self, scene: &Scene, light: &Highlight, looks: &[Look], out: &mut Vec<Shape>) {
        let Some(i) = light.handles else { return };
        let p = self.palette;
        let up = vec2(0.0, -self.lift(looks[i]));
        let kind = scene.content.nodes[i].kind();
        let rect = scene.rects[i];
        for side in Side::ALL {
            let edge = side.at(rect, side.middle_along(rect));
            let at = self.handle_at(rect, side, kind) + up + self.pull(rect, looks[i], Some(&edge));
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
    pub fn rubber_band(&self, from: Rect, kind: Kind, to: Pos2, valid: bool) {
        let p = self.palette;
        let start = Side::ALL
            .into_iter()
            .map(|side| self.anchor_at(from, side, kind))
            .min_by(|a, b| a.distance(to).total_cmp(&b.distance(to)))
            .unwrap_or(self.rect(from).center());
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
    pub fn target(&self, rect: Rect, kind: Kind, valid: bool) {
        let p = self.palette;
        let rect = self.rect(rect);
        let radius = self.radius();
        let shape = Silhouette::new(kind, self.zoom(), radius, 0.0);
        if valid && !shape.is_sheet() {
            for (grow, width, color) in [(4.5, 5.0, p.halo()), (1.0, 2.0, p.accent)] {
                let points = shape.points(rect, grow);
                let line = Shape::closed_line(points, Stroke::new(width, color));
                self.painter.add(line);
            }
        } else if valid {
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
            let outline = shape.outline(rect, 4.0);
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

/// En deçà de cet écart, un texte garde sa taille : étiré de si peu, il ne ferait que baver.
const TEXT_SLACK: f32 = 0.06;

/// Agrandit ou rétrécit des formes autour de `center`.
pub(crate) fn resize(shapes: &mut [Shape], center: Pos2, scale: f32) {
    let transform = TSTransform::new(center.to_vec2() * (1.0 - scale), scale);
    for shape in shapes {
        match shape {
            // Le texte reste net ; il garde son ancrage, pour que les lignes restent alignées.
            Shape::Text(text) if (scale - 1.0).abs() <= TEXT_SLACK => {
                let half = vec2(0.0, text.galley.rect.center().y);
                text.pos = transform * (text.pos + half) - half;
            }
            shape => shape.transform(transform),
        }
    }
}

/// Déplacement de chaque point d'un tracé dont les bouts se déplacent de `start` et `end`. Les
/// points d'un même segment droit partagent le leur, pour que ses angles restent droits.
fn spread(points: &[Pos2], start: Vec2, end: Vec2) -> Vec<Vec2> {
    let mut shifts = vec![Vec2::ZERO; points.len()];
    for axis in [0, 1] {
        // Rang du groupe de points alignés auquel chacun appartient.
        let mut group = 0;
        let mut ranks = Vec::with_capacity(points.len());
        for (k, point) in points.iter().enumerate() {
            if k > 0 && (point[axis] - points[k - 1][axis]).abs() > 0.01 {
                group += 1;
            }
            ranks.push(group);
        }
        for (k, shift) in shifts.iter_mut().enumerate() {
            let part = if group > 0 {
                ranks[k] as f32 / group as f32
            } else {
                k as f32 / (points.len() - 1).max(1) as f32
            };
            shift[axis] = start[axis] + (end[axis] - start[axis]) * part;
        }
    }
    shifts
}

/// Ne garde que le début d'un tracé, jusqu'à la part `part` de sa longueur. Renvoie la direction
/// de son bout ; rien s'il est trop court pour se voir.
fn cut_path(path: &mut Vec<Pos2>, part: f32) -> Option<Vec2> {
    let total: f32 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = total * part.clamp(0.0, 1.0);
    if left < 1.0 {
        return None;
    }
    let mut dir = Vec2::ZERO;
    for k in 1..path.len() {
        let along = path[k] - path[k - 1];
        let length = along.length();
        if length > 0.0 {
            dir = along / length;
        }
        if length >= left {
            path[k] = path[k - 1] + dir * left;
            path.truncate(k + 1);
            break;
        }
        left -= length;
    }
    Some(dir)
}

/// Rend une forme plus transparente, texte compris.
pub(crate) fn fade(shape: &mut Shape, alpha: f32) {
    if let Shape::Text(text) = shape {
        // Sans recopier la mise en forme du texte.
        text.opacity_factor *= alpha;
        return;
    }
    adjust_colors(shape, move |color| *color = color.gamma_multiply(alpha));
}

/// Couleur d'un texte ou d'une icône posés par la mise en page.
pub fn tone_color(p: &Palette, tone: Tone) -> Color32 {
    match tone {
        Tone::Ink => p.ink,
        Tone::Soft => p.ink_soft,
        Tone::Pencil => p.pencil,
        Tone::Entry => p.entry,
        Tone::Exit => p.exit,
    }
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

/// Polygone dont chaque coin, saillant ou rentrant, a son propre arrondi.
fn rounded_corners(corners: &[Pos2], rounds: &[f32]) -> Vec<Pos2> {
    let n = corners.len();
    let mut out = Vec::with_capacity(n * 6);
    for i in 0..n {
        let (before, at, after) = (corners[(i + n - 1) % n], corners[i], corners[(i + 1) % n]);
        let cut = rounds[i]
            .min(at.distance(before) / 2.0)
            .min(at.distance(after) / 2.0);
        if cut < 0.5 {
            out.push(at);
            continue;
        }
        let from = at + (before - at).normalized() * cut;
        let to = at + (after - at).normalized() * cut;
        let steps = ((cut / 2.0).ceil() as usize).clamp(2, 8);
        out.extend((0..=steps).map(|k| quadratic(from, at, to, k as f32 / steps as f32)));
    }
    out
}

/// `q` est-il dans le rectangle aux coins arrondis de rayon `radius` ?
fn inside_rounded(q: Pos2, rect: Rect, radius: f32) -> bool {
    if !rect.expand(0.01).contains(q) {
        return false;
    }
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let cx = q.x.clamp(rect.left() + r, rect.right() - r);
    let cy = q.y.clamp(rect.top() + r, rect.bottom() - r);
    q.distance(pos2(cx, cy)) <= r + 0.01
}

/// Ce qu'un nœud montre de loin. Un endpoint se reconnaît à sa méthode et à sa route ; si elles
/// ne tiennent pas en entier, son nom, plus lisible qu'une route abrégée.
fn far_text(node: &NodeContent, room: Vec2, step: i32, m: &mut FontMeasure<'_>) -> (String, Face) {
    match node.system() {
        Some(body) if body.kind == SystemKind::HttpEndpoint => {
            let route = if body.route.is_empty() {
                "/"
            } else {
                &body.route
            };
            let text = match method_text(body.method) {
                Some(method) => format!("{method} {route}"),
                None => route.to_owned(),
            };
            let named = !node.name.trim().is_empty();
            if named && !text::fits_whole(m, &text, Face::Mono, step, room) {
                (node.name.clone(), Face::Title)
            } else {
                (text, Face::Mono)
            }
        }
        Some(body) if body.kind == SystemKind::Reference => {
            let aim = body.reference.as_ref().map(|a| a.name.clone());
            (aim.unwrap_or_default(), Face::Title)
        }
        _ => (node.name.clone(), Face::Title),
    }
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
    fn an_entry_point_is_an_arrow_whose_tip_reaches_the_right_edge() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(240.0, 100.0));
        let kind = Kind::System(SystemKind::Task);
        let shape = Silhouette::new(kind, 1.0, 14.0, 0.0);
        let points = shape.points(rect, 0.0);
        assert!(points.iter().all(|p| rect.expand(0.01).contains(*p)));
        let tip = points.iter().copied().max_by(|a, b| a.x.total_cmp(&b.x));
        let tip = tip.expect("des points");
        assert!(
            tip.x > rect.right() - 3.0 && (tip.y - 50.0).abs() < 3.0,
            "{tip:?}"
        );
        // Le coin haut-droit est vide : la pointe s'en écarte.
        assert!(
            !points
                .iter()
                .any(|p| p.x > rect.right() - 5.0 && p.y < 20.0)
        );
        // Au survol, la pointe avance.
        let ahead = Silhouette {
            advance: 3.0,
            ..shape
        };
        let further = ahead
            .points(rect, 0.0)
            .iter()
            .map(|p| p.x)
            .fold(0.0, f32::max);
        assert!(further > tip.x + 2.0);
    }

    /// Le vrai remplissage d'egui : surface couverte par des triangles opaques, et vrai si `q` en
    /// fait partie.
    fn filled(points: Vec<Pos2>, stroke: Stroke, q: Pos2) -> (f32, bool) {
        let options = egui::epaint::TessellationOptions {
            feathering: false,
            ..Default::default()
        };
        let mut tessellator = egui::epaint::Tessellator::new(1.0, options, [1, 1], Vec::new());
        let mut mesh = egui::Mesh::default();
        let shape = Shape::convex_polygon(points, Color32::WHITE, stroke);
        tessellator.tessellate_shape(shape, &mut mesh);
        let (mut area, mut inside) = (0.0, false);
        for t in mesh.indices.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize].pos);
            let cross = |a: Pos2, b: Pos2, c: Pos2| (b - a).x * (c - a).y - (b - a).y * (c - a).x;
            area += cross(a, b, c).abs() / 2.0;
            let sides = [cross(a, b, q), cross(b, c, q), cross(c, a, q)];
            inside |= sides.iter().all(|s| *s > 0.0) || sides.iter().all(|s| *s < 0.0);
        }
        (area, inside)
    }

    #[test]
    fn an_exit_point_is_filled_without_covering_its_notch() {
        for (size, zoom) in [
            (vec2(240.0, 88.0), 1.0),
            (vec2(320.0, 320.0), 1.0),
            (vec2(264.0, 156.0), 3.0),
            (vec2(264.0, 156.0), 0.05),
        ] {
            let rect = Rect::from_min_size(pos2(10.0, 20.0), size * zoom);
            let kind = Kind::System(SystemKind::File);
            let shape = Silhouette::new(kind, zoom, 14.0 * zoom, 0.0);
            let depth = NOTCH_DEPTH * zoom;
            for grow in [0.0, -0.75, 1.0, 4.5, 10.0] {
                let points = shape.points(rect, grow);
                let next = points.iter().cycle().skip(1);
                let exact: f32 = points
                    .iter()
                    .zip(next)
                    .map(|(a, b)| a.x * b.y - b.x * a.y)
                    .sum();
                // Positif : sens horaire à l'écran, celui qu'egui garde tel quel.
                assert!(exact > 0.0);
                let vertex = rect.left_center() + vec2(depth, 0.0);
                let (area, notch) = filled(
                    points,
                    Stroke::NONE,
                    vertex - vec2(depth / 2.0 + grow.max(0.0), 0.0),
                );
                let exact = exact / 2.0;
                assert!(
                    (area - exact).abs() < exact * 0.002,
                    "{size} {grow} : {area} {exact}"
                );
                assert!(!notch, "encoche couverte : {size} {grow}");
            }
            let points = shape.points(rect, 0.0);
            assert!(points.iter().all(|p| rect.expand(0.01).contains(*p)));
            let (_, body) = filled(
                points,
                Stroke::NONE,
                rect.left_center() + vec2(depth * 1.2, 0.3),
            );
            assert!(body, "le fond de l'encoche est plein");
        }
    }

    #[test]
    fn a_pulled_route_keeps_its_right_angles() {
        let points = [
            pos2(0.0, 0.0),
            pos2(50.0, 0.0),
            pos2(50.0, 80.0),
            pos2(100.0, 80.0),
        ];
        let shifts = spread(&points, vec2(10.0, 4.0), Vec2::ZERO);
        let moved: Vec<Pos2> = points.iter().zip(&shifts).map(|(p, s)| *p + *s).collect();
        assert_eq!(moved[0], pos2(10.0, 4.0));
        assert_eq!(moved[3], points[3]);
        assert_eq!(moved[0].y, moved[1].y);
        assert_eq!(moved[1].x, moved[2].x);
        assert_eq!(moved[2].y, moved[3].y);
    }

    #[test]
    fn a_path_is_cut_at_a_share_of_its_length() {
        let whole = vec![pos2(0.0, 0.0), pos2(60.0, 0.0), pos2(60.0, 40.0)];
        let mut path = whole.clone();
        assert_eq!(cut_path(&mut path, 0.8), Some(vec2(0.0, 1.0)));
        assert_eq!(path.last(), Some(&pos2(60.0, 20.0)));
        assert_eq!(cut_path(&mut whole.clone(), 0.0), None);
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
