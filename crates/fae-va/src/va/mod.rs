//! Encodes with VA-API, which works with older GPUs and drivers.

mod display;
mod encoder;
mod surface;
#[allow(warnings, clippy::all)]
#[rustfmt::skip]
mod sys;

pub use display::Display;
pub use encoder::Encoder;
pub use surface::{Reader, Surface};
