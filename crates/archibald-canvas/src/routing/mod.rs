//! Tracé orthogonal des flèches : choix des côtés, répartition des arrivées, contournement des
//! nœuds, puis écartement des segments superposés.

mod detour;
mod ports;
mod spacing;

use crate::geometry::{RectIndex, Side, segment_hits};
use egui::emath::{Pos2, Rect, pos2};
use ports::{capacity, place_ports};

/// Longueur du segment qui sort perpendiculairement d'un nœud.
const STUB: f32 = 18.0;
/// Distance minimale entre une flèche et un nœud qu'elle longe.
const CLEARANCE: f32 = 6.0;
const BEND_COST: f32 = 45.0;
const HIT_COST: f32 = 900.0;
/// États explorés au plus par les détours d'un tracé complet : un graphe énorme reste tracé vite,
/// quitte à ce que quelques flèches passent sous un nœud.
const FEW: usize = 12;
const DETOUR_BUDGET: usize = 600_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    /// Départ imposé à cette hauteur du nœud (ligne d'un membre) : sort à gauche ou à droite.
    pub row: Option<f32>,
    /// Arrivée imposée à cette hauteur sur les côtés gauche et droit. Les arrivées ainsi
    /// imposées se rejoignent en un seul point.
    pub aim: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub points: Vec<Pos2>,
    pub from: Side,
    pub to: Side,
}

/// Tracé simple : six points au plus, sans allocation.
#[derive(Clone, Copy, Debug)]
struct Path {
    points: [Pos2; 6],
    len: usize,
}

impl Path {
    /// Retire les points confondus ou alignés.
    fn new(points: [Pos2; 6]) -> Self {
        let mut path = Self { points, len: 0 };
        for p in points {
            path.len = push_point(&mut path.points, path.len, p);
        }
        path
    }

    fn as_slice(&self) -> &[Pos2] {
        &self.points[..self.len]
    }
}

/// Côtés et positions des deux bouts d'un lien.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ends {
    from: Side,
    to: Side,
    start: f32,
    end: f32,
}

#[derive(Debug, Default)]
pub struct Router {
    rects: Vec<Rect>,
    links: Vec<Link>,
    /// Côtés préférés de chaque lien, sans regarder l'affluence.
    wishes: Vec<Ends>,
    ends: Vec<Ends>,
    /// Tracés avant écartement, réutilisés tant que leurs extrémités ne bougent pas.
    raw: Vec<Route>,
    pub routes: Vec<Route>,
    /// Tracés modifiés par la dernière mise à jour.
    pub changed: Vec<bool>,
}

impl Router {
    /// Met les tracés à jour. Ne recalcule que ce que les nœuds déplacés ou les liens changés
    /// affectent. Faux si rien n'a changé.
    pub fn update(&mut self, rects: &[Rect], links: &[Link]) -> bool {
        let same_links = self.links == links && self.rects.len() == rects.len();
        if same_links && self.rects == rects {
            return false;
        }
        let moved: Vec<bool> = if same_links {
            self.rects.iter().zip(rects).map(|(a, b)| a != b).collect()
        } else {
            vec![true; rects.len()]
        };
        self.rects = rects.to_vec();
        if !same_links {
            self.links = links.to_vec();
            self.wishes.clear();
            self.ends.clear();
            self.raw.clear();
        }
        let index = RectIndex::new(rects);
        let space = Space {
            rects,
            index: &index,
        };

        for (i, link) in links.iter().enumerate() {
            match self.wishes.get_mut(i) {
                Some(_) if !moved[link.from] && !moved[link.to] => {}
                Some(old) => *old = space.choose_sides(link, |_, _| true),
                None => self.wishes.push(space.choose_sides(link, |_, _| true)),
            }
        }
        let mut ends = self.wishes.clone();
        space.relieve_crowded_sides(links, &mut ends);
        let rooms = place_ports(rects, links, &mut ends);

        let mut budget = DETOUR_BUDGET;
        let mut raw = Vec::with_capacity(links.len());
        // Un déplacement ne touche d'habitude que quelques nœuds : on les compare directement.
        let few: Vec<Rect> = moved_rects(rects, &moved);
        for (i, link) in links.iter().enumerate() {
            let kept = self.raw.get(i).filter(|route| {
                self.ends[i] == ends[i]
                    && !moved[link.from]
                    && !moved[link.to]
                    && !space.crosses(&route.points, &moved, &few)
            });
            raw.push(match kept {
                Some(route) => route.clone(),
                None => space.route(link, ends[i], &mut budget),
            });
        }
        self.ends = ends;
        self.raw = raw;
        let before = std::mem::replace(&mut self.routes, self.raw.clone());
        spacing::spread(&mut self.routes, links, &rooms, &space);
        let routes = self.routes.iter().enumerate();
        self.changed = routes.map(|(i, r)| before.get(i) != Some(r)).collect();
        true
    }
}

/// Les nœuds déplacés, s'ils sont peu nombreux ; vide sinon.
fn moved_rects(rects: &[Rect], moved: &[bool]) -> Vec<Rect> {
    let all = rects.iter().zip(moved).filter(|(_, m)| **m);
    let some: Vec<Rect> = all.map(|(r, _)| *r).take(FEW + 1).collect();
    if some.len() > FEW { Vec::new() } else { some }
}

/// Les nœuds, vus comme des obstacles.
struct Space<'a> {
    rects: &'a [Rect],
    index: &'a RectIndex,
}

impl Space<'_> {
    /// Nombre de nœuds traversés. Les deux nœuds reliés comptent sans marge : la flèche les
    /// touche forcément.
    fn hits(&self, a: Pos2, b: Pos2, link: &Link) -> usize {
        let area = Rect::from_two_pos(a, b).expand(CLEARANCE);
        let mut found = 0;
        // Un nœud à cheval sur plusieurs cases est vu plusieurs fois.
        let mut seen = [usize::MAX; 8];
        self.index.visit(area, |i| {
            let own = i == link.from || i == link.to;
            let margin = if own { -0.5 } else { CLEARANCE };
            if segment_hits(a, b, self.rects[i].expand(margin)) && !seen.contains(&i) {
                seen[found % seen.len()] = i;
                found += 1;
            }
        });
        found
    }

    fn path_hits(&self, points: &[Pos2], link: &Link) -> usize {
        points.windows(2).map(|w| self.hits(w[0], w[1], link)).sum()
    }

    /// Vrai si le tracé passe sur un des nœuds marqués.
    fn crosses(&self, points: &[Pos2], marked: &[bool], few: &[Rect]) -> bool {
        if !few.is_empty() {
            return points.windows(2).any(|w| {
                let hit = |r: &Rect| segment_hits(w[0], w[1], r.expand(CLEARANCE));
                few.iter().any(hit)
            });
        }
        points.windows(2).any(|w| {
            let mut hit = false;
            let area = Rect::from_two_pos(w[0], w[1]).expand(CLEARANCE);
            self.index.visit(area, |i| {
                hit |= marked[i] && segment_hits(w[0], w[1], self.rects[i].expand(CLEARANCE));
            });
            hit
        })
    }

    /// Envoie sur un autre côté les flèches qui ne tiennent pas sur le leur.
    fn relieve_crowded_sides(&self, links: &[Link], ends: &mut [Ends]) {
        // Une flèche de type tient à sa ligne et à l'entête qu'elle vise.
        let is_free = |link: &Link| link.row.is_none() && link.aim.is_none();
        let slot = |node: usize, side: Side| node * 4 + side as usize;
        let mut used = vec![0_isize; self.rects.len() * 4];
        for (link, e) in links.iter().zip(ends.iter()).filter(|(l, _)| is_free(l)) {
            used[slot(link.from, e.from)] += 1;
            used[slot(link.to, e.to)] += 1;
        }
        let room = |used: &[isize], node: usize, side: Side| {
            let (lo, hi) = side.span(self.rects[node]);
            capacity(hi - lo) as isize - used[slot(node, side)]
        };
        let crowded: Vec<(usize, Side)> = (0..self.rects.len())
            .flat_map(|node| Side::ALL.map(|side| (node, side)))
            .filter(|(node, side)| room(&used, *node, *side) < 0)
            .collect();
        for (node, side) in crowded {
            // Les plus décalées d'abord : elles font de toute façon un détour.
            let drift = |i: usize| {
                let link = &links[i];
                let other = if link.from == node {
                    link.to
                } else {
                    link.from
                };
                let d = self.rects[other].center() - self.rects[node].center();
                if side.is_vertical() { d.y } else { d.x }.abs()
            };
            let here = |i: &usize| {
                let (link, e) = (&links[*i], &ends[*i]);
                let leaves = link.from == node && e.from == side;
                is_free(link) && (leaves || link.to == node && e.to == side)
            };
            let mut members: Vec<usize> = (0..links.len()).filter(here).collect();
            members.sort_by(|a, b| drift(*b).total_cmp(&drift(*a)).then(a.cmp(b)));
            for i in members {
                if room(&used, node, side) >= 0 {
                    break;
                }
                let (link, old) = (&links[i], ends[i]);
                let allowed = |from: Side, to: Side| {
                    let ok = |node, side, old| side == old || room(&used, node, side) > 0;
                    let leaves = if link.from == node { from } else { to } != side;
                    leaves && ok(link.from, from, old.from) && ok(link.to, to, old.to)
                };
                let mut pairs = Side::ALL.iter().flat_map(|f| Side::ALL.map(|t| (*f, t)));
                if !pairs.any(|(from, to)| allowed(from, to)) {
                    continue;
                }
                let new = self.choose_sides(link, allowed);
                for (node, was, now) in [(link.from, old.from, new.from), (link.to, old.to, new.to)]
                {
                    used[slot(node, was)] -= 1;
                    used[slot(node, now)] += 1;
                }
                ends[i] = new;
            }
        }
    }

    /// Les meilleurs côtés de départ et d'arrivée parmi ceux que `allowed` accepte.
    fn choose_sides(&self, link: &Link, allowed: impl Fn(Side, Side) -> bool) -> Ends {
        let (a, b) = (self.rects[link.from], self.rects[link.to]);
        let start_sides = if link.row.is_some() {
            &Side::ALL[..2]
        } else {
            &Side::ALL[..]
        };
        let mut options = Vec::with_capacity(16 * 6);
        for &from in start_sides {
            for &to in &Side::ALL {
                if !allowed(from, to) {
                    continue;
                }
                let ends = Ends {
                    from,
                    to,
                    start: link
                        .row
                        .map_or_else(|| from.middle_along(a), |y| a.top() + y),
                    end: match link.aim {
                        Some(y) if to.is_vertical() => b.top() + y,
                        _ => to.middle_along(b),
                    },
                };
                candidates(a, b, ends, |path| {
                    options.push((cost(path.as_slice()), ends, path));
                });
            }
        }
        match self.cheapest(&options, link) {
            Some((ends, ..)) => ends,
            None => Ends {
                from: Side::Right,
                to: Side::Left,
                start: a.center().y,
                end: b.center().y,
            },
        }
    }

    /// Le candidat le moins cher une fois les nœuds traversés comptés, et leur nombre.
    fn cheapest(&self, options: &[(f32, Ends, Path)], link: &Link) -> Option<(Ends, Path, usize)> {
        let mut best: Option<(f32, usize, usize)> = None;
        // Du moins cher au plus cher sans trier : le premier ou le deuxième suffit presque
        // toujours.
        let mut last = (f32::NEG_INFINITY, 0);
        loop {
            let mut next: Option<(f32, usize)> = None;
            for (i, (base, ..)) in options.iter().enumerate() {
                let later = *base > last.0 || (*base == last.0 && i > last.1);
                if later && next.is_none_or(|(b, _)| *base < b) {
                    next = Some((*base, i));
                }
            }
            let Some((base, i)) = next else { break };
            // Plus rien ne peut faire mieux.
            if best.is_some_and(|(c, ..)| base >= c) {
                break;
            }
            last = (base, i);
            let hits = self.path_hits(options[i].2.as_slice(), link);
            let total = base + hits as f32 * HIT_COST;
            if best.is_none_or(|(c, ..)| total < c) {
                best = Some((total, i, hits));
            }
        }
        best.map(|(_, i, hits)| (options[i].1, options[i].2, hits))
    }

    fn route(&self, link: &Link, ends: Ends, budget: &mut usize) -> Route {
        let (a, b) = (self.rects[link.from], self.rects[link.to]);
        let mut options = Vec::with_capacity(8);
        candidates(a, b, ends, |path| {
            options.push((cost(path.as_slice()), ends, path));
        });
        let best = self.cheapest(&options, link);
        let (mut points, hits) = match best {
            Some((_, path, hits)) => (path.as_slice().to_vec(), hits),
            None => (stubs(a, b, ends).to_vec(), 1),
        };
        if hits > 0
            && let Some(path) = detour::find(self, link, ends, budget)
        {
            points = path;
        }
        Route {
            points: simplify(points),
            from: ends.from,
            to: ends.to,
        }
    }
}

fn cost(points: &[Pos2]) -> f32 {
    let length: f32 = points.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    length + BEND_COST * points.len().saturating_sub(2) as f32
}

/// Points de sortie et d'arrivée, et leurs prolongements perpendiculaires.
fn stubs(a: Rect, b: Rect, ends: Ends) -> [Pos2; 4] {
    let (p0, q0) = (ends.from.at(a, ends.start), ends.to.at(b, ends.end));
    let (n, k) = (ends.from.normal(), ends.to.normal());
    // Face à face rapprochés : les deux prolongements se partagent l'espace.
    let gap = (q0 - p0).dot(n);
    let reach = if n == -k && gap > 0.0 {
        STUB.min(gap / 2.0)
    } else {
        STUB
    };
    [p0, p0 + n * reach, q0 + k * reach, q0]
}

/// Tracés simples (droit, L, Z, U) entre deux points, sans regarder les obstacles.
fn candidates(a: Rect, b: Rect, ends: Ends, mut found: impl FnMut(Path)) {
    let [p0, p1, q1, q0] = stubs(a, b, ends);
    let (n, k) = (ends.from.normal(), ends.to.normal());
    let mut seen: [Option<Path>; 9] = [None; 9];
    let mut count = 0;
    let mut add = |[m0, m1]: [Pos2; 2]| {
        let path = Path::new([p0, p1, m0, m1, q1, q0]);
        let points = path.as_slice();
        // Un tracé qui revient sur ses pas n'a pas de sens.
        let reverses = points
            .windows(3)
            .any(|w| (w[1] - w[0]).dot(w[2] - w[1]) < -0.01);
        let known = seen[..count].iter().flatten();
        if !reverses && !known.into_iter().any(|p| p.as_slice() == points) {
            seen[count] = Some(path);
            count += 1;
            found(path);
        }
    };
    add([pos2(q1.x, p1.y); 2]);
    add([pos2(p1.x, q1.y); 2]);
    let via_x = |x: f32| [pos2(x, p1.y), pos2(x, q1.y)];
    if n.x * k.x < 0.0 {
        add(via_x((p1.x + q1.x) / 2.0));
    }
    add(via_x(a.right().max(b.right()) + STUB));
    add(via_x(a.left().min(b.left()) - STUB));
    let via_y = |y: f32| [pos2(p1.x, y), pos2(q1.x, y)];
    if n.y * k.y < 0.0 {
        add(via_y((p1.y + q1.y) / 2.0));
    }
    add(via_y(a.bottom().max(b.bottom()) + STUB));
    add(via_y(a.top().min(b.top()) - STUB));
    if a.bottom() < b.top() {
        add(via_y((a.bottom() + b.top()) / 2.0));
    } else if b.bottom() < a.top() {
        add(via_y((b.bottom() + a.top()) / 2.0));
    }
}

/// Retire les points confondus ou alignés.
fn simplify(mut points: Vec<Pos2>) -> Vec<Pos2> {
    let mut len = 0;
    for i in 0..points.len() {
        let p = points[i];
        len = push_point(&mut points, len, p);
    }
    points.truncate(len);
    points
}

/// Ajoute `p` après les `len` premiers points, sauf s'il n'apporte rien ; renvoie leur nombre.
fn push_point(points: &mut [Pos2], mut len: usize, p: Pos2) -> usize {
    if len > 0 && points[len - 1].distance(p) < 0.01 {
        return len;
    }
    if let [.., a, b] = points[..len] {
        let (u, v) = (b - a, p - b);
        if (u.x * v.y - u.y * v.x).abs() < 0.01 && u.dot(v) > 0.0 {
            len -= 1;
        }
    }
    points[len] = p;
    len + 1
}

#[cfg(test)]
mod tests;
