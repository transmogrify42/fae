//! Where someone decides about the history of their clipboard, in the settings.

use crate::history::{State, Wish};
use crate::settings::{choice, setting, switch};
use crate::ui::{self, Colors, Icon, bold, button, danger_button, ring};
use crate::unlocking::code_of;
use egui::text::LayoutJob;
use egui::{
    Color32, ComboBox, FontId, Role, Sense, Shadow, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, vec2,
};
use fae_protocol::Holder;
use std::time::{Duration, Instant};

/// How long the question stays whether someone is sure.
const SURE: Duration = Duration::from_secs(6);

const DAYS: [(u32, &str); 4] = [
    (1, "1 day"),
    (7, "7 days"),
    (30, "30 days"),
    (365, "1 year"),
];

#[derive(Default)]
pub struct ClipboardSettings {
    /// Until when the next click clears everything.
    is_sure: Option<Instant>,
}

impl ClipboardSettings {
    /// Returns what someone wants to change.
    pub fn draw(&mut self, ui: &mut Ui, state: &State) -> Option<Wish> {
        let mut wish = None;
        let mut settings = state.settings.clone();
        let about = "Saves what you copy, except from password managers";
        switch(ui, "Keep clipboard history", about, &mut settings.is_on);
        if state.rules.on_server() && state.rules.this_computer {
            ui.add_space(6.0);
            let places = [
                (false, Icon::Server, "On the server", "On all your devices"),
                (
                    true,
                    Icon::Computer,
                    "On this computer",
                    "One history for all servers",
                ),
            ];
            let gap = 10.0;
            let size = vec2((ui.available_width() - gap) / 2.0, 116.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (is_here, icon, name, about) in places {
                    if place(ui, size, icon, name, about, is_here == state.is_here) {
                        wish = Some(Wish::KeepHere(is_here));
                    }
                }
            });
            ui.add_space(6.0);
        }
        if state.rules.sign_in && state.rules.certificate && !state.is_here {
            unlock_with(ui, state, &mut wish);
        }
        if state.code.is_some() {
            let about = "For when no device of yours opens the old one";
            if self.asks_twice(ui, "Start a new history", about, "Start") {
                wish = Some(Wish::StartOver);
            }
            return wish;
        }
        for holder in &state.holders {
            wish = device(ui, holder).or(wish);
        }
        // The nearest of those that are there.
        let mut days = (DAYS.iter())
            .map(|(days, _)| *days)
            .find(|days| *days >= settings.days);
        let before = days.get_or_insert(365).to_owned();
        let mut days = before;
        let name = |days| {
            DAYS.iter()
                .find(|(one, _)| *one == days)
                .map_or("", |(_, name)| name)
        };
        let all = DAYS.iter().map(|(days, _)| *days);
        let about = "Deletes older items, except those in groups";
        choice(ui, "Keep history for", about, &mut days, all, |days| {
            name(days).into()
        });
        if days != before {
            settings.days = days;
        }
        if self.asks_twice(
            ui,
            "Clear history",
            "Deletes all items, except those in groups",
            "Clear",
        ) {
            wish = Some(Wish::Clear);
        }
        if settings != state.settings {
            let (is_on, days) = (settings.is_on, settings.days);
            wish = Some(Wish::Set { is_on, days });
        }
        wish
    }

    /// Something that can't be undone. Returns whether they are sure.
    fn asks_twice(&mut self, ui: &mut Ui, label: &str, about: &str, does: &str) -> bool {
        self.is_sure.take_if(|until| *until < Instant::now());
        let text = if self.is_sure.is_some() {
            "Clear everything?"
        } else {
            does
        };
        ui.add_space(12.0);
        let line = Stroke::new(1.0, Colors::of(ui.ctx()).fill_more);
        let across = ui.max_rect().x_range();
        ui.painter().hline(across, ui.cursor().top(), line);
        ui.add_space(8.0);
        let is_clicked = ui.scope(|ui| {
            let red = Colors::of(ui.ctx()).problem;
            ui.visuals_mut().override_text_color = Some(red);
            let press = |ui: &mut Ui| danger_button(ui, text, vec2(0.0, 32.0)).clicked();
            setting(ui, label, about, press)
        });
        let is_clicked = is_clicked.inner;
        if is_clicked && self.is_sure.take().is_none() {
            self.is_sure = Some(Instant::now() + SURE);
            ui.ctx().request_repaint_after(SURE);
            return false;
        }
        is_clicked
    }
}

/// What opens the history on the server.
fn unlock_with(ui: &mut Ui, state: &State, wish: &mut Option<Wish>) {
    let is_sealed = state.settings.is_sealed;
    let sealed = if state.has_certificate {
        (
            true,
            "Your certificate",
            "Only you can open it. Nobody can recover it if you lose the certificate",
        )
    } else {
        (
            true,
            "Your devices",
            "Only devices that you allow can open it. Nobody can recover it if you lose them all",
        )
    };
    let ways = [
        (
            false,
            "Your sign-in",
            "Opens on any device. Nothing is lost if you replace your password or certificate",
        ),
        sealed,
    ];
    let label = "Unlock history with";
    setting(ui, label, "The history is encrypted on the server", |ui| {
        if state.is_turning {
            ui.label("Encrypting…");
            return;
        }
        let name = ways[usize::from(is_sealed)].1;
        // Only something that has the key can change that.
        if state.code.is_some() {
            ui.label(name);
            return;
        }
        let list = ComboBox::from_id_salt(label)
            .width(152.0)
            .selected_text(name);
        let shown = list.show_ui(ui, |ui| {
            for (seals, name, about) in ways {
                if way(ui, name, about, seals == is_sealed) && seals != is_sealed {
                    *wish = Some(Wish::Seal(seals));
                }
            }
        });
        ui::list(ui, &shown.response, label, name);
    });
}

/// One of the ways, with what it means.
fn way(ui: &mut Ui, name: &str, about: &str, is_on: bool) -> bool {
    let colors = Colors::of(ui.ctx());
    let width = 340.0;
    let font = FontId::proportional(13.0);
    let about_text = LayoutJob::simple(about.into(), font, colors.dim, width - 56.0);
    let about_text = ui.painter().layout_job(about_text);
    let size = vec2(width, about_text.size().y + 40.0);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        let label = format!("{name}. {about}");
        WidgetInfo::selected(Role::MenuItemRadio, true, is_on, label)
    });
    let painter = ui.painter();
    if response.hovered() || is_on {
        let fill = if response.hovered() {
            colors.fill_more
        } else {
            colors.fill
        };
        painter.rect_filled(area, 10.0, fill);
    }
    if is_on {
        let stroke = Stroke::new(2.0, colors.focus);
        Icon::Check.paint(painter, area.min + vec2(22.0, 20.0), 18.0, stroke);
    }
    let start = area.min + vec2(44.0, 10.0);
    let name = painter.layout_no_wrap(name.into(), bold(15.0), colors.text);
    painter.galley(start, name, colors.text);
    painter.galley(start + vec2(0.0, 20.0), about_text, colors.dim);
    ring(ui, &response, 10.0);
    response.clicked()
}

/// Another device or certificate that opens a sealed history, or asks for that.
fn device(ui: &mut Ui, holder: &Holder) -> Option<Wish> {
    let asks = holder.wrapped.is_empty();
    let about = if asks {
        format!("Allow it if it shows {}", code_of(holder))
    } else if holder.is_certificate {
        "This certificate opens your history".into()
    } else {
        "This device opens your history".into()
    };
    let mut wish = None;
    setting(ui, &holder.name, &about, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let size = vec2(0.0, 32.0);
        if asks && button(ui, "Allow", true, size).clicked() {
            wish = Some(Wish::Allow(holder.clone()));
        }
        if button(ui, "Remove", false, size).clicked() {
            wish = Some(Wish::Forbid(holder.clone()));
        }
    });
    wish
}

/// Where the history can be. Returns whether someone has just chosen it.
fn place(ui: &mut Ui, size: Vec2, icon: Icon, name: &str, about: &str, is_on: bool) -> bool {
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        let label = format!("{name}. {about}");
        WidgetInfo::selected(Role::RadioButton, true, is_on, label)
    });
    // Like cards that lie on the panel.
    let fill = if ui.visuals().dark_mode {
        colors.fill
    } else {
        Color32::WHITE
    };
    let shadow = Shadow {
        offset: [0, 2],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(28),
    };
    let edge = match (is_on, response.hovered()) {
        (true, _) => Stroke::new(3.0, colors.focus),
        (false, true) => Stroke::new(1.0, colors.switch),
        (false, false) => Stroke::new(1.0, colors.edge),
    };
    let painter = ui.painter();
    painter.add(shadow.as_shape(area, 16));
    painter.rect(area, 16.0, fill, edge, StrokeKind::Inside);
    let start = area.min + vec2(16.0, 16.0);
    let stroke = Stroke::new(1.8, colors.focus);
    icon.paint(painter, start + Vec2::splat(13.0), 28.0, stroke);
    let width = area.width() - 28.0;
    let name = LayoutJob::simple(name.into(), bold(15.0), colors.text, width);
    let about = LayoutJob::simple(about.into(), FontId::proportional(13.0), colors.dim, width);
    painter.galley(
        start + vec2(0.0, 38.0),
        painter.layout_job(name),
        colors.text,
    );
    painter.galley(
        start + vec2(0.0, 60.0),
        painter.layout_job(about),
        colors.dim,
    );
    ring(ui, &response, 16.0);
    response.clicked() && !is_on
}
