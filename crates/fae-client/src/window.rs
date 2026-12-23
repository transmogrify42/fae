//! The window that shows a desktop.

use crate::keys;
use crate::picture::Painter;
use crate::session::{self, CursorImage, Event, Remote};
use fae_protocol::ToServer;
use std::collections::HashSet;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{CustomCursor, Window, WindowId};

/// Shows the desktop that `open` connects to, until the person closes the window or the
/// session ends. Must be called on the program's main thread.
pub fn show<From, To>(
    open: impl AsyncFnMut() -> Result<(From, To), String> + Send + 'static,
    secret: Vec<u8>,
) -> Result<(), String>
where
    From: AsyncRead + Unpin + 'static,
    To: AsyncWrite + Unpin + Send + 'static,
{
    let events = EventLoop::with_user_event()
        .build()
        .map_err(|reason| format!("Can't open a window: {reason}"))?;
    let proxy = events.create_proxy();
    let remote = session::start(open, secret, move |event| {
        // This only fails after the window has closed.
        let _ = proxy.send_event(event);
    })
    .map_err(|reason| format!("Can't start a session: {reason}"))?;
    let mut app = App {
        remote,
        shown: None,
        title: String::new(),
        desktop: (0, 0),
        keys: HashSet::new(),
        scrolled: (0.0, 0.0),
        result: Ok(()),
    };
    let ran = events.run_app(&mut app);
    ran.map_err(|reason| format!("The window failed: {reason}"))?;
    app.result
}

struct App {
    remote: Remote,
    /// The window opens once there is a desktop to show.
    shown: Option<Shown>,
    title: String,
    /// The desktop's size in pixels.
    desktop: (u16, u16),
    /// The keys that the desktop thinks are down.
    keys: HashSet<u16>,
    /// Scrolling that is too small to send yet.
    scrolled: (f64, f64),
    result: Result<(), String>,
}

struct Shown {
    window: Arc<Window>,
    painter: Painter,
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        let (width, height) = (f64::from(self.desktop.0), f64::from(self.desktop.1));
        let monitor = events
            .primary_monitor()
            .or_else(|| events.available_monitors().next());
        // One pixel of the desktop on one of the screen, if that fits.
        let mut size = PhysicalSize::new(width, height);
        if let Some(monitor) = monitor {
            let screen = monitor.size().cast::<f64>();
            let fits = (screen.width * 0.9 / width).min(screen.height * 0.85 / height);
            if fits < 1.0 && fits > 0.0 {
                size = PhysicalSize::new(width * fits, height * fits);
            }
        }
        let options = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(size)
            .with_min_inner_size(LogicalSize::new(320, 180));
        let window = events
            .create_window(options)
            .map_err(|reason| format!("Can't open a window: {reason}"))?;
        let window = Arc::new(window);
        let painter = Painter::new(Arc::clone(&window), events.owned_display_handle())?;
        self.shown = Some(Shown { window, painter });
        Ok(())
    }

    fn finish(&mut self, events: &ActiveEventLoop, result: Result<(), String>) {
        self.result = result;
        events.exit();
    }

    fn key(&mut self, event: &KeyEvent) {
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        let down = event.state == ElementState::Pressed;
        let Some(code) = keys::key(code) else {
            return;
        };
        // The desktop repeats keys that are held by itself.
        let changed = if down {
            self.keys.insert(code)
        } else {
            self.keys.remove(&code)
        };
        if changed {
            self.remote.send(ToServer::Key { code, down });
        }
    }

    /// Without the window's attention, the end of a key press would be missed.
    fn release_keys(&mut self) {
        for code in std::mem::take(&mut self.keys) {
            self.remote.send(ToServer::Key { code, down: false });
        }
    }

    fn point(&self, position: PhysicalPosition<f64>) {
        let area = self.shown.as_ref().and_then(|shown| shown.painter.area());
        let Some(area) = area else { return };
        let (x, y) = (
            (position.x - f64::from(area.x)) / f64::from(area.width),
            (position.y - f64::from(area.y)) / f64::from(area.height),
        );
        // The desktop keeps the pointer inside.
        self.remote.send(ToServer::Pointer {
            x: (x * f64::from(self.desktop.0)).floor() as i32,
            y: (y * f64::from(self.desktop.1)).floor() as i32,
        });
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        let (x, y) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (f64::from(x) * 120.0, f64::from(y) * 120.0),
            // A step of a wheel is about 15 pixels.
            MouseScrollDelta::PixelDelta(by) => (by.x * 8.0, by.y * 8.0),
        };
        // Here positive means that the content moves right or down. The protocol counts
        // which way the view moves.
        self.scrolled.0 -= x;
        self.scrolled.1 -= y;
        let (x, y) = (self.scrolled.0.trunc(), self.scrolled.1.trunc());
        if (x, y) != (0.0, 0.0) {
            self.scrolled.0 -= x;
            self.scrolled.1 -= y;
            self.remote.send(ToServer::Scroll {
                x: x as i32,
                y: y as i32,
            });
        }
    }

    fn set_cursor(&self, events: &ActiveEventLoop, cursor: CursorImage) {
        let Some(shown) = &self.shown else { return };
        let (width, height) = (cursor.width, cursor.height);
        shown.window.set_cursor_visible(width > 0);
        let (x, y) = cursor.hotspot;
        // It fails for an empty one, which was hidden above.
        if let Ok(source) = CustomCursor::from_rgba(cursor.pixels, width, height, x, y) {
            shown.window.set_cursor(events.create_custom_cursor(source));
        }
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn user_event(&mut self, events: &ActiveEventLoop, event: Event) {
        match event {
            Event::Connected {
                title,
                width,
                height,
            } => {
                self.title = format!("{title} - Fae");
                self.desktop = (width, height);
                // The desktop let go of them when the last connection ended.
                self.keys.clear();
                if let Some(shown) = &self.shown {
                    shown.window.set_title(&self.title);
                } else if let Err(reason) = self.open(events) {
                    self.finish(events, Err(reason));
                }
            }
            Event::Lost => {
                if let Some(shown) = &self.shown {
                    let title = format!("Reconnecting - {}", self.title);
                    shown.window.set_title(&title);
                }
            }
            Event::Frame(frame) => {
                if let Some(shown) = &mut self.shown {
                    shown.painter.set(&frame);
                    shown.window.request_redraw();
                }
            }
            Event::Cursor(cursor) => self.set_cursor(events, cursor),
            Event::Ended(reason) => self.finish(events, Err(reason)),
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.finish(events, Ok(())),
            WindowEvent::Resized(size) => {
                if let Some(shown) = &mut self.shown {
                    shown.painter.resize(size);
                    shown.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(shown) = &mut self.shown
                    && shown.painter.paint(&shown.window)
                {
                    shown.window.request_redraw();
                }
            }
            WindowEvent::Focused(false) => self.release_keys(),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => self.key(&event),
            WindowEvent::CursorMoved { position, .. } => self.point(position),
            WindowEvent::MouseInput { state, button, .. } => {
                self.remote.send(ToServer::Button {
                    code: keys::button(button),
                    down: state == ElementState::Pressed,
                });
            }
            WindowEvent::MouseWheel { delta, .. } => self.scroll(delta),
            _ => {}
        }
    }
}
