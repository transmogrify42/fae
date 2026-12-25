//! Encodes H.264 on AMD's and Intel's GPUs.

mod display;
mod encoder;
mod headers;
mod quality;
mod surface;
#[allow(warnings, clippy::all)]
#[rustfmt::skip]
mod sys;

pub use display::Display;
pub use encoder::{Encoder, Settings};
pub use surface::{Plane, Reader, Surface};
