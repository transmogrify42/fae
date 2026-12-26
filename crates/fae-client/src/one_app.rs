//! A desktop that shows one app and nothing else. Its window here is like that of any other app: it
//! has the app's title, icon and size, and closing it closes the app.

use crate::session::Remote;
use fae_protocol::{App, ToServer};
use std::time::{Duration, Instant};
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Icon, Window};

/// Closing the window again within this time leaves the app alone, in case it doesn't answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// How much of the screen a new window may take, across and down.
const MOST: [f64; 2] = [0.9, 0.85];

#[derive(Default)]
pub struct OneApp {
    /// None if the desktop shows more than one app.
    title: Option<String>,
    is_full_screen: bool,
    /// When the person has closed the window.
    closed: Option<Instant>,
}

impl OneApp {
    pub fn is_shown(&self) -> bool {
        self.title.is_some()
    }

    /// What to call the window, if the app says.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref().filter(|title| !title.is_empty())
    }

    /// Whether the app has closed its last window.
    pub fn is_over(&self) -> bool {
        self.title.as_deref() == Some("")
    }

    /// Takes in what the app says. `taken` is what the window needs for something else. Returns
    /// the window's new size if it has that already. Otherwise, the window hears of it later.
    pub fn hear(
        &mut self,
        app: &App,
        window: &Window,
        taken: [f32; 2],
    ) -> Option<PhysicalSize<u32>> {
        self.title = Some(app.title.clone().into_owned());
        if !app.icon.is_empty() {
            window.set_window_icon(read_icon(&app.icon));
        }
        if app.is_full_screen != self.is_full_screen {
            self.is_full_screen = app.is_full_screen;
            window.set_fullscreen((app.is_full_screen).then_some(Fullscreen::Borderless(None)));
        }
        if let Some((width, height)) = app.wants
            && window.fullscreen().is_none()
            && !window.is_maximized()
        {
            let wanted = LogicalSize::new(
                f64::from(width) + f64::from(taken[0]),
                f64::from(height) + f64::from(taken[1]),
            );
            return window.request_inner_size(match window.current_monitor() {
                Some(monitor) => shrink(wanted, &monitor),
                None => wanted,
            });
        }
        None
    }

    /// The person closes the window. Returns whether the app closes instead.
    pub fn close(&mut self, remote: &Remote) -> bool {
        let asked = self.closed.replace(Instant::now());
        if self.title().is_none() || asked.is_some_and(|asked| asked.elapsed() < PATIENCE) {
            return false;
        }
        remote.send(ToServer::CloseApp);
        true
    }
}

/// Makes a window's size fit on this monitor.
pub fn shrink(size: LogicalSize<f64>, monitor: &MonitorHandle) -> LogicalSize<f64> {
    let screen = monitor.size().to_logical::<f64>(monitor.scale_factor());
    if screen.width <= 0.0 || screen.height <= 0.0 {
        return size;
    }
    LogicalSize::new(
        size.width.min(screen.width * MOST[0]),
        size.height.min(screen.height * MOST[1]),
    )
}

/// Not every system shows one.
fn read_icon(file: &[u8]) -> Option<Icon> {
    let image = image::load_from_memory(file).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Icon::from_rgba(image.into_raw(), width, height).ok()
}
