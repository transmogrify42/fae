//! Title bars for dialogs that have none of their own.

use super::Result;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont, VariableFont, point};
use std::sync::Arc;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, Gcontext, ImageFormat, SetMode,
    Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;

/// How much is above a dialog, and on its other sides.
pub const HEIGHT: u16 = 36;
pub const BORDER: u16 = 1;

/// The button is a square at the right end, this far from the edges.
const BUTTON: u16 = 28;
const GAP: u16 = (HEIGHT - BUTTON) / 2;
/// Half of the cross in it.
const CROSS: f32 = 4.5;

const TEXT: f32 = 15.0;
const MARGIN: f32 = 14.0;

/// The same as in Fae's own clients.
const FONT: &[u8] = include_bytes!("../../../../../fae-client/fonts/atkinson.ttf");
const BAR: [u8; 3] = [0xfb, 0xfb, 0xfd];
const FILL: [u8; 3] = [0xdf, 0xdf, 0xe1];
const EDGE: [u8; 3] = [0xc4, 0xc4, 0xc8];
const DARK: [u8; 3] = [0x1d, 0x1d, 0x1f];
const DIM: [u8; 3] = [0x5f, 0x5f, 0x66];

pub struct TitleBar {
    connection: Arc<RustConnection>,
    root: Window,
    pen: Gcontext,
    font: FontRef<'static>,
}

impl TitleBar {
    pub fn new(connection: &Arc<RustConnection>, root: Window) -> Result<Self> {
        let pen = connection.generate_id()?;
        connection.create_gc(pen, root, &CreateGCAux::new())?;
        let mut font = FontRef::try_from_slice(FONT)?;
        font.set_variation(b"wght", 600.0);
        Ok(Self {
            connection: Arc::clone(connection),
            root,
            pen,
            font,
        })
    }

    /// Puts a frame around a window. Someone else decides how large it is.
    pub fn frame(&self, window: Window) -> Result<Window> {
        let connection = &self.connection;
        let frame = connection.generate_id()?;
        let events = EventMask::SUBSTRUCTURE_REDIRECT
            | EventMask::BUTTON_PRESS
            | EventMask::POINTER_MOTION
            | EventMask::LEAVE_WINDOW
            | EventMask::EXPOSURE;
        let attributes = CreateWindowAux::new()
            .event_mask(events)
            .background_pixel(pixel(EDGE));
        connection.create_window(
            0,
            frame,
            self.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &attributes,
        )?;
        // It must not go away with the frame if Fae stops.
        connection.change_save_set(SetMode::INSERT, window)?;
        connection.reparent_window(window, frame, BORDER as i16, HEIGHT as i16)?;
        Ok(frame)
    }

    pub fn paint(
        &self,
        frame: Window,
        width: u16,
        title: &str,
        has_focus: bool,
        is_on_button: bool,
    ) -> Result<()> {
        let picture = self.draw(width, title, has_focus, is_on_button);
        self.connection.put_image(
            ImageFormat::Z_PIXMAP,
            frame,
            self.pen,
            width,
            HEIGHT,
            0,
            0,
            0,
            self.connection.setup().roots[0].root_depth,
            &picture.pixels,
        )?;
        Ok(())
    }

    fn draw(&self, width: u16, title: &str, has_focus: bool, is_on_button: bool) -> Picture {
        let mut picture = Picture::new(width);
        let ink = if has_focus { DARK } else { DIM };
        let left = button_left(width);
        if is_on_button {
            picture.round_square(left, GAP, BUTTON);
        }
        picture.cross(left, ink);
        let room = f32::from(left) - MARGIN;
        self.write(&mut picture, &self.shorten(title, room), ink);
        picture
    }

    fn write(&self, picture: &mut Picture, text: &str, ink: [u8; 3]) {
        let font = self.font.as_scaled(PxScale::from(TEXT));
        let middle = f32::from(HEIGHT) / 2.0;
        let base = middle + (font.ascent() + font.descent()) / 2.0;
        let mut x = MARGIN;
        let mut last = None;
        for letter in text.chars() {
            let mut glyph = font.scaled_glyph(letter);
            x += last.map_or(0.0, |last| font.kern(last, glyph.id));
            last = Some(glyph.id);
            glyph.position = point(x, base.round());
            x += font.h_advance(glyph.id);
            if let Some(shape) = font.outline_glyph(glyph) {
                let corner = shape.px_bounds().min;
                shape.draw(|across, down, much| {
                    let x = corner.x as i32 + across as i32;
                    let y = corner.y as i32 + down as i32;
                    picture.mix(x, y, ink, much);
                });
            }
        }
    }

    fn length(&self, text: &str) -> f32 {
        let font = self.font.as_scaled(PxScale::from(TEXT));
        let letters = text
            .chars()
            .map(|letter| font.h_advance(font.glyph_id(letter)));
        letters.sum()
    }

    /// Leaves out the end if there isn't enough room.
    fn shorten(&self, text: &str, room: f32) -> String {
        if self.length(text) <= room {
            return text.to_owned();
        }
        let mut short = text.to_owned();
        while short.pop().is_some() {
            let shown = format!("{}\u{2026}", short.trim_end());
            if self.length(&shown) <= room {
                return shown;
            }
        }
        short
    }
}

/// Whether this point in the frame is on the button that closes the window.
pub fn is_on_button(width: u16, x: i16, y: i16) -> bool {
    let left = i32::from(button_left(width));
    let (x, y, side) = (i32::from(x), i32::from(y), i32::from(BUTTON));
    (left..left + side).contains(&x) && (0..i32::from(HEIGHT)).contains(&y)
}

fn button_left(width: u16) -> u16 {
    width.saturating_sub(BUTTON + GAP)
}

fn pixel([red, green, blue]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, red, green, blue])
}

/// Rows of blue, green, red and an unused byte.
struct Picture {
    width: u16,
    pixels: Vec<u8>,
}

impl Picture {
    fn new(width: u16) -> Self {
        let [red, green, blue] = BAR;
        let count = usize::from(width) * usize::from(HEIGHT);
        let mut picture = Self {
            width,
            pixels: [blue, green, red, 0].repeat(count),
        };
        let (right, below) = (i32::from(width) - 1, i32::from(HEIGHT) - 1);
        for x in 0..=right {
            picture.mix(x, 0, EDGE, 1.0);
            picture.mix(x, below, EDGE, 1.0);
        }
        for y in 0..=below {
            picture.mix(0, y, EDGE, 1.0);
            picture.mix(right, y, EDGE, 1.0);
        }
        picture
    }

    fn mix(&mut self, x: i32, y: i32, ink: [u8; 3], much: f32) {
        let (width, height) = (i32::from(self.width), i32::from(HEIGHT));
        if !(0..width).contains(&x) || !(0..height).contains(&y) {
            return;
        }
        let start = (y * width + x) as usize * 4;
        let much = much.clamp(0.0, 1.0);
        for (old, new) in self.pixels[start..start + 3]
            .iter_mut()
            .zip(ink.iter().rev())
        {
            *old = (f32::from(*old) * (1.0 - much) + f32::from(*new) * much).round() as u8;
        }
    }

    /// Calls this for each pixel of the button, with where its middle is from that of the button.
    fn over_button(&mut self, left: u16, ink: [u8; 3], much: impl Fn(f32, f32) -> f32) {
        let half = f32::from(BUTTON) / 2.0;
        for down in 0..BUTTON {
            for across in 0..BUTTON {
                let x = f32::from(across) + 0.5 - half;
                let y = f32::from(down) + 0.5 - half;
                let (across, down) = (i32::from(left + across), i32::from(GAP + down));
                self.mix(across, down, ink, much(x, y));
            }
        }
    }

    fn round_square(&mut self, left: u16, _: u16, side: u16) {
        const ROUND: f32 = 6.0;
        let inner = f32::from(side) / 2.0 - ROUND;
        self.over_button(left, FILL, |x, y| {
            let (x, y) = ((x.abs() - inner).max(0.0), (y.abs() - inner).max(0.0));
            ROUND + 0.5 - x.hypot(y)
        });
    }

    fn cross(&mut self, left: u16, ink: [u8; 3]) {
        const THICK: f32 = 0.75;
        self.over_button(left, ink, |x, y| {
            // How far it is from the nearer of the two lines, and from its end.
            let turned = [(x + y).abs(), (x - y).abs()].map(|side| side / 2.0_f32.sqrt());
            let (across, along) = (turned[0].min(turned[1]), turned[0].max(turned[1]));
            let past = (along - CROSS * 2.0_f32.sqrt()).max(0.0);
            THICK + 0.5 - across.hypot(past)
        });
    }
}
