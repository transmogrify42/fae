//! The question before a recording, or a part of it, becomes a video that anyone can watch.

use crate::courier::Film;
use crate::recordings::lasted;
use crate::ui::{Colors, bold, button, card, cross, row};
use crate::watching::clock;
use egui::{Align, Color32, Context, Id, Layout, Modal, RichText, vec2};
use fae_protocol::Recorded;

pub struct Exporting {
    pub film: Film,
    /// The name for the file.
    pub name: String,
    about: String,
}

pub enum Answer {
    Yes,
    No,
}

impl Exporting {
    /// `part` is what to call this part. The times are in milliseconds since the recording started.
    pub fn new(recording: &Recorded, since: u32, until: u32, part: &str) -> Self {
        let when = clock(recording.started, since, "%Y-%m-%d %H.%M");
        // In whole seconds, like the times in `part`.
        let long = (until / 1000).saturating_sub(since / 1000) * 1000;
        Self {
            film: Film {
                recording: recording.id.to_string(),
                since,
                until,
            },
            // Such as ":32", for one without a name.
            name: match recording.title.strip_prefix(':') {
                Some(display) => format!("Desktop {display} {when}.mp4"),
                None => format!("{} {when}.mp4", recording.title),
            },
            about: format!("{part}, {}.", lasted(long)),
        }
    }

    pub fn whole(recording: &Recorded, since: u32, until: u32) -> Self {
        Self::new(recording, since, until, "The whole recording")
    }

    /// Returns what someone says to it, if they have.
    pub fn draw(&self, context: &Context) -> Option<Answer> {
        let shown = Modal::new(Id::unique("exporting"))
            .backdrop_color(Color32::TRANSPARENT)
            .frame(card(Colors::of(context), 28).inner_margin(24))
            .show(context, |ui| {
                ui.set_width(336.0);
                ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                let mut answer = None;
                row(ui, 32.0, |ui| {
                    ui.label(RichText::new("Export video").font(bold(26.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if cross(ui, "Close", true).clicked() {
                            answer = Some(Answer::No);
                        }
                    });
                });
                ui.add_space(16.0);
                ui.label(&self.about);
                ui.add_space(8.0);
                let warning =
                    "The video isn\u{2019}t encrypted. Anyone who has the file can watch it.";
                ui.label(RichText::new(warning).color(Colors::of(context).dim));
                ui.add_space(20.0);
                let size = vec2(ui.available_width(), 48.0);
                if button(ui, "Export", true, size).clicked() {
                    answer = Some(Answer::Yes);
                }
                answer
            });
        let closes = shown.should_close().then_some(Answer::No);
        shown.inner.or(closes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_goes_with_the_times() {
        let recording = Recorded {
            id: "7".into(),
            title: ":71".into(),
            by: "".into(),
            started: 0,
            milliseconds: 13_000,
            bytes: 0,
            is_on: false,
            is_memory: false,
        };
        let part = Exporting::new(&recording, 3900, 7100, "0:03 to 0:07");
        assert_eq!(part.about, "0:03 to 0:07, 4 seconds.");
        assert!(part.name.starts_with("Desktop 71 "));
        assert_eq!((part.film.since, part.film.until), (3900, 7100));
    }
}
