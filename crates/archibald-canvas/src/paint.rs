//! Dessin du graphe : trame, flèches et cartes (systèmes et classes).
//!
//! Une carte est posée sur la table par deux ombres douces ; un système se distingue d'une classe
//! sans la couleur : un feuillet dépasse sous lui (il en contient d'autres), une classe porte un
//! entête et la liste de ses membres. La sélection soulève la carte et l'entoure de l'accent.

use crate::{
    ChangeMark,
    anim::{CardLook, CardTransitions},
    camera::Camera,
    content::{EdgeKind, NodeBody, NodeContent, NodeKind},
    effects::GestureEffects,
    geometry::{Side, distance_to_segment, quadratic},
    glyph::{Icon, icon_shapes},
    layout::{
        ARROW_DEPTH, EXTERNAL_BAND, Face, NOTCH_DEPTH, NodeLayout, PADLOCK_SIZE, SYSTEM_NAME_LINE,
        SYSTEM_PAD, SYSTEM_TOP, Separator, Tone, endpoint_address, kind_icon,
    },
    routing::Route,
    scene::{LABEL_SIZE, Scene},
    text::{self, FontMeasure, step_zoom, zoom_step},
    theme::{self, Palette, RADIUS_CARD, motion},
};
use archibald_core::{EntityId, NodeId, SystemKind};
use egui::{
    Align, Color32, CornerRadius, FontId, Painter, Shape, Stroke, StrokeKind,
    emath::{GuiRounding, Pos2, Rect, TSTransform, Vec2, pos2, vec2},
    epaint::{CircleShape, RectShape, Shadow, shape_transform::adjust_colors},
    text::LayoutJob,
};
use std::collections::{HashMap, HashSet};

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
enum CardForm {
    /// Rectangle arrondi.
    Sheet,
    /// Bord droit en pointe : un point d'entrée pousse vers la droite.
    Arrow,
    /// Bord gauche entaillé, où les flèches viennent se loger : un point de sortie reçoit.
    Notch,
}

impl CardForm {
    /// Ce que la pointe ou l'encoche prend sur la largeur de la carte.
    fn depth(self) -> f32 {
        match self {
            Self::Sheet => 0.0,
            Self::Arrow => ARROW_DEPTH,
            Self::Notch => NOTCH_DEPTH,
        }
    }

    fn of(kind: NodeKind) -> Self {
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
struct CardStyle {
    form: CardForm,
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

/// Forme d'une carte à l'écran. Un rectangle arrondi et un polygone ne se dessinent pas de la même
/// façon : elle le cache à ceux qui remplissent la carte ou l'entourent.
struct Silhouette {
    form: CardForm,
    radius: f32,
    /// Profondeur de la pointe ou de l'encoche.
    depth: f32,
    /// Avancée de la pointe au survol.
    advance: f32,
}

impl Silhouette {
    fn new(kind: NodeKind, zoom: f32, radius: f32, advance: f32) -> Self {
        let form = CardForm::of(kind);
        Self {
            form,
            radius,
            depth: form.depth() * zoom,
            advance,
        }
    }

    /// Un rectangle arrondi se dessine sans polygone, à moindre coût.
    fn is_sheet(&self) -> bool {
        self.form == CardForm::Sheet
    }

    /// Polygone de la silhouette, élargi de `grow` (négatif : rétréci). Il se remplit en éventail
    /// depuis son premier point.
    fn points(&self, rect: Rect, grow: f32) -> Vec<Pos2> {
        match self.form {
            CardForm::Notch => self.notched_points(rect, grow),
            CardForm::Arrow | CardForm::Sheet => self.arrow_points(rect, grow),
        }
    }

    /// Forme à encoche. Elle n'est pas convexe, or egui remplit un polygone en éventail depuis son
    /// premier point : celui-ci est au milieu du bord droit, d'où l'on voit tout le contour. Les
    /// triangles couvrent alors la forme exactement. Le sens horaire compte : egui retournerait
    /// la liste, et changerait de premier point.
    fn notched_points(&self, rect: Rect, grow: f32) -> Vec<Pos2> {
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
    fn arrow_points(&self, rect: Rect, grow: f32) -> Vec<Pos2> {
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

    /// Contour à `gap` de la carte, dont le trait s'épaissit du côté `side` de cette ligne.
    fn stroked(&self, rect: Rect, gap: f32, stroke: Stroke, side: StrokeKind) -> Shape {
        if self.is_sheet() {
            let ring = RectShape::stroke(rect.expand(gap), self.radius + gap, stroke, side);
            return ring.into();
        }
        // Le trait d'un polygone est toujours centré sur ses points.
        let middle = match side {
            StrokeKind::Inside => -stroke.width / 2.0,
            StrokeKind::Middle => 0.0,
            StrokeKind::Outside => stroke.width / 2.0,
        };
        Shape::closed_line(self.points(rect, gap + middle), stroke)
    }

    fn filled(&self, rect: Rect, fill: Color32, ring: Stroke) -> Shape {
        if self.is_sheet() {
            return RectShape::new(rect, self.radius, fill, ring, StrokeKind::Inside).into();
        }
        Shape::convex_polygon(self.points(rect, -ring.width / 2.0), fill, ring)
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

/// Ce que les cartes et leurs flèches partagent pendant une image.
struct ShownCards<'a> {
    highlight: &'a Highlight,
    /// Aspect de chaque carte, par rang.
    looks: Vec<CardLook>,
    /// Partie visible du graphe.
    visible: Rect,
    /// Avancée des pointillés ; `None` sans animations.
    flow: Option<f32>,
}

impl ShownCards<'_> {
    /// Une flèche apparaît avec la moins avancée de ses deux cartes.
    fn arrow_opacity(&self, from: usize, to: usize) -> f32 {
        motion::ease_out(self.looks[from].appear.min(self.looks[to].appear))
    }
}

pub struct GraphPainter<'a> {
    pub painter: Painter,
    pub view: Rect,
    pub camera: Camera,
    pub palette: &'a Palette,
    pub flagged: &'a HashSet<EntityId>,
}

impl GraphPainter<'_> {
    pub(crate) fn zoom(&self) -> f32 {
        self.camera.zoom
    }

    fn shows_details(&self) -> bool {
        self.zoom() >= DETAIL_ZOOM
    }

    /// Échelle des signes et pastilles : ils suivent le zoom, sans devenir illisibles ni énormes.
    fn sign_scale(&self) -> f32 {
        self.zoom().clamp(0.6, 1.25)
    }

    /// Arrondi des cartes à l'écran. Sous deux pixels et demi il ne se voit plus : un angle droit
    /// coûte bien moins cher à dessiner sur mille cartes vues de loin.
    fn corner_radius(&self, radius: u8) -> f32 {
        let radius = f32::from(radius) * self.zoom();
        if radius < 2.5 { 0.0 } else { radius }
    }

    pub(crate) fn point(&self, p: Pos2) -> Pos2 {
        self.camera.to_screen(self.view, p)
    }

    /// Rectangle d'écran calé sur les pixels, pour des traits nets.
    pub fn rect(&self, r: Rect) -> Rect {
        self.crisp(self.camera.rect_to_screen(self.view, r))
    }

    /// Cale une longueur, un point ou un rectangle sur les pixels.
    fn crisp<T: GuiRounding>(&self, value: T) -> T {
        value.round_to_pixels(self.painter.pixels_per_point())
    }

    /// Épaisseur en nombre entier de pixels : un trait net, sans bord grisé.
    fn whole_pixel_width(&self, width: f32) -> f32 {
        let ppp = self.painter.pixels_per_point();
        (width * ppp).round().max(1.0) / ppp
    }

    /// Épaisseur des flèches de dépendance.
    fn edge_width(&self) -> f32 {
        self.whole_pixel_width(if self.zoom() < 0.3 { 1.0 } else { 1.5 })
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
    fn lift_height(&self, look: CardLook) -> f32 {
        let held = look.pose.held;
        let height = LIFT * look.lift.max(0.0) + HELD_LIFT * held;
        let lift = height * self.zoom().clamp(0.5, 1.0);
        if look.lift == 1.0 && (held == 0.0 || held == 1.0) {
            self.crisp(lift)
        } else {
            lift
        }
    }

    /// Profondeur visible du feuillet sous un système, s'il est dessiné à ce zoom.
    fn under_sheet_depth(&self) -> f32 {
        if self.zoom() < MARK_ZOOM {
            return 0.0;
        }
        self.crisp((STACK * self.zoom()).max(2.0))
    }

    /// Lignes fines de la trame, sur des multiples du pas d'accroche. En dézoomant, le pas double
    /// et les lignes qui disparaissent s'effacent d'abord ; toute la trame s'éclaircit au loin.
    pub fn draw_grid(&self) {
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
        let ink = |alpha: f32| Stroke::new(hair, p.canvas_background.lerp_to_gamma(p.grid, alpha));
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
    pub fn draw_scene(
        &self,
        scene: &mut Scene,
        highlight: &Highlight,
        anim: &CardTransitions,
        effects: &mut GestureEffects,
        m: &mut FontMeasure<'_>,
    ) -> bool {
        let looks = (scene.content.nodes.iter().enumerate()).map(|(i, n)| {
            let selected = highlight.selected.contains(&n.id);
            CardLook {
                pose: effects.pose(n.id),
                ..anim.look(n.id, selected, highlight.hovered == Some(i))
            }
        });
        let shown = ShownCards {
            highlight,
            looks: looks.collect(),
            visible: self.camera.visible(self.view).expand(12.0 / self.zoom()),
            flow: anim.motion().then(|| (anim.now() * FLOW_SPEED) as f32),
        };
        let looks = &shown.looks;
        let mut out = Vec::new();
        // Sous les flèches et les cartes : un effet ne cache jamais rien.
        self.draw_gesture_effects(effects, &mut out);
        let mut above_arrows = Vec::new();
        self.draw_type_arrows(scene, &shown, false, &mut out);
        let is_lit =
            |i: usize| highlight.hovered_edge == Some(i) || highlight.selected_edge == Some(i);
        let edges = scene.content.edges.len();
        if !self.flagged.is_empty() || scene.marks.has_edge() {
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
            flowing |= self.draw_edge(scene, i, &shown, &mut out, &mut above_arrows);
        }
        out.append(&mut above_arrows);
        let is_top = |i: usize| {
            highlight.selected.contains(&scene.content.nodes[i].id)
                || highlight.hovered == Some(i)
                || highlight.focused == Some(i)
        };
        let is_target = |i: usize| highlight.target == Some(i);
        let nodes = 0..scene.rects.len();
        let order: Vec<usize> = nodes
            .clone()
            .filter(|i| !is_top(*i) && !is_target(*i))
            .chain(nodes.filter(|i| is_top(*i) && !is_target(*i)))
            .chain(highlight.target)
            .filter(|i| {
                let rect = scene.rects[*i].translate(looks[*i].pose.offset);
                rect.expand(16.0).intersects(shown.visible)
            })
            .collect();
        self.draw_departed_cards(effects, m, &mut out);
        for i in order {
            let start = out.len();
            self.draw_card(scene, i, highlight, looks[i], m, &mut out);
            if highlight.faded.contains(&scene.content.nodes[i].id) {
                fade_all(&mut out[start..], FADED_INK);
            }
            let center = self.rect(scene.rects[i]).center();
            let scale = looks[i].pose.scale;
            // Une carte qui jaillit prend corps deux fois plus vite.
            let hurry = if scale == 1.0 { 1.0 } else { 2.0 };
            grow_in(&mut out[start..], center, looks[i].appear * hurry);
            if scale != 1.0 {
                let center = center + self.screen_offset(looks[i]);
                scale_shapes(&mut out[start..], center, scale);
            }
        }
        self.draw_type_arrows(scene, &shown, true, &mut out);
        self.draw_link_handles(scene, highlight, looks, &mut out);
        self.painter.extend(out);
        flowing
    }

    /// Écart d'une carte à sa place, à l'écran, sans son soulèvement.
    fn screen_offset(&self, look: CardLook) -> Vec2 {
        look.pose.offset * self.zoom()
    }

    /// Contour d'une carte de ce genre, élargi de `grow`.
    pub(crate) fn contour(&self, rect: Rect, kind: NodeKind, grow: f32, stroke: Stroke) -> Shape {
        let radius = self.card_style(kind).radius;
        let shape = Silhouette::new(kind, self.zoom(), radius, 0.0);
        shape.stroked(rect, grow, stroke, StrokeKind::Middle)
    }

    // --- Flèches ---

    /// De combien le bout `at` d'une flèche suit sa carte, déplacée ou agrandie à l'écran.
    fn end_shift(&self, rect: Rect, look: CardLook, at: Option<&Pos2>) -> Vec2 {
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
    fn shift_to_cards(
        &self,
        scene: &Scene,
        looks: &[CardLook],
        (from, to): (usize, usize),
        route: &Route,
        points: &mut [Pos2],
    ) -> Vec<Vec2> {
        let start = self.end_shift(scene.rects[from], looks[from], route.points.first());
        let end = self.end_shift(scene.rects[to], looks[to], route.points.last());
        if start == Vec2::ZERO && end == Vec2::ZERO {
            return Vec::new();
        }
        let shifts = spread_shift(points, start, end);
        for (point, shift) in points.iter_mut().zip(&shifts) {
            *point += *shift;
        }
        shifts
    }

    /// Tracé d'écran aux coudes arrondis.
    fn rounded_path(&self, points: &[Pos2]) -> Vec<Pos2> {
        let radius = BEND * self.zoom().min(1.0);
        let mut out = Vec::with_capacity(points.len() * 4);
        for (i, at) in points.iter().enumerate() {
            let before = i.checked_sub(1).map(|j| &points[j]);
            let (Some(before), Some(after)) = (before, points.get(i + 1)) else {
                out.push(*at);
                continue;
            };
            let cut = radius
                .min(before.distance(*at) / 2.0)
                .min(after.distance(*at) / 2.0);
            // Un arrondi de moins d'un pixel et demi ne se voit pas.
            if cut < 1.5 {
                out.push(*at);
                continue;
            }
            let steps = ((cut / 2.0).ceil() as usize).clamp(2, 6);
            push_rounded_corner(&mut out, [*before, *at, *after], cut, steps);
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

    /// Une dépendance. Ses textes et ses signes vont dans `late`, peint après toutes les flèches.
    /// Vrai si son pointillé avance.
    fn draw_edge(
        &self,
        scene: &Scene,
        i: usize,
        shown: &ShownCards<'_>,
        out: &mut Vec<Shape>,
        above_arrows: &mut Vec<Shape>,
    ) -> bool {
        let ShownCards {
            highlight, looks, ..
        } = shown;
        let route = scene.edge_route(i);
        if !bounds_of_points(&route.points).intersects(shown.visible) {
            return false;
        }
        let (start, above_start) = (out.len(), above_arrows.len());
        let p = self.palette;
        let edge = &scene.content.edges[i];
        let selected = highlight.selected_edge == Some(i);
        let hovered = highlight.hovered_edge == Some(i);
        let mark = scene.marks.of_edge(i);
        let grouped = matches!(edge.kind, EdgeKind::Grouped(_));
        let width = if selected {
            self.whole_pixel_width(2.5)
        } else {
            self.edge_width()
        };
        let lifts = (
            self.lift_height(looks[edge.from]),
            self.lift_height(looks[edge.to]),
        );
        let (mut points, shifts) = self.lifted_route(route, width, lifts, scene.edge_notches(i));
        let ends = (edge.from, edge.to);
        let pulled = self.shift_to_cards(scene, looks, ends, route, &mut points);

        // La pointe touche la carte, sous le feuillet d'un système si elle arrive par-dessous.
        let n = route.to.normal();
        let mut gap = 0.5;
        if route.to == Side::Bottom && self.card_style(scene.content.nodes[edge.to].kind()).stack {
            gap += self.under_sheet_depth();
        }
        let (length, half) = self.head_size();
        let Some(&end) = points.last() else {
            return false;
        };
        let mut tip = end + n * gap;
        shorten_end(&mut points, gap + length * 0.6);
        let mut path = self.rounded_path(&points);
        // Une flèche nouvelle se trace, sa pointe en tête.
        let mut back = n;
        let traced = highlight.traced.get(&i).copied();
        if let Some(part) = traced {
            let Some(dir) = keep_path_start(&mut path, part) else {
                return false;
            };
            back = -dir;
            tip = path.last().copied().unwrap_or(tip) + dir * length * 0.6;
        }

        let color = match (selected, mark) {
            (true, _) => p.accent,
            (_, Some(ChangeMark::Removed)) => p.removed.gamma_multiply(REMOVED_INK),
            (_, Some(mark)) => p.mark(mark),
            _ if hovered => p.secondary_text,
            _ => p.control_outline,
        };
        if highlight.focused_edge == Some(i) {
            out.push(Shape::line(
                path.clone(),
                Stroke::new(width + 8.0, p.project_type),
            ));
            out.push(Shape::line(
                path.clone(),
                Stroke::new(width + 4.0, p.canvas_background),
            ));
        }
        if selected {
            out.push(Shape::line(
                path.clone(),
                Stroke::new(width + 7.0, p.selection_halo()),
            ));
        }
        let stroke = Stroke::new(width, color);
        let mut flowing = false;
        match mark {
            // Pointillé serré, distinct du tireté des dépendances regroupées.
            Some(ChangeMark::Removed) => self.draw_dashes(&path, stroke, 4.0, 4.0, out),
            Some(ChangeMark::Added) if !selected => {
                let offset = shown.flow.unwrap_or(0.0);
                let any = self.draw_dots(&path, color, width * 0.75, offset, out);
                flowing = any && shown.flow.is_some();
            }
            _ if grouped => self.draw_dashes(&path, stroke, 8.0, 5.0, out),
            _ => out.push(Shape::line(path, stroke)),
        }
        let round = if self.zoom() < SHADOW_ZOOM { 0.0 } else { 1.6 };
        out.push(arrow_head(tip, back, length, half, round, color));

        if self.shows_details()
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
            self.draw_edge_label(&label.text, rect, selected, hovered, above_arrows);
            let mut aside = rect.left_center();
            if let Some(mark) = mark {
                let size = pill_size(self.sign_scale());
                let at = aside - vec2(size.x / 2.0 + 5.0, 0.0);
                self.draw_mark(at, mark, above_arrows);
                aside.x -= size.x + 5.0;
            }
            if self.is_edge_flagged(scene, i) {
                self.draw_alert(
                    aside - vec2(11.0 * self.sign_scale(), 0.0),
                    14.0 * self.sign_scale(),
                    above_arrows,
                );
            }
        } else if self.zoom() >= MARK_ZOOM {
            let middle = scene.sign_position(i);
            if shown.visible.contains(middle) {
                let at = self.point(middle);
                if let Some(mark) = mark {
                    self.draw_mark(at, mark, above_arrows);
                }
                if self.is_edge_flagged(scene, i) {
                    let aside = if mark.is_some() { 22.0 } else { 0.0 } * self.sign_scale();
                    self.draw_alert(
                        at - vec2(aside, 0.0),
                        14.0 * self.sign_scale(),
                        above_arrows,
                    );
                }
            }
        }
        let opacity = shown.arrow_opacity(edge.from, edge.to);
        fade_all(&mut out[start..], opacity);
        fade_all(
            &mut above_arrows[above_start..],
            opacity * traced.unwrap_or(1.0),
        );
        flowing
    }

    fn is_edge_flagged(&self, scene: &Scene, i: usize) -> bool {
        match &scene.content.edges[i].kind {
            EdgeKind::Direct { id, .. } => self.flagged.contains(&EntityId::Dependency(*id)),
            EdgeKind::Grouped(_) => false,
        }
    }

    /// Texte d'une flèche, dans une pastille qui interrompt son trait.
    fn draw_edge_label(
        &self,
        text: &str,
        rect: Rect,
        selected: bool,
        hovered: bool,
        out: &mut Vec<Shape>,
    ) {
        let p = self.palette;
        let radius = (rect.height() / 2.0).min(10.0 * self.zoom().min(1.0));
        let (fill, ring, ink) = if selected {
            (p.accent, Stroke::NONE, p.on_accent)
        } else if hovered {
            (
                p.card_background,
                Stroke::new(1.0, p.control_outline),
                p.text,
            )
        } else {
            (
                p.card_background,
                Stroke::new(1.0, p.separator),
                p.secondary_text,
            )
        };
        out.push(Shape::Rect(RectShape::new(
            rect,
            radius,
            fill,
            ring,
            StrokeKind::Inside,
        )));
        let size = LABEL_SIZE * step_zoom(zoom_step(self.zoom()));
        let font = FontId::new(size, theme::medium_font());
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
    fn draw_dashes(&self, path: &[Pos2], stroke: Stroke, on: f32, off: f32, out: &mut Vec<Shape>) {
        self.visit_pattern(path, on + off, 0.0, |from, dir, at, length| {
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
    fn draw_dots(
        &self,
        path: &[Pos2],
        color: Color32,
        radius: f32,
        offset: f32,
        out: &mut Vec<Shape>,
    ) -> bool {
        let mut any = false;
        self.visit_pattern(path, FLOW_GAP, offset, |from, dir, at, length| {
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
    fn visit_pattern(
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

    fn draw_type_arrows(
        &self,
        scene: &Scene,
        shown: &ShownCards<'_>,
        lit: bool,
        out: &mut Vec<Shape>,
    ) {
        if self.zoom() < MARK_ZOOM {
            return;
        }
        let ShownCards {
            highlight, looks, ..
        } = shown;
        let is_lit = |i: usize| {
            highlight.hovered == Some(i)
                || highlight.focused == Some(i)
                || highlight.selected.contains(&scene.content.nodes[i].id)
        };
        for (i, arrow) in scene.types.iter().enumerate() {
            let route = scene.type_route(i);
            let is_visible = bounds_of_points(&route.points).intersects(shown.visible);
            if !is_visible || (is_lit(arrow.from) || is_lit(arrow.to)) != lit {
                continue;
            }
            let start = out.len();
            let color = if lit {
                self.palette.project_type
            } else {
                self.palette.pencil_faint()
            };
            let stroke = Stroke::new(1.0, color);
            let lifts = (
                self.lift_height(looks[arrow.from]),
                self.lift_height(looks[arrow.to]),
            );
            let (mut points, _) = self.lifted_route(route, 1.0, lifts, scene.type_notches(i));
            self.shift_to_cards(scene, looks, (arrow.from, arrow.to), route, &mut points);
            if arrow.implements {
                self.draw_implementation(points, route.to.normal(), color, out);
                fade_all(&mut out[start..], shown.arrow_opacity(arrow.from, arrow.to));
                continue;
            }
            out.push(Shape::line(self.rounded_path(&points), stroke));
            if let (Some(first), Some(last)) = (points.first(), points.last()) {
                let n = route.to.normal();
                let size = (7.0 * self.zoom()).clamp(3.0, 9.0);
                let wing = n.rot90() * size * 0.55;
                let tip = *last + n * 0.5;
                out.push(Shape::line(
                    vec![tip + n * size + wing, tip, tip + n * size - wing],
                    Stroke::new(self.whole_pixel_width(1.5), color),
                ));
                let dot = (2.2 * self.zoom()).clamp(1.2, 3.0);
                out.push(Shape::circle_filled(*first, dot, color));
            }
            fade_all(&mut out[start..], shown.arrow_opacity(arrow.from, arrow.to));
        }
    }

    /// Tireté terminé par un triangle vide, comme en UML : sa forme, pas sa couleur, le distingue
    /// d'une flèche de type.
    fn draw_implementation(
        &self,
        mut points: Vec<Pos2>,
        n: Vec2,
        color: Color32,
        out: &mut Vec<Shape>,
    ) {
        let Some(&end) = points.last() else {
            return;
        };
        let size = (11.0 * self.zoom()).clamp(5.0, 14.0);
        shorten_end(&mut points, size);
        let stroke = Stroke::new(self.whole_pixel_width(1.0), color);
        self.draw_dashes(&self.rounded_path(&points), stroke, 5.0, 4.0, out);
        let (tip, wing) = (end + n * 0.5, n.rot90() * size * 0.55);
        out.push(Shape::convex_polygon(
            vec![tip, tip + n * size + wing, tip + n * size - wing],
            self.palette.canvas_background,
            Stroke::new(self.whole_pixel_width(1.5), color),
        ));
    }

    // --- Cartes ---

    pub(crate) fn draw_card(
        &self,
        scene: &mut Scene,
        i: usize,
        highlight: &Highlight,
        look: CardLook,
        m: &mut FontMeasure<'_>,
        out: &mut Vec<Shape>,
    ) {
        let p = self.palette;
        let id = scene.content.nodes[i].id;
        let kind = scene.content.nodes[i].kind();
        let card = self.card_style(kind);
        let mark = scene.marks.of_node(id);
        let removed = mark == Some(ChangeMark::Removed);
        let rect = self
            .rect(scene.rects[i])
            .translate(self.screen_offset(look) - vec2(0.0, self.lift_height(look)));
        let lift = look.lift.max(0.0);
        let zoom = self.zoom();
        // La pointe d'un point d'entrée s'avance au survol ; rien ne bouge sans animations. Une
        // encoche reste en place : les flèches y sont logées.
        let advance = if card.form == CardForm::Arrow && highlight.motion {
            3.0 * zoom.min(1.0) * look.hover
        } else {
            0.0
        };
        let shape = Silhouette::new(kind, zoom, card.radius, advance);

        // Halo de la sélection, sous la carte : il ne déborde que dehors.
        if lift > 0.0 {
            let halo = Stroke::new(5.0 * lift, p.selection_halo());
            out.push(shape.stroked(rect, 2.0, halo, StrokeKind::Outside));
        }
        if !removed && zoom >= SHADOW_ZOOM {
            self.draw_card_shadows(rect, &card, &shape, look, out);
        }
        let outline = card.rest.lerp_to_gamma(card.hovered, 0.6 * look.hover);
        let stack = self.under_sheet_depth();
        if card.stack && stack > 0.0 {
            self.draw_under_sheet(rect, card.radius, stack, (!removed).then_some(outline), out);
        }
        let fill = match mark {
            Some(ChangeMark::Added) => card.fill.lerp_to_gamma(p.added, 0.05),
            _ => card.fill,
        };
        // De loin, rien ne touche le bord : fond et contour se dessinent d'un seul trait.
        let ringed = mark.is_none() && !self.shows_details() && !card.dashed && !card.double;
        let ring = if ringed {
            Stroke::new(self.whole_pixel_width(card.width), outline)
        } else {
            Stroke::NONE
        };
        out.push(shape.filled(rect, fill, ring));
        if kind == NodeKind::System(SystemKind::External) && zoom >= SHADOW_ZOOM {
            self.draw_external_band(rect, card.radius, out);
        }

        let content = out.len();
        if self.shows_details() {
            self.draw_card_details(scene, i, rect, out);
        } else {
            self.draw_far_card(scene, i, rect, m, out);
        }
        if removed {
            fade_all(&mut out[content..], REMOVED_INK);
        }

        match mark {
            Some(ChangeMark::Removed) => {
                let stroke = Stroke::new(self.whole_pixel_width(1.5), p.removed);
                let outline = shape.outline(rect, -stroke.width / 2.0);
                self.draw_dashes(&outline, stroke, 6.0, 4.0, out);
            }
            Some(mark) => {
                let stroke = Stroke::new(self.whole_pixel_width(1.5), p.mark(mark));
                out.push(shape.stroked(rect, 0.0, stroke, StrokeKind::Inside));
            }
            None if !ringed => self.draw_outline(rect, &card, &shape, outline, out),
            None => {}
        }
        if lift > 0.0 {
            let ink = Stroke::new(2.0, p.accent.gamma_multiply(lift.min(1.0)));
            out.push(shape.stroked(rect, 0.0, ink, StrokeKind::Outside));
        }
        if highlight.focused == Some(i) {
            let gap = if highlight.selected.contains(&id) {
                9.0
            } else {
                3.0
            };
            let ink = Stroke::new(2.0, p.project_type);
            out.push(shape.stroked(rect, gap, ink, StrokeKind::Outside));
        }
        if !shape.is_sheet() && highlight.motion && look.pulse < 1.0 && self.shows_details() {
            self.draw_hover_pulse(scene, i, rect, look.pulse, out);
        }
        self.draw_card_signs(scene, i, rect, &shape, out);
    }

    fn draw_card_shadows(
        &self,
        rect: Rect,
        card: &CardStyle,
        shape: &Silhouette,
        look: CardLook,
        out: &mut Vec<Shape>,
    ) {
        // Sous une flèche, l'ombre d'un rectangle qui s'arrête avant la pointe ; sous une
        // encoche, d'un rectangle qui commence dedans.
        let under = match shape.form {
            CardForm::Arrow => rect.with_max_x(rect.right() - shape.depth * 0.7),
            CardForm::Notch => rect.with_min_x(rect.left() + shape.depth * 0.7),
            CardForm::Sheet => rect,
        };
        // L'ombre de contact tient dans un pixel : de loin, le contour suffit à la remplacer.
        if self.zoom() >= CONTACT_ZOOM && card.contact {
            let shadow = self.palette.contact_shadow();
            out.push(self.shadow(under, card.radius, shadow));
        }
        if card.soft {
            let lift = look.lift.max(0.0);
            let strength = 1.0 + 0.6 * look.hover + 1.2 * lift + 0.8 * look.pose.held;
            let shadow = self.palette.soft_shadow(strength);
            out.push(self.shadow(under, card.radius, shadow));
        }
    }

    /// Feuillet qui dépasse de `depth` sous un système ; sans `outline`, le système est retiré.
    fn draw_under_sheet(
        &self,
        rect: Rect,
        radius: f32,
        depth: f32,
        outline: Option<Color32>,
        out: &mut Vec<Shape>,
    ) {
        let p = self.palette;
        let inset = vec2(STACK_INSET * self.zoom(), 0.0);
        let under = rect.translate(vec2(0.0, depth)).shrink2(inset);
        // Un ton sous la carte : le feuillet est derrière elle.
        let fill = p.card_background.lerp_to_gamma(p.canvas_background, 0.6);
        let ring = outline.map_or(Stroke::NONE, |color| Stroke::new(1.0, color));
        out.push(RectShape::new(under, radius, fill, ring, StrokeKind::Inside).into());
        if outline.is_none() {
            let stroke = Stroke::new(1.0, p.removed.gamma_multiply(REMOVED_INK));
            let outline = rounded_outline(under.shrink(0.5), radius);
            self.draw_dashes(&outline, stroke, 6.0, 4.0, out);
        }
    }

    /// Signes à cheval sur le bord d'une carte : son changement, ceux de son contenu, une alerte.
    fn draw_card_signs(
        &self,
        scene: &Scene,
        i: usize,
        rect: Rect,
        shape: &Silhouette,
        out: &mut Vec<Shape>,
    ) {
        let node = &scene.content.nodes[i];
        let soft = self.sign_scale();
        if let Some(mark) = scene.marks.of_node(node.id) {
            // Côté droit, avant la pointe d'une flèche.
            let shift = match shape.form {
                CardForm::Arrow => shape.depth,
                CardForm::Notch | CardForm::Sheet => 0.0,
            };
            let at = pos2(rect.right() - 22.0 * soft - shift, rect.top());
            self.draw_mark(at, mark, out);
        }
        let inside = scene.marks.inner_change_count(node.id);
        if inside > 0 {
            // Pastille creuse sur le bord inférieur : le changement est à l'intérieur.
            let at = pos2(rect.right() - 26.0 * soft, rect.bottom());
            self.draw_inner_change_count(at, inside, out);
        }
        if node.is_flagged(self.flagged) {
            // Côté gauche : le nom reste lisible.
            let at = pos2(rect.left() + 20.0 * soft, rect.top() - 1.0);
            self.draw_alert(at, 16.0 * soft, out);
        }
    }

    /// Apparence d'une carte selon son genre. Le système classique est la référence ; tout ce
    /// qui s'en écarte le désigne comme « autre chose », jamais par la couleur seule.
    fn card_style(&self, kind: NodeKind) -> CardStyle {
        let p = self.palette;
        let card = CardStyle {
            form: CardForm::of(kind),
            radius: self.corner_radius(RADIUS_CARD),
            fill: p.card_background,
            rest: p.separator,
            hovered: p.control_outline,
            width: 1.0,
            soft: true,
            contact: true,
            stack: false,
            dashed: false,
            double: false,
        };
        let marked = CardStyle {
            rest: p.control_outline,
            hovered: p.secondary_text,
            ..card
        };
        let colored = |color| CardStyle {
            rest: color,
            hovered: color,
            width: 1.5,
            ..card
        };
        let NodeKind::System(kind) = kind else {
            return card;
        };
        match kind {
            SystemKind::Standard => CardStyle {
                stack: true,
                ..card
            },
            SystemKind::Application => CardStyle {
                stack: true,
                double: true,
                ..marked
            },
            SystemKind::External => CardStyle {
                fill: p.alternate_card_background,
                soft: false,
                ..marked
            },
            SystemKind::Action => CardStyle {
                radius: self.corner_radius(theme::RADIUS_CONTROL),
                ..marked
            },
            SystemKind::Task | SystemKind::HttpEndpoint => colored(p.entry),
            SystemKind::HttpCall
            | SystemKind::File
            | SystemKind::Message
            | SystemKind::Notification => colored(p.exit),
            SystemKind::Reference => CardStyle {
                fill: p.reference_fill(),
                width: 1.5,
                soft: false,
                contact: false,
                dashed: true,
                ..marked
            },
        }
    }

    /// Contour d'une carte au repos ou survolée.
    fn draw_outline(
        &self,
        rect: Rect,
        card: &CardStyle,
        shape: &Silhouette,
        color: Color32,
        out: &mut Vec<Shape>,
    ) {
        let stroke = Stroke::new(self.whole_pixel_width(card.width), color);
        if card.dashed {
            // Tirets d'au moins un pixel : on lit encore « ce n'est pas ici » de loin.
            let scale = self.zoom().clamp(0.5, 1.0);
            let outline = shape.outline(rect, -stroke.width / 2.0);
            self.draw_dashes(&outline, stroke, 6.0 * scale, 4.0 * scale, out);
        } else {
            out.push(shape.stroked(rect, 0.0, stroke, StrokeKind::Inside));
        }
        let gap = 3.0 * self.zoom();
        if card.double && gap >= 1.5 {
            let (rect, radius) = (rect.shrink(gap), (card.radius - gap).max(0.0));
            let inner = Stroke::new(1.0, self.palette.separator);
            out.push(RectShape::stroke(rect, radius, inner, StrokeKind::Inside).into());
        }
    }

    /// Bande en tête d'un système externe : hachurée de près, pleine de loin.
    fn draw_external_band(&self, rect: Rect, radius: f32, out: &mut Vec<Shape>) {
        let p = self.palette;
        let zoom = self.zoom();
        let corners = top_corners(radius);
        if !self.shows_details() {
            let height = (6.0 * zoom.max(0.5)).max(3.0);
            let band = Rect::from_min_size(rect.min, vec2(rect.width(), height));
            out.push(Shape::Rect(RectShape::filled(band, corners, p.hatch())));
            return;
        }
        let height = EXTERNAL_BAND * zoom;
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
        let rule = Stroke::new(1.0, p.separator);
        let y = self.crisp_line(pos2(0.0, band.bottom()), 1.0).y;
        out.push(Shape::hline(rect.x_range(), y, rule));
    }

    /// Anneau qui part de la pastille d'un point d'entrée ou de sortie quand on le survole, une fois.
    fn draw_hover_pulse(
        &self,
        scene: &Scene,
        i: usize,
        rect: Rect,
        progress: f32,
        out: &mut Vec<Shape>,
    ) {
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
    fn draw_far_card(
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
        let icon = (zoom >= SHADOW_ZOOM).then(|| kind_icon(kind)).flatten();
        let form = CardForm::of(kind);
        let pill = form != CardForm::Sheet;
        let mark = match (icon, pill) {
            (Some(_), true) => 20.0,
            (Some(_), false) => 14.0,
            (None, _) => 0.0,
        };
        let radius = match kind {
            NodeKind::System(SystemKind::Action) => f32::from(theme::RADIUS_CONTROL) * zoom,
            _ => self.corner_radius(RADIUS_CARD),
        };
        let pad = 4.0 + radius * 0.3;
        let mut room = (rect.size() - Vec2::splat(2.0 * pad)).max(Vec2::ZERO);
        let depth = form.depth() * zoom;
        room.x -= depth;
        let mut center_x = rect.center().x
            + match form {
                CardForm::Notch => depth / 2.0,
                CardForm::Arrow | CardForm::Sheet => -depth / 2.0,
            };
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
            scene.texts[i].name(m, &text, face, step, room, p.text);
        }
        let Some(galley) = scene.texts[i].galleys.first() else {
            return;
        };
        let top = rect.center().y - galley.size().y / 2.0;
        let at = self.crisp(pos2(center_x, top));
        out.push(Shape::galley(at, galley.clone(), p.text));
        let Some(icon) = icon else { return };
        let x = center_x - galley.size().x / 2.0 - 4.0 - mark / 2.0;
        let square = Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(mark));
        if pill {
            let tone = match form {
                CardForm::Notch => Tone::Exit,
                CardForm::Arrow | CardForm::Sheet => Tone::Entry,
            };
            self.draw_pill(icon, tone, square.center(), mark / 2.0, mark * 0.6, out);
        } else {
            let color = match kind {
                NodeKind::System(SystemKind::Reference) => p.secondary_text,
                _ => p.text,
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

    fn draw_card_details(&self, scene: &mut Scene, i: usize, rect: Rect, out: &mut Vec<Shape>) {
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
            let corners = top_corners(self.corner_radius(RADIUS_CARD));
            out.push(Shape::Rect(RectShape::filled(
                header,
                corners,
                p.alternate_card_background,
            )));
            let rule = Stroke::new(1.0, p.separator);
            out.push(Shape::hline(rect.x_range(), row(layout.header), rule));
        }
        let bands = scene.marks.member_bands(scene.content.nodes[i].id, layout);
        for &(top, bottom, mark) in &bands {
            let band = Rect::from_x_y_ranges(rect.x_range().shrink(1.0), row(top)..=row(bottom));
            let tint = p.card_background.lerp_to_gamma(p.mark(mark), 0.12);
            out.push(Shape::rect_filled(band, 0, tint));
            let at = pos2(rect.left() + 7.0 * zoom, rect.top() + (top + 9.0) * zoom);
            mark_symbol(at, 3.0 * zoom, mark, p.mark(mark), out);
        }
        for separator in &layout.separators {
            match *separator {
                Separator::Plain(y) => {
                    let inset = if is_system { SYSTEM_PAD * zoom } else { 0.0 };
                    let range = rect.x_range().shrink(inset);
                    out.push(Shape::hline(range, row(y), Stroke::new(1.0, p.separator)));
                }
                Separator::Dashed(y) => {
                    let range = rect.x_range().shrink(16.0 * zoom);
                    let y = row(y);
                    let line = [pos2(range.min, y), pos2(range.max, y)];
                    let (on, off) = (6.0 * zoom.min(1.0), 4.0 * zoom.min(1.0));
                    self.draw_dashes(&line, Stroke::new(1.0, p.separator), on, off, out);
                }
                // La liste est close : un trait plein, arrêté par deux butées.
                Separator::ClosedList(y) => {
                    let range = rect.x_range().shrink(14.0 * zoom);
                    let y = row(y);
                    let stroke = Stroke::new(self.whole_pixel_width(1.5), p.control_outline);
                    let stop = 3.0 * zoom;
                    out.push(Shape::hline(range, y, stroke));
                    for x in [range.min, range.max] {
                        out.push(Shape::vline(x, y - stop..=y + stop, stroke));
                    }
                }
            }
        }
        self.draw_decorations(&scene.layouts[i], rect, out);
        let step = zoom_step(zoom);
        scene.texts[i].full(self.painter.ctx(), &scene.layouts[i], step, p);
        for (line, galley) in scene.layouts[i].lines.iter().zip(&scene.texts[i].galleys) {
            let slack = (line.height * zoom - galley.size().y) / 2.0;
            let at = rect.min + vec2(line.x * zoom, line.y * zoom + slack);
            out.push(Shape::galley(self.crisp(at), galley.clone(), p.text));
            // Un membre retiré est barré, comme sur un plan corrigé.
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
            NodeBody::System(system) => {
                if system.strict {
                    let band = kind == NodeKind::System(SystemKind::External);
                    self.draw_padlock(self.padlock_rect(rect, band), out);
                }
            }
            NodeBody::Class(_) if !self.flagged.is_empty() => {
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
                        self.draw_alert(at, 10.0 * zoom, out);
                    }
                }
            }
            NodeBody::Class(_) => {}
        }
    }

    /// Icônes, pastille et puce posées par la mise en page.
    fn draw_decorations(&self, layout: &NodeLayout, rect: Rect, out: &mut Vec<Shape>) {
        let p = self.palette;
        let zoom = self.zoom();
        let place =
            |r: Rect| Rect::from_min_size(rect.min + r.min.to_vec2() * zoom, r.size() * zoom);
        if let Some(chip) = layout.method_chip {
            let stroke = Stroke::new(self.whole_pixel_width(1.5), p.text);
            let chip = RectShape::stroke(place(chip), 6.0 * zoom, stroke, StrokeKind::Inside);
            out.push(Shape::Rect(chip));
        }
        if let Some(pill) = layout.pill {
            let center = rect.min + pill.center.to_vec2() * zoom;
            let radius = pill.radius * zoom;
            self.draw_pill(pill.icon, pill.tone, center, radius, 14.0 * zoom, out);
        }
        for placed in &layout.icons {
            let color = self.tone(placed.tone);
            out.extend(icon_shapes(placed.icon, place(placed.rect), color, 1.0));
        }
    }

    /// Pastille pleine portant l'icône d'un point d'entrée ou de sortie.
    fn draw_pill(
        &self,
        icon: Icon,
        tone: Tone,
        center: Pos2,
        radius: f32,
        icon_size: f32,
        out: &mut Vec<Shape>,
    ) {
        out.push(Shape::circle_filled(center, radius, self.tone(tone)));
        let ink = match tone {
            Tone::Exit => self.palette.on_exit,
            _ => self.palette.on_entry,
        };
        let square = Rect::from_center_size(center, Vec2::splat(icon_size));
        out.extend(icon_shapes(icon, square, ink, 1.25));
    }

    fn tone(&self, tone: Tone) -> Color32 {
        tone_color(self.palette, tone)
    }

    /// Emplacement du cadenas, en haut à droite d'un système affiché en `rect`, à hauteur de la
    /// première ligne du nom ; plus bas sous la bande d'un système externe.
    pub fn padlock_rect(&self, rect: Rect, band: bool) -> Rect {
        let zoom = self.zoom();
        let size = Vec2::splat(PADLOCK_SIZE * zoom);
        let band = if band { EXTERNAL_BAND } else { 0.0 };
        let top = SYSTEM_TOP + band + (SYSTEM_NAME_LINE - PADLOCK_SIZE) / 2.0;
        Rect::from_min_size(
            pos2(
                rect.right() - SYSTEM_PAD * zoom - size.x,
                rect.top() + top * zoom,
            ),
            size,
        )
    }

    /// Cadenas : seules les dépendances déclarées sont permises.
    fn draw_padlock(&self, rect: Rect, out: &mut Vec<Shape>) {
        let p = self.palette;
        let u = rect.width() / 14.0;
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * u;
        let body = Rect::from_min_max(at(2.0, 6.0), at(12.0, 13.5));
        out.push(Shape::rect_filled(body, 2.0 * u, p.secondary_text));
        let shackle = vec![
            at(4.2, 6.0),
            at(4.2, 3.6),
            at(5.4, 1.4),
            at(7.0, 0.9),
            at(8.6, 1.4),
            at(9.8, 3.6),
            at(9.8, 6.0),
        ];
        out.push(Shape::line(shackle, Stroke::new(1.6 * u, p.secondary_text)));
        out.push(Shape::circle_filled(
            at(7.0, 9.6),
            1.3 * u,
            p.card_background,
        ));
    }

    /// Triangle d'alerte arrondi portant un « ! » : élément signalé par un diagnostic.
    fn draw_alert(&self, center: Pos2, size: f32, out: &mut Vec<Shape>) {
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
        out.push(Shape::convex_polygon(
            outline,
            p.card_background,
            Stroke::NONE,
        ));
        let body = rounded_polygon(&corners(0.0), round);
        out.push(Shape::convex_polygon(body, p.warning, Stroke::NONE));
        let at = |y: f32| center + vec2(0.0, y * size);
        let bar = Stroke::new((size * 0.13).max(1.0), p.card_background);
        out.push(Shape::line_segment([at(-0.2), at(0.1)], bar));
        out.push(Shape::circle_filled(
            at(0.26),
            (size * 0.075).max(0.7),
            p.card_background,
        ));
    }

    /// Pastille pleine portant le signe d'un changement.
    fn draw_mark(&self, center: Pos2, mark: ChangeMark, out: &mut Vec<Shape>) {
        let p = self.palette;
        let size = pill_size(self.sign_scale());
        let rect = self.crisp(Rect::from_center_size(center, size));
        let radius = size.y / 2.0;
        out.push(Shape::Rect(RectShape::filled(
            rect.expand(1.5),
            radius + 1.5,
            p.card_background,
        )));
        out.push(Shape::Rect(RectShape::filled(rect, radius, p.mark(mark))));
        mark_symbol(rect.center(), size.y * 0.24, mark, p.card_background, out);
    }

    /// Pastille creuse « ~ n » : autant de changements plus profonds que le graphe.
    fn draw_inner_change_count(&self, center: Pos2, count: usize, out: &mut Vec<Shape>) {
        let p = self.palette;
        let soft = self.sign_scale();
        let font = FontId::new(11.0 * soft, theme::semibold_font());
        let galley = self
            .painter
            .layout_no_wrap(count.to_string(), font, p.modified);
        let height = pill_size(soft).y;
        let size = vec2(height * 1.1 + galley.size().x + 6.0 * soft, height);
        let rect = self.crisp(Rect::from_center_size(center, size));
        let ring = Stroke::new(self.whole_pixel_width(1.5), p.modified);
        out.push(Shape::Rect(RectShape::new(
            rect,
            height / 2.0,
            p.card_background,
            ring,
            StrokeKind::Inside,
        )));
        let sign_at = pos2(rect.left() + height * 0.62, rect.center().y);
        mark_symbol(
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
    fn anchor_at(&self, rect: Rect, side: Side, kind: NodeKind) -> Pos2 {
        let rect = self.rect(rect);
        let notch = match (side, CardForm::of(kind)) {
            (Side::Left, CardForm::Notch) => NOTCH_DEPTH * self.zoom(),
            _ => 0.0,
        };
        side.at(rect, side.middle_along(rect)) + vec2(notch, 0.0)
    }

    pub fn handle_at(&self, rect: Rect, side: Side, kind: NodeKind) -> Pos2 {
        self.anchor_at(rect, side, kind) + side.normal() * HANDLE_OFFSET
    }

    fn draw_link_handles(
        &self,
        scene: &Scene,
        highlight: &Highlight,
        looks: &[CardLook],
        out: &mut Vec<Shape>,
    ) {
        let Some(i) = highlight.handles else { return };
        let p = self.palette;
        let up = vec2(0.0, -self.lift_height(looks[i]));
        let kind = scene.content.nodes[i].kind();
        let rect = scene.rects[i];
        for side in Side::ALL {
            let edge = side.at(rect, side.middle_along(rect));
            let at =
                self.handle_at(rect, side, kind) + up + self.end_shift(rect, looks[i], Some(&edge));
            let active = highlight.hovered_handle == Some(side);
            let radius = if active { 9.0 } else { 7.0 };
            let (fill, ring, ink) = if active {
                (p.accent, Stroke::NONE, p.on_accent)
            } else {
                (
                    p.card_background,
                    Stroke::new(1.0, p.control_outline),
                    p.secondary_text,
                )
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
            out.push(arrow_head(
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
    pub fn draw_link_in_progress(&self, from: Rect, kind: NodeKind, to: Pos2, valid: bool) {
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
            out.push(arrow_head(to, n, 12.0, 6.0, 1.6, color));
        } else {
            self.draw_dashes(&[start, to + n * 9.0], stroke, 6.0, 4.0, &mut out);
            // Sens interdit, lisible sans la couleur.
            out.push(Shape::circle_filled(to, 9.0, p.card_background));
            out.push(Shape::circle_stroke(to, 8.0, stroke));
            let d = vec2(5.6, 5.6);
            out.push(Shape::line_segment([to - d, to + d], stroke));
        }
        self.painter.extend(out);
    }

    /// Contour du système visé par le lien en cours.
    pub fn draw_target(&self, rect: Rect, kind: NodeKind, valid: bool) {
        let p = self.palette;
        let rect = self.rect(rect);
        let radius = self.corner_radius(RADIUS_CARD);
        let shape = Silhouette::new(kind, self.zoom(), radius, 0.0);
        if valid {
            let halo = Stroke::new(5.0, p.selection_halo());
            let ring = Stroke::new(2.0, p.accent);
            let out = [(2.0, halo), (0.0, ring)];
            let out = out.map(|(gap, ink)| shape.stroked(rect, gap, ink, StrokeKind::Outside));
            self.painter.extend(out);
        } else {
            let mut out = Vec::new();
            let stroke = Stroke::new(2.0, p.error);
            self.draw_dashes(&shape.outline(rect, 4.0), stroke, 6.0, 4.0, &mut out);
            self.painter.extend(out);
        }
    }

    pub fn draw_marquee(&self, rect: Rect) {
        let p = self.palette;
        let stroke = Stroke::new(1.0, p.accent);
        let fill = p.accent.gamma_multiply(0.1);
        self.painter
            .add(RectShape::new(rect, 4.0, fill, stroke, StrokeKind::Inside));
    }

    /// Consigne affichée en bas du graphe pendant une action au clavier ou un lien.
    pub fn draw_hint(&self, text: &str, problem: bool) -> Rect {
        let p = self.palette;
        let color = if problem { p.error } else { p.text };
        let font = FontId::new(13.0, theme::medium_font());
        let width = (self.view.width() - 64.0).max(80.0);
        let galley = self.painter.layout(text.to_owned(), font, color, width);
        let size = galley.size() + vec2(32.0, 16.0);
        // Posée sur le bas, quel que soit son nombre de lignes.
        let middle = self.view.bottom() - 20.0 - size.y / 2.0;
        let center = pos2(self.view.center().x, middle);
        let rect = self.crisp(Rect::from_center_size(center, size));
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
            Stroke::new(1.0, p.separator)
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
fn grow_in(shapes: &mut [Shape], center: Pos2, progress: f32) {
    if progress >= 1.0 {
        return;
    }
    let scale = 0.92 + 0.08 * motion::spring(progress);
    let alpha = motion::ease_out(progress);
    let transform = TSTransform::new(center.to_vec2() * (1.0 - scale), scale);
    for shape in &mut *shapes {
        shape.transform(transform);
    }
    fade_all(shapes, alpha);
}

/// En deçà de cet écart, un texte garde sa taille : étiré de si peu, il ne ferait que baver.
const TEXT_SLACK: f32 = 0.06;

/// Agrandit ou rétrécit des formes autour de `center`.
pub(crate) fn scale_shapes(shapes: &mut [Shape], center: Pos2, scale: f32) {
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
fn spread_shift(points: &[Pos2], start: Vec2, end: Vec2) -> Vec<Vec2> {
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
fn keep_path_start(path: &mut Vec<Pos2>, part: f32) -> Option<Vec2> {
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

/// Rend des formes plus transparentes, texte compris.
pub(crate) fn fade_all(shapes: &mut [Shape], alpha: f32) {
    if alpha >= 1.0 {
        return;
    }
    for shape in shapes {
        if let Shape::Text(text) = shape {
            // Sans recopier la mise en forme du texte.
            text.opacity_factor *= alpha;
        } else {
            adjust_colors(shape, move |color| *color = color.gamma_multiply(alpha));
        }
    }
}

/// Couleur d'un texte ou d'une icône posés par la mise en page.
pub fn tone_color(p: &Palette, tone: Tone) -> Color32 {
    match tone {
        Tone::Ink => p.text,
        Tone::Soft => p.secondary_text,
        Tone::ProjectType => p.project_type,
        Tone::Entry => p.entry,
        Tone::Exit => p.exit,
    }
}

fn pill_size(soft: f32) -> Vec2 {
    vec2(24.0, 16.0) * soft
}

/// « + », « ~ » ou « − », dessiné pour rester net à toute taille.
fn mark_symbol(center: Pos2, radius: f32, mark: ChangeMark, color: Color32, out: &mut Vec<Shape>) {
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
fn arrow_head(tip: Pos2, back: Vec2, length: f32, half: f32, round: f32, color: Color32) -> Shape {
    let wing = back.rot90() * half;
    let corners = [tip, tip + back * length + wing, tip + back * length - wing];
    let points = if round > 0.0 {
        rounded_polygon(&corners, round)
    } else {
        corners.to_vec()
    };
    Shape::convex_polygon(points, color, Stroke::NONE)
}

/// Remplace l'angle `at` par une courbe qui commence et finit à `cut` de lui.
fn push_rounded_corner(
    out: &mut Vec<Pos2>,
    [before, at, after]: [Pos2; 3],
    cut: f32,
    steps: usize,
) {
    let from = at + (before - at).normalized() * cut;
    let to = at + (after - at).normalized() * cut;
    out.extend((0..=steps).map(|k| quadratic(from, at, to, k as f32 / steps as f32)));
}

/// Coins du haut arrondis comme ceux de la carte, pour un entête posé dessus.
fn top_corners(radius: f32) -> CornerRadius {
    let r = radius.round().clamp(0.0, 255.0) as u8;
    CornerRadius {
        nw: r,
        ne: r,
        sw: 0,
        se: 0,
    }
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
        push_rounded_corner(&mut out, [before, at, after], cut, 3);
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
        let steps = ((cut / 2.0).ceil() as usize).clamp(2, 8);
        push_rounded_corner(&mut out, [before, at, after], cut, steps);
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
            let text = endpoint_address(body);
            let named = !node.name.trim().is_empty();
            if named && !text::fits_whole(m, &text, Face::Mono, step, room) {
                (node.name.clone(), Face::Title)
            } else {
                (text, Face::Mono)
            }
        }
        Some(body) if body.kind == SystemKind::Reference => {
            let target = body.reference.as_ref().map(|r| r.name.clone());
            (target.unwrap_or_default(), Face::Title)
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

pub fn bounds_of_points(points: &[Pos2]) -> Rect {
    Rect::from_points(points)
}

/// Milieu du plus long segment.
pub fn middle_of_longest_segment(points: &[Pos2]) -> Pos2 {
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
        let pencil = GraphPainter {
            painter: Painter::new(ctx, egui::LayerId::background(), Rect::EVERYTHING),
            view: Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0)),
            camera: Camera::default(),
            palette: &Palette::LIGHT,
            flagged: &HashSet::new(),
        };
        let path = pencil.rounded_path(&a);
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
        let kind = NodeKind::System(SystemKind::Task);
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
            let kind = NodeKind::System(SystemKind::File);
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
        let shifts = spread_shift(&points, vec2(10.0, 4.0), Vec2::ZERO);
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
        assert_eq!(keep_path_start(&mut path, 0.8), Some(vec2(0.0, 1.0)));
        assert_eq!(path.last(), Some(&pos2(60.0, 20.0)));
        assert_eq!(keep_path_start(&mut whole.clone(), 0.0), None);
    }

    #[test]
    fn appearing_shapes_grow_from_their_center_and_fade_in() {
        let rect = Rect::from_center_size(pos2(50.0, 50.0), vec2(20.0, 20.0));
        let mut shapes = [Shape::rect_filled(rect, 0, Color32::WHITE)];
        grow_in(&mut shapes, rect.center(), 0.0);
        let Shape::Rect(shape) = &shapes[0] else {
            panic!("rectangle")
        };
        assert!(shape.rect.width() < 20.0);
        assert_eq!(shape.rect.center(), rect.center());
        assert_eq!(shape.fill.a(), 0);
    }
}
