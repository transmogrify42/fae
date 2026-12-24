//! What shows a desktop's programs and takes what people do.

use super::Drawing;
use super::connections::Controllers;
use super::input::Input;
use super::streams::Streams;
use super::x_display::XDisplay;
use calloop::channel::Channel;
use calloop::ping::PingSource;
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

/// What a screen has to listen to.
pub struct Events {
    /// Someone may be able to take a picture now.
    pub woken: PingSource,
    pub inputs: Channel<Input>,
}

pub struct Started {
    pub screen: Box<dyn Screen>,
    /// What to call it.
    pub program: String,
    /// How apps reach it.
    pub way_in: XDisplay,
    pub controllers: Controllers,
    /// While the owner uses it from another computer.
    pub hides_monitor: bool,
}
