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
}

/// A finger, or a pen.
#[derive(Debug, Clone, PartialEq)]
pub enum Touch {
    /// Where it is, or none if it doesn't touch any more. In 256ths of a pixel.
    Finger(u32, Option<(i32, i32)>),
    /// None if it is away.
    Stylus(Option<Stylus>),
}
