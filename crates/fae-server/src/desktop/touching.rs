//! Fingers and pens. Programs get them as what they are, with every finger, and a pen's pressure
//! and angle. X11 makes a mouse out of them for programs that don't know them.

use super::compositor::Compositor;
use fae_protocol::Stylus;
use smithay::backend::input::{
    ButtonState, TabletToolCapabilities, TabletToolDescriptor, TabletToolType, TouchSlot,
};
use smithay::input::touch::{DownEvent, MotionEvent, UpEvent};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::tablet_manager::{
    TabletDescriptor, TabletManagerState, TabletSeatTrait, TabletToolHandle,
};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// How long programs may take to notice that there is a touch screen now.
const NOTICE: Duration = Duration::from_millis(150);

/// The buttons on a pen, as Linux numbers them. Programs open a menu with the first, like with
/// the right mouse button, and the second is like the middle one.
const BUTTONS: [u32; 2] = [0x14c, 0x14b];

/// A finger, or a pen.
#[derive(Debug, Clone, PartialEq)]
pub enum Touch {
    /// Where it is, or none if it doesn't touch any more. In 256ths of a pixel.
    Finger(u32, Option<(i32, i32)>),
    /// None if it is away.
    Stylus(Option<Stylus>),
}

/// What touches the desktop now.
pub struct Touching {
    /// When the desktop got a touch screen. Many websites look different with one, so that is
    /// only when someone touches it.
    since: Option<Instant>,
    /// What came before programs had noticed.
    early: Vec<Touch>,
    fingers: BTreeMap<u32, (i32, i32)>,
    stylus: Option<Stylus>,
    /// Dropping it would take the pen away from programs.
    _tablets: TabletManagerState,
}

fn tablet() -> TabletDescriptor {
    TabletDescriptor {
        name: "Fae".into(),
        usb_id: None,
        syspath: None,
    }
}

/// Programs know the ends of a pen as two tools.
fn end(is_eraser: bool) -> TabletToolDescriptor {
    TabletToolDescriptor {
        tool_type: if is_eraser {
            TabletToolType::Eraser
        } else {
            TabletToolType::Pen
        },
        hardware_serial: 0,
        hardware_id_wacom: 0,
        capabilities: TabletToolCapabilities::PRESSURE
            | TabletToolCapabilities::TILT
            | TabletToolCapabilities::ROTATION,
    }
}

impl Touching {
    pub fn new(display: &DisplayHandle) -> Self {
        Self {
            since: None,
            early: Vec::new(),
            fingers: BTreeMap::new(),
            stylus: None,
            _tablets: TabletManagerState::new::<Compositor>(display),
        }
    }

    pub fn has_early(&self) -> bool {
        !self.early.is_empty()
    }
}

impl Compositor {
    /// Unlike a touch screen, a pen changes nothing for programs before it is used.
    pub(super) fn add_pen(&mut self, display: &DisplayHandle) {
        let seat = self.seat.tablet_seat();
        seat.add_tablet::<Self>(display, &tablet());
        for is_eraser in [false, true] {
            seat.add_tool::<Self>(self, display, &end(is_eraser));
        }
    }

    pub(super) fn touch(&mut self, touch: Touch) {
        match touch {
            Touch::Finger(..) => {
                if self.touching.since.is_none() {
                    self.seat.add_touch();
                    self.touching.since = Some(Instant::now());
                }
                self.touching.early.push(touch);
                self.touch_early();
            }
            Touch::Stylus(stylus) => self.move_stylus(stylus),
        }
    }

    /// Does what has waited, as soon as programs know about the touch screen.
    pub(super) fn touch_early(&mut self) {
        if self.touching.since.is_some_and(|at| at.elapsed() < NOTICE) {
            return;
        }
        for touch in std::mem::take(&mut self.touching.early) {
            if let Touch::Finger(number, place) = touch {
                self.move_finger(number, place);
            }
        }
    }

    fn move_finger(&mut self, number: u32, place: Option<(i32, i32)>) {
        let old = match place {
            Some(place) => self.touching.fingers.insert(number, place),
            None => self.touching.fingers.remove(&number),
        };
        let Some(touch) = self.seat.get_touch().filter(|_| old != place) else {
            return;
        };
        let (serial, time) = (SERIAL_COUNTER.next_serial(), self.time());
        let slot = TouchSlot::from(Some(number));
        match place {
            Some(place) => {
                let (focus, location) = (self.window(), self.inside(place));
                if old.is_none() {
                    let event = DownEvent {
                        slot,
                        location,
                        serial,
                        time,
                    };
                    touch.down(self, focus, &event);
                } else {
                    let event = MotionEvent {
                        slot,
                        location,
                        time,
                    };
                    touch.motion(self, focus, &event);
                }
            }
            None => touch.up(self, &UpEvent { slot, serial, time }),
        }
        touch.frame(self);
    }

    fn move_stylus(&mut self, new: Option<Stylus>) {
        let time = self.time();
        let old = std::mem::replace(&mut self.touching.stylus, new.clone());
        if old == new {
            return;
        }
        let is_same_end = |old: &Stylus| new.as_ref().is_some_and(|n| n.is_eraser == old.is_eraser);
        let is_near = old.as_ref().is_some_and(is_same_end);
        let pressed = old.as_ref().map_or(0, |old| old.buttons);
        let seat = self.seat.tablet_seat();
        let away = old.filter(|_| !is_near);
        if let Some(tool) = away.and_then(|old| seat.get_tool(&end(old.is_eraser))) {
            press_buttons(&tool, pressed, 0, time);
            tool.tip_up(time);
            tool.proximity_out(time);
        }
        let Some(new) = new else {
            return;
        };
        let tool = seat.get_tool(&end(new.is_eraser));
        let Some((tablet, tool)) = seat.get_tablet(&tablet()).zip(tool) else {
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        let location = self.inside((new.x, new.y));
        let go = || tool.motion(location, self.window(), &tablet, serial, time);
        if !is_near {
            // This doesn't take the pressure with it.
            go();
        }
        tool.pressure(f64::from(new.pressure) / f64::from(u16::MAX));
        tool.tilt((new.tilt_x.into(), new.tilt_y.into()));
        tool.rotation(new.rotation.into());
        go();
        if new.is_down {
            tool.tip_down(serial, time);
        } else {
            tool.tip_up(time);
        }
        press_buttons(&tool, if is_near { pressed } else { 0 }, new.buttons, time);
    }

    fn window(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        let window = self.shell.toplevel_surfaces().first();
        window.map(|window| (window.wl_surface().clone(), (0.0, 0.0).into()))
    }

    fn inside(&self, (x, y): (i32, i32)) -> Point<f64, Logical> {
        let inside = |place: i32, size: i32| {
            (f64::from(place) / 256.0).clamp(0.0, f64::from(size) - 1.0 / 256.0)
        };
        (inside(x, self.size.w), inside(y, self.size.h)).into()
    }
}

fn press_buttons(tool: &TabletToolHandle, before: u8, now: u8, time: u32) {
    for (place, code) in BUTTONS.into_iter().enumerate() {
        let is_down = |buttons: u8| buttons >> place & 1 == 1;
        if is_down(before) != is_down(now) {
            let state = if is_down(now) {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            };
            tool.button(code, state, SERIAL_COUNTER.next_serial(), time);
        }
    }
}
