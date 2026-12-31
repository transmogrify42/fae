//! Text in pictures that are made here: watermarks, and names in videos of recordings.

use cosmic_text::{
    Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight, fontdb,
};
use std::sync::{LazyLock, Mutex};

/// The same as in Fae's own clients.
const FONT: &[u8] = include_bytes!("../../../fae-client/fonts/atkinson.ttf");
const FAMILY: &str = "Atkinson Hyperlegible Next";

/// With the fonts of this computer after the first text that needs them.
static FONTS: LazyLock<Mutex<(FontSystem, bool)>> = LazyLock::new(|| {
    let mut fonts = fontdb::Database::new();
    fonts.load_font_data(FONT.to_vec());
    let fonts = FontSystem::new_with_locale_and_db("en-US".into(), fonts);
    Mutex::new((fonts, false))
});

/// Where shorter lines are.
#[derive(Clone, Copy)]
pub enum Side {
    Start,
    Middle,
}

/// Some text as a picture.
pub struct Letters {
    pub width: usize,
    pub height: usize,
    /// How much of each pixel they cover.
    pub cover: Vec<u8>,
}

impl Letters {
    /// The lines are `spacing` times as far apart as the letters are large.
    pub fn write(text: &str, size: f32, spacing: f32, side: Side) -> Self {
        let mut fonts = FONTS.lock().expect("nothing panics while holding it");
        let (fonts, has_all) = &mut *fonts;
        let mut buffer = lay_out(fonts, text, size, spacing, side);
        let mut runs = buffer.layout_runs();
        if !*has_all && runs.any(|run| run.glyphs.iter().any(|glyph| glyph.glyph_id == 0)) {
            // That takes up to a second, and most names don't need it.
            fonts.db_mut().load_system_fonts();
            *has_all = true;
            buffer = lay_out(fonts, text, size, spacing, side);
        }
        let widest = buffer.layout_runs().map(|run| run.line_w);
        let width = widest.fold(0.0, f32::max).ceil();
        buffer.set_size(Some(width), None);
        buffer.shape_until_scroll(fonts, false);
        let lines = buffer.layout_runs().count() as f32;
        let width = width as usize;
        let height = (lines * buffer.metrics().line_height).ceil() as usize;
        let mut covered = vec![0; width * height];
        let mut put = |x: i32, y: i32, cover: u8| {
            let place = |at: i32| usize::try_from(at).unwrap_or(usize::MAX);
            let (x, y) = (place(x), place(y));
            if x < width && y < height {
                let pixel: &mut u8 = &mut covered[y * width + x];
                *pixel = cover.max(*pixel);
            }
        };
        let black = Color::rgb(0, 0, 0);
        buffer.draw(fonts, &mut SwashCache::new(), black, |x, y, w, h, color| {
            for y in y..y + h as i32 {
                for x in x..x + w as i32 {
                    put(x, y, color.a());
                }
            }
        });
        Self {
            width,
            height,
            cover: covered,
        }
    }

    /// How much the letters cover there, from 0 to 1.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let (left, top) = (x.floor(), y.floor());
        let is_inside = |at: f32, end: usize| at >= 0.0 && at + 1.0 < end as f32;
        if !is_inside(left, self.width) || !is_inside(top, self.height) {
            return 0.0;
        }
        let (across, down) = (x - left, y - top);
        let line = |first: usize| {
            let [left, right] = [first, first + 1].map(|at| f32::from(self.cover[at]) / 255.0);
            left + (right - left) * across
        };
        let first = top as usize * self.width + left as usize;
        let (upper, lower) = (line(first), line(first + self.width));
        upper + (lower - upper) * down
    }
}

fn lay_out(fonts: &mut FontSystem, text: &str, size: f32, spacing: f32, side: Side) -> Buffer {
    let mut buffer = Buffer::new(fonts, Metrics::new(size, size * spacing));
    let align = match side {
        Side::Start => Align::Left,
        Side::Middle => Align::Center,
    };
    let style = Attrs::new()
        .family(Family::Name(FAMILY))
        .weight(Weight::BOLD);
    buffer.set_text(text, &style, Shaping::Advanced, Some(align));
    buffer.shape_until_scroll(fonts, false);
    buffer
}
