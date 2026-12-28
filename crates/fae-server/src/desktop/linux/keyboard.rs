//! Lets viewers type and use the mouse in a virtual desktop.

use super::compositor::Compositor;
use super::input::Input;
use super::keymap;
use super::monitors::Wish;
use super::typing::{Step, Typing};
use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState};
use smithay::input::keyboard::Layout;
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::utils::SERIAL_COUNTER;
use std::collections::BTreeSet;
use std::mem::discriminant;
use std::time::Instant;

/// The keys for Control, Shift, Alt and Super, as Linux numbers them.
const MODIFIERS: [u16; 8] = [29, 42, 54, 56, 97, 100, 125, 126];

/// A key that types nothing in any layout.
pub const UNKNOWN: u16 = 240;

/// The state of the desktop's keyboard.
#[derive(Default)]
pub struct Keys {
    /// What a viewer last said about their keyboard's layout.
    layout: Vec<Input>,
    /// The complete description of the layout, if it isn't the one from the start.
    keymap: Option<String>,
    /// Those of `MODIFIERS` that are down.
    modifiers: BTreeSet<u16>,
    typing: Typing,
}

/// Programs get keys and layouts from this.
pub trait Keyboard {
    /// Returns whether the desktop can use the keymap.
    fn load(&mut self, keymap: &str) -> bool;

    /// Uses this layout of the keymap.
    fn choose(&mut self, layout: u8);

    fn press(&mut self, code: u16, down: bool);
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

/// How a compositor learns about them that doesn't look at those of its window.
pub trait Layouts {
    /// Returns whether it can use the keymap.
    fn load(&mut self, keymap: &str) -> bool;

    fn choose(&mut self, layout: u8);
}

impl Keys {
    pub fn is_done(&self) -> bool {
        self.typing.is_done()
    }

    /// Does nothing with other input.
    pub fn handle(&mut self, input: Input, keyboard: &mut impl Keyboard) {
        match input {
            // X11 numbers keys from 8 to 255.
            Input::Key { code, down } if code <= 247 => {
                if self.typing.is_done() {
                    self.press_key(code, down, keyboard);
                } else {
                    self.typing.press(code, down);
                }
            }
            Input::Text(text) => {
                self.typing.write(&text);
                self.type_text(keyboard);
            }
            Input::Paste { in_terminal } => {
                let key_of_v = || keymap::key_of(self.current_keymap(), 'v');
                let (holds, key) = paste_keys(in_terminal, key_of_v);
                for (code, down) in [(holds, true), (key, true), (key, false), (holds, false)] {
                    self.press_key(code, down, keyboard);
                }
            }
            Input::Layout(_)
            | Input::Keymap(_)
            | Input::LayoutInKeymap(_)
            | Input::Characters(_) => self.set_layout(input, keyboard),
            _ => {}
        }
    }

    /// Changes the keyboard layout to what a viewer has, given in one of four ways. Does
    /// nothing if they come back with the same one, because they may have chosen another in
    /// the desktop's own settings since.
    fn set_layout(&mut self, input: Input, keyboard: &mut impl Keyboard) {
        let same_kind = |old: &Input| discriminant(old) == discriminant(&input);
        if self.layout.contains(&input) {
            return;
        }
        let learned = if let Input::Characters(characters) = &input {
            let new = keymap::with_characters(self.current_keymap(), characters);
            if new.is_none() {
                return;
            }
            new
        } else {
            None
        };
        self.let_go_of_modifiers(keyboard);
        // The others keep what the keymap has for typing text.
        if matches!(input, Input::Layout(_) | Input::Keymap(_)) {
            self.typing.forget();
        }
        let load = |keymap| self.load_keymap(keymap, keyboard);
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
                keyboard.choose(*number);
                true
            }
            Input::Characters(_) => learned.is_some_and(load),
            _ => return,
        };
        if !is_known {
            log!("A viewer has a keyboard layout that doesn't work here");
        }
        self.press_modifiers(keyboard);
        // Another keymap starts with its first layout.
        if matches!(input, Input::LayoutInKeymap(_)) {
            self.layout.retain(|old| !same_kind(old));
        } else {
            self.layout = vec![];
        }
        // With these it is no longer what someone else had before, and they can come again.
        if !matches!(input, Input::Characters(_)) {
            self.layout.push(input);
        }
    }

    /// The complete description of the current one.
    fn current_keymap(&self) -> String {
        let from_the_start = || keymap::with_layout("us").expect("it is a safe name");
        self.keymap.clone().unwrap_or_else(from_the_start)
    }

    fn load_keymap(&mut self, keymap: String, keyboard: &mut impl Keyboard) -> bool {
        let is_right = keyboard.load(&keymap);
        if is_right {
            self.keymap = Some(keymap);
        }
        is_right
    }

    /// For as long as something else is done with the keyboard. Xwayland forgets them when it gets
    /// another keymap.
    fn let_go_of_modifiers(&self, keyboard: &mut impl Keyboard) {
        for &code in &self.modifiers {
            keyboard.press(code, false);
        }
    }

    fn press_modifiers(&self, keyboard: &mut impl Keyboard) {
        for &code in &self.modifiers {
            keyboard.press(code, true);
        }
    }

    /// Types what waits, as far as that is possible now.
    pub fn type_text(&mut self, keyboard: &mut impl Keyboard) {
        if self.typing.is_done() {
            return;
        }
        let batch = self.typing.next(Instant::now());
        if !batch.lent.is_empty() {
            self.let_go_of_modifiers(keyboard);
            let keymap = keymap::with_text(self.current_keymap(), &batch.lent);
            let is_ready = keymap.is_some_and(|keymap| self.load_keymap(keymap, keyboard));
            self.press_modifiers(keyboard);
            if !is_ready {
                log!("The keyboard layout can't be changed to type text");
                self.typing.forget();
            }
        }
        for step in batch.steps {
            match step {
                Step::Press { code, down } => self.press_key(code, down, keyboard),
                Step::Write(code) => {
                    // With Control down, for example, it would mean something else.
                    self.let_go_of_modifiers(keyboard);
                    keyboard.press(code, true);
                    keyboard.press(code, false);
                    self.press_modifiers(keyboard);
                }
            }
        }
    }

    fn press_key(&mut self, code: u16, down: bool, keyboard: &mut impl Keyboard) {
        if MODIFIERS.contains(&code) {
            if down {
                self.modifiers.insert(code);
            } else {
                self.modifiers.remove(&code);
            }
        }
        keyboard.press(code, down);
    }
}

/// What viewers type in Fae's own compositor goes to its only window.
impl Keyboard for Compositor {
    fn load(&mut self, keymap: &str) -> bool {
        let keyboard = self.seat.get_keyboard().expect("the seat has a keyboard");
        let is_right = (keyboard.set_keymap_from_string(self, keymap.to_owned())).is_ok();
        if is_right {
            self.warm_up();
        }
        match &mut self.layouts {
            Some(layouts) if is_right => {
                // Keys from before are for the old one.
                let _ = self.clients.flush_clients();
                layouts.load(keymap)
            }
            _ => is_right,
        }
    }

    fn choose(&mut self, layout: u8) {
        let keyboard = self.seat.get_keyboard().expect("the seat has a keyboard");
        keyboard.with_xkb_state(self, |mut state| state.set_layout(Layout(layout.into())));
        if let Some(layouts) = &mut self.layouts {
            let _ = self.clients.flush_clients();
            layouts.choose(layout);
        }
    }

    fn press(&mut self, code: u16, down: bool) {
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
}

impl Compositor {
    /// Programs in the desktop hear of a keymap with the first key after it, and GNOME takes 0.1 seconds
    /// for that. The same happens after a program like xdotool has pressed keys. Nobody should wait for their first letter.
    pub(super) fn warm_up(&mut self) {
        self.press(UNKNOWN, true);
        self.press(UNKNOWN, false);
    }

    /// The keyboard needs all of this while it is used.
    fn with_keys(&mut self, use_them: impl FnOnce(&mut Keys, &mut Self)) {
        let mut keys = std::mem::take(&mut self.keys);
        use_them(&mut keys, self);
        self.keys = keys;
    }

    pub(super) fn type_text(&mut self) {
        self.with_keys(Keys::type_text);
    }

    pub fn handle(&mut self, input: Input) {
        if let Input::Touch(touch) = input {
            self.touch(touch);
            return;
        }
        if input.is_typing() {
            // Whoever says this is about to type, and a program may have used the keyboard since.
            let is_layout = matches!(
                input,
                Input::Layout(_) | Input::Keymap(_) | Input::Characters(_)
            );
            self.with_keys(|keys, all| keys.handle(input, all));
            if is_layout {
                self.warm_up();
            }
            return;
        }
        let (serial, time) = (SERIAL_COUNTER.next_serial(), self.time());
        let pointer = self.seat.get_pointer().expect("the seat has a pointer");
        match input {
            Input::CloseApp => {
                if let Some(windows) = &self.windows {
                    windows.close();
                }
            }
            Input::Resize { .. } | Input::Arrange(_) => {
                if let Some(wish) = Wish::of(&input) {
                    self.ask_for_size(wish);
                }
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
            // Those are done.
            _ => {}
        }
        pointer.frame(self);
    }
}
