//! This computer's clipboard, for text to and from a desktop.
//!
//! It has its own thread, because the app that has the clipboard can take a while to answer.

use crate::session::Remote;
use fae_protocol::ToServer;
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Change {
    /// The connection is new, so the desktop doesn't know what it was offered before.
    Connected,
    /// The person may have copied something since the window last had their attention.
    Returned,
    /// Something was copied in the desktop.
    Copied(String),
    /// Something in the desktop pastes.
    Wanted,
}

/// Starts to do what the changes say. It ends when nobody can send any more.
pub fn start(remote: Remote) -> Sender<Change> {
    let (send, changes) = channel();
    // Without this thread, only the clipboard doesn't work.
    let _ = std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || run(&remote, &changes));
    send
}

fn run(remote: &Remote, changes: &Receiver<Change>) {
    let Ok(mut clipboard) = arboard::Clipboard::new() else {
        return;
    };
    // What both sides have, or this one has offered. That is what the clipboard had when the window
    // last got the person's attention.
    let mut known = String::new();
    let mut is_offered = false;
    for change in changes {
        match change {
            Change::Connected => {
                if is_offered {
                    remote.send(ToServer::OfferText);
                }
            }
            Change::Returned => {
                let text = clipboard.get_text().unwrap_or_default();
                if !text.is_empty() && text != known {
                    known = text;
                    is_offered = true;
                    remote.send(ToServer::OfferText);
                }
            }
            Change::Copied(text) => {
                is_offered = false;
                known.clone_from(&text);
                let _ = clipboard.set_text(text);
            }
            // Only what was offered. The desktop has no business with what someone copies in their
            // other programs meanwhile.
            Change::Wanted => {
                let text = if is_offered { &known[..] } else { "" };
                remote.send(ToServer::Clipboard(text));
            }
        }
    }
}
