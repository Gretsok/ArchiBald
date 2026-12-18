//! Contournement : A* sur la grille formée par les bords des nœuds proches.

use super::{BEND_COST, CLEARANCE, Ends, Link, STUB, Space, stubs};
use crate::geometry::distance_to_segment;
use egui::emath::{Pos2, Rect, Vec2, pos2};
use std::{cmp::Reverse, collections::BinaryHeap};

/// Nœuds pris en compte autour des deux extrémités.
const MAX_OBSTACLES: usize = 90;

pub(super) fn find(
    space: &Space<'_>,
    link: &Link,
    ends: Ends,
    budget: &mut usize,
) -> Option<Vec<Pos2>> {
    if *budget == 0 {
        return None;
    }
    let (a, b) = (space.rects[link.from], space.rects[link.to]);
    let [p0, p1, q1, q0] = stubs(a, b, ends);
    let mut near = space.index.near(a.union(b).expand(260.0));
    if near.len() > MAX_OBSTACLES {
        let distance = |i: usize| distance_to_segment(space.rects[i].center(), p1, q1);
        near.sort_by(|i, j| distance(*i).total_cmp(&distance(*j)));
        near.truncate(MAX_OBSTACLES);
    }
    let obstacle = |&i: &usize| {
        let own = i == link.from || i == link.to;
        space.rects[i].expand(if own { -0.5 } else { CLEARANCE })
    };
    let obstacles: Vec<Rect> = near.iter().map(obstacle).collect();

    let mut xs = vec![p1.x, q1.x];
    let mut ys = vec![p1.y, q1.y];
    for &i in &near {
        let r = space.rects[i].expand(STUB - 4.0);
        xs.extend([r.left(), r.right()]);
        ys.extend([r.top(), r.bottom()]);
    }
    for axis in [&mut xs, &mut ys] {
        axis.sort_by(f32::total_cmp);
        axis.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    }
    let path = Grid::new(xs, ys, &obstacles).search(p1, q1, ends, budget)?;
    Some([p0].into_iter().chain(path).chain([q0]).collect())
}

struct Grid {
    xs: Vec<f32>,
    ys: Vec<f32>,
    /// Passage barré entre x et x + 1, rangé ligne par ligne.
    right: Vec<bool>,
    /// Passage barré entre y et y + 1.
    down: Vec<bool>,
}

type Cell = (usize, usize);

/// Droite, bas, gauche, haut.
const STEPS: [(isize, isize); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

fn direction(normal: Vec2) -> usize {
    let found = STEPS
        .iter()
        .position(|s| s.0 as f32 == normal.x && s.1 as f32 == normal.y);
    found.unwrap_or(0)
}

impl Grid {
    fn new(xs: Vec<f32>, ys: Vec<f32>, obstacles: &[Rect]) -> Self {
        let (w, h) = (xs.len(), ys.len());
        let mut right = vec![false; w * h];
        let mut down = vec![false; w * h];
        // Lignes strictement dans l'obstacle, et intervalles qu'il touche.
        let range = |axis: &[f32], lo: f32, hi: f32| {
            let inside = axis.partition_point(|v| *v <= lo)..axis.partition_point(|v| *v < hi);
            let gaps = inside.start.saturating_sub(1)..inside.end.min(axis.len() - 1);
            (inside, gaps)
        };
        for r in obstacles {
            let (x_in, x_gaps) = range(&xs, r.left(), r.right());
            let (y_in, y_gaps) = range(&ys, r.top(), r.bottom());
            for y in y_in {
                right[y * w..][x_gaps.clone()].fill(true);
            }
            for y in y_gaps {
                down[y * w..][x_in.clone()].fill(true);
            }
        }
        Self {
            xs,
            ys,
            right,
            down,
        }
    }

    fn step(&self, (x, y): Cell, dir: usize) -> Option<Cell> {
        let w = self.xs.len();
        let (dx, dy) = STEPS[dir];
        let next = (x.checked_add_signed(dx)?, y.checked_add_signed(dy)?);
        if next.0 >= w || next.1 >= self.ys.len() {
            return None;
        }
        let blocked = match dir {
            0 => self.right[y * w + x],
            1 => self.down[y * w + x],
            2 => self.right[y * w + next.0],
            _ => self.down[next.1 * w + x],
        };
        (!blocked).then_some(next)
    }

    fn search(&self, from: Pos2, to: Pos2, ends: Ends, budget: &mut usize) -> Option<Vec<Pos2>> {
        let index = |axis: &[f32], v: f32| axis.partition_point(|a| *a < v - 0.02);
        let start = (index(&self.xs, from.x), index(&self.ys, from.y));
        let goal = (index(&self.xs, to.x), index(&self.ys, to.y));
        let leaving = direction(ends.from.normal());
        let arriving = direction(-ends.to.normal());
        let w = self.xs.len();
        let state = |(x, y): Cell, dir: usize| (y * w + x) * 4 + dir;
        let point = |(x, y): Cell| pos2(self.xs[x], self.ys[y]);
        let guess = |at: Cell| {
            let d = (point(at) - point(goal)).abs();
            let bend = if d.x > 0.01 && d.y > 0.01 {
                BEND_COST
            } else {
                0.0
            };
            d.x + d.y + bend
        };
        // Centièmes entiers : le tas exige un ordre total.
        let key = |v: f32| Reverse((v * 100.0) as u32);

        let mut best = vec![f32::INFINITY; w * self.ys.len() * 4];
        let mut came = vec![u32::MAX; best.len()];
        let mut queue = BinaryHeap::new();
        best[state(start, leaving)] = 0.0;
        queue.push((key(guess(start)), start, leaving));
        while let Some((_, at, dir)) = queue.pop() {
            *budget = budget.saturating_sub(1);
            if *budget == 0 {
                return None;
            }
            let here = state(at, dir);
            if at == goal {
                let mut path = vec![point(at)];
                let mut s = here;
                while came[s] != u32::MAX {
                    s = came[s] as usize;
                    path.push(point(((s / 4) % w, s / 4 / w)));
                }
                path.reverse();
                return Some(path);
            }
            for next_dir in (0..4).filter(|d| (d + 2) % 4 != dir) {
                let Some(next) = self.step(at, next_dir) else {
                    continue;
                };
                let mut cost = best[here] + (point(next) - point(at)).length();
                if next_dir != dir {
                    cost += BEND_COST;
                }
                if next == goal && next_dir != arriving {
                    // Arriver à contresens obligerait à revenir sur ses pas.
                    if (next_dir + 2) % 4 == arriving {
                        continue;
                    }
                    cost += BEND_COST;
                }
                let s = state(next, next_dir);
                if cost + 0.01 < best[s] {
                    best[s] = cost;
                    came[s] = here as u32;
                    queue.push((key(cost + guess(next)), next, next_dir));
                }
            }
        }
        None
    }
}
