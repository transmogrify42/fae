//! What the start window looks like. The page for signing in has the same themes, in page.css.

use crate::ui::{Colors, GREEN};
use egui::{Color32, Rect, Vec2, pos2, vec2};

pub struct Theme {
    pub name: &'static str,
    pub colors: Colors,
    /// The button that most people need, and the same with the pointer on it.
    pub accent: [Color32; 2],
    /// What stands for the theme where people pick one.
    pub dot: [Color32; 2],
    pub photo: &'static [u8],
    place: Place,
}

/// How wide the photo is, as shares of the window, and where it is. It always covers the window's
/// whole height.
struct Place {
    of_width: f32,
    /// At least this much of the height, and at most that much.
    of_height: [f32; 2],
    /// How far it goes out of the window on the right.
    beyond: f32,
    /// How much of what doesn't fit is above the window.
    above: f32,
}

impl Theme {
    pub fn named(name: &str) -> &'static Self {
        let found = THEMES.iter().find(|theme| theme.name == name);
        found.unwrap_or(&THEMES[0])
    }

    /// Where a photo of this size belongs.
    pub fn area(&self, photo: Vec2, window: Rect) -> Rect {
        let Place {
            of_width,
            of_height: [least, most],
            beyond,
            above,
        } = self.place;
        let (width, height) = (window.width(), window.height());
        let across = (width * of_width)
            .min(height * most)
            .max(height * least)
            .max(height * photo.x / photo.y);
        let size = vec2(across, across * photo.y / photo.x);
        let corner = pos2(
            window.right() + width * beyond - size.x,
            window.top() + (height - size.y) * above,
        );
        Rect::from_min_size(corner, size)
    }
}

const fn color(all: u32) -> Color32 {
    let [_, red, green, blue] = all.to_be_bytes();
    Color32::from_rgb(red, green, blue)
}

/// `parts` are the panel, dim text, what someone can fill in, the same with the pointer on it,
/// and edges.
const fn colors(parts: [u32; 5], accent: u32) -> Colors {
    let [panel, dim, fill, fill_more, edge] = parts;
    Colors {
        panel: color(panel),
        dim: color(dim),
        fill: color(fill),
        fill_more: color(fill_more),
        edge: color(edge),
        focus: color(accent),
        ..GREEN
    }
}

macro_rules! photo {
    ($name:literal) => {
        include_bytes!(concat!("../../fae-web/pictures/", $name, ".webp"))
    };
}

const fn place(of_width: f32, least: f32, beyond: f32, above: f32) -> Place {
    Place {
        of_width,
        of_height: [least, f32::INFINITY],
        beyond,
        above,
    }
}

pub static THEMES: [Theme; 8] = [
    Theme {
        name: "Foxglove",
        colors: GREEN,
        accent: [color(0xdc9bea), color(0xebb8f5)],
        dot: [color(0xdc9bea), color(0x2f6b4f)],
        photo: photo!("foxglove"),
        place: Place {
            of_width: 0.8,
            of_height: [0.67, 1.3],
            beyond: 0.04,
            above: 0.32,
        },
    },
    Theme {
        name: "Sunrise",
        colors: colors([0x001219, 0x94d2bd, 0x03303c, 0x005f73, 0x0a9396], 0xee9b00),
        accent: [color(0xee9b00), color(0xffb52e)],
        dot: [color(0xee9b00), color(0x005f73)],
        photo: photo!("sunrise"),
        place: place(0.74, 1.46, 0.0, 0.5),
    },
    Theme {
        name: "Coast",
        colors: colors([0x03102e, 0xade8f4, 0x0a2350, 0x023e8a, 0x0096c7], 0x48cae4),
        accent: [color(0x48cae4), color(0x90e0ef)],
        dot: [color(0x48cae4), color(0x023e8a)],
        photo: photo!("coast"),
        place: place(0.86, 1.52, 0.1, 0.5),
    },
    Theme {
        name: "Mist",
        colors: colors([0x0d1315, 0xb4c3c4, 0x1e282b, 0x2c3a3e, 0x7a8d90], 0xdfe9e9),
        accent: [color(0xdfe9e9), color(0xffffff)],
        dot: [color(0xdfe9e9), color(0x52666a)],
        photo: photo!("mist"),
        place: place(0.74, 1.52, 0.0, 0.5),
    },
    Theme {
        name: "Lake",
        colors: colors([0x0b0a2b, 0xc3bdea, 0x1d1a4d, 0x2f2a73, 0x7a6fd0], 0xc58bff),
        accent: [color(0xc58bff), color(0xdbb6ff)],
        dot: [color(0xc58bff), color(0x2f2a86)],
        photo: photo!("lake"),
        place: place(0.86, 1.82, 0.14, 0.5),
    },
    Theme {
        name: "Sunset",
        colors: colors([0x071826, 0xb3cad8, 0x122d42, 0x1c4461, 0x5b8aa8], 0xff8a4c),
        accent: [color(0xff8a4c), color(0xffab7d)],
        dot: [color(0xff8a4c), color(0x1c4f78)],
        photo: photo!("sunset"),
        place: place(0.8, 1.8, 0.06, 0.5),
    },
    Theme {
        name: "Shore",
        colors: colors([0x1a0b24, 0xdcbfdc, 0x33193f, 0x4b265b, 0xa06bb0], 0xff7fa8),
        accent: [color(0xff7fa8), color(0xffa6c2)],
        dot: [color(0xff7fa8), color(0x5b2a80)],
        photo: photo!("shore"),
        place: place(0.86, 1.8, 0.14, 0.5),
    },
    Theme {
        name: "Mountain",
        colors: colors([0x0c1720, 0xbccddb, 0x1a2b39, 0x274153, 0x6d8ba3], 0xf0b84a),
        accent: [color(0xf0b84a), color(0xffd07a)],
        dot: [color(0xf0b84a), color(0x5f87a8)],
        photo: photo!("mountain"),
        place: place(0.76, 1.02, 0.0, 0.62),
    },
];
