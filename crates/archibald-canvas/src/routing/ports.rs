//! Répartition des arrivées et départs le long des côtés.

use super::{Ends, Link};
use crate::geometry::Side;
use egui::emath::Rect;

const GAP: f32 = 20.0;
/// Distance minimale entre une porte et l'angle du nœud.
const CORNER: f32 = 18.0;
/// La même, quand les portes sont nombreuses.
const TIGHT_CORNER: f32 = 14.0;
/// En dessous, deux portes voisines et leurs pointes se confondent.
const TIGHT_GAP: f32 = 10.0;
/// Glissement maximal d'une porte seule sur son côté.
const ROOM: f32 = 16.0;

/// Nombre de portes lisibles sur un côté de cette longueur.
pub(super) fn capacity(length: f32) -> usize {
    ((length - 2.0 * TIGHT_CORNER) / TIGHT_GAP).max(0.0) as usize + 1
}

/// Place les valeurs `desired`, déjà ordonnées, au plus près de leur souhait en les espaçant de
/// `gap` (moins si la place manque) entre `lo` et `hi`.
pub fn spread(desired: &[f32], lo: f32, hi: f32, gap: f32) -> Vec<f32> {
    let n = desired.len();
    if n == 0 {
        return Vec::new();
    }
    let middle = (lo + hi) / 2.0;
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (middle, middle) };
    let gap = if n > 1 {
        gap.min((hi - lo) / (n - 1) as f32)
    } else {
        0.0
    };
    // Régression isotone : les voisins trop serrés forment un bloc centré sur leur moyenne.
    let mut blocks: Vec<(f32, usize)> = Vec::new();
    for (i, d) in desired.iter().enumerate() {
        let mut block = (d - i as f32 * gap, 1);
        while let Some((mean, count)) = blocks.last().copied()
            && mean >= block.0
        {
            blocks.pop();
            let total = count + block.1;
            let sum = mean * count as f32 + block.0 * block.1 as f32;
            block = (sum / total as f32, total);
        }
        blocks.push(block);
    }
    let top = hi - (n - 1) as f32 * gap;
    blocks
        .into_iter()
        .flat_map(|(mean, count)| std::iter::repeat_n(mean, count))
        .enumerate()
        .map(|(i, base)| base.clamp(lo, top.max(lo)) + i as f32 * gap)
        .collect()
}

/// Un bout de lien sur un côté de nœud.
#[derive(Clone, Copy)]
struct Port {
    node: usize,
    side: Side,
    link: usize,
    arriving: bool,
    /// Centre de l'autre nœud le long du côté : range les portes sans croiser les flèches.
    other: f32,
    /// Les deux côtés se font face : une flèche droite est possible.
    facing: bool,
}

impl Port {
    fn slot(self, ends: &mut [Ends]) -> &mut f32 {
        let e = &mut ends[self.link];
        if self.arriving {
            &mut e.end
        } else {
            &mut e.start
        }
    }

    fn at(self, ends: &[Ends]) -> f32 {
        let e = &ends[self.link];
        if self.arriving { e.end } else { e.start }
    }

    fn opposite(self, ends: &[Ends]) -> f32 {
        let e = &ends[self.link];
        if self.arriving { e.start } else { e.end }
    }
}

/// Ajuste `start` et `end` de chaque lien une fois les côtés choisis. Renvoie de combien chacun
/// peut encore glisser sans gêner ses voisins.
pub(super) fn place_ports(rects: &[Rect], links: &[Link], ends: &mut [Ends]) -> Vec<[f32; 2]> {
    let mut ports: Vec<Port> = Vec::with_capacity(links.len() * 2);
    for (i, (link, e)) in links.iter().zip(ends.iter_mut()).enumerate() {
        let (a, b) = (rects[link.from], rects[link.to]);
        // Face à face, la flèche est droite si ses deux bouts tombent à la même hauteur : on part
        // du milieu de la partie commune, puis chaque bout s'aligne à son tour sur l'autre.
        let common = common_middle(a, b, *e);
        let port = |node, side: Side, other: Rect, arriving| Port {
            node,
            side,
            link: i,
            arriving,
            other: if side.is_vertical() {
                other.center().y
            } else {
                other.center().x
            },
            facing: common.is_some(),
        };
        match link.row {
            Some(y) => e.start = a.top() + y,
            None => {
                e.start = common.unwrap_or_else(|| e.from.middle_along(a));
                ports.push(port(link.from, e.from, b, false));
            }
        }
        match link.aim {
            Some(y) if e.to.is_vertical() => e.end = b.top() + y,
            // Les flèches de type se rejoignent près de l'angle, à part des dépendances.
            Some(_) => e.end = e.to.span(b).0 + CORNER,
            None => {
                e.end = common.unwrap_or_else(|| e.to.middle_along(b));
                ports.push(port(link.to, e.to, a, true));
            }
        }
    }
    // Un ordre total, pour un résultat toujours identique.
    ports.sort_unstable_by(|a, b| {
        let key = |p: &Port| (p.node, p.side as u8);
        let place = a.other.total_cmp(&b.other);
        let place = place.then(a.link.cmp(&b.link));
        key(a).cmp(&key(b)).then(place)
    });
    let same_side = |a: &Port, b: &Port| a.node == b.node && a.side == b.side;
    let mut desired = Vec::new();
    for round in 0..3 {
        for members in ports.chunk_by(same_side) {
            let (lo, hi) = members[0].side.span(rects[members[0].node]);
            desired.clear();
            desired.extend(members.iter().map(|p| {
                if round > 0 && p.facing {
                    p.opposite(ends)
                } else {
                    p.at(ends)
                }
            }));
            let crowded = (members.len() - 1) as f32 * GAP > hi - lo - 2.0 * CORNER;
            let inset = if crowded { TIGHT_CORNER } else { CORNER };
            let inset = inset.min((hi - lo) / 2.0);
            if let [wish] = desired[..] {
                *members[0].slot(ends) = wish.clamp(lo + inset, (hi - inset).max(lo + inset));
                continue;
            }
            let placed = spread(&desired, lo + inset, hi - inset, GAP);
            for (port, at) in members.iter().zip(placed) {
                *port.slot(ends) = at;
            }
        }
    }
    let mut rooms = vec![[0.0; 2]; links.len()];
    for members in ports.chunk_by(same_side) {
        let (lo, hi) = members[0].side.span(rects[members[0].node]);
        for (i, port) in members.iter().enumerate() {
            let own = port.at(ends);
            // Chacun garde sa moitié de l'écart, moins de quoi rester distinct.
            let share = |other: &Port| ((other.at(ends) - own).abs() - 8.0) / 2.0;
            let before = i.checked_sub(1).map_or(ROOM, |j| share(&members[j]));
            let after = members.get(i + 1).map_or(ROOM, share);
            let corner = (own - lo).min(hi - own) - TIGHT_CORNER;
            let room = before.min(after).min(corner).clamp(0.0, ROOM);
            rooms[port.link][usize::from(port.arriving)] = room;
        }
    }
    rooms
}

/// Milieu de la partie commune de deux côtés qui se font face.
fn common_middle(a: Rect, b: Rect, e: Ends) -> Option<f32> {
    let ahead = (b.center() - a.center()).dot(e.from.normal());
    if e.from.normal() != -e.to.normal() || ahead <= 0.0 {
        return None;
    }
    let ((lo_a, hi_a), (lo_b, hi_b)) = (e.from.span(a), e.to.span(b));
    let (lo, hi) = (lo_a.max(lo_b) + CORNER, hi_a.min(hi_b) - CORNER);
    (lo <= hi).then_some((lo + hi) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_keeps_wishes_that_fit() {
        assert_eq!(spread(&[10.0, 50.0], 0.0, 100.0, 18.0), [10.0, 50.0]);
    }

    #[test]
    fn spread_separates_equal_wishes_around_their_mean() {
        let placed = spread(&[50.0, 50.0, 50.0], 0.0, 100.0, 10.0);
        assert_eq!(placed, [40.0, 50.0, 60.0]);
    }

    #[test]
    fn spread_stays_inside_and_tightens_when_crowded() {
        let placed = spread(&[100.0; 11], 0.0, 100.0, 18.0);
        assert_eq!(placed.first(), Some(&0.0));
        assert!(placed.iter().all(|p| (0.0..=100.01).contains(p)));
        assert_eq!(spread(&[5.0], 60.0, 40.0, 18.0), [50.0]);
    }
}
