//! Draws the Markdown of messages and of an agent's answers.

use crate::browser;
use crate::markdown::{Block, Kind, Piece};
use crate::ui::{bold, ring};
use egui::{
    Color32, FontId, Frame, Label, Margin, Rect, RichText, Role, Sense, Ui, Vec2, WidgetInfo, vec2,
};

/// Colors in one's own messages, and in those of others.
#[derive(Clone, Copy)]
pub struct Ink {
    pub text: Color32,
    pub dim: Color32,
    pub link: Color32,
    pub code: Color32,
}

/// Returns the moment that someone wants to see.
pub fn draw_block(ui: &mut Ui, block: &Block, ink: Ink) -> Option<usize> {
    let mut wanted = None;
    match block {
        Block::Paragraph(pieces) => wanted = draw_pieces(ui, pieces, ink),
        Block::Quote(pieces) => {
            let content = ui.horizontal(|ui| {
                ui.add_space(13.0);
                ui.vertical(|ui| {
                    let text = ink.dim;
                    wanted = draw_pieces(ui, pieces, Ink { text, ..ink });
                });
            });
            let area = content.response.rect;
            let bar = Rect::from_min_size(area.min, vec2(3.0, area.height()));
            ui.painter().rect_filled(bar, 0.0, ink.dim);
        }
        Block::Code(text) => draw_code(ui, text, ink),
        Block::List { is_numbered, items } => {
            for (index, item) in items.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mark = if *is_numbered {
                        format!("{}.", index + 1)
                    } else {
                        "•".to_owned()
                    };
                    let (area, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    let place = area.right_center() - vec2(6.0, 0.0);
                    let font = FontId::proportional(15.0);
                    let right = egui::Align2::RIGHT_CENTER;
                    ui.painter().text(place, right, mark, font, ink.text);
                    ui.vertical(|ui| wanted = draw_pieces(ui, item, ink).or(wanted));
                });
            }
        }
    }
    wanted
}

fn draw_code(ui: &mut Ui, text: &str, ink: Ink) {
    let frame = Frame::new()
        .fill(ink.code)
        .corner_radius(5)
        .inner_margin(Margin::symmetric(10, 8));
    frame.show(ui, |ui| {
        ui.add(Label::new(RichText::new(text).monospace().size(13.0)).wrap());
    });
}

fn draw_pieces(ui: &mut Ui, pieces: &[Piece], ink: Ink) -> Option<usize> {
    let mut wanted = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for Piece { kind, text } in pieces {
            let plain = RichText::new(text).color(ink.text);
            let text = match kind {
                Kind::Text => plain,
                Kind::Code => plain.monospace().size(13.0).background_color(ink.code),
                Kind::Strong | Kind::Mention => plain.font(bold(15.0)),
                Kind::Emphasis => plain.italics(),
                Kind::Struck => plain.strikethrough(),
                Kind::Moment(at) => {
                    if draw_moment(ui, text, ink) {
                        wanted = Some(*at);
                    }
                    continue;
                }
                Kind::Link => {
                    let link = plain.color(ink.link).underline();
                    let response = ui.add(Label::new(link).sense(Sense::click()));
                    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, text));
                    ring(ui, &response, 2.0);
                    if response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        browser::open(text);
                    }
                    continue;
                }
            };
            ui.label(text);
        }
    });
    wanted
}

/// A time that goes there.
fn draw_moment(ui: &mut Ui, text: &str, ink: Ink) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(15.0), ink.text);
    let (area, response) = ui.allocate_exact_size(galley.size() + vec2(12.0, 0.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let fill = if response.hovered() {
        ink.dim.gamma_multiply(0.5)
    } else {
        ink.code
    };
    ui.painter().rect_filled(area, 6.0, fill);
    ui.painter()
        .galley(area.min + vec2(6.0, 0.0), galley, ink.text);
    ring(ui, &response, 6.0);
    response.clicked()
}
