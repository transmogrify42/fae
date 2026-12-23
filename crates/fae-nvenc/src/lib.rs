//! Encodes H.264 on NVIDIA GPUs, and moves pictures there from OpenGL.

mod cuda;
mod encoder;
mod session;
mod sys;

pub use cuda::{Context, Device, Memory, Texture, devices};
pub use encoder::{Encoder, Settings};
pub use session::{Capability, Codec, Session};
