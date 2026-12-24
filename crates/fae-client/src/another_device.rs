//! A code that the owner scans with another device, to go on there.

use crate::session::Remote;
use crate::ui::{Colors, button};
use egui::{ColorImage, Image, RichText, TextureHandle, TextureOptions, Ui, Vec2, vec2};
use fae_protocol::link::Place;
use fae_protocol::{Code, ToServer};

/// How wide it is, and the light squares that cameras want around it.
const WIDTH: f32 = 208.0;
const MARGIN: usize = 4;

pub struct AnotherDevice {
    remote: Remote,
    /// Where this one has reached the desktop, if over the network.
    pub reached: Option<Place>,
    /// None until the desktop has answered.
    code: Option<Code<'static>>,
    picture: Option<TextureHandle>,
    is_copied: bool,
}

impl AnotherDevice {
    pub fn new(remote: Remote) -> Self {
        Self {
            remote,
            reached: None,
            code: None,
            picture: None,
            is_copied: false,
        }
    }

    /// A code works once and not for long, so this gets a new one each time.
    pub fn ask(&mut self) {
        self.code = None;
        self.picture = None;
        self.is_copied = false;
        let reached = self.reached.as_ref().map(ToString::to_string);
        self.remote
            .send(ToServer::MakeCode(&reached.unwrap_or_default()));
    }

    pub fn hear(&mut self, code: Code<'static>) {
        self.code = Some(code);
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let Some(code) = &self.code else { return };
        let dim = Colors::of(ui.ctx()).dim;
        if code.link.is_empty() {
            let why = "The network can’t reach this desktop, because it was started with --local.";
            ui.label(RichText::new(why).color(dim));
            return;
        }
        let picture = self.picture.get_or_insert_with(|| {
            let options = TextureOptions::NEAREST;
            ui.ctx().load_texture("code", draw(&code.squares), options)
        });
        let picture = Image::new((picture.id(), Vec2::splat(WIDTH)))
            .corner_radius(12)
            .alt_text("A QR code with the link");
        let explain = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label("Scan this with your phone, or open the link on another computer.");
            // Without a secret, it leads to where people sign in.
            let about = if code.link.contains('#') {
                "It works once, in the next 10 minutes, and gives full control. Show it to nobody."
            } else {
                "You sign in there as you did here."
            };
            ui.label(RichText::new(about).size(13.0).color(dim));
            let text = if self.is_copied {
                "Copied"
            } else {
                "Copy link"
            };
            let copies = button(ui, text, false, vec2(112.0, 36.0)).clicked();
            if copies {
                ui.ctx().copy_text(code.link.clone().into_owned());
            }
            copies
        };
        let is_wide = ui.available_width() > WIDTH + 140.0;
        let copies = if is_wide {
            let row = ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                ui.add(picture);
                ui.vertical(explain).inner
            });
            row.inner
        } else {
            ui.vertical_centered(|ui| ui.add(picture));
            ui.add_space(8.0);
            explain(ui)
        };
        self.is_copied |= copies;
    }
}

fn draw(squares: &[u8]) -> ColorImage {
    let side = squares.len().isqrt();
    let whole = side + 2 * MARGIN;
    let mut gray = vec![255; whole * whole];
    for (y, row) in squares.chunks(side.max(1)).enumerate() {
        for (x, square) in row.iter().enumerate() {
            if *square != 0 {
                gray[(y + MARGIN) * whole + x + MARGIN] = 0;
            }
        }
    }
    ColorImage::from_gray([whole, whole], &gray)
}
