//! What each tool makes of the points that someone drew, and the color of each person. The page does
//! the same.

use crate::Tool;
use std::f32::consts::{PI, TAU};

/// In pixels of the desktop.
pub type Place = [f32; 2];

/// A hand and a mouse shake by a few pixels. Points that are closer than this don't count.
const SHAKE: f32 = 4.0;

/// The largest head of an arrow, and how far its sides are from the shaft, as an angle.
const HEAD: f32 = 22.0;
const SPREAD: f32 = PI / 6.0;

/// How close to a drawing the eraser has to be.
const REACH: f32 = 12.0;

/// How many straight parts look like a curve.
const PARTS: u8 = 4;
const AROUND: u8 = 72;

/// Everyone has one of these, by their number. The page has the same.
pub const PEOPLE: [u32; 8] = [
    0xc2185b, 0x1565c0, 0xb35900, 0x1b7f5c, 0x7b3fc4, 0x8a6d00, 0x007a8a, 0xc0392b,
];

pub fn color_of(person: u64) -> u32 {
    PEOPLE[(person % PEOPLE.len() as u64) as usize]
}

/// The lines to draw, each through all its points.
pub fn outline(tool: Tool, points: &[Place]) -> Vec<Vec<Place>> {
    let (Some(&from), Some(&to)) = (points.first(), points.last()) else {
        return Vec::new();
    };
    match tool {
        Tool::Text => Vec::new(),
        Tool::Pen | Tool::Marker => vec![smooth(points)],
        Tool::Arrow => {
            let [x, y] = [to[0] - from[0], to[1] - from[1]];
            let size = HEAD.min(x.hypot(y) / 2.0);
            let side = |angle: f32| {
                let direction = y.atan2(x) + angle;
                [
                    to[0] - size * direction.cos(),
                    to[1] - size * direction.sin(),
                ]
            };
            vec![vec![from, to], vec![side(SPREAD), to, side(-SPREAD)]]
        }
        Tool::Rectangle => vec![vec![from, [to[0], from[1]], to, [from[0], to[1]], from]],
        Tool::Oval => {
            let middle = halfway(from, to);
            let around = (0..=AROUND).map(|part| {
                let angle = f32::from(part) / f32::from(AROUND) * TAU;
                [
                    middle[0] + (to[0] - from[0]) / 2.0 * angle.cos(),
                    middle[1] + (to[1] - from[1]) / 2.0 * angle.sin(),
                ]
            });
            vec![around.collect()]
        }
    }
}

/// Whether the eraser hits one of these lines there.
pub fn hits(lines: &[Vec<Place>], [x, y]: Place) -> bool {
    let is_near = |from: Place, to: Place| {
        let [across, down] = [to[0] - from[0], to[1] - from[1]];
        let length = across * across + down * down;
        let along = ((x - from[0]) * across + (y - from[1]) * down) / length.max(0.0001);
        let t = along.clamp(0.0, 1.0);
        (from[0] + t * across - x).hypot(from[1] + t * down - y) <= REACH
    };
    lines.iter().any(|line| {
        // A single point is a line too.
        let next = line.iter().skip(1).chain(line.last());
        line.iter().zip(next).any(|(from, to)| is_near(*from, *to))
    })
}

fn halfway(a: Place, b: Place) -> Place {
    [0, 1].map(|along| (a[along] + b[along]) / 2.0)
}

/// Goes from the middle of each part to the next, and bends toward the point between them.
fn smooth(points: &[Place]) -> Vec<Place> {
    let mut kept: Vec<Place> = Vec::new();
    for &point in points {
        let is_far = |last: &Place| (point[0] - last[0]).hypot(point[1] - last[1]) >= SHAKE;
        if kept.last().is_none_or(is_far) {
            kept.push(point);
        }
    }
    let mut curve: Vec<_> = kept.first().copied().into_iter().collect();
    for around in kept.windows(3) {
        let bend = around[1];
        let (start, end) = (halfway(around[0], bend), halfway(bend, around[2]));
        curve.extend((0..=PARTS).map(|part| {
            let t = f32::from(part) / f32::from(PARTS);
            let rest = 1.0 - t;
            [0, 1].map(|i| rest * rest * start[i] + 2.0 * rest * t * bend[i] + t * t * end[i])
        }));
    }
    // The end is where the hand is.
    curve.extend(points.last());
    curve
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_go_from_the_first_point_to_the_last() {
        let points = [[0.0, 0.0], [500.0, 500.0], [100.0, 50.0]];
        let [shaft, head] = &outline(Tool::Arrow, &points)[..] else {
            panic!("an arrow has two lines");
        };
        assert_eq!(shaft[..], [points[0], points[2]]);
        assert_eq!(head[1], points[2]);
        let oval = &outline(Tool::Oval, &points)[0];
        assert!(oval.iter().all(|p| (-0.1..=100.1).contains(&p[0])));
        assert!(oval.iter().all(|p| (-0.1..=50.1).contains(&p[1])));
        assert!(outline(Tool::Oval, &[]).is_empty());
    }

    #[test]
    fn the_eraser_only_hits_what_is_close() {
        let line = [vec![[0.0, 0.0], [100.0, 0.0]]];
        assert!(hits(&line, [50.0, 10.0]));
        assert!(!hits(&line, [50.0, 20.0]));
        assert!(!hits(&line, [120.0, 0.0]));
        assert!(hits(&[vec![[5.0, 5.0]]], [5.0, 5.0]));
        assert!(!hits(&[], [0.0, 0.0]));
    }

    #[test]
    fn a_pen_draws_curves_and_ends_at_the_hand() {
        let shaky: Vec<_> = (0..=100_u8)
            .map(|x| [f32::from(x), f32::from(x % 2)])
            .collect();
        for count in [1, 2, 3, 101] {
            let line = &outline(Tool::Pen, &shaky[..count])[0];
            assert_eq!(line.first(), shaky.first());
            assert_eq!(line.last(), shaky[..count].last());
        }
    }
}
