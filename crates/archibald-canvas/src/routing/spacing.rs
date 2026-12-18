//! Écarte les segments parallèles qui se superposent, pour que chaque flèche reste lisible.
//!
//! Chaque segment dispose d'un couloir : jusqu'où il peut glisser sans toucher un nœud. Les
//! segments trop proches se partagent leurs couloirs, en gardant le plus grand écart possible.

use super::{CLEARANCE, Link, Route, Space};
use egui::emath::{Pos2, Rect, pos2};

/// Écart voulu entre deux flèches, puis ce dont on se contente quand la place manque.
const GAPS: [f32; 4] = [9.0, 7.0, 5.0, 3.5];
const LANE: f32 = GAPS[0];
/// Deux segments bout à bout se confondent encore à cette distance.
const TOUCH: f32 = 4.0;
/// Glissement maximal d'un segment.
const REACH: f32 = 64.0;
/// Trait gardé devant un des deux nœuds reliés, pour que la pointe reste visible.
const OWN_CLEARANCE: f32 = 10.0;

struct Lane {
    route: usize,
    segment: usize,
    /// Coordonnée fixe, puis étendue dans l'autre direction.
    at: f32,
    lo: f32,
    hi: f32,
    /// Ordonne les voies d'un groupe sans créer de croisement.
    order: (i8, f32),
}

impl Lane {
    fn overlaps(&self, other: &Self) -> bool {
        self.lo < other.hi + TOUCH && other.lo < self.hi + TOUCH
    }
}

/// Une ou plusieurs voies qui restent confondues : des flèches de type vers la même classe.
#[derive(Clone)]
struct Track {
    lanes: Vec<usize>,
    bundle: Option<usize>,
    at: f32,
    lo: f32,
    hi: f32,
    /// Couloir.
    min: f32,
    max: f32,
}

impl Track {
    fn is_fixed(&self) -> bool {
        self.max - self.min < 0.01
    }

    /// Les deux traits se confondraient, et on peut y faire quelque chose.
    fn conflicts(&self, other: &Self) -> bool {
        self.lo < other.hi + TOUCH
            && other.lo < self.hi + TOUCH
            && !(self.is_fixed() && other.is_fixed())
    }
}

/// `rooms` : de combien chaque départ et chaque arrivée peut glisser le long de son côté.
pub(super) fn spread(routes: &mut [Route], links: &[Link], rooms: &[[f32; 2]], space: &Space<'_>) {
    for (route, (link, room)) in routes.iter_mut().zip(links.iter().zip(rooms)) {
        straighten(route, link, room, space);
    }
    // Axe 0 : segments verticaux (x fixe) ; 1 : horizontaux.
    for axis in [0, 1] {
        let mut lanes = collect(routes, axis);
        lanes.sort_by(|a, b| a.at.total_cmp(&b.at));
        for group in groups(&lanes) {
            let made: Vec<Track> = (group.iter())
                .map(|&i| {
                    let lane = &lanes[i];
                    let link = &links[lane.route];
                    let (min, max) = corridor(routes, links, rooms, space, lane, axis);
                    Track {
                        lanes: vec![i],
                        bundle: link.aim.map(|_| link.to),
                        at: lane.at,
                        lo: lane.lo,
                        hi: lane.hi,
                        min,
                        max,
                    }
                })
                .collect();
            let stack = |by_order| {
                let mut tracks = made.clone();
                tracks.sort_by(|x, y| {
                    let (i, j) = (x.lanes[0], y.lanes[0]);
                    let (a, b) = (&lanes[i], &lanes[j]);
                    let turn = a.order.0.cmp(&b.order.0);
                    let turn = turn.then(a.order.1.total_cmp(&b.order.1));
                    let near = (a.at / 2.0).round().total_cmp(&(b.at / 2.0).round());
                    let sorted = if by_order { turn } else { near.then(turn) };
                    sorted.then(i.cmp(&j))
                });
                Stack::new(bundle(tracks))
            };
            let by_order = stack(true);
            let (stack, gap) = match by_order.widest_gap() {
                Some(gap) if gap == LANE => (by_order, Some(gap)),
                first => {
                    // L'ordre idéal demande trop de place : celui des positions actuelles ?
                    let by_place = stack(false);
                    match (first, by_place.widest_gap()) {
                        (Some(a), b) if b.is_none_or(|b| b <= a) => (by_order, Some(a)),
                        (_, b) => (by_place, b),
                    }
                }
            };
            for (track, at) in stack.tracks.iter().zip(stack.place(gap)) {
                for &i in &track.lanes {
                    let points = &mut routes[lanes[i].route].points;
                    points[lanes[i].segment][axis] = at;
                    points[lanes[i].segment + 1][axis] = at;
                }
            }
        }
    }
}

/// Un décrochement de quelques unités ressemble à un défaut : on aligne les deux bouts.
fn straighten(route: &mut Route, link: &Link, room: &[f32; 2], space: &Space<'_>) {
    let [a, b, c, d] = route.points[..] else {
        return;
    };
    let axis = usize::from(route.from.is_vertical());
    if (b[axis] - a[axis]).abs() > 0.01 || (d[axis] - c[axis]).abs() > 0.01 {
        return;
    }
    let lo = (a[axis] - room[0]).max(d[axis] - room[1]);
    let hi = (a[axis] + room[0]).min(d[axis] + room[1]);
    if lo > hi {
        return;
    }
    let at = ((a[axis] + d[axis]) / 2.0).clamp(lo, hi);
    let (mut start, mut end) = (a, d);
    start[axis] = at;
    end[axis] = at;
    if space.hits(start, end, link) <= space.path_hits(&route.points, link) {
        route.points = vec![start, end];
    }
}

fn collect(routes: &[Route], axis: usize) -> Vec<Lane> {
    let mut lanes = Vec::with_capacity(routes.len() * 2);
    for (route, r) in routes.iter().enumerate() {
        let p = &r.points;
        for segment in 0..p.len().saturating_sub(1) {
            let (a, b) = (p[segment], p[segment + 1]);
            if (a[axis] - b[axis]).abs() > 0.01 {
                continue;
            }
            let (u, v) = (a[1 - axis], b[1 - axis]);
            lanes.push(Lane {
                route,
                segment,
                at: a[axis],
                lo: u.min(v),
                hi: u.max(v),
                order: lane_order(p, segment, axis),
            });
        }
    }
    lanes
}

/// D'abord le côté d'où viennent et où vont les segments voisins. Puis, entre flèches qui tournent
/// dans le même sens, celle qui part le plus en dehors du virage garde la voie extérieure.
fn lane_order(p: &[Pos2], segment: usize, axis: usize) -> (i8, f32) {
    let (a, b) = (p[segment], p[segment + 1]);
    let side = |v: &Pos2| if v[axis] > a[axis] { 1 } else { -1 };
    let before = segment.checked_sub(1).map(|i| &p[i]);
    let after = p.get(segment + 2);
    let sides = before.map_or(0, side) + after.map_or(0, side);
    let turn = before.map_or(0.0, |v| {
        (a[axis] - v[axis]).signum() * (b[1 - axis] - a[1 - axis]).signum()
    });
    (sides, -turn * a[1 - axis])
}

/// Ensembles d'au moins deux segments proches qui se recouvrent, ou qui se gêneront une fois
/// écartés. `lanes` est trié par position.
fn groups(lanes: &[Lane]) -> Vec<Vec<usize>> {
    let mut parent: Vec<usize> = (0..lanes.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 0..lanes.len() {
        for j in (0..i).rev() {
            if lanes[i].at - lanes[j].at >= LANE - 0.5 {
                break;
            }
            if lanes[i].overlaps(&lanes[j]) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    // Un groupe s'élargit en s'écartant : il absorbe les voies qu'il viendrait toucher.
    let mut sizes = vec![0_usize; lanes.len()];
    for i in 0..lanes.len() {
        sizes[root(&mut parent, i)] += 1;
    }
    let swell: Vec<f32> = (0..lanes.len())
        .map(|i| (sizes[root(&mut parent, i)] - 1) as f32 * LANE / 2.0)
        .map(|half| half.min(REACH))
        .collect();
    for i in 0..lanes.len() {
        for j in (0..i).rev() {
            let apart = lanes[i].at - lanes[j].at;
            if apart >= swell[i] + REACH + LANE {
                break;
            }
            if apart < swell[i] + swell[j] + LANE - 0.5 && lanes[i].overlaps(&lanes[j]) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut slot = vec![usize::MAX; lanes.len()];
    for i in 0..lanes.len() {
        let r = root(&mut parent, i);
        if slot[r] == usize::MAX {
            slot[r] = out.len();
            out.push(Vec::new());
        }
        out[slot[r]].push(i);
    }
    out.retain(|group| group.len() > 1);
    out
}

/// Jusqu'où la voie peut glisser sans toucher un nœud ni retourner un segment voisin.
fn corridor(
    routes: &[Route],
    links: &[Link],
    rooms: &[[f32; 2]],
    space: &Space<'_>,
    lane: &Lane,
    axis: usize,
) -> (f32, f32) {
    let (p, at) = (&routes[lane.route].points, lane.at);
    let last = p.len() - 2;
    match (lane.segment == 0, lane.segment == last) {
        (true, true) => return (at, at),
        (true, false) => {
            let room = rooms[lane.route][0];
            return (at - room, at + room);
        }
        (false, true) => {
            let room = rooms[lane.route][1];
            return (at - room, at + room);
        }
        (false, false) => {}
    }
    let (mut min, mut max) = (at - REACH, at + REACH);
    let place = |u: f32, v: f32| if axis == 0 { pos2(u, v) } else { pos2(v, u) };
    let area = Rect::from_two_pos(place(min, lane.lo), place(max, lane.hi)).expand(CLEARANCE);
    let link = &links[lane.route];
    space.index.visit(area, |i| {
        let r = space.rects[i];
        if r.max[1 - axis] + CLEARANCE <= lane.lo || r.min[1 - axis] - CLEARANCE >= lane.hi {
            return;
        }
        let own = i == link.from || i == link.to;
        let margin = if own { OWN_CLEARANCE } else { CLEARANCE };
        if r.max[axis] <= at + 0.01 {
            min = min.max((r.max[axis] + margin).min(at));
        } else if r.min[axis] >= at - 0.01 {
            max = max.min((r.min[axis] - margin).max(at));
        }
    });
    // Les deux voies parallèles d'un même tracé gardent chacune leur moitié de l'écart.
    let mut keep_from = |other: f32| {
        let share = ((at - other).abs() / 2.0 - 2.0).max(0.0);
        if other < at {
            min = min.max(at - share);
        } else {
            max = max.min(at + share);
        }
    };
    if lane.segment > 1 {
        keep_from(p[lane.segment - 1][axis]);
    }
    if lane.segment + 1 < last {
        keep_from(p[lane.segment + 2][axis]);
    }
    (min, max)
}

/// Réunit en un seul tronc les flèches de type d'un groupe qui visent la même classe.
fn bundle(tracks: Vec<Track>) -> Vec<Track> {
    let mut out: Vec<Track> = Vec::with_capacity(tracks.len());
    for new in tracks {
        if new.bundle.is_none() {
            out.push(new);
            continue;
        }
        let trunk = out.iter_mut().find(|t| {
            let meets = t.lo < new.hi + TOUCH && new.lo < t.hi + TOUCH;
            let common = t.min.max(new.min) <= t.max.min(new.max);
            t.bundle == new.bundle && meets && common
        });
        match trunk {
            Some(t) => {
                t.lanes.extend(new.lanes);
                (t.lo, t.hi) = (t.lo.min(new.lo), t.hi.max(new.hi));
                (t.min, t.max) = (t.min.max(new.min), t.max.min(new.max));
                t.at = t.at.clamp(t.min, t.max);
            }
            None => out.push(new),
        }
    }
    out
}

/// Voies d'un groupe, dans l'ordre, et couples à tenir écartés.
struct Stack {
    tracks: Vec<Track>,
    /// Rangs `(avant, après)`, triés par le second.
    pairs: Vec<(usize, usize)>,
}

impl Stack {
    fn new(tracks: Vec<Track>) -> Self {
        let mut pairs = Vec::with_capacity(tracks.len() * 2);
        for j in 0..tracks.len() {
            let first = pairs.len();
            for i in (0..j).rev() {
                // Déjà tenu par une voie intermédiaire : les couples utiles restent peu nombreux.
                let held = |(k, _): &(usize, usize)| tracks[i].conflicts(&tracks[*k]);
                if tracks[i].conflicts(&tracks[j]) && !pairs[first..].iter().any(held) {
                    pairs.push((i, j));
                }
            }
        }
        Self { tracks, pairs }
    }

    /// Limite haute de chaque voie si toutes les suivantes gardent `gap`.
    fn ceilings(&self, gap: f32) -> Vec<f32> {
        let mut high: Vec<f32> = self.tracks.iter().map(|t| t.max).collect();
        for &(i, j) in self.pairs.iter().rev() {
            high[i] = high[i].min(high[j] - gap);
        }
        high
    }

    /// Le plus grand écart que les couloirs permettent, dans cet ordre.
    fn widest_gap(&self) -> Option<f32> {
        GAPS.into_iter().find(|gap| {
            let mut low: Vec<f32> = self.tracks.iter().map(|t| t.min).collect();
            for &(i, j) in &self.pairs {
                low[j] = low[j].max(low[i] + gap);
            }
            let fits = |(low, t): (&f32, &Track)| *low <= t.max + 0.01;
            low.iter().zip(&self.tracks).all(fits)
        })
    }

    /// Positions au plus près des positions actuelles, dans l'ordre donné et à `gap` les unes des
    /// autres. Sans écart possible partout (`None`), chacun s'écarte autant que son couloir le
    /// permet.
    fn place(&self, gap: Option<f32>) -> Vec<f32> {
        let mut at: Vec<f32> = self.tracks.iter().map(|t| t.at).collect();
        let wanted = gap.unwrap_or(GAPS[2]);
        // Chaque couple trop serré s'écarte de moitié, ce qui garde le groupe centré.
        for _ in 0..60 {
            let mut still = true;
            for &(i, j) in &self.pairs {
                let missing = wanted - (at[j] - at[i]);
                if missing > 0.05 {
                    at[i] = (at[i] - missing / 2.0).max(self.tracks[i].min);
                    at[j] = (at[j] + missing / 2.0).min(self.tracks[j].max);
                    still = false;
                }
            }
            if still {
                return at;
            }
        }
        let Some(gap) = gap else { return at };
        // Ce qui n'a pas convergé est calé au plus juste.
        let high = self.ceilings(gap);
        let mut low: Vec<f32> = self.tracks.iter().map(|t| t.min).collect();
        let mut pairs = self.pairs.iter().peekable();
        for j in 0..at.len() {
            while let Some((i, _)) = pairs.next_if(|(_, k)| *k == j) {
                low[j] = low[j].max(at[*i] + gap);
            }
            at[j] = at[j].min(high[j]).max(low[j]);
        }
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(at: f32, min: f32, max: f32) -> Track {
        Track {
            lanes: Vec::new(),
            bundle: None,
            at,
            lo: 0.0,
            hi: 100.0,
            min,
            max,
        }
    }

    #[test]
    fn coinciding_tracks_spread_around_their_place() {
        let stack = Stack::new(vec![track(50.0, 0.0, 100.0); 3]);
        assert_eq!(stack.widest_gap(), Some(LANE));
        let at = stack.place(Some(LANE));
        for (found, wanted) in at.iter().zip([41.0, 50.0, 59.0]) {
            assert!((found - wanted).abs() < 1.0, "{at:?}");
        }
    }

    #[test]
    fn a_narrow_corridor_tightens_the_gap_but_is_never_left() {
        let stack = Stack::new(vec![track(50.0, 48.0, 68.0); 5]);
        let gap = stack.widest_gap();
        assert_eq!(gap, Some(5.0));
        let at = stack.place(gap);
        assert!(at.iter().all(|x| (48.0..=68.0).contains(x)), "{at:?}");
        assert!(at.windows(2).all(|w| w[1] - w[0] > 4.9), "{at:?}");
        assert_eq!(
            Stack::new(vec![track(50.0, 50.0, 52.0); 3]).widest_gap(),
            None
        );
    }

    #[test]
    fn a_fixed_track_pushes_the_other_one_away() {
        let stack = Stack::new(vec![track(50.0, 50.0, 50.0), track(50.0, 0.0, 100.0)]);
        let at = stack.place(Some(LANE));
        assert!(at[0] == 50.0 && (at[1] - 59.0).abs() < 0.1, "{at:?}");
    }
}
