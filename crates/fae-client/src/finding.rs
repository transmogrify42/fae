//! Looks for words in recordings, in one of them or in all.

use crate::session::Remote;
use crate::timeline::{Only, Timeline};
use crate::ui::{Colors, bold, field, ring};
use egui::{Label, Rect, Response, RichText, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use fae_protocol::{Moment, RecordingsWanted, ToServer};
use std::time::{Duration, Instant};

/// How long people may think between two letters.
const TYPING: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Search {
    words: String,
    /// When to look for them.
    look_at: Option<Instant>,
    /// What was found, and for which words.
    found: Option<(String, Vec<Moment<'static>>)>,
}

impl Search {
    /// Empty if nobody looks for anything.
    pub fn words(&self) -> &str {
        self.words.trim()
    }

    pub fn draw_field(&mut self, ui: &mut Ui, hint: &str) -> Response {
        let field = field(ui, &mut self.words, hint, false);
        let words = &self.words;
        field.widget_info(|| WidgetInfo::text_edit(true, words.as_str(), words.as_str(), hint));
        if field.changed() {
            self.look_at = Some(Instant::now() + TYPING);
            if self.words().is_empty() {
                self.found = None;
            }
        }
        field
    }

    /// Something else about it has changed.
    pub fn look_again(&mut self) {
        self.look_at = Some(Instant::now());
    }

    /// Asks once nobody types any more. An empty name means all recordings.
    pub fn ask(&mut self, ui: &Ui, remote: &Remote, recording: &str, only: &Only) {
        let Some(look_at) = self.look_at else {
            return;
        };
        let wait = look_at.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            ui.ctx().request_repaint_after(wait);
            return;
        }
        self.look_at = None;
        let words = self.words();
        if !words.is_empty() {
            let search = RecordingsWanted::Search {
                recording,
                words,
                app: &only.app,
                kind: &only.kind,
            };
            remote.send(ToServer::Recordings(search));
        }
    }

    /// Returns whether someone still wants to know that.
    pub fn hear(&mut self, words: &str, moments: Vec<Moment>) -> bool {
        let is_wanted = words == self.words();
        if is_wanted {
            let moments = moments.into_iter().map(Moment::into_owned).collect();
            self.found = Some((words.to_owned(), moments));
        }
        is_wanted
    }

    pub fn found(&self) -> &[Moment<'static>] {
        self.found.as_ref().map_or(&[], |(_, moments)| moments)
    }

    /// `timeline` has the pictures of the apps. Returns the one that someone wants to see.
    pub fn draw_found(
        &self,
        ui: &mut Ui,
        time: impl Fn(&Moment) -> String,
        timeline: Option<&Timeline>,
    ) -> Option<&Moment<'static>> {
        let (words, moments) = self.found.as_ref()?;
        if moments.is_empty() {
            let text = format!("Nothing says “{words}”.");
            let color = Colors::of(ui.ctx()).dim;
            ui.add(Label::new(RichText::new(text).color(color)).wrap());
        }
        let mut wanted = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        for (index, moment) in moments.iter().enumerate() {
            let row = ui.push_id(index, |ui| draw_moment(ui, moment, &time(moment), timeline));
            if row.inner {
                wanted = Some(moment);
            }
        }
        wanted
    }
}

fn draw_moment(ui: &mut Ui, moment: &Moment, time: &str, timeline: Option<&Timeline>) -> bool {
    let colors = Colors::of(ui.ctx());
    let names = [&moment.text, &moment.title, &moment.app];
    let mut names = names.into_iter().filter(|name| !name.is_empty());
    let text = names.next().map_or("", |name| name);
    let place = if moment.text.is_empty() {
        &moment.app
    } else {
        names.next().unwrap_or(&moment.app)
    };
    let about = if place.is_empty() {
        time.to_owned()
    } else {
        format!("{time}, {place}")
    };
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
    if !ui.is_rect_visible(area) {
        return false;
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{text}, {about}")));
    if response.hovered() {
        ui.painter().rect_filled(area, 12.0, colors.fill);
    }
    let mut left = area.left() + 10.0;
    if let Some(timeline) = timeline.filter(|_| !moment.app.is_empty()) {
        let corner = pos2(left, area.center().y - 9.0);
        timeline.badge(
            ui,
            &moment.app,
            Rect::from_min_size(corner, vec2(18.0, 18.0)),
        );
        left += 28.0;
    }
    let lines = [
        (text, bold(15.0), colors.text, 8.0),
        (&about, egui::FontId::proportional(13.0), colors.dim, 29.0),
    ];
    for (text, font, color, down) in lines {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(area.right() - 10.0 - left);
        let galley = ui.painter().layout_job(job);
        (ui.painter()).galley(pos2(left, area.top() + down), galley, color);
    }
    ring(ui, &response, 12.0);
    response.clicked()
}
