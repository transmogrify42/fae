//! Lets viewers type and use the mouse in a virtual desktop.

use super::compositor::Compositor;
use super::input::Input;
use super::keymap;
use super::monitors::Wish;
use super::typing::{Step, Typing};
use fae_protocol::Monitor;
use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState};
use smithay::input::keyboard::Layout;
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::utils::SERIAL_COUNTER;
use std::collections::BTreeSet;
use std::mem::discriminant;
use std::time::Instant;

/// The keys for Control, Shift, Alt and Super, as Linux numbers them.
const MODIFIERS: [u16; 8] = [29, 42, 54, 56, 97, 100, 125, 126];

/// The state of the desktop's keyboard.
#[derive(Default)]
pub struct Keys {
    /// What a viewer last said about their keyboard's layout.
    layout: Vec<Input>,
    /// The complete description of the layout, if it isn't the one from the start.
    keymap: Option<String>,
    /// Those of `MODIFIERS` that are down.
    modifiers: BTreeSet<u16>,
    pub(super) typing: Typing,
}

/// The two keys that paste, the one to hold down first.
pub fn paste_keys(in_terminal: bool, key_of_v: impl FnOnce() -> Option<u16>) -> (u16, u16) {
    const CONTROL: u16 = 29;
    const SHIFT: u16 = 42;
    const V: u16 = 47;
    const INSERT: u16 = 110;
    if in_terminal {
        (SHIFT, INSERT)
    } else {
        // Control and V is where the letter is, and other layouts have it elsewhere.
        (CONTROL, key_of_v().unwrap_or(V))
    }
}

impl Compositor {
    /// Changes the keyboard layout to what a viewer has, given in one of four ways. Does
    /// nothing if they come back with the same one, because they may have chosen another in
    /// the desktop's own settings since.
    fn set_layout(&mut self, input: Input) {
        let same_kind = |old: &Input| discriminant(old) == discriminant(&input);
        if self.keys.layout.contains(&input) {
            return;
        }
        let keyboard = self.seat.get_keyboard().expect("the seat has a keyboard");
        let learned = if let Input::Characters(characters) = &input {
            let new = keymap::with_characters(self.current_keymap(), characters);
            if new.is_none() {
                return;
            }
            new
        } else {
            None
        };
        let modifiers = self.let_go_of_modifiers();
        // The others keep what the keymap has for typing text.
        if matches!(input, Input::Layout(_) | Input::Keymap(_)) {
            self.keys.typing.forget();
        }
        let load = |keymap| self.load_keymap(keymap);
        let is_known = match &input {
            Input::Layout(layout) => {
                // This computer may know the language but not one of the options after it.
                let language = layout.split('+').next().unwrap_or_default();
                let mut tries = [layout, language]
                    .into_iter()
                    .filter_map(keymap::with_layout);
                tries.any(load)
            }
            Input::Keymap(text) => keymap::checked(text).is_some_and(load),
            Input::LayoutInKeymap(number) => {
                let layout = Layout((*number).into());
                keyboard.with_xkb_state(self, |mut state| state.set_layout(layout));
                true
            }
            Input::Characters(_) => learned.is_some_and(load),
            _ => return,
        };
        if !is_known {
            log!("A viewer has a keyboard layout that doesn't work here");
        }
        self.press_all(modifiers);
        // Another keymap starts with its first layout.
        if matches!(input, Input::LayoutInKeymap(_)) {
            self.keys.layout.retain(|old| !same_kind(old));
        } else {
            self.keys.layout = vec![];
        }
        // With these it is no longer what someone else had before, and they can come again.
        if !matches!(input, Input::Characters(_)) {
            self.keys.layout.push(input);
        }
    }

    /// The complete description of the current one.
    fn current_keymap(&self) -> String {
        let from_the_start = || keymap::with_layout("us").expect("it is a safe name");
        self.keys.keymap.clone().unwrap_or_else(from_the_start)
    }

    fn load_keymap(&mut self, keymap: String) -> bool {
        let keyboard = self.seat.get_keyboard().expect("the seat has a keyboard");
        let is_right = keyboard.set_keymap_from_string(self, keymap.clone());
        is_right.map(|()| self.keys.keymap = Some(keymap)).is_ok()
    }

    /// Returns those that were down, to press them again. Xwayland forgets them when it gets
    /// another keymap.
    fn let_go_of_modifiers(&mut self) -> BTreeSet<u16> {
        let modifiers = self.keys.modifiers.clone();
        for &code in &modifiers {
            self.pass_on_key(code, false);
        }
        modifiers
    }

    fn press_all(&mut self, modifiers: BTreeSet<u16>) {
        for code in modifiers {
            self.pass_on_key(code, true);
        }
    }

    /// Types what waits, as far as that is possible now.
    pub(super) fn type_text(&mut self) {
        if self.keys.typing.is_done() {
            return;
        }
        let batch = self.keys.typing.next(Instant::now());
        if !batch.lent.is_empty() {
            let modifiers = self.let_go_of_modifiers();
            let keymap = keymap::with_text(self.current_keymap(), &batch.lent);
            let is_ready = keymap.is_some_and(|keymap| self.load_keymap(keymap));
            self.press_all(modifiers);
            if !is_ready {
                log!("The keyboard layout can't be changed to type text");
                self.keys.typing.forget();
            }
        }
        for step in batch.steps {
            match step {
                Step::Press { code, down } => self.press_key(code, down),
                Step::Write(code) => {
                    // With Control down, for example, it would mean something else.
                    let modifiers = self.let_go_of_modifiers();
                    self.pass_on_key(code, true);
                    self.pass_on_key(code, false);
                    self.press_all(modifiers);
                }
            }
        }
    }

    fn press_key(&mut self, code: u16, down: bool) {
        if MODIFIERS.contains(&code) {
            if down {
                self.keys.modifiers.insert(code);
            } else {
                self.keys.modifiers.remove(&code);
            }
        }
        self.pass_on_key(code, down);
    }

    fn pass_on_key(&mut self, code: u16, down: bool) {
        let state = if down {
            KeyState::Pressed
        } else {
            KeyState::Released
        };
        let keyboard = self.seat.get_keyboard().expect("the seat has a keyboard");
        let (serial, time) = (SERIAL_COUNTER.next_serial(), self.time());
        // Xwayland works out the modifiers itself, with the layout that the desktop has
        // chosen. This compositor doesn't know that layout, so its own idea of them would for
        // example turn AltGr into Alt.
        let modifiers_changed = false;
        let code = (u32::from(code) + 8).into();
        keyboard.input_forward(self, code, state, serial, time, modifiers_changed);
    }

    pub fn handle(&mut self, input: Input) {
        if let Input::Touch(touch) = input {
            self.touch(touch);
            return;
        }
        let (serial, time) = (SERIAL_COUNTER.next_serial(), self.time());
        let pointer = self.seat.get_pointer().expect("the seat has a pointer");
        let is_key = matches!(input, Input::Key { .. });
        match input {
            // X11 numbers keys from 8 to 255.
            Input::Key { code, down } if code <= 247 => {
                if self.keys.typing.is_done() {
                    self.press_key(code, down);
                } else {
                    self.keys.typing.press(code, down);
                }
            }
            Input::Key { .. } | Input::Touch(_) => {}
            Input::CloseApp => {
                if let Some(windows) = &self.windows {
                    windows.close();
                }
            }
            Input::Text(text) => {
                self.keys.typing.write(&text);
                self.type_text();
            }
            Input::Paste { in_terminal } => {
                let key_of_v = || keymap::key_of(self.current_keymap(), 'v');
                let (holds, key) = paste_keys(in_terminal, key_of_v);
                for (code, down) in [(holds, true), (key, true), (key, false), (holds, false)] {
                    self.press_key(code, down);
                }
            }
            Input::Layout(_)
            | Input::Keymap(_)
            | Input::LayoutInKeymap(_)
            | Input::Characters(_) => {
                self.set_layout(input);
            }
            Input::Resize { width, height } => {
                self.ask_for_size(Wish {
                    size: super::Size::nearest(width.into(), height.into()),
                    monitors: Vec::new(),
                });
            }
            Input::Arrange(monitors) => {
                let (width, height) = Monitor::whole(&monitors);
                let size = super::Size::nearest(width.into(), height.into());
                // Otherwise they are more than a desktop can have, and it stays in one piece.
                let fits = monitors.len() > 1 && (size.width, size.height) == (width, height);
                let monitors = if fits { monitors } else { Vec::new() };
                self.ask_for_size(Wish { size, monitors });
            }
            Input::Pointer { x, y } => {
                let window = self.shell.toplevel_surfaces().first();
                let focus = window.map(|w| (w.wl_surface().clone(), (0.0, 0.0).into()));
                let location = (
                    f64::from(x.clamp(0, self.size.w - 1)),
                    f64::from(y.clamp(0, self.size.h - 1)),
                );
                let event = MotionEvent {
                    location: location.into(),
                    serial,
                    time,
                };
                pointer.motion(self, focus, &event);
            }
            Input::Button { code, down } => {
                let event = ButtonEvent {
                    serial,
                    time,
                    button: code.into(),
                    state: if down {
                        ButtonState::Pressed
                    } else {
                        ButtonState::Released
                    },
                };
                pointer.button(self, &event);
            }
            Input::Scroll { x, y } => {
                let mut frame = AxisFrame::new(time).source(AxisSource::Wheel);
                for (axis, amount) in [(Axis::Horizontal, x), (Axis::Vertical, y)] {
                    if amount != 0 {
                        // One step of a wheel moves things by 15 pixels.
                        let pixels = f64::from(amount) / 120.0 * 15.0;
                        frame = frame.v120(axis, amount).value(axis, pixels);
                    }
                }
                pointer.axis(self, frame);
            }
        }
        if !is_key {
            pointer.frame(self);
        }
    }
}
