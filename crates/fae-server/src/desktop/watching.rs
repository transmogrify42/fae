//! Shows one connection the recordings that it asks for, one after the other. That has its own
//! thread, because disks are slow.

use super::asking::{self, About, tell_about};
use super::history::History;
use super::recordings::Recording;
use super::viewers::Viewers;
use fae_protocol::{Moment, PART, Recorded, RecordingsTold, RecordingsWanted, Stretch, ToClient};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;

/// How many wishes may wait. Clients of ours never have that many.
const WAITING: usize = 64;

/// What someone wants.
enum Wish {
    List,
    Open(String),
    Piece(String, u32),
    Delete(String),
    Search {
        recording: String,
        words: String,
        app: String,
        kind: String,
    },
    Apps(String, u32),
    Ask(Box<Asked>),
    StopAsking,
}

/// A question about a part of a recording, or about all of them if it has no name.
struct Asked {
    number: u32,
    agent: String,
    recording: String,
    since: Duration,
    until: Duration,
    clock: String,
    text: String,
}

pub struct Watching {
    id: u64,
    viewers: Viewers,
    to: mpsc::Sender<Vec<u8>>,
    /// None until they ask for something.
    wishes: Option<mpsc::Sender<Wish>>,
}

impl Watching {
    /// Answers go to `to`.
    pub fn new(id: u64, viewers: Viewers, to: mpsc::Sender<Vec<u8>>) -> Self {
        Self {
            id,
            viewers,
            to,
            wishes: None,
        }
    }

    pub fn wanted(&mut self, what: RecordingsWanted) {
        let wish = match what {
            RecordingsWanted::List => Wish::List,
            RecordingsWanted::Open(id) => Wish::Open(id.into()),
            RecordingsWanted::Piece { recording, number } => Wish::Piece(recording.into(), number),
            RecordingsWanted::Delete(id) => Wish::Delete(id.into()),
            RecordingsWanted::Search {
                recording,
                words,
                app,
                kind,
            } => Wish::Search {
                recording: recording.into(),
                words: words.into(),
                app: app.into(),
                kind: kind.into(),
            },
            RecordingsWanted::Ask(question) => Wish::Ask(Box::new(Asked {
                number: question.number,
                agent: question.agent.into(),
                recording: question.recording.into(),
                since: Duration::from_millis(question.since.into()),
                until: Duration::from_millis(question.until.into()),
                clock: question.clock.into(),
                text: question.text.into(),
            })),
            RecordingsWanted::StopAsking => Wish::StopAsking,
            RecordingsWanted::Apps { recording, since } => Wish::Apps(recording.into(), since),
        };
        let wishes = self.wishes.get_or_insert_with(|| {
            let (wishes, waiting) = mpsc::channel(WAITING);
            let work = Work {
                id: self.id,
                viewers: self.viewers.clone(),
                to: self.to.clone(),
                open: None,
                questions: None,
            };
            drop(spawn_blocking(move || work.run(waiting)));
            wishes
        });
        let _ = wishes.try_send(wish);
    }
}

struct Work {
    id: u64,
    viewers: Viewers,
    to: mpsc::Sender<Vec<u8>>,
    /// What they watch.
    open: Option<Recording>,
    /// Goes to whoever talks with the agent. None until they ask something.
    questions: Option<mpsc::Sender<Option<asking::Question>>>,
}

impl Work {
    fn run(mut self, mut wishes: mpsc::Receiver<Wish>) {
        while let Some(wish) = wishes.blocking_recv() {
            let (recording, done) = match wish {
                Wish::List => (String::new(), self.list()),
                Wish::Open(id) => {
                    let done = self.open(&id);
                    (id, done)
                }
                Wish::Piece(id, number) => {
                    let done = self.piece(&id, number);
                    (id, done)
                }
                Wish::Delete(id) => {
                    let deleted = self.viewers.delete_recording(self.id, &id);
                    (id, deleted.and_then(|()| self.list()))
                }
                Wish::Search {
                    recording,
                    words,
                    app,
                    kind,
                } => {
                    let done = self.search(&recording, &words, &app, &kind);
                    (recording, done)
                }
                Wish::Ask(asked) => {
                    if let Err(problem) = self.ask(&asked) {
                        self.tell(&RecordingsTold::Answer {
                            number: asked.number,
                            text: "",
                            is_done: true,
                            problem: &problem,
                        });
                    }
                    continue;
                }
                Wish::StopAsking => {
                    if let Some(questions) = &self.questions {
                        let _ = questions.blocking_send(None);
                    }
                    continue;
                }
                Wish::Apps(id, since) => {
                    let done = self.apps(&id, since);
                    (id, done)
                }
            };
            if let Err(reason) = done {
                self.tell(&RecordingsTold::Problem {
                    recording: &recording,
                    reason: &reason,
                });
            }
        }
    }

    /// If the connection has ended, this ends soon too.
    fn tell(&self, what: &RecordingsTold) {
        let _ = self
            .to
            .blocking_send(ToClient::Recordings(what.clone()).to_bytes());
    }

    fn list(&self) -> Result<(), String> {
        let all = self.viewers.recordings(self.id)?;
        let all = all.iter().map(|one| self.describe(one)).collect();
        self.tell(&RecordingsTold::List(all));
        Ok(())
    }

    fn describe<'a>(&self, recording: &'a Recording) -> Recorded<'a> {
        let about = &recording.about;
        let since = about.started.duration_since(UNIX_EPOCH).unwrap_or_default();
        Recorded {
            id: recording.id.as_str().into(),
            title: about.title.as_str().into(),
            by: about.by.as_str().into(),
            started: since.as_secs(),
            milliseconds: milliseconds(recording.end),
            bytes: recording.bytes,
            is_on: self.viewers.is_taping(&recording.id),
            is_memory: about.remembers.is_some(),
        }
    }

    fn open(&mut self, id: &str) -> Result<(), String> {
        let recording = self.viewers.recording(self.id, id)?;
        // They can ask again and again while it goes on.
        if self.open.as_ref().is_none_or(|open| open.id != id) {
            self.viewers
                .note_recording(self.id, "watched a recording", id);
        }
        let pieces = recording.pieces.iter();
        let pieces = pieces.map(|piece| (piece.number as u32, milliseconds(piece.start)));
        self.tell(&RecordingsTold::Opened {
            recording: self.describe(&recording),
            pieces: pieces.collect(),
        });
        self.open = Some(recording);
        Ok(())
    }

    fn search(&self, id: &str, words: &str, app: &str, kind: &str) -> Result<(), String> {
        let recordings = if id.is_empty() {
            self.viewers.recordings(self.id)?
        } else {
            vec![self.viewers.recording(self.id, id)?]
        };
        self.viewers
            .note_recording(self.id, "searched recordings", id);
        let mut moments = Vec::new();
        for recording in recordings.iter().rev() {
            for found in recording.search(words, app, kind) {
                let (text, place) = found
                    .line
                    .map(|line| (line.text, line.place))
                    .unwrap_or_default();
                moments.push(Moment {
                    recording: recording.id.as_str().into(),
                    at: milliseconds(found.at),
                    app: found.front.app.into(),
                    title: found.front.title.into(),
                    text: text.into(),
                    place,
                });
            }
        }
        self.tell(&RecordingsTold::Found { words, moments });
        Ok(())
    }

    fn apps(&self, id: &str, since: u32) -> Result<(), String> {
        let apps = self.viewers.recording(self.id, id)?.apps(since.into());
        let stretches = apps.stretches.into_iter().map(|stretch| Stretch {
            at: milliseconds(stretch.at),
            app: stretch.front.app.into(),
            title: stretch.front.title.into(),
            kind: stretch.front.kind.into(),
        });
        let icons = apps.icons.into_iter();
        self.tell(&RecordingsTold::Apps {
            recording: id,
            since,
            stretches: stretches.collect(),
            icons: icons.map(|(app, icon)| (app.into(), icon.into())).collect(),
            busy: apps.busy,
        });
        Ok(())
    }

    fn ask(&mut self, asked: &Asked) -> Result<(), String> {
        let about = if asked.recording.is_empty() {
            let recordings = self.viewers.recordings(self.id)?;
            About::Everything(Arc::new(History::new(recordings, &asked.clock)))
        } else {
            let recording = self.viewers.recording(self.id, &asked.recording)?;
            About::Part(tell_about(
                &recording,
                asked.since,
                asked.until,
                &asked.clock,
            ))
        };
        let setup = self.viewers.agent_for_recording(self.id, &asked.agent)?;
        let question = asking::Question {
            number: asked.number,
            agent: asked.agent.clone(),
            setup,
            text: asked.text.clone(),
            about,
        };
        let questions = self.questions.get_or_insert_with(|| {
            let (questions, waiting) = mpsc::channel(1);
            Handle::current().spawn(asking::run(waiting, self.to.clone()));
            questions
        });
        let sent = questions.blocking_send(Some(question));
        sent.map_err(|_| "The desktop is ending".into())
    }

    fn piece(&self, id: &str, number: u32) -> Result<(), String> {
        let open = self.open.as_ref().filter(|open| open.id == id);
        let open = open.ok_or("Open the recording first")?;
        // They can have lost the permission since then, or it can be deleted.
        self.viewers.recording(self.id, id)?;
        let messages = open.read(number.into())?;
        let mut parts = messages.chunks(PART).peekable();
        while let Some(data) = parts.next() {
            self.tell(&RecordingsTold::Piece {
                recording: id,
                number,
                is_last: parts.peek().is_none(),
                data,
            });
        }
        Ok(())
    }
}

fn milliseconds(time: Duration) -> u32 {
    u32::try_from(time.as_millis()).unwrap_or(u32::MAX)
}
