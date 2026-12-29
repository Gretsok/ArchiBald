//! Le graphe prêt à dessiner, mémorisé d'une image à l'autre et recalculé seulement quand le
//! projet, la langue ou un nœud déplacé l'exige.

use crate::{
    ChangeMark,
    content::{Content, EdgeKind, NodeBody, single_line},
    geometry::{
        Cells, RectIndex, Side, clamp_position, distance_to_polyline, notch_depth, segment_hits,
    },
    layout::{CLASS_NAME_MIDDLE, Face, Measure, NOTCH_DEPTH, NodeLayout, elide, layout_node},
    marks::Marks,
    paint::middle_of_longest_segment,
    routing::{Link, Route, Router},
    text::NodeText,
};
use archibald_core::{DependencyId, EntityId, NodeId, Position, Project, SystemId};
use archibald_i18n::Lang;
use egui::emath::{Pos2, Rect, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};

pub const LABEL_SIZE: f32 = 12.0;
/// Hauteur réservée à une ligne de texte sur une flèche.
const LABEL_HEIGHT: f32 = 16.0;
/// Les textes des flèches sont écrits en demi-gras.
pub const LABEL_FACE: Face = Face::Medium;

/// Texte posé sur une flèche, dans une pastille qui en interrompt le trait.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub rect: Rect,
    pub text: String,
    pub elided: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypeArrow {
    pub from: usize,
    pub to: usize,
    /// `from` implémente (ou étend) `to`, au lieu d'en citer le type.
    pub implements: bool,
}

pub struct Scene {
    pub graph: SystemId,
    lang: Lang,
    project: Project,
    pub content: Content,
    pub layouts: Vec<NodeLayout>,
    pub rects: Vec<Rect>,
    pub texts: Vec<NodeText>,
    /// Par dépendance affichée, dans l'ordre de `content.edges`.
    pub labels: Vec<Option<Label>>,
    /// Où poser le signe d'une dépendance sans texte, calculé seulement s'il y en a un à poser.
    signs: Vec<Option<Pos2>>,
    signed: Vec<bool>,
    /// Flèches de type, une seule par couple (ligne, cible).
    pub types: Vec<TypeArrow>,
    links: Vec<Link>,
    router: Router,
    ranks: HashMap<NodeId, usize>,
    is_stale: bool,
    /// Changements relus, ramenés aux éléments de la scène.
    pub marks: Marks,
    changes: HashMap<EntityId, ChangeMark>,
    are_marks_stale: bool,
    /// Change à chaque reconstruction : la liste des nœuds a pu changer.
    pub generation: u64,
    /// Change aussi à chaque aperçu : une carte a pu changer de place.
    pub revision: u64,
    /// Cartes que la dernière reconstruction a retirées de ce graphe, telles qu'elles étaient.
    pub departed: Option<Box<Scene>>,
}

impl Scene {
    pub fn new(project: &Project, graph: SystemId, lang: Lang, m: &mut dyn Measure) -> Self {
        let mut scene = Self::empty(project.clone(), graph, lang);
        scene.rebuild(m, None);
        scene
    }

    fn empty(project: Project, graph: SystemId, lang: Lang) -> Self {
        Self {
            graph,
            lang,
            project,
            content: Content::default(),
            layouts: Vec::new(),
            rects: Vec::new(),
            texts: Vec::new(),
            labels: Vec::new(),
            signs: Vec::new(),
            signed: Vec::new(),
            types: Vec::new(),
            links: Vec::new(),
            router: Router::default(),
            ranks: HashMap::new(),
            is_stale: false,
            marks: Marks::default(),
            changes: HashMap::new(),
            are_marks_stale: true,
            generation: 0,
            revision: 0,
            departed: None,
        }
    }

    /// Reprend le projet s'il a changé. Vrai si la scène a été reconstruite.
    pub fn refresh(
        &mut self,
        project: &Project,
        graph: SystemId,
        lang: Lang,
        m: &mut dyn Measure,
    ) -> bool {
        let same = self.graph == graph && self.lang == lang && self.project == *project;
        if same && !self.is_stale {
            return false;
        }
        let old = (!same).then(|| std::mem::replace(&mut self.project, project.clone()));
        let old = old.filter(|_| self.graph == graph);
        self.graph = graph;
        self.lang = lang;
        self.is_stale = false;
        self.rebuild(m, old);
        true
    }

    /// Force une relecture du projet à la prochaine image : l'aperçu local d'un déplacement
    /// s'efface alors devant la position réelle, acceptée ou non.
    pub fn reload_next_frame(&mut self) {
        self.is_stale = true;
    }

    pub fn set_marks(&mut self, changes: &HashMap<EntityId, ChangeMark>) {
        if !self.are_marks_stale && self.changes == *changes {
            return;
        }
        self.are_marks_stale = false;
        self.changes.clone_from(changes);
        self.marks = Marks::new(&self.project, self.graph, &self.content, changes);
    }

    /// `old` : ce que montrait ce même graphe, si le projet vient de changer.
    fn rebuild(&mut self, m: &mut dyn Measure, old: Option<Project>) {
        self.are_marks_stale = true;
        self.generation += 1;
        self.revision += 1;
        let unnamed = self.lang.tr("common.unnamed");
        let content = Content::new(&self.project, self.graph, unnamed);
        let layouts: Vec<NodeLayout> = content
            .nodes
            .iter()
            .map(|n| layout_node(n, self.lang, m))
            .collect();
        // Les textes déjà mis en forme restent valables pour les nœuds inchangés.
        let texts = content.nodes.iter().zip(&layouts).map(|(node, layout)| {
            let old = *self.ranks.get(&node.id)?;
            let same = self.layouts[old] == *layout && self.content.nodes[old].name == node.name;
            same.then(|| std::mem::take(&mut self.texts[old]))
        });
        let texts = texts.map(Option::unwrap_or_default).collect();
        self.departed = old.and_then(|old| self.take_departed(old, &content));
        self.texts = texts;
        let nodes = content.nodes.iter();
        self.ranks = nodes.enumerate().map(|(i, n)| (n.id, i)).collect();
        self.rects = content
            .nodes
            .iter()
            .zip(&layouts)
            .map(|(n, l)| Rect::from_min_size(clamp_position(n.position.x, n.position.y), l.size))
            .collect();

        self.links = content
            .edges
            .iter()
            .map(|e| Link {
                from: e.from,
                to: e.to,
                row: None,
                aim: None,
            })
            .collect();
        self.types.clear();
        for ty in &content.types {
            let link = Link {
                from: ty.from,
                to: ty.to,
                row: layouts[ty.from].anchor(ty.member),
                aim: Some(match content.nodes[ty.to].body {
                    NodeBody::Class(_) => CLASS_NAME_MIDDLE,
                    NodeBody::System(_) => CLASS_NAME_MIDDLE + 10.0,
                }),
            };
            if !self.links[content.edges.len()..].contains(&link) {
                self.links.push(link);
                self.types.push(TypeArrow {
                    from: ty.from,
                    to: ty.to,
                    implements: matches!(ty.member, EntityId::Class(_)),
                });
            }
        }
        self.content = content;
        self.layouts = layouts;
        self.router.update(&self.rects, &self.links);
        self.labels.clear();
        self.place_labels(m);
    }

    /// Détache les cartes absentes du nouveau contenu, dans une scène à elles : on peut encore les
    /// peindre pendant qu'elles s'effacent.
    fn take_departed(&mut self, old: Project, content: &Content) -> Option<Box<Self>> {
        let stays: HashSet<NodeId> = content.nodes.iter().map(|n| n.id).collect();
        let gone: Vec<usize> = (0..self.content.nodes.len())
            .filter(|i| !stays.contains(&self.content.nodes[*i].id))
            .collect();
        if gone.is_empty() {
            return None;
        }
        let mut scene = Self::empty(old, self.graph, self.lang);
        for i in gone {
            scene.content.nodes.push(self.content.nodes[i].clone());
            scene.layouts.push(self.layouts[i].clone());
            scene.rects.push(self.rects[i]);
            scene.texts.push(std::mem::take(&mut self.texts[i]));
        }
        Some(Box::new(scene))
    }

    /// Aperçu local : déplace des nœuds sans toucher au projet, et retrace les flèches.
    pub fn preview(
        &mut self,
        moves: impl IntoIterator<Item = (NodeId, Pos2)>,
        m: &mut dyn Measure,
    ) {
        self.revision += 1;
        for (id, at) in moves {
            if let Some(i) = self.rank(id) {
                let at = clamp_position(at.x, at.y);
                self.rects[i] = Rect::from_min_size(at, self.rects[i].size());
                self.content.nodes[i].position = Position::new(at.x, at.y);
            }
        }
        if self.router.update(&self.rects, &self.links) {
            self.place_labels(m);
        }
    }

    pub fn rank(&self, id: NodeId) -> Option<usize> {
        self.ranks.get(&id).copied()
    }

    pub fn rect_of(&self, id: NodeId) -> Option<Rect> {
        self.rank(id).map(|i| self.rects[i])
    }

    pub fn bounds(&self) -> Option<Rect> {
        self.rects.iter().copied().reduce(Rect::union)
    }

    /// Où regarder quand tout ne tient pas dans la vue : le nœud le plus proche de la médiane, donc
    /// là où sont la plupart des nœuds.
    pub fn densest_center(&self) -> Option<Pos2> {
        let median = |axis: usize| {
            let mut all: Vec<f32> = self.rects.iter().map(|r| r.center()[axis]).collect();
            all.sort_by(f32::total_cmp);
            all.get(all.len() / 2).copied()
        };
        let middle = pos2(median(0)?, median(1)?);
        let centers = self.rects.iter().map(|r| r.center());
        centers.min_by(|a, b| a.distance(middle).total_cmp(&b.distance(middle)))
    }

    /// Tracé de la dépendance affichée au rang `edge`.
    pub fn edge_route(&self, edge: usize) -> &Route {
        &self.router.routes[edge]
    }

    pub fn type_route(&self, arrow: usize) -> &Route {
        &self.router.routes[self.content.edges.len() + arrow]
    }

    /// De combien la carte `i` rentre sur son côté gauche à la hauteur `y` : l'encoche d'un point
    /// de sortie, rien ailleurs.
    fn notch_at(&self, i: usize, y: f32) -> f32 {
        if self.content.nodes[i].kind().is_exit_point() {
            notch_depth(self.rects[i], NOTCH_DEPTH, y)
        } else {
            0.0
        }
    }

    /// De combien le départ et l'arrivée d'un tracé s'avancent dans une encoche pour toucher la
    /// carte : le tracé, lui, s'arrête au rectangle du nœud.
    fn end_notches(&self, from: usize, to: usize, route: &Route) -> (f32, f32) {
        let end = |node, side, p: Option<&Pos2>| match (side, p) {
            (Side::Left, Some(p)) => self.notch_at(node, p.y),
            _ => 0.0,
        };
        (
            end(from, route.from, route.points.first()),
            end(to, route.to, route.points.last()),
        )
    }

    pub fn edge_notches(&self, edge: usize) -> (f32, f32) {
        let e = &self.content.edges[edge];
        self.end_notches(e.from, e.to, self.edge_route(edge))
    }

    pub fn type_notches(&self, arrow: usize) -> (f32, f32) {
        let a = self.types[arrow];
        self.end_notches(a.from, a.to, self.type_route(arrow))
    }

    pub fn direct_edge(&self, id: DependencyId) -> Option<usize> {
        let is = |kind: &EdgeKind| matches!(kind, EdgeKind::Direct { id: d, .. } if *d == id);
        self.content.edges.iter().position(|e| is(&e.kind))
    }

    /// Le nœud sous `p` ; parmi ceux qui se recouvrent, celui dessiné au-dessus.
    pub fn node_at(&self, p: Pos2, on_top: impl Fn(NodeId) -> bool) -> Option<usize> {
        // L'encoche d'un point de sortie est du vide : on y vise la flèche qui s'y loge.
        let under = |i: &usize| {
            let rect = self.rects[*i];
            rect.contains(p) && p.x - rect.left() >= self.notch_at(*i, p.y)
        };
        let all = || (0..self.rects.len()).rev().filter(under);
        all()
            .find(|i| on_top(self.content.nodes[*i].id))
            .or_else(|| all().next())
    }

    pub fn edge_at(&self, p: Pos2, tolerance: f32) -> Option<usize> {
        (0..self.content.edges.len())
            .map(|i| {
                let on_label = self.labels[i].as_ref().is_some_and(|l| l.rect.contains(p));
                let points = &self.edge_route(i).points;
                let mut distance = distance_to_polyline(p, points);
                // Le bout logé dans une encoche se vise aussi.
                let (from, to) = self.edge_notches(i);
                for (end, notch) in [(points.first(), from), (points.last(), to)] {
                    if let (Some(end), true) = (end, notch > 0.0) {
                        let inside = [*end, *end + vec2(notch, 0.0)];
                        distance = distance.min(distance_to_polyline(p, &inside));
                    }
                }
                (i, if on_label { 0.0 } else { distance })
            })
            .filter(|(_, d)| *d <= tolerance)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Où poser le signe (changement, signalement) d'une dépendance sans texte.
    pub fn sign_position(&self, edge: usize) -> Pos2 {
        let found = self.signs.get(edge).copied().flatten();
        found.unwrap_or_else(|| middle_of_longest_segment(&self.edge_route(edge).points))
    }

    /// Donne à chaque signe un endroit où il ne cache ni un nœud, ni une autre flèche, ni un autre
    /// signe.
    pub fn place_signs(&mut self, flagged: impl Fn(&EdgeKind) -> bool) {
        let edges = self.content.edges.iter().enumerate();
        let signed: Vec<bool> = edges
            .map(|(i, e)| {
                self.labels[i].is_none() && (self.marks.of_edge(i).is_some() || flagged(&e.kind))
            })
            .collect();
        if signed == self.signed && self.signs.len() == signed.len() {
            return;
        }
        let obstacles = Obstacles::new(&self.router.routes, &self.rects);
        let mut placed = PlacedLabels::default();
        for label in self.labels.iter().flatten() {
            // Le texte porte ses propres signes sur sa gauche.
            let mut rect = label.rect;
            rect.min.x -= 30.0;
            placed.add(rect);
        }
        let mut signs = vec![None; signed.len()];
        for i in (0..signed.len()).filter(|i| signed[*i]) {
            let mut segments: Vec<&[Pos2]> = self.edge_route(i).points.windows(2).collect();
            let length = |w: &[Pos2]| w[0].distance(w[1]);
            segments.sort_by(|a, b| length(b).total_cmp(&length(a)));
            let spots = || {
                segments.iter().flat_map(|w| {
                    let steps = [0.5, 0.4, 0.6, 0.3, 0.7, 0.2, 0.8].into_iter();
                    steps.map(move |t| w[0].lerp(w[1], t))
                })
            };
            let sheet = |p: Pos2| Rect::from_center_size(p, vec2(34.0, 20.0));
            let apart = |p: &Pos2| !placed.touches(sheet(*p));
            let clear = spots().find(|p| apart(p) && obstacles.is_free(sheet(*p), i));
            let found = clear.or_else(|| spots().find(apart));
            if let Some(p) = found {
                placed.add(sheet(p));
            }
            signs[i] = found;
        }
        self.signs = signs;
        self.signed = signed;
    }

    /// Place le texte de chaque dépendance sur un segment où il ne couvre ni nœud, ni autre
    /// flèche, ni autre texte. Sans place, il reste lisible au survol. Pendant un déplacement, les
    /// textes des flèches inchangées restent où ils sont tant qu'ils ne gênent pas.
    fn place_labels(&mut self, m: &mut dyn Measure) {
        self.signs.clear();
        let routes = &self.router.routes;
        let obstacles = Obstacles::new(routes, &self.rects);
        let mut placed = PlacedLabels::default();
        let old = std::mem::take(&mut self.labels);
        let mut labels = Vec::with_capacity(self.content.edges.len());
        for (i, edge) in self.content.edges.iter().enumerate() {
            let text = match &edge.kind {
                EdgeKind::Direct { description, .. } => single_line(description),
                EdgeKind::Grouped(list) if list.len() > 1 => format!("×{}", list.len()),
                EdgeKind::Grouped(_) => String::new(),
            };
            if text.is_empty() {
                labels.push(None);
                continue;
            }
            let is_free =
                |rect: Rect| !placed.touches(rect.expand(2.0)) && obstacles.is_free(rect, i);
            let kept = old.get(i).filter(|_| !self.router.changed[i]);
            let label = match kept {
                Some(None) => None,
                Some(Some(label)) if is_free(label.rect) => Some(label.clone()),
                _ => place_label(&routes[i].points, &text, m, is_free),
            };
            if let Some(label) = &label {
                placed.add(label.rect);
            }
            labels.push(label);
        }
        self.labels = labels;
    }
}

/// Nœuds et flèches, pour savoir si un texte ou un signe les couvrirait.
struct Obstacles<'a> {
    rects: &'a [Rect],
    nodes: RectIndex,
    /// Flèche et emprise de chaque segment.
    segments: Vec<(usize, Rect)>,
    lines: RectIndex,
}

impl<'a> Obstacles<'a> {
    fn new(routes: &[Route], rects: &'a [Rect]) -> Self {
        let segments: Vec<(usize, Rect)> = routes
            .iter()
            .enumerate()
            .flat_map(|(i, r)| r.points.windows(2).map(move |w| (i, w)))
            .map(|(i, w)| (i, Rect::from_two_pos(w[0], w[1])))
            .collect();
        let boxes: Vec<Rect> = segments.iter().map(|(_, r)| *r).collect();
        Self {
            rects,
            nodes: RectIndex::new(rects),
            lines: RectIndex::new(&boxes),
            segments,
        }
    }

    /// Vrai si `rect`, posé sur la flèche `own`, ne couvre ni nœud ni autre flèche.
    fn is_free(&self, rect: Rect, own: usize) -> bool {
        let mut free = true;
        self.nodes.visit(rect, |n| {
            free &= !self.rects[n].expand(3.0).intersects(rect);
        });
        self.lines.visit(rect, |s| {
            let (owner, b) = self.segments[s];
            free &= owner == own || !segment_hits(b.min, b.max, rect.expand(2.5));
        });
        free
    }
}

/// Textes déjà posés, rangés par case pour ne comparer que les voisins.
#[derive(Default)]
struct PlacedLabels(Cells<Vec<Rect>>);

impl PlacedLabels {
    fn cells(rect: Rect) -> impl Iterator<Item = (i32, i32)> {
        const CELL: f32 = 256.0;
        let at = |v: f32| (v / CELL).floor() as i32;
        let rows = at(rect.top())..=at(rect.bottom());
        (at(rect.left())..=at(rect.right())).flat_map(move |x| rows.clone().map(move |y| (x, y)))
    }

    fn add(&mut self, rect: Rect) {
        for cell in Self::cells(rect) {
            self.0.entry(cell).or_default().push(rect);
        }
    }

    fn touches(&self, rect: Rect) -> bool {
        let mut near = Self::cells(rect).filter_map(|cell| self.0.get(&cell));
        near.any(|list| list.iter().any(|r| r.intersects(rect)))
    }
}

fn place_label(
    points: &[Pos2],
    text: &str,
    m: &mut dyn Measure,
    is_free: impl Fn(Rect) -> bool,
) -> Option<Label> {
    const PAD: f32 = 8.0;
    /// Trait laissé visible de chaque côté du texte.
    const TAIL: f32 = 14.0;
    const MAX: f32 = 220.0;
    const MIN: f32 = 56.0;
    let full = m.width(text, LABEL_FACE, LABEL_SIZE) + 1.0;
    let natural = full.min(MAX + 1.0);
    let mut segments: Vec<(Pos2, Pos2)> = points.windows(2).map(|w| (w[0], w[1])).collect();
    // Les segments horizontaux d'abord, du plus long au plus court.
    segments.sort_by(|a, b| {
        let key = |(p, q): &(Pos2, Pos2)| ((q.x - p.x).abs(), (q.y - p.y).abs());
        key(b)
            .partial_cmp(&key(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for (a, b) in segments {
        let along = b - a;
        let horizontal = along.x.abs() > along.y.abs();
        let room = if horizontal {
            along.x.abs() - 2.0 * (PAD + TAIL)
        } else if along.y.abs() >= LABEL_HEIGHT + 2.0 * TAIL {
            f32::INFINITY
        } else {
            0.0
        };
        let width = natural.min(room);
        if width < natural.min(MIN) {
            continue;
        }
        let spot = |size: Vec2| {
            [0.5, 0.35, 0.65, 0.2, 0.8].into_iter().find_map(|t| {
                let rect = Rect::from_center_size(a + along * t, size);
                let reach = if horizontal { size.x } else { size.y } / 2.0 + TAIL - 0.5;
                let to_ends = along.length() * f32::min(t, 1.0 - t);
                (to_ends >= reach && is_free(rect)).then_some(rect)
            })
        };
        // Trop long pour une ligne : deux lignes plutôt qu'un texte abrégé, si la place est libre.
        if full > width
            && let Some((lines, elided)) = two_lines(text, room.min(MAX), m)
        {
            let widest = lines.iter().map(|l| m.width(l, LABEL_FACE, LABEL_SIZE));
            let inner = (widest.fold(0.0, f32::max) + 1.0).min(width);
            if let Some(rect) = spot(vec2(inner + 2.0 * PAD, 2.0 * LABEL_HEIGHT)) {
                let text = lines.join("\n");
                return Some(Label { rect, text, elided });
            }
        }
        if let Some(rect) = spot(vec2(width + 2.0 * PAD, LABEL_HEIGHT)) {
            let (text, elided) = elide(text, LABEL_FACE, LABEL_SIZE, width, m);
            return Some(Label { rect, text, elided });
        }
    }
    None
}

/// Coupe `text` à une espace en deux lignes de `max` au plus, la première aussi remplie que
/// possible ; chaque ligne n'est abrégée que si elle ne tient pas. Rien pour un seul mot : deux
/// lignes n'en montreraient pas davantage.
fn two_lines(text: &str, max: f32, m: &mut dyn Measure) -> Option<([String; 2], bool)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    let fits = |m: &mut dyn Measure, k: usize| {
        m.width(&words[..k].join(" "), LABEL_FACE, LABEL_SIZE) <= max
    };
    let split = (2..words.len())
        .take_while(|k| fits(m, *k))
        .last()
        .unwrap_or(1);
    let (first, cut_first) = elide(&words[..split].join(" "), LABEL_FACE, LABEL_SIZE, max, m);
    let (second, cut_second) = elide(&words[split..].join(" "), LABEL_FACE, LABEL_SIZE, max, m);
    Some(([first, second], cut_first || cut_second))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::Fixed;
    use archibald_core::{Dependency, System};

    fn project(description: &str, distance: f32) -> (Project, [SystemId; 2], DependencyId) {
        placed(description, vec2(distance, 0.0))
    }

    fn placed(description: &str, offset: Vec2) -> (Project, [SystemId; 2], DependencyId) {
        let root = System::new(None, "P", Position::default());
        let a = System::new(Some(root.id), "A", Position::new(0.0, 0.0));
        let b = System::new(Some(root.id), "B", Position::new(offset.x, offset.y));
        let d = Dependency {
            id: DependencyId::new(),
            from: a.id,
            to: b.id,
            description: description.into(),
            linked: Vec::new(),
        };
        let (ids, id) = ([a.id, b.id], d.id);
        let project = Project::from_entities([root.into(), a.into(), b.into(), d.into()]);
        (project.expect("one root"), ids, id)
    }

    fn scene(project: &Project) -> Scene {
        Scene::new(project, project.root(), Lang::Fr, &mut Fixed)
    }

    #[test]
    fn nothing_is_rebuilt_while_the_project_is_the_same() {
        let (project, ..) = project("", 400.0);
        let mut scene = scene(&project);
        let root = project.root();
        assert!(!scene.refresh(&project, root, Lang::Fr, &mut Fixed));
        assert!(scene.refresh(&project, root, Lang::En, &mut Fixed));
        scene.reload_next_frame();
        assert!(scene.refresh(&project, root, Lang::En, &mut Fixed));
    }

    #[test]
    fn a_preview_moves_the_arrow_and_vanishes_when_expired() {
        let (project, [a, _], _) = project("", 400.0);
        let mut scene = scene(&project);
        let before = scene.edge_route(0).clone();
        scene.preview([(NodeId::System(a), pos2(0.0, 320.0))], &mut Fixed);
        assert_ne!(*scene.edge_route(0), before);
        scene.reload_next_frame();
        scene.refresh(&project, project.root(), Lang::Fr, &mut Fixed);
        assert_eq!(*scene.edge_route(0), before);
    }

    #[test]
    fn a_description_is_written_on_the_arrow_when_there_is_room() {
        let (wide, ..) = project("débite la carte", 500.0);
        let label = scene(&wide).labels[0].clone().expect("a label");
        assert_eq!(label.text, "débite la carte");
        let (narrow, ..) = project("débite la carte", 240.0);
        assert_eq!(scene(&narrow).labels[0], None);
    }

    #[test]
    fn a_description_too_long_for_one_line_takes_two() {
        // 6 px par caractère : 28 caractères ne tiennent pas sur une ligne entre ces deux nœuds.
        let (short, ..) = project("encaisser la commande client", 340.0);
        let label = scene(&short).labels[0].clone().expect("a label");
        assert_eq!(label.text, "encaisser la\ncommande client");
        assert!(!label.elided);
        assert!(label.rect.height() >= 2.0 * LABEL_HEIGHT);
        // Chaque ligne n'est abrégée que si elle ne tient pas.
        let (long, ..) = project("encaisser la commande client immédiatement", 340.0);
        let label = scene(&long).labels[0].clone().expect("a label");
        let lines: Vec<&str> = label.text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "encaisser la");
        assert!(lines[1].ends_with('…'), "{lines:?}");
        assert!(label.elided);
    }

    #[test]
    fn a_vertical_arrow_also_takes_two_lines() {
        let text = "encaisser la commande client puis prévenir le service des expéditions";
        let (tall, ..) = placed(text, vec2(0.0, 500.0));
        let label = scene(&tall).labels[0].clone().expect("a label");
        assert_eq!(label.text.lines().count(), 2, "{label:?}");
        assert!(label.rect.height() >= 2.0 * LABEL_HEIGHT);
    }

    #[test]
    fn labels_never_cover_each_other_nor_nodes() {
        let root = System::new(None, "P", Position::default());
        let mut entities = vec![];
        let hub = System::new(Some(root.id), "Hub", Position::new(0.0, 0.0));
        for k in 0..6 {
            let other = System::new(
                Some(root.id),
                "N",
                Position::new(400.0, k as f32 * 140.0 - 350.0),
            );
            entities.push(
                Dependency {
                    id: DependencyId::new(),
                    from: hub.id,
                    to: other.id,
                    description: "encaisser la commande client".into(),
                    linked: Vec::new(),
                }
                .into(),
            );
            entities.push(other.into());
        }
        entities.extend([root.into(), hub.into()]);
        let project = Project::from_entities(entities).expect("one root");
        let scene = scene(&project);
        let rects: Vec<Rect> = scene.labels.iter().flatten().map(|l| l.rect).collect();
        assert!(!rects.is_empty());
        for (i, a) in rects.iter().enumerate() {
            assert!(scene.rects.iter().all(|n| !n.intersects(*a)), "{a:?}");
            for b in &rects[i + 1..] {
                assert!(!a.intersects(*b), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn an_arrow_reaches_the_bottom_of_the_notch_and_is_found_there() {
        let root = System::new(None, "P", Position::default());
        let a = System::new(Some(root.id), "A", Position::default());
        let mut file = System::new(Some(root.id), "Facturer", Position::new(500.0, 0.0));
        file.kind = archibald_core::SystemKind::File;
        let dependency = Dependency {
            id: DependencyId::new(),
            from: a.id,
            to: file.id,
            description: String::new(),
            linked: Vec::new(),
        };
        let (target, id) = (NodeId::System(file.id), dependency.id);
        let entities = [root.into(), a.into(), file.into(), dependency.into()];
        let project = Project::from_entities(entities).expect("one root");
        let scene = scene(&project);
        let rect = scene.rect_of(target).expect("le fichier");
        let (from, to) = scene.edge_notches(0);
        let end = *scene.edge_route(0).points.last().expect("une arrivée");
        assert_eq!((from, end.x), (0.0, rect.left()));
        assert!(to > NOTCH_DEPTH * 0.5 && to <= NOTCH_DEPTH, "{to}");
        // Dans l'encoche : la flèche, pas la carte.
        let inside = end + vec2(to / 2.0, 0.0);
        assert_eq!(scene.node_at(inside, |_| false), None);
        assert_eq!(scene.edge_at(inside, 1.0), scene.direct_edge(id));
        // Au-delà, et près des coins : la carte.
        for p in [
            end + vec2(NOTCH_DEPTH + 1.0, 0.0),
            rect.left_top() + vec2(3.0, 2.0),
            rect.left_bottom() + vec2(3.0, -2.0),
        ] {
            assert_eq!(scene.node_at(p, |_| false), scene.rank(target), "{p:?}");
        }
    }

    #[test]
    fn arrows_and_nodes_are_found_under_the_pointer() {
        let (project, [a, _], id) = project("", 500.0);
        let scene = scene(&project);
        assert_eq!(
            scene.node_at(pos2(10.0, 10.0), |_| false),
            scene.rank(NodeId::System(a))
        );
        let middle = scene.edge_route(0).points[0] + vec2(40.0, 3.0);
        assert_eq!(scene.edge_at(middle, 5.0), scene.direct_edge(id));
        assert_eq!(scene.edge_at(middle + vec2(0.0, 30.0), 5.0), None);
    }
}
