//! Where someone decides about the history of their clipboard, in the settings.

use crate::history::{State, Wish};
use crate::settings::{choice, setting, switch};
use crate::ui::{Colors, Icon, bold, button, ring};
use egui::text::LayoutJob;
use egui::{FontId, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, vec2};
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
        let about = "Passwords from password managers are left out";
        switch(ui, "Keep a history", about, &mut settings.is_on);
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
        let about = "Cards in groups stay until deleted";
        choice(ui, "Keep for", about, &mut days, all, |days| {
            name(days).into()
        });
        if days != before {
            settings.days = days;
        }
        self.is_sure.take_if(|until| *until < Instant::now());
        let text = if self.is_sure.is_some() {
            "Clear everything?"
        } else {
            "Clear"
        };
        let is_clicked = setting(ui, "Clear history", "Cards in groups stay", |ui| {
            button(ui, text, false, vec2(0.0, 32.0)).clicked()
        });
        if is_clicked {
            if self.is_sure.take().is_some() {
                wish = Some(Wish::Clear);
            } else {
                self.is_sure = Some(Instant::now() + SURE);
                ui.ctx().request_repaint_after(SURE);
            }
        }
        if settings != state.settings {
            let (is_on, days) = (settings.is_on, settings.days);
            wish = Some(Wish::Set { is_on, days });
        }
        wish
    }
}

/// Where the history can be. Returns whether someone has just chosen it.
fn place(ui: &mut Ui, size: Vec2, icon: Icon, name: &str, about: &str, is_on: bool) -> bool {
    let colors = Colors::of(ui.ctx());
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        let label = format!("{name}. {about}");
        WidgetInfo::selected(Role::RadioButton, true, is_on, label)
    });
    let fill = if response.hovered() {
        colors.fill_more
    } else {
        colors.fill
    };
    let painter = ui.painter();
    painter.rect_filled(area, 16.0, fill);
    if is_on {
        let stroke = Stroke::new(2.5, colors.focus);
        painter.rect_stroke(area, 16.0, stroke, StrokeKind::Inside);
    }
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
