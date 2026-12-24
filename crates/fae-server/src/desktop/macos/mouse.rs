//! Moves the mouse, clicks and scrolls.

use objc2_app_kit::NSEvent;
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton,
    CGScrollEventUnit,
};
use std::error::Error;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How far a step of the wheel goes, in points.
const STEP: i32 = 50;
/// What the protocol counts for it.
const WHOLE_STEP: i32 = 120;

/// How far the mouse can move between two clicks that belong together, in points.
const NEARBY: f64 = 4.0;

#[derive(Default)]
pub struct Mouse {
    place: CGPoint,
    /// Which buttons are down, by macOS's numbers.
    down: Vec<u32>,
    clicks: Clicks,
    /// What was too little to scroll, across and down.
    left: (i32, i32),
}

/// Counts clicks. Apps go by this number to tell a double click, and only the mouse's driver
/// counts otherwise.
#[derive(Default)]
struct Clicks {
    last: Option<(u32, CGPoint, Instant)>,
    count: i64,
}

impl Clicks {
    fn press(&mut self, button: u32, place: CGPoint, now: Instant, longest: Duration) {
        let follows = self.last.is_some_and(|(last, there, then)| {
            last == button
                && now.duration_since(then) <= longest
                && (there.x - place.x).abs() <= NEARBY
                && (there.y - place.y).abs() <= NEARBY
        });
        self.count = if follows { self.count + 1 } else { 1 };
        self.last = Some((button, place, now));
    }
}

impl Mouse {
    pub fn move_to(&mut self, place: CGPoint, flags: CGEventFlags) -> Result<()> {
        self.place = place;
        // Apps only follow what is dragged if macOS says that it is.
        let (kind, button) = match self.down.last() {
            None => (CGEventType::MouseMoved, 0),
            Some(0) => (CGEventType::LeftMouseDragged, 0),
            Some(1) => (CGEventType::RightMouseDragged, 1),
            Some(other) => (CGEventType::OtherMouseDragged, *other),
        };
        self.send(kind, button, flags)
    }

    /// Takes Linux's number for the button.
    pub fn click(&mut self, button: u16, down: bool, flags: CGEventFlags) -> Result<()> {
        let button = match button {
            0x110..=0x114 => u32::from(button - 0x110),
            _ => return Ok(()),
        };
        self.down.retain(|other| *other != button);
        if down {
            self.down.push(button);
            let longest = Duration::from_secs_f64(NSEvent::doubleClickInterval().max(0.0));
            self.clicks
                .press(button, self.place, Instant::now(), longest);
        }
        let kind = match (button, down) {
            (0, true) => CGEventType::LeftMouseDown,
            (0, false) => CGEventType::LeftMouseUp,
            (1, true) => CGEventType::RightMouseDown,
            (1, false) => CGEventType::RightMouseUp,
            (_, true) => CGEventType::OtherMouseDown,
            (_, false) => CGEventType::OtherMouseUp,
        };
        self.send(kind, button, flags)
    }

    fn send(&self, kind: CGEventType, button: u32, flags: CGEventFlags) -> Result<()> {
        let event = CGEvent::new_mouse_event(None, kind, self.place, CGMouseButton(button));
        let event = event.ok_or("macOS can't move the mouse")?;
        let count = if self.down.is_empty() && kind == CGEventType::MouseMoved {
            0
        } else {
            self.clicks.count
        };
        let set = |field, value| CGEvent::set_integer_value_field(Some(&event), field, value);
        set(CGEventField::MouseEventClickState, count);
        set(CGEventField::MouseEventButtonNumber, button.into());
        CGEvent::set_flags(Some(&event), flags);
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        Ok(())
    }

    /// By 120ths of a step, to the right and down.
    pub fn scroll(&mut self, x: i32, y: i32, flags: CGEventFlags) -> Result<()> {
        let (across, down) = (points(&mut self.left.0, x), points(&mut self.left.1, y));
        if (across, down) == (0, 0) {
            return Ok(());
        }
        // For macOS, more than zero is up and to the left.
        let unit = CGScrollEventUnit::Pixel;
        let event = CGEvent::new_scroll_wheel_event2(None, unit, 2, -down, -across, 0);
        let event = event.ok_or("macOS can't scroll")?;
        CGEvent::set_flags(Some(&event), flags);
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        Ok(())
    }
}

/// How many points to scroll. What is too little stays in `left` for the next time.
fn points(left: &mut i32, amount: i32) -> i32 {
    let all = left.saturating_add(amount.saturating_mul(STEP));
    *left = all % WHOLE_STEP;
    all / WHOLE_STEP
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_clicks_in_one_place_count_together() {
        let mut clicks = Clicks::default();
        let (start, longest) = (Instant::now(), Duration::from_millis(500));
        let mut count = |button, x, after| {
            let now = start + Duration::from_millis(after);
            clicks.press(button, CGPoint::new(x, 0.0), now, longest);
            clicks.count
        };
        assert_eq!(count(0, 0.0, 0), 1);
        assert_eq!(count(0, 2.0, 200), 2);
        assert_eq!(count(0, 2.0, 400), 3);
        assert_eq!(count(0, 90.0, 500), 1);
        assert_eq!(count(1, 90.0, 600), 1);
        assert_eq!(count(1, 90.0, 2000), 1);
    }

    #[test]
    fn slow_scrolling_adds_up() {
        let mut left = 0;
        let sum: i32 = (0..120).map(|_| points(&mut left, 1)).sum();
        assert_eq!((sum, left), (STEP, 0));
        assert_eq!(points(&mut left, -120), -STEP);
    }
}
