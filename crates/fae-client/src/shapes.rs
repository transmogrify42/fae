//! What each tool makes of the points that someone drew. The browser does the same.

use fae_protocol::Tool;
use std::f32::consts::{PI, TAU};

/// In pixels of the desktop.
pub type Place = [f32; 2];

/// A hand and a mouse shake by a few pixels. Points that are closer than this don't count.
const SHAKE: f32 = 4.0;

/// The largest head of an arrow, and how far its sides are from the shaft, as an angle.
const HEAD: f32 = 22.0;
const SPREAD: f32 = PI / 6.0;

/// How many straight parts look like a curve.
const PARTS: u8 = 4;
const AROUND: u8 = 72;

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
