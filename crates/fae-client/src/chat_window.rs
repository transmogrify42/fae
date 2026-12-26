//! A window of its own for the chat.

use crate::capture;
use crate::panel::Panel;
use crate::picture::Painter;
use crate::ui::{Layer, Screen};
use crate::window::{Happened, attributes};
use egui_winit::accesskit_winit;
use std::sync::Arc;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

pub struct ChatWindow {
    painter: Painter,
    screen: Screen,
    layer: Option<Layer>,
    pub window: Arc<Window>,
    is_stale: bool,
}

impl ChatWindow {
    pub fn open(
        events: &ActiveEventLoop,
        panel: &Panel,
        main: &Painter,
        proxy: EventLoopProxy<Happened>,
        blocks_capture: bool,
    ) -> Result<Self, String> {
        let options = attributes("Chat")
            .with_inner_size(LogicalSize::new(380, 640))
            .with_min_inner_size(LogicalSize::new(300, 320))
            // Screen readers have to know it before it shows.
            .with_visible(false);
        let window = events
            .create_window(options)
            .map_err(|reason| format!("Can't open a window for the chat: {reason}"))?;
        capture::block(&window, blocks_capture)?;
        let window = Arc::new(window);
        let screen =
            (panel.screen()).beside(events, &events.owned_display_handle(), &window, proxy);
        let painter = main.with_same_images(Arc::clone(&window))?;
        window.set_visible(true);
        Ok(Self {
            painter,
            screen,
            layer: None,
            window,
            is_stale: true,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    /// Something in the chat has changed.
    pub fn refresh(&mut self) {
        self.is_stale = true;
        self.window.request_redraw();
    }

    /// Returns whether the person closes it.
    pub fn hear(&mut self, event: &WindowEvent, panel: &mut Panel) -> bool {
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => return true,
            WindowEvent::RedrawRequested => self.paint(panel),
            WindowEvent::Resized(size) => {
                self.painter.resize(*size);
                self.refresh();
            }
            _ => {}
        }
        if self.screen.hear(&self.window, event) {
            self.refresh();
        }
        false
    }

    pub fn read(&mut self, event: accesskit_winit::WindowEvent) {
        self.screen.read(event);
        self.refresh();
    }

    pub fn wait(&mut self) {
        if self.screen.is_due() {
            self.refresh();
        }
    }

    pub fn next(&self) -> Option<std::time::Instant> {
        self.screen.next()
    }

    fn paint(&mut self, panel: &mut Panel) {
        if std::mem::take(&mut self.is_stale) || self.layer.is_none() {
            self.layer = Some(panel.draw_chat_in(&mut self.screen, &self.window));
        }
        let layer = self.layer.as_mut();
        if (self.painter).paint_with(&self.window, &[], false, layer) {
            self.window.request_redraw();
        }
    }
}
