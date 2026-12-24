//! What shows a desktop's programs and takes what people do.

use super::Drawing;
use super::connections::Controllers;
use super::streams::Streams;
use super::system::{Clipboard, InFront};
use std::error::Error;
use std::path::Path;

pub trait Screen {
    fn streams(&mut self) -> &mut Streams;

    /// Waits until something happens or is due, and does it.
    fn step(&mut self) -> Result<(), Box<dyn Error>>;

    fn has_ended(&mut self) -> bool;

    fn drawing(&self) -> Drawing;

    fn screenshot(&mut self, path: &Path) -> Result<(), Box<dyn Error>>;
}

pub struct Started {
    pub screen: Box<dyn Screen>,
    /// What to call it.
    pub program: String,
    pub clipboard: Clipboard,
    pub controllers: Controllers,
    pub in_front: InFront,
    /// While the owner uses it from another computer.
    pub hides_monitor: bool,
}
