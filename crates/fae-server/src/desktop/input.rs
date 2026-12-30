//! What viewers do: keys, text, the mouse, touch and the layout of their keyboard.

use fae_protocol::{Character, Monitor, Stylus};

/// What a viewer does.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Key {
        code: u16,
        down: bool,
    },
    Pointer {
        x: i32,
        y: i32,
    },
    Button {
        code: u16,
        down: bool,
    },
    Scroll {
        x: i32,
        y: i32,
    },
    Resize {
        width: u16,
        height: u16,
        /// How large things should be there. Zero if that isn't known.
        percent: u16,
    },
    /// The same for several monitors.
    Arrange(Vec<Monitor>),
    CloseApp,
    // The layout of their keyboard, as `fae_protocol::ToServer` describes it.
    Layout(String),
    Keymap(String),
    LayoutInKeymap(u8),
    Characters(Vec<Character>),
    Touch(Touch),
    /// To be typed.
    Text(String),
    /// Presses the keys that paste. Terminals have others, because Control and V mean something else
    /// to what runs in them.
    Paste {
        in_terminal: bool,
    },
}

impl Input {
    /// Whether it is about the keyboard.
    #[cfg(target_os = "linux")]
    pub fn is_typing(&self) -> bool {
        matches!(
            self,
            Self::Key { .. }
                | Self::Text(_)
                | Self::Paste { .. }
                | Self::Layout(_)
                | Self::Keymap(_)
                | Self::LayoutInKeymap(_)
                | Self::Characters(_)
        )
    }
}

/// A finger, or a pen.
#[derive(Debug, Clone, PartialEq)]
pub enum Touch {
    /// Where it is, or none if it doesn't touch any more. In 256ths of a pixel.
    Finger(u32, Option<(i32, i32)>),
    /// None if it is away.
    Stylus(Option<Stylus>),
}

/// Makes a mouse out of the first finger, and out of a pen, where programs can't have more.
#[derive(Default)]
pub struct OneFinger(Option<u32>);

impl OneFinger {
    pub fn as_mouse(&mut self, touch: Touch) -> Vec<Input> {
        const PEN: u32 = u32::MAX;
        const LEFT: u16 = 0x110;
        let to = |x: i32, y: i32| Input::Pointer {
            x: x / 256,
            y: y / 256,
        };
        let press = |down| Input::Button { code: LEFT, down };
        let mut steps = Vec::new();
        let (finger, place) = match touch {
            Touch::Finger(finger, place) => (finger, place),
            Touch::Stylus(None) => (PEN, None),
            Touch::Stylus(Some(pen)) => {
                steps.push(to(pen.x, pen.y));
                (PEN, pen.is_down.then_some((pen.x, pen.y)))
            }
        };
        match (place, self.0) {
            (Some((x, y)), None) => {
                self.0 = Some(finger);
                steps.extend([to(x, y), press(true)]);
            }
            (Some((x, y)), Some(known)) if known == finger => steps.push(to(x, y)),
            (None, Some(known)) if known == finger => {
                self.0 = None;
                steps.push(press(false));
            }
            _ => {}
        }
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_finger_is_the_mouse() {
        let mut fingers = OneFinger::default();
        let to = |x, y| Input::Pointer { x, y };
        let press = |down| Input::Button { code: 0x110, down };
        let put = |finger, x| Touch::Finger(finger, Some((x * 256, 512)));
        assert_eq!(fingers.as_mouse(put(1, 3)), [to(3, 2), press(true)]);
        assert_eq!(fingers.as_mouse(put(2, 9)), []);
        assert_eq!(fingers.as_mouse(put(1, 4)), [to(4, 2)]);
        assert_eq!(fingers.as_mouse(Touch::Finger(2, None)), []);
        assert_eq!(fingers.as_mouse(Touch::Finger(1, None)), [press(false)]);
    }
}
