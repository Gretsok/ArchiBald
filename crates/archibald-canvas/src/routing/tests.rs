use super::*;
use egui::emath::vec2;

fn rect(x: f32, y: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(200.0, 100.0))
}

fn link(from: usize, to: usize) -> Link {
    Link {
        from,
        to,
        row: None,
        aim: None,
    }
}

fn routes(rects: &[Rect], links: &[Link]) -> Vec<Route> {
    let mut router = Router::default();
    router.update(rects, links);
    router.routes
}

/// Horizontal ou vertical partout, accroché aux deux nœuds, sans traverser aucun nœud.
fn assert_clean(rects: &[Rect], link: &Link, route: &Route) {
    let p = &route.points;
    assert!(p.len() >= 2, "{route:?}");
    for w in p.windows(2) {
        let straight = (w[0].x - w[1].x).abs() < 0.01 || (w[0].y - w[1].y).abs() < 0.01;
        assert!(straight, "oblique: {route:?}");
        for r in rects {
            assert!(
                !segment_hits(w[0], w[1], r.shrink(0.5)),
                "crosses {r:?}: {route:?}"
            );
        }
    }
    let on = |r: Rect, p: Pos2| r.expand(0.1).contains(p) && !r.shrink(0.1).contains(p);
    assert!(on(rects[link.from], p[0]), "{route:?}");
    assert!(on(rects[link.to], p[p.len() - 1]), "{route:?}");
}

#[test]
fn facing_nodes_get_a_straight_arrow() {
    let rects = [rect(0.0, 0.0), rect(400.0, 30.0)];
    let found = routes(&rects, &[link(0, 1)]);
    assert_eq!(found[0].points.len(), 2, "{found:?}");
    assert_clean(&rects, &link(0, 1), &found[0]);
}

#[test]
fn arrows_go_around_a_node_in_between() {
    let rects = [rect(0.0, 0.0), rect(300.0, 0.0), rect(600.0, 0.0)];
    let found = routes(&rects, &[link(0, 2)]);
    assert_clean(&rects, &link(0, 2), &found[0]);
}

#[test]
fn arrows_find_their_way_through_a_wall_of_nodes() {
    let mut rects = vec![rect(0.0, 300.0), rect(900.0, 300.0)];
    // Un mur de nœuds avec un seul passage, loin de l'axe.
    for (column, hole) in [(300.0, 0), (600.0, 6)] {
        let rows = (0..8_i16).filter(|i| *i != hole);
        rects.extend(rows.map(|i| rect(column, f32::from(i) * 110.0 - 100.0)));
    }
    let found = routes(&rects, &[link(0, 1)]);
    assert_clean(&rects, &link(0, 1), &found[0]);
}

#[test]
fn several_arrivals_are_spread_along_the_side() {
    let rects = [
        rect(0.0, -300.0),
        rect(0.0, 0.0),
        rect(0.0, 300.0),
        rect(600.0, 0.0),
    ];
    let links = [link(0, 3), link(1, 3), link(2, 3)];
    let found = routes(&rects, &links);
    let mut ends: Vec<_> = found.iter().map(|r| r.points[r.points.len() - 1]).collect();
    ends.sort_by(|a, b| (a.x, a.y).partial_cmp(&(b.x, b.y)).expect("finite"));
    ends.dedup_by(|a, b| a.distance(*b) < 12.0);
    assert_eq!(ends.len(), 3);
    for (route, link) in found.iter().zip(&links) {
        assert_clean(&rects, link, route);
    }
}

#[test]
fn opposite_dependencies_do_not_overlap() {
    let rects = [rect(0.0, 0.0), rect(400.0, 0.0)];
    let found = routes(&rects, &[link(0, 1), link(1, 0)]);
    assert!((found[0].points[0].y - found[1].points[0].y).abs() >= 12.0);
    assert!(found.iter().all(|r| r.points.len() == 2), "{found:?}");
}

#[test]
fn a_type_arrow_leaves_from_its_row_and_aims_at_the_header() {
    let rects = [rect(0.0, 0.0), rect(400.0, 300.0)];
    let typed = Link {
        row: Some(70.0),
        aim: Some(16.0),
        ..link(0, 1)
    };
    let found = routes(&rects, &[typed]);
    assert_eq!(found[0].points[0], pos2(200.0, 70.0));
    if found[0].to.is_vertical() {
        assert_eq!(found[0].points.last(), Some(&pos2(400.0, 316.0)));
    }
    assert_clean(&rects, &typed, &found[0]);
}

#[test]
fn parallel_segments_do_not_lie_on_each_other() {
    let rects = [
        rect(0.0, 0.0),
        rect(0.0, 200.0),
        rect(600.0, 500.0),
        rect(600.0, 700.0),
    ];
    let links = [link(0, 2), link(0, 3), link(1, 2), link(1, 3)];
    let found = routes(&rects, &links);
    let segments: Vec<_> = found
        .iter()
        .enumerate()
        .flat_map(|(i, r)| r.points.windows(2).map(move |w| (i, w[0], w[1])))
        .collect();
    for (i, a, b) in &segments {
        for (j, c, d) in &segments {
            if i == j || (a.x - b.x).abs() > 0.01 || (c.x - d.x).abs() > 0.01 {
                continue;
            }
            let overlap = a.y.max(b.y).min(c.y.max(d.y)) - a.y.min(b.y).max(c.y.min(d.y));
            assert!(
                overlap < 1.0 || (a.x - c.x).abs() > 4.0,
                "{i} and {j} overlap: {found:?}"
            );
        }
    }
}

#[test]
fn moving_a_node_gives_the_same_result_as_starting_over() {
    let mut rects = vec![
        rect(0.0, 0.0),
        rect(400.0, 0.0),
        rect(800.0, 200.0),
        rect(0.0, 400.0),
    ];
    let links = [link(0, 1), link(1, 2), link(3, 2), link(0, 2)];
    let mut router = Router::default();
    assert!(router.update(&rects, &links));
    assert!(!router.update(&rects, &links));
    rects[1] = rect(420.0, 160.0);
    assert!(router.update(&rects, &links));
    for (route, link) in router.routes.iter().zip(&links) {
        assert_clean(&rects, link, route);
    }
    assert_eq!(router.routes, routes(&rects, &links));
}

#[test]
fn overlapping_nodes_do_not_panic() {
    let rects = [rect(0.0, 0.0), rect(10.0, 10.0), rect(0.0, 0.0)];
    let links = [link(0, 1), link(1, 2), link(2, 0)];
    assert_eq!(routes(&rects, &links).len(), 3);
}

/// Deux flèches différentes ne partagent jamais un bout de trait.
fn assert_distinct(found: &[Route], gap: f32) {
    let segments: Vec<_> = found
        .iter()
        .enumerate()
        .flat_map(|(i, r)| r.points.windows(2).map(move |w| (i, w[0], w[1])))
        .collect();
    for (i, a, b) in &segments {
        for (j, c, d) in segments.iter().filter(|(j, ..)| j > i) {
            for axis in [0, 1] {
                if (a[axis] - b[axis]).abs() > 0.01 || (c[axis] - d[axis]).abs() > 0.01 {
                    continue;
                }
                let o = 1 - axis;
                let overlap =
                    a[o].max(b[o]).min(c[o].max(d[o])) - a[o].min(b[o]).max(c[o].min(d[o]));
                assert!(
                    overlap < 1.0 || (a[axis] - c[axis]).abs() > gap,
                    "{i} et {j} se confondent : {:?} {:?}",
                    found[*i],
                    found[*j]
                );
            }
        }
    }
}

#[test]
fn crossed_dependencies_leave_facing_nodes_without_merging() {
    let small = |x, y| Rect::from_min_size(pos2(x, y), vec2(200.0, 80.0));
    let rects = [
        small(0.0, 0.0),
        small(480.0, 0.0),
        small(0.0, 240.0),
        small(480.0, 240.0),
    ];
    let pairs = [
        (0, 3),
        (1, 2),
        (0, 1),
        (1, 0),
        (2, 3),
        (3, 2),
        (0, 2),
        (2, 0),
    ];
    let links = pairs.map(|(a, b)| link(a, b));
    let found = routes(&rects, &links);
    assert_distinct(&found, 5.0);
    for (route, link) in found.iter().zip(&links) {
        assert_clean(&rects, link, route);
    }
}

#[test]
fn thirty_heavily_linked_nodes_stay_readable() {
    let rects: Vec<Rect> = (0..30_i16)
        .map(|i| {
            let at = pos2(f32::from(i % 6) * 320.0, f32::from(i / 6) * 240.0);
            Rect::from_min_size(at, vec2(200.0, 80.0))
        })
        .collect();
    let mut links = Vec::new();
    let mut seed = 5_usize;
    for _ in 0..90 {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let new = link((seed >> 33) % 30, (seed >> 45) % 30);
        if new.from != new.to && !links.contains(&new) {
            links.push(new);
        }
    }
    let found = routes(&rects, &links);
    for (route, link) in found.iter().zip(&links) {
        assert_clean(&rects, link, route);
    }
    assert_distinct(&found, 2.5);
}

#[test]
fn a_tiny_jog_is_straightened() {
    let rects = [
        rect(0.0, 0.0),
        rect(500.0, 0.0),
        rect(0.0, 300.0),
        rect(500.0, 90.0),
    ];
    let links = [link(0, 1), link(0, 1), link(2, 1), link(0, 3)];
    for route in routes(&rects, &links) {
        let jog = route.points.windows(2).any(|w| w[0].distance(w[1]) < 6.0);
        assert!(!jog, "{route:?}");
    }
}
