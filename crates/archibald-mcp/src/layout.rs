//! Placement des nouveaux nœuds d'un graphe. Logique pure : les nœuds existants ne bougent
//! jamais, les dépendances vont de gauche à droite autant que possible, et le temps aussi : les
//! étapes d'un même système se suivent sur une ligne.

use std::collections::BTreeSet;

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
/// Une suite d'étapes se lit mieux d'une traite, sans pour autant dépasser l'écran.
const STEPS_PER_ROW: usize = 6;

/// Ce qui se lit dans l'ordre du temps. Mêmes numéros que `edges`.
#[derive(Debug, Default)]
pub struct Timeline {
    /// Les nœuds qui sont une étape : ils se suivent dans l'ordre de leur création.
    pub steps: BTreeSet<usize>,
    /// Couples (avant, après) demandés.
    pub order: Vec<(usize, usize)>,
}

/// Rectangles des nouveaux nœuds, dans l'ordre de `sizes`. Dans `edges`, les nœuds existants sont
/// numérotés en premier, puis les nouveaux ; chaque couple va de l'utilisateur vers l'utilisé.
pub fn place_beside_existing(
    existing: &[Rect],
    sizes: &[(f32, f32)],
    edges: &[(usize, usize)],
    timeline: &Timeline,
) -> Vec<Rect> {
    let known = existing.len();
    let total = known + sizes.len();
    let valid = |pairs: &[(usize, usize)]| -> Vec<_> {
        let pairs = pairs.iter().copied();
        pairs
            .filter(|&(a, b)| a != b && a < total && b < total)
            .collect()
    };
    let edges = valid(edges);
    let order = valid(&timeline.order);
    let is_step = |n: &usize| timeline.steps.contains(n);
    let mut rects: Vec<Option<Rect>> = existing.iter().copied().map(Some).collect();
    rects.resize(total, None);

    let sequence = users_first(known, total, &[&edges[..], &order].concat());
    let (linked, isolated): (Vec<_>, Vec<_>) = sequence
        .into_iter()
        .partition(|&n| edges.iter().chain(&order).any(|&(a, b)| a == n || b == n));
    for &node in &linked {
        if rects[node].is_some() {
            continue;
        }
        let before = order.iter().find(|e| e.1 == node).and_then(|e| rects[e.0]);
        let user = edges
            .iter()
            .find(|e| e.1 == node && rects[e.0].is_some())
            .map(|e| e.0);
        if let Some(before) = before {
            let at = (before.right() + COLUMN_GAP, before.y);
            place_row(&mut rects, sizes, known, &[node], at, COLUMN_GAP);
        } else if let Some(user) = user.filter(|_| is_step(&node)) {
            // Toutes les étapes d'un même utilisateur d'un coup : elles forment une ligne.
            let used = |n: &usize| is_step(n) && edges.contains(&(user, *n));
            let row: Vec<_> = linked
                .iter()
                .copied()
                .filter(|n| used(n) && rects[*n].is_none())
                .filter(|n| *n == node || !order.iter().any(|e| e.1 == *n))
                .collect();
            let at = steps_position(&rects, user, (0..total).filter(used), row.len());
            for row in row.chunks(STEPS_PER_ROW) {
                place_row(&mut rects, sizes, known, row, at, COLUMN_GAP);
            }
        } else {
            let at = wished_position(&rects, &edges, node, sizes[node - known].0);
            place_row(&mut rects, sizes, known, &[node], at, COLUMN_GAP);
        }
    }

    // Les données d'abord, puis les étapes : la première action commence une ligne.
    let (steps, others): (Vec<_>, Vec<_>) = isolated.into_iter().partition(is_step);
    let rows = others
        .chunks(GRID_COLUMNS)
        .chain(steps.chunks(STEPS_PER_ROW));
    for row in rows {
        let at = below_everything(&rects);
        place_row(&mut rects, sizes, known, row, at, ROW_GAP);
    }
    rects.into_iter().skip(known).flatten().collect()
}

/// Pose des nouveaux nœuds côte à côte à partir de `at`, ou plus bas si la place est prise : la
/// ligne descend entière, pour rester une ligne.
fn place_row(
    rects: &mut [Option<Rect>],
    sizes: &[(f32, f32)],
    known: usize,
    row: &[usize],
    (x, y): (f32, f32),
    gap: f32,
) {
    let sizes: Vec<_> = row.iter().map(|&n| sizes[n - known]).collect();
    let gaps = gap * row.len().saturating_sub(1) as f32;
    let room = Rect {
        x,
        y,
        width: sizes.iter().map(|s| s.0).sum::<f32>() + gaps,
        height: sizes.iter().map(|s| s.1).fold(0.0, f32::max),
    };
    let Rect { mut x, y, .. } = drop_until_free(rects, room);
    for (&node, (width, height)) in row.iter().zip(sizes) {
        rects[node] = Some(Rect {
            x,
            y,
            width,
            height,
        });
        x += width + gap;
    }
}

/// Où commence la ligne des étapes que `user` enchaîne : à la suite de celles déjà posées, sinon à
/// sa droite. À plusieurs, un cran plus bas : ses flèches descendent alors sur chacune sans en
/// traverser une autre.
fn steps_position(
    rects: &[Option<Rect>],
    user: usize,
    used: impl Iterator<Item = usize>,
    count: usize,
) -> (f32, f32) {
    let Some(user) = rects[user] else {
        return below_everything(rects);
    };
    let last = used
        .filter_map(|n| rects[n])
        .max_by(|a, b| a.right().total_cmp(&b.right()));
    match last {
        Some(last) => (last.right().max(user.right()) + COLUMN_GAP, last.y),
        None if count == 1 => (user.right() + COLUMN_GAP, user.y),
        None => (user.right() + COLUMN_GAP, user.bottom() + ROW_GAP),
    }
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
    const NO_STEPS: Timeline = Timeline {
        steps: BTreeSet::new(),
        order: Vec::new(),
    };

    fn steps(steps: impl IntoIterator<Item = usize>) -> Timeline {
        Timeline {
            steps: steps.into_iter().collect(),
            order: Vec::new(),
        }
    }

    /// Vrai si ces rectangles se lisent de gauche à droite, sur une même ligne.
    fn is_a_row(rects: &[Rect]) -> bool {
        rects
            .windows(2)
            .all(|w| w[0].right() < w[1].x && w[0].y == w[1].y)
    }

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
        let r = place_beside_existing(&[], &[SIZE; 3], &[(2, 1), (1, 0)], &NO_STEPS);
        assert!(r[2].right() < r[1].x && r[1].right() < r[0].x, "{r:?}");
        assert_eq!((r[0].y, r[1].y), (r[2].y, r[2].y));
    }

    #[test]
    fn the_steps_a_node_goes_through_follow_each_other_from_left_to_right() {
        // 0 enchaîne 1, 2 et 3, dans l'ordre où elles ont été créées.
        let calls = [(0, 3), (0, 1), (0, 2)];
        let r = place_beside_existing(&[], &[SIZE; 4], &calls, &steps([1, 2, 3]));
        assert!(is_a_row(&r[1..]), "{r:?}");
        assert!(r[0].right() < r[1].x && r[0].bottom() < r[1].y, "{r:?}");
        // Une seule étape reste en face de qui l'appelle.
        let r = place_beside_existing(&[], &[SIZE; 2], &[(0, 1)], &steps([1]));
        assert!(is_a_row(&r), "{r:?}");
        // Des systèmes ne sont pas des étapes : l'un sous l'autre, comme avant.
        let r = place_beside_existing(&[], &[SIZE; 3], &[(0, 1), (0, 2)], &NO_STEPS);
        assert_eq!(r[1].x, r[2].x);
    }

    #[test]
    fn a_step_that_needs_another_one_comes_after_it_was_called() {
        // 0 enchaîne 1 et 2, et 2 utilise 1 : 2 vient donc avant.
        let calls = [(0, 1), (0, 2), (2, 1)];
        let r = place_beside_existing(&[], &[SIZE; 3], &calls, &steps([1, 2]));
        assert!(is_a_row(&[r[2], r[1]]), "{r:?}");
    }

    #[test]
    fn a_new_step_continues_the_row_of_the_existing_ones() {
        let at = |x, y| Rect {
            x,
            y,
            width: 200.0,
            height: 100.0,
        };
        let existing = [at(0.0, 0.0), at(320.0, 148.0), at(640.0, 148.0)];
        let calls = [(0, 1), (0, 2), (0, 3)];
        let r = place_beside_existing(&existing, &[SIZE], &calls, &steps([1, 2, 3]));
        assert_eq!((r[0].x, r[0].y), (960.0, 148.0));
    }

    #[test]
    fn steps_without_links_have_their_own_row_after_the_data() {
        // 0, 2 et 5 sont des données, le reste des actions.
        let r = place_beside_existing(&[], &[SIZE; 8], &[], &steps([1, 3, 4, 6, 7]));
        assert!(is_a_row(&[r[0], r[2], r[5]]), "{r:?}");
        assert!(is_a_row(&[r[1], r[3], r[4], r[6], r[7]]), "{r:?}");
        assert!(r[1].y > r[0].bottom() && r[1].x == r[0].x);
    }

    #[test]
    fn a_step_can_be_asked_to_follow_another_one() {
        let existing = [Rect {
            x: 500.0,
            y: 300.0,
            width: 200.0,
            height: 100.0,
        }];
        // Le deuxième nouveau suit l'existant, le premier suit le deuxième.
        let timeline = Timeline {
            steps: [0, 1, 2].into(),
            order: vec![(2, 1), (0, 2)],
        };
        let r = place_beside_existing(&existing, &[SIZE; 2], &[], &timeline);
        assert!(is_a_row(&[existing[0], r[1], r[0]]), "{r:?}");
        // Un ordre qui tourne en rond ne bloque rien.
        let timeline = Timeline {
            steps: [0, 1].into(),
            order: vec![(0, 1), (1, 0)],
        };
        let r = place_beside_existing(&[], &[SIZE; 2], &[], &timeline);
        assert_no_overlap(&r);
    }

    #[test]
    fn new_nodes_surround_the_existing_one_they_are_linked_to() {
        let existing = [Rect {
            x: 500.0,
            y: 300.0,
            width: 200.0,
            height: 100.0,
        }];
        let r = place_beside_existing(&existing, &[SIZE; 2], &[(0, 1), (2, 0)], &NO_STEPS);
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
        for timeline in [NO_STEPS, steps((0..46).filter(|i| i % 3 != 0))] {
            let mut all = existing.clone();
            all.extend(place_beside_existing(&existing, &sizes, &edges, &timeline));
            assert_eq!(all.len(), 46);
            assert_no_overlap(&all);
        }
    }

    #[test]
    fn unrelated_nodes_form_rows_below_the_rest() {
        let existing = [Rect {
            x: -50.0,
            y: 0.0,
            width: 200.0,
            height: 100.0,
        }];
        let r = place_beside_existing(&existing, &[SIZE; 6], &[], &NO_STEPS);
        assert!(r.iter().all(|r| r.y > 100.0));
        assert_eq!(r[0].y, r[3].y);
        assert!(r[4].y > r[0].bottom());
        assert_eq!(r[0].x, -50.0);
        assert_no_overlap(&r);
    }

    #[test]
    fn cycles_self_links_and_absurd_positions_do_not_hang() {
        let r = place_beside_existing(
            &[],
            &[SIZE; 2],
            &[(0, 1), (1, 0), (0, 0), (9, 1)],
            &NO_STEPS,
        );
        assert_no_overlap(&r);
        let far = [Rect {
            x: f32::INFINITY,
            y: f32::NAN,
            width: 1.0,
            height: 1.0,
        }];
        assert_eq!(
            place_beside_existing(&far, &[SIZE; 3], &[(0, 1), (1, 2)], &NO_STEPS).len(),
            3
        );
    }
}
