//! Questions to an agent about a part of a recording. Only the person who asks gets the answers.

use crate::markdown::{Block, Kind, Piece, parse};
use crate::prose::{Ink, draw_block};
use crate::session::Remote;
use crate::ui::{Colors, bold, button, field};
use egui::{ComboBox, Key, Label, RichText, Role, ScrollArea, Ui, WidgetInfo, vec2};
use fae_protocol::{Question, RecordingsWanted, ToServer};

const IDEAS: [&str; 2] = ["What happened here?", "List what was done, and when"];

struct Turn {
    /// The part, if the question before was about another one.
    about: Option<String>,
    question: String,
    answer: Vec<Block>,
    is_done: bool,
    problem: String,
}

/// What a question is about.
pub struct About<'a> {
    pub recording: &'a str,
    pub since: u32,
    pub until: u32,
    /// What the clock said when it started.
    pub clock: &'a str,
    /// The part, for a person.
    pub name: &'a str,
}

pub struct Asking {
    remote: Remote,
    question: String,
    agent: String,
    turns: Vec<Turn>,
    about: String,
    /// Of the last question.
    number: u32,
    has_focus: bool,
}

impl Drop for Asking {
    fn drop(&mut self) {
        if self.number > 0 {
            (self.remote).send(ToServer::Recordings(RecordingsWanted::StopAsking));
        }
    }
}

impl Asking {
    pub fn new(remote: Remote) -> Self {
        Self {
            remote,
            question: String::new(),
            agent: String::new(),
            turns: Vec::new(),
            about: String::new(),
            number: 0,
            has_focus: false,
        }
    }

    /// It takes the keyboard when it shows next.
    pub fn open(&mut self) {
        self.has_focus = false;
    }

    /// `time` is how to write one.
    pub fn hear(
        &mut self,
        number: u32,
        text: &str,
        is_done: bool,
        problem: &str,
        time: impl Fn(u32) -> String,
    ) {
        if number != self.number {
            return;
        }
        if let Some(turn) = self.turns.last_mut() {
            turn.answer = parse(text, &[]);
            find_times(&mut turn.answer, time);
            turn.is_done = is_done;
            turn.problem = problem.to_owned();
        }
    }

    fn ask(&mut self, text: &str, about: &About) {
        self.number += 1;
        if let Some(last) = self.turns.last_mut() {
            // Nothing more comes for that one.
            last.is_done = true;
        }
        let is_other = !self.turns.is_empty() && self.about != about.name;
        self.about = about.name.to_owned();
        self.turns.push(Turn {
            about: is_other.then(|| about.name.to_owned()),
            question: text.to_owned(),
            answer: Vec::new(),
            is_done: false,
            problem: String::new(),
        });
        let question = Question {
            number: self.number,
            agent: &self.agent,
            recording: about.recording,
            since: about.since,
            until: about.until,
            clock: about.clock,
            text,
        };
        (self.remote).send(ToServer::Recordings(RecordingsWanted::Ask(question)));
    }

    /// Returns the moment that someone wants to see.
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        agents: &[String],
        about: &About,
        most: f32,
    ) -> Option<u32> {
        if !agents.contains(&self.agent) {
            self.agent = agents.first().cloned().unwrap_or_default();
        }
        ui.spacing_mut().item_spacing.y = 10.0;
        ui.label(RichText::new(about.name).font(bold(16.0)));
        let mut wanted = None;
        if self.turns.is_empty() {
            for idea in IDEAS {
                if button(ui, idea, false, vec2(0.0, 36.0)).clicked() {
                    self.ask(idea, about);
                }
            }
        } else {
            let list = ScrollArea::vertical()
                .max_height(most)
                .min_scrolled_height(most)
                .stick_to_bottom(true);
            list.show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (index, turn) in self.turns.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(10.0);
                    }
                    let seen = ui.push_id(index, |ui| draw_turn(ui, turn, &self.agent));
                    wanted = wanted.or(seen.inner);
                }
            });
        }
        const HINT: &str = "Ask about this part";
        let field = field(ui, &mut self.question, HINT, false);
        let question = &self.question;
        field.widget_info(|| WidgetInfo::text_edit(true, question.as_str(), question, HINT));
        let is_sent = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        if is_sent {
            let question = std::mem::take(&mut self.question);
            if !question.trim().is_empty() {
                self.ask(question.trim(), about);
            }
        }
        if is_sent || !std::mem::replace(&mut self.has_focus, true) {
            field.request_focus();
        }
        if agents.len() > 1 {
            let list = ComboBox::from_id_salt("agent")
                .width(ui.available_width())
                .selected_text(&self.agent)
                .show_ui(ui, |ui| {
                    for agent in agents {
                        ui.selectable_value(&mut self.agent, agent.clone(), agent);
                    }
                });
            let agent = &self.agent;
            list.response.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::ComboBox, true, "Agent");
                info.current_text_value = Some(agent.clone());
                info
            });
        }
        wanted
    }
}

fn draw_turn(ui: &mut Ui, turn: &Turn, agent: &str) -> Option<u32> {
    let colors = Colors::of(ui.ctx());
    let ink = Ink {
        text: colors.text,
        dim: colors.dim,
        link: colors.focus,
        code: colors.fill_more,
    };
    ui.spacing_mut().item_spacing.y = 6.0;
    // Lines are only as high as their text.
    ui.spacing_mut().interact_size.y = 0.0;
    let small = |text: &str| RichText::new(text).size(13.0).color(colors.dim);
    if let Some(about) = &turn.about {
        ui.label(small(about));
    }
    ui.add(Label::new(RichText::new(&turn.question).font(bold(15.0))).wrap());
    let mut wanted = None;
    for block in &turn.answer {
        wanted = wanted.or(draw_block(ui, block, ink));
    }
    if !turn.problem.is_empty() {
        let text = format!("{agent} can’t answer. {}", turn.problem);
        ui.add(Label::new(RichText::new(text).color(colors.dim)).wrap());
    } else if turn.answer.is_empty() && !turn.is_done {
        ui.label(RichText::new("Reading…").color(colors.dim));
    }
    wanted
}

/// Such as 1:02:09, in milliseconds.
fn milliseconds(time: &str) -> Option<u32> {
    let parts: Vec<&str> = time.split(':').collect();
    let is_time = (2..=3).contains(&parts.len())
        && parts.iter().all(|part| (1..=3).contains(&part.len()))
        && parts.last()?.len() == 2;
    let seconds = parts.iter().try_fold(0_u32, |sum, part| {
        let is_number = part.bytes().all(|sign| sign.is_ascii_digit());
        sum.checked_mul(60)?
            .checked_add(part.parse().ok().filter(|_| is_number)?)
    });
    seconds.filter(|_| is_time)?.checked_mul(1000)
}

/// Agents write times in brackets. People can click on them.
fn find_times(blocks: &mut [Block], time: impl Fn(u32) -> String) {
    let mut change = |pieces: &mut Vec<Piece>| {
        let old = std::mem::take(pieces);
        for Piece { kind, text } in old {
            if matches!(kind, Kind::Code | Kind::Link) {
                pieces.push(Piece { kind, text });
                continue;
            }
            let mut rest = &*text;
            let mut from = 0;
            while let Some(start) = rest[from..].find('[').map(|start| from + start) {
                let end = rest[start..].find(']').map(|end| start + end);
                let at = end.and_then(|end| milliseconds(&rest[start + 1..end]));
                let (Some(end), Some(at)) = (end, at) else {
                    from = start + 1;
                    continue;
                };
                let before = rest[..start].to_owned();
                if !before.is_empty() {
                    pieces.push(Piece { kind, text: before });
                }
                pieces.push(Piece {
                    kind: Kind::Moment(at),
                    text: time(at),
                });
                (rest, from) = (&rest[end + 1..], 0);
            }
            if !rest.is_empty() {
                let text = rest.to_owned();
                pieces.push(Piece { kind, text });
            }
        }
    };
    for block in blocks {
        match block {
            Block::Paragraph(pieces) | Block::Quote(pieces) => change(pieces),
            Block::List { items, .. } => items.iter_mut().for_each(&mut change),
            Block::Code(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_in_answers_go_there() {
        assert_eq!(milliseconds("1:02:05"), Some(3_725_000));
        assert_eq!(milliseconds("0:07"), Some(7000));
        for other in ["7", "1:2", "a:07", "1:+7", "1:2:3:04"] {
            assert_eq!(milliseconds(other), None);
        }
        let mut blocks = parse("At [0:07] and [1:02:05] in [this]", &[]);
        find_times(&mut blocks, |at| format!("{at} ms"));
        let Block::Paragraph(pieces) = &blocks[0] else {
            panic!("{blocks:?}");
        };
        let pieces: Vec<_> = (pieces.iter())
            .map(|piece| (piece.kind, &*piece.text))
            .collect();
        assert_eq!(
            pieces,
            [
                (Kind::Text, "At "),
                (Kind::Moment(7000), "7000 ms"),
                (Kind::Text, " and "),
                (Kind::Moment(3_725_000), "3725000 ms"),
                (Kind::Text, " in [this]"),
            ]
        );
    }
}
