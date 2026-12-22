//! Placement des nouveaux nœuds d'un graphe. Logique pure : les nœuds existants ne bougent
//! jamais, les dépendances vont de gauche à droite autant que possible.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    fn right(&self) -> f32 {
        self.x + self.width
    }

    fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// Vrai si les deux nœuds se touchent ou sont à moins de `gap` l'un de l'autre.
    fn closer_than(&self, other: &Self, gap: f32) -> bool {
        self.x < other.right() + gap
            && other.x < self.right() + gap
            && self.y < other.bottom() + gap
            && other.y < self.bottom() + gap
    }
}

/// Assez large pour que les flèches et leur sens restent lisibles.
const COLUMN_GAP: f32 = 120.0;
const ROW_GAP: f32 = 48.0;
/// Les nœuds sans aucun lien sont rangés en lignes de cette longueur.
const GRID_COLUMNS: usize = 4;

/// Rectangles des nouveaux nœuds, dans l'ordre de `sizes`. Dans `edges`, les nœuds existants sont
/// numérotés en premier, puis les nouveaux ; chaque couple va de l'utilisateur vers l'utilisé.
pub fn place_beside_existing(
    existing: &[Rect],
    sizes: &[(f32, f32)],
    edges: &[(usize, usize)],
) -> Vec<Rect> {
    let known = existing.len();
    let total = known + sizes.len();
    let edges: Vec<_> = edges
        .iter()
        .copied()
        .filter(|&(a, b)| a != b && a < total && b < total)
        .collect();
    let mut rects: Vec<Option<Rect>> = existing.iter().copied().map(Some).collect();
    rects.resize(total, None);

    let linked = |n: usize| edges.iter().any(|&(a, b)| a == n || b == n);
    for node in users_first(known, total, &edges) {
        if !linked(node) {
            continue;
        }
        let (width, height) = sizes[node - known];
        let (x, y) = wished_position(&rects, &edges, node, width);
        rects[node] = Some(drop_until_free(
            &rects,
            Rect {
                x,
                y,
                width,
                height,
            },
        ));
    }

    let isolated: Vec<_> = (known..total).filter(|&n| !linked(n)).collect();
    for row in isolated.chunks(GRID_COLUMNS) {
        let (mut x, y) = below_everything(&rects);
        for &node in row {
            let (width, height) = sizes[node - known];
            rects[node] = Some(Rect {
                x,
                y,
                width,
                height,
            });
            x += width + ROW_GAP;
        }
    }
    rects.into_iter().skip(known).flatten().collect()
}

/// Nouveaux nœuds, chacun après ceux qui l'utilisent. Un cycle est coupé à son premier nœud.
fn users_first(known: usize, total: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let mut waiting: Vec<_> = (known..total).collect();
    let mut order = Vec::with_capacity(waiting.len());
    while !waiting.is_empty() {
        let free = |&n: &usize| {
            !edges
                .iter()
                .any(|&(a, b)| b == n && a >= known && waiting.contains(&a))
        };
        let next = waiting.iter().position(free).unwrap_or(0);
        order.push(waiting.remove(next));
    }
    order
}

/// À droite de ceux qui utilisent le nœud, sinon à gauche de ceux qu'il utilise, sinon dessous.
fn wished_position(
    rects: &[Option<Rect>],
    edges: &[(usize, usize)],
    node: usize,
    width: f32,
) -> (f32, f32) {
    let users: Vec<Rect> = edges
        .iter()
        .filter(|e| e.1 == node)
        .filter_map(|e| rects[e.0])
        .collect();
    if let Some(first) = users.first() {
        let right = users.iter().map(Rect::right).fold(f32::MIN, f32::max);
        return (right + COLUMN_GAP, first.y);
    }
    let used: Vec<Rect> = edges
        .iter()
        .filter(|e| e.0 == node)
        .filter_map(|e| rects[e.1])
        .collect();
    if let Some(first) = used.first() {
        let left = used.iter().map(|r| r.x).fold(f32::MAX, f32::min);
        return (left - COLUMN_GAP - width, first.y);
    }
    below_everything(rects)
}

fn below_everything(rects: &[Option<Rect>]) -> (f32, f32) {
    let placed = || rects.iter().flatten();
    if placed().next().is_none() {
        return (0.0, 0.0);
    }
    (
        placed().map(|r| r.x).fold(f32::MAX, f32::min),
        placed().map(Rect::bottom).fold(f32::MIN, f32::max) + ROW_GAP,
    )
}

/// Descend jusqu'à la première place libre. Chaque obstacle n'est franchi qu'une fois, d'où la
/// borne, qui protège aussi de positions aberrantes (infinies) venues de la base.
fn drop_until_free(rects: &[Option<Rect>], mut rect: Rect) -> Rect {
    for _ in 0..=rects.len() {
        let obstacle = rects
            .iter()
            .flatten()
            .find(|r| r.closer_than(&rect, ROW_GAP));
        let Some(obstacle) = obstacle else { break };
        rect.y = obstacle.bottom() + ROW_GAP;
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (200.0, 100.0);

    fn assert_no_overlap(rects: &[Rect]) {
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(!a.closer_than(b, ROW_GAP - 1.0), "{a:?} / {b:?}");
            }
        }
    }

    #[test]
    fn a_chain_reads_from_left_to_right() {
        // Donnée à l'envers : 2 utilise 1 qui utilise 0.
        let r = place_beside_existing(&[], &[SIZE; 3], &[(2, 1), (1, 0)]);
        assert!(r[2].right() < r[1].x && r[1].right() < r[0].x, "{r:?}");
        assert_eq!((r[0].y, r[1].y), (r[2].y, r[2].y));
    }

    #[test]
    fn new_nodes_surround_the_existing_one_they_are_linked_to() {
        let existing = [Rect {
            x: 500.0,
            y: 300.0,
            width: 200.0,
            height: 100.0,
        }];
        let r = place_beside_existing(&existing, &[SIZE; 2], &[(0, 1), (2, 0)]);
        assert!(r[0].x > 700.0 && r[1].right() < 500.0);
        assert_eq!((r[0].y, r[1].y), (300.0, 300.0));
    }

    #[test]
    fn nothing_ever_overlaps() {
        let existing: Vec<_> = (0..6)
            .map(|i| Rect {
                x: 320.0 * (i % 3) as f32,
                y: 90.0 * (i / 3) as f32 * 2.0,
                width: 200.0,
                height: 100.0,
            })
            .collect();
        let sizes: Vec<_> = (0..40)
            .map(|i| (150.0 + 10.0 * (i % 7) as f32, 80.0 + 40.0 * (i % 5) as f32))
            .collect();
        let edges: Vec<_> = (0..60).map(|i| (i * 7 % 46, i * 11 % 40)).collect();
        let mut all = existing.clone();
        all.extend(place_beside_existing(&existing, &sizes, &edges));
        assert_eq!(all.len(), 46);
        assert_no_overlap(&all);
    }

    #[test]
    fn unrelated_nodes_form_rows_below_the_rest() {
        let existing = [Rect {
            x: -50.0,
            y: 0.0,
            width: 200.0,
            height: 100.0,
        }];
        let r = place_beside_existing(&existing, &[SIZE; 6], &[]);
        assert!(r.iter().all(|r| r.y > 100.0));
        assert_eq!(r[0].y, r[3].y);
        assert!(r[4].y > r[0].bottom());
        assert_eq!(r[0].x, -50.0);
        assert_no_overlap(&r);
    }

    #[test]
    fn cycles_self_links_and_absurd_positions_do_not_hang() {
        let r = place_beside_existing(&[], &[SIZE; 2], &[(0, 1), (1, 0), (0, 0), (9, 1)]);
        assert_no_overlap(&r);
        let far = [Rect {
            x: f32::INFINITY,
            y: f32::NAN,
            width: 1.0,
            height: 1.0,
        }];
        assert_eq!(
            place_beside_existing(&far, &[SIZE; 3], &[(0, 1), (1, 2)]).len(),
            3
        );
    }
}
