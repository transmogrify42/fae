//! The history of the clipboard. The desktop and the native client both keep one, so what they have in
//! common is here: what a card shows, how all of it is encrypted, and how it is kept in files. The
//! page for browsers does the same in `clippings.ts`.

mod face;
mod holding;
mod rich;
mod sealing;
mod shelf;

pub use face::{Face, Link, Preview, Thing, Things, body, color_of, parts_of, small_icon};
pub use holding::{Device, code, holder_id, unwrap, wrap};
pub use rich::{Block, Look, Rich, Run, typefaces_of};
pub use sealing::{Key, KeyBytes};
pub use shelf::{Collected, Shelf, now};
