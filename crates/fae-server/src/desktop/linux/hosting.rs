//! What other compositors ask for before they show themselves in Fae's. KDE's needs all of this.

use super::compositor::Compositor;
use smithay::input::pointer::PointerHandle;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Clock, Logical, Monotonic, Point};
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};
use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState,
};
use smithay::wayland::pointer_constraints::{PointerConstraintsHandler, PointerConstraintsState};
use smithay::wayland::presentation::{PresentationFeedbackCachedState, PresentationState, Refresh};
use smithay::wayland::single_pixel_buffer::SinglePixelBufferState;
use smithay::wayland::xdg_toplevel_icon::{XdgToplevelIconHandler, XdgToplevelIconManager};
use smithay::{
    delegate_keyboard_shortcuts_inhibit, delegate_pointer_constraints, delegate_presentation,
    delegate_single_pixel_buffer, delegate_xdg_toplevel_icon,
};
use std::time::Duration;

/// Dropping these would take them away.
pub struct Hosting {
    shortcuts: KeyboardShortcutsInhibitState,
    _constraints: PointerConstraintsState,
    _icons: XdgToplevelIconManager,
    _presentation: PresentationState,
    _single_pixels: SinglePixelBufferState,
}

impl Hosting {
    pub fn new(display: &DisplayHandle) -> Self {
        let clock = Clock::<Monotonic>::new().id() as u32;
        Self {
            shortcuts: KeyboardShortcutsInhibitState::new::<Compositor>(display),
            _constraints: PointerConstraintsState::new::<Compositor>(display),
            _icons: XdgToplevelIconManager::new::<Compositor>(display),
            _presentation: PresentationState::new::<Compositor>(display, clock),
            _single_pixels: SinglePixelBufferState::new::<Compositor>(display),
        }
    }
}

impl Compositor {
    /// Says that people see what this window has drawn. Compositors time their next picture by it.
    pub(super) fn has_shown(&self, window: &WlSurface) {
        let now: Duration = Clock::<Monotonic>::new().now().into();
        let refresh = Refresh::fixed(self.streams.frame());
        with_surface_tree_downward(
            window,
            (),
            |_, _, ()| TraversalAction::DoChildren(()),
            |_, states, ()| {
                let mut asked = states.cached_state.get::<PresentationFeedbackCachedState>();
                for asked in asked.current().callbacks.drain(..) {
                    asked.presented(self.outputs.first(), now, refresh, 0, Kind::empty());
                }
            },
            |_, _, ()| true,
        );
    }
}

// The mouse is the viewer's, so nothing can hold it.
impl PointerConstraintsHandler for Compositor {
    fn new_constraint(&mut self, _: &WlSurface, _: &PointerHandle<Self>) {}
    fn cursor_position_hint(
        &mut self,
        _: &WlSurface,
        _: &PointerHandle<Self>,
        _: Point<f64, Logical>,
    ) {
    }
}

// Fae has no shortcuts of its own here.
impl KeyboardShortcutsInhibitHandler for Compositor {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        let hosting = self.hosting.as_mut();
        &mut hosting.expect("only it offers this").shortcuts
    }
}

impl XdgToplevelIconHandler for Compositor {}

delegate_keyboard_shortcuts_inhibit!(Compositor);
delegate_pointer_constraints!(Compositor);
delegate_presentation!(Compositor);
delegate_single_pixel_buffer!(Compositor);
delegate_xdg_toplevel_icon!(Compositor);
