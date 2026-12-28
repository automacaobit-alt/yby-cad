//! How a board lies: along which of its sides its grain runs, which one is its width and which its
//! thickness, read from its triangles, so that a board standing at any angle is read alike.

use crate::vector::{add, cross, dot, length_and_unit, scaled, sub};

/// Directions closer than this (the cosine between them) count as one.
const SAME: f64 = 0.999_9;

/// The most triangles read and the most directions told apart: a part of more is no board, and its
/// first ones say well enough how it lies.
const MOST_TRIANGLES: usize = 20_000;
const MOST_DIRECTIONS: usize = 48;

/// A face turned at least this much (a cosine) towards a board's end shows its end.
const END: f64 = 0.7;

/// A board's own axes, each of length 1 and square to the others, right-handed in this order, and
/// the middle of the box they make round it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Board {
    /// The middle of the box.
    pub center: [f64; 3],
    /// Along its longest side, which the grain follows.
    pub along: [f64; 3],
    /// Along its width.
    pub across: [f64; 3],
    /// Along its thickness.
    pub through: [f64; 3],
    /// Its sizes along the three axes.
    pub sizes: [f64; 3],
}

impl Board {
    /// Whether a triangle shows one of the board's ends.
    #[must_use]
    pub fn on_end(&self, triangle: [[f64; 3]; 3]) -> bool {
        let [a, b, c] = triangle;
        length_and_unit(cross(sub(b, a), sub(c, a)))
            .is_some_and(|(_, normal)| dot(normal, self.along).abs() > END)
    }

    /// Where `point` lies on a pattern laid round the board, from its middle: along the grain and
    /// across it. The pattern goes round the long edges unbroken; on the ends it lies along the
    /// width.
    #[must_use]
    pub fn place(&self, point: [f64; 3], end: bool) -> [f64; 2] {
        let from = sub(point, self.center);
        let through = dot(from, self.through);
        if end {
            [dot(from, self.across), through]
        } else {
            [dot(from, self.along), dot(from, self.across) + through]
        }
    }

    /// A picture laid flat on the board's face, `tile` mm of it along and across the grain (less
    /// than 0: the other way round), begun `start` of a picture before the middle: its origin and
    /// its two sides.
    #[must_use]
    pub fn frame(&self, tile: [f64; 2], start: [f64; 2]) -> [[f64; 3]; 3] {
        let [u, v] = [scaled(self.along, tile[0]), scaled(self.across, tile[1])];
        [
            sub(self.center, add(scaled(u, start[0]), scaled(v, start[1]))),
            u,
            v,
        ]
    }
}

/// How far the points reach along `axis`: from, to.
fn reach(points: &[[f64; 3]], axis: [f64; 3]) -> [f64; 2] {
    points
        .iter()
        .map(|p| dot(*p, axis))
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], d| {
            [low.min(d), high.max(d)]
        })
}

/// Adds `weight` to the direction `v` (either way round) of `found`, which keeps the first ones.
fn gather(found: &mut Vec<([f64; 3], f64)>, v: [f64; 3], weight: f64) {
    if let Some((_, sum)) = found.iter_mut().find(|(d, _)| dot(*d, v).abs() > SAME) {
        *sum += weight;
    } else if found.len() < MOST_DIRECTIONS {
        found.push((v, weight));
    }
}

/// The heaviest direction, the first of those as heavy.
fn heaviest(found: &[([f64; 3], f64)]) -> Option<[f64; 3]> {
    let mut best: Option<([f64; 3], f64)> = None;
    for (direction, weight) in found {
        if best.is_none_or(|(_, most)| *weight > most * (1.0 + 1e-9)) {
            best = Some((*direction, *weight));
        }
    }
    best.map(|(direction, _)| direction)
}

/// How the part made of `triangles` lies: its broadest flat side is its face, and the smallest
/// rectangle round it there gives its length and width. `None` for a part without area.
#[must_use]
pub fn board(triangles: impl IntoIterator<Item = [[f64; 3]; 3]>) -> Option<Board> {
    let (mut points, mut flats, mut sides) = (Vec::new(), Vec::new(), Vec::new());
    for triangle in triangles.into_iter().take(MOST_TRIANGLES) {
        let [a, b, c] = triangle;
        points.extend(triangle);
        if let Some((twice, normal)) = length_and_unit(cross(sub(b, a), sub(c, a))) {
            gather(&mut flats, normal, twice);
            sides.extend([
                (sub(b, a), normal),
                (sub(c, b), normal),
                (sub(a, c), normal),
            ]);
        }
    }
    let through = heaviest(&flats)?;
    let mut directions = Vec::new();
    for (side, normal) in sides {
        let flat = sub(side, scaled(through, dot(side, through)));
        if dot(normal, through).abs() > SAME
            && let Some((length, side)) = length_and_unit(flat)
        {
            gather(&mut directions, side, length);
        }
    }
    let size = |axis: [f64; 3]| {
        let [low, high] = reach(&points, axis);
        high - low
    };
    // The box round the part that takes the least of its face; the first of those as small.
    let mut best: Option<(f64, [f64; 3])> = None;
    for (side, _) in directions {
        let area = size(side) * size(cross(through, side));
        if best.is_none_or(|(least, _)| area < least * (1.0 - 1e-6)) {
            best = Some((area, side));
        }
    }
    let side = best?.1;
    let other = cross(through, side);
    let along = if size(other) > size(side) * (1.0 + 1e-6) {
        other
    } else {
        side
    };
    let across = cross(through, along);
    let middle = |axis: [f64; 3]| {
        let [low, high] = reach(&points, axis);
        scaled(axis, 0.5 * (low + high))
    };
    let board = Board {
        center: add(add(middle(along), middle(across)), middle(through)),
        along,
        across,
        through,
        sizes: [size(along), size(across), size(through)],
    };
    board
        .center
        .iter()
        .chain(&board.sizes)
        .all(|v| v.is_finite())
        .then_some(board)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const WORLD: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    /// A box of `size` with a corner at `at`, its sides along the axes given.
    fn cuboid(at: [f64; 3], axes: [[f64; 3]; 3], size: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
        let corner = |k: usize| {
            (0..3).fold(at, |p, i| {
                if k >> i & 1 == 1 {
                    add(p, scaled(axes[i], size[i]))
                } else {
                    p
                }
            })
        };
        [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ]
        .iter()
        .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
        .map(|t| t.map(corner))
        .collect()
    }

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        let d = sub(a, b);
        dot(d, d) < 1e-12
    }

    #[test]
    fn a_door_s_grain_runs_up_it_and_a_shelf_s_along_it() {
        let door = board(cuboid([5.0, 0.0, 0.0], WORLD, [400.0, 15.0, 700.0])).unwrap();
        assert!(dot(door.along, WORLD[2]).abs() > SAME);
        assert!(dot(door.through, WORLD[1]).abs() > SAME);
        assert_eq!(door.sizes.map(f64::round), [700.0, 400.0, 15.0]);
        assert!(close(door.center, [205.0, 7.5, 350.0]));
        let shelf = board(cuboid([0.0; 3], WORLD, [770.0, 530.0, 15.0])).unwrap();
        assert!(dot(shelf.along, WORLD[0]).abs() > SAME);
        assert!(dot(shelf.through, WORLD[2]).abs() > SAME);
        assert!(
            close(cross(shelf.along, shelf.across), shelf.through),
            "right-handed"
        );
    }

    #[test]
    fn a_board_at_an_angle_is_read_as_it_is() {
        let axes = [[0.8, 0.6, 0.0], [-0.6, 0.8, 0.0], [0.0, 0.0, 1.0]];
        let b = board(cuboid([9.0, -4.0, 2.0], axes, [900.0, 18.0, 300.0])).unwrap();
        assert!(dot(b.along, axes[0]).abs() > SAME, "{b:?}");
        assert!(dot(b.through, axes[1]).abs() > SAME, "{b:?}");
        assert_eq!(b.sizes.map(f64::round), [900.0, 300.0, 18.0]);
    }

    #[test]
    fn a_pattern_goes_round_the_edges_and_lies_across_the_ends() {
        let triangles = cuboid([0.0; 3], WORLD, [770.0, 530.0, 15.0]);
        let shelf = board(triangles.clone()).unwrap();
        let ends = triangles.iter().filter(|t| shelf.on_end(**t)).count();
        assert_eq!(ends, 4, "two triangles an end");
        let [s, t] = shelf.place([770.0, 265.0, 7.5], false);
        assert!((s.abs() - 385.0).abs() < 1e-9 && t.abs() < 1e-9);
        let [s, t] = shelf.place([770.0, 530.0, 7.5], true);
        assert!((s.abs() - 265.0).abs() < 1e-9 && t.abs() < 1e-9);
    }

    #[test]
    fn nothing_and_a_broken_mesh_lie_no_way() {
        assert_eq!(board([]), None);
        assert_eq!(board([[[0.0; 3]; 3]]), None);
        assert_eq!(
            board([[[f64::NAN, 0.0, 0.0], [0.0; 3], [1.0, 0.0, 0.0]]]),
            None
        );
    }
}
