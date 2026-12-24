//! This computer's clipboard, for text and images to and from a desktop.
//!
//! It has its own thread, because the app that has the clipboard can take a while to answer.

use crate::session::Remote;
use arboard::ImageData;
use fae_protocol::{Clipboard as Said, CopiedPart, Gathering, Kind, Received, ToClient, ToServer};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, codecs::png};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Change {
    /// The connection is new, so the desktop doesn't know what it was offered before.
    Connected,
    /// The person may have copied something since the window last had their attention.
    Returned,
    /// Something about the clipboard, from the desktop.
    Heard(Received),
}

/// Starts to do what the changes say. It ends when nobody can send any more.
pub fn start(remote: Remote) -> Sender<Change> {
    let (send, changes) = channel();
    // Without this thread, only the clipboard doesn't work.
    let _ = std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            if let Ok(system) = arboard::Clipboard::new() {
                Clipboard {
                    system,
                    remote,
                    known: None,
                    number: 0,
                    offered: Vec::new(),
                    coming: Vec::new(),
                }
                .run(&changes);
            }
        });
    send
}

struct Clipboard {
    system: arboard::Clipboard,
    remote: Remote,
    /// Tells apart what both sides have, or this one has offered. That is what the clipboard had
    /// when the window last got the person's attention.
    known: Option<u64>,
    number: u64,
    /// Only this. The desktop has no business with what someone copies in their other programs
    /// meanwhile.
    offered: Vec<(Kind, Vec<u8>)>,
    /// What was copied in the desktop, and isn't all here yet.
    coming: Vec<Gathering>,
}

impl Clipboard {
    fn run(mut self, changes: &Receiver<Change>) {
        for change in changes {
            match change {
                Change::Connected => {
                    self.coming.clear();
                    self.offer();
                }
                Change::Returned => {
                    if let Some(things) = self.look() {
                        self.offered = things;
                        self.offer();
                    }
                }
                Change::Heard(message) => {
                    if let Ok(Some(ToClient::Copied(what))) = message.to_client() {
                        self.hear(what);
                    }
                }
            }
        }
    }

    fn say(&self, what: Said) {
        self.remote.send(ToServer::Copied(what));
    }

    fn offer(&mut self) {
        if !self.offered.is_empty() {
            self.number += 1;
            let kinds = self.offered.iter().map(|(kind, _)| *kind).collect();
            self.say(Said::Offer {
                number: self.number,
                kinds,
            });
        }
    }

    /// What is on this computer's clipboard. None if that isn't new.
    fn look(&mut self) -> Option<Vec<(Kind, Vec<u8>)>> {
        let text = self.system.get_text().unwrap_or_default();
        if !text.is_empty() {
            if !self.is_new(&text) {
                return None;
            }
            let html = self.system.get().html().unwrap_or_default();
            let things = [(Kind::Text, text), (Kind::RichText, html)];
            let there = things.into_iter().filter(|(_, text)| !text.is_empty());
            return Some(
                there
                    .map(|(kind, text)| (kind, text.into_bytes()))
                    .collect(),
            );
        }
        let image = self.system.get_image().ok()?;
        self.is_new(&(image.width, image.height, &image.bytes))
            .then(|| write(&image))?
            .map(|image| vec![(Kind::Image, image)])
    }

    fn is_new(&mut self, what: &impl Hash) -> bool {
        let mut hasher = DefaultHasher::new();
        what.hash(&mut hasher);
        let known = Some(hasher.finish());
        std::mem::replace(&mut self.known, known) != known
    }

    fn hear(&mut self, what: Said) {
        match what {
            Said::Offer { number, kinds } => {
                let kinds = kinds.into_iter();
                self.coming = kinds.map(|kind| Gathering::new(number, kind)).collect();
                for coming in &mut self.coming {
                    if let Some(want) = coming.want() {
                        self.remote.send(ToServer::Copied(want));
                    }
                }
            }
            Said::Want {
                number,
                kind,
                start,
            } => {
                let mut things = self.offered.iter();
                let thing = things.find(|(one, _)| *one == kind && number == self.number);
                let all = thing.map_or(&[][..], |(_, data)| data);
                self.say(Said::Part(CopiedPart::of(all, number, kind, start)));
            }
            Said::Part(part) => self.gather(&part),
        }
    }

    fn gather(&mut self, part: &CopiedPart) {
        let Some(place) = self.coming.iter().position(|one| one.is_about(part)) else {
            return;
        };
        if !self.coming[place].add(part) {
            // The desktop has something newer, and says so.
            self.coming.clear();
            return;
        }
        while let Some(want) = self.coming[place].want() {
            self.say(want);
        }
        if self.coming.iter().all(Gathering::is_whole) {
            let things = std::mem::take(&mut self.coming).into_iter();
            self.keep(things.map(|thing| (thing.kind, thing.data)).collect());
        }
    }

    /// Puts what was copied in the desktop on this computer's clipboard.
    fn keep(&mut self, mut things: Vec<(Kind, Vec<u8>)>) {
        let mut take = |kind| {
            let place = things.iter().position(|(one, _)| *one == kind)?;
            Some(things.swap_remove(place).1)
        };
        let mut text = |kind| take(kind).and_then(|text| String::from_utf8(text).ok());
        let (plain, rich) = (text(Kind::Text), text(Kind::RichText));
        let kept = if let Some(plain) = plain {
            self.is_new(&plain);
            match rich {
                Some(rich) => self.system.set_html(rich, Some(plain)),
                None => self.system.set_text(plain),
            }
        } else if let Some(rich) = rich {
            self.system.set_html(rich, None)
        } else if let Some(image) = take(Kind::Image).and_then(|image| read(&image)) {
            self.is_new(&(image.width, image.height, &image.bytes));
            self.system.set_image(image)
        } else {
            return;
        };
        if kept.is_ok() {
            self.offered.clear();
        }
    }
}

/// As PNG. It is quick, because someone may be about to paste it.
fn write(image: &ImageData) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    let (quick, filter) = (png::CompressionType::Fast, png::FilterType::Adaptive);
    png::PngEncoder::new_with_quality(&mut png, quick, filter)
        .write_image(
            &image.bytes,
            image.width as u32,
            image.height as u32,
            ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(png)
}

fn read(png: &[u8]) -> Option<ImageData<'static>> {
    let image = image::load_from_memory_with_format(png, ImageFormat::Png).ok()?;
    let image = image.into_rgba8();
    Some(ImageData {
        width: image.width() as usize,
        height: image.height() as usize,
        bytes: image.into_raw().into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_stay_the_same() {
        let bytes: Vec<u8> = (0..40 * 30 * 4_u32).map(|n| (n * 7 / 3) as u8).collect();
        let image = ImageData {
            width: 40,
            height: 30,
            bytes: bytes.into(),
        };
        let back = read(&write(&image).unwrap()).unwrap();
        assert_eq!((back.width, back.height, back.bytes), (40, 30, image.bytes));
        assert!(read(b"\x89PNG\r\n\x1a\nbroken").is_none());
    }
}
