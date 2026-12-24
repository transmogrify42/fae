//! The fingers that touch the desktop.

use fae_protocol::ToServer;
use std::collections::BTreeMap;

/// In 256ths of a pixel in the desktop.
type Place = (i32, i32);

/// The number that the desktop knows each finger by, the lowest that is free, with the window's
/// number for it and where it is.
#[derive(Default)]
pub struct Fingers(BTreeMap<u8, (u64, Place)>);

impl Fingers {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn start(&mut self, id: u64, place: Place) -> Option<ToServer<'static>> {
        let free = (0..32).find(|number| !self.0.contains_key(number))?;
        self.0.insert(free, (id, place));
        Some(message(free, place, true))
    }

    /// Nothing for one that didn't start over the desktop.
    pub fn go(&mut self, id: u64, place: Place) -> Option<ToServer<'static>> {
        let (number, finger) = self.0.iter_mut().find(|(_, finger)| finger.0 == id)?;
        finger.1 = place;
        Some(message(*number, place, true))
    }

    pub fn end(&mut self, id: u64) -> Option<ToServer<'static>> {
        let number = *self.0.iter().find(|(_, finger)| finger.0 == id)?.0;
        let (_, place) = self.0.remove(&number)?;
        Some(message(number, place, false))
    }

    /// Where all of them are now.
    pub fn all(&self, is_down: bool) -> impl Iterator<Item = ToServer<'static>> {
        let all = self.0.iter();
        all.map(move |(number, (_, place))| message(*number, *place, is_down))
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

fn message(number: u8, (x, y): Place, is_down: bool) -> ToServer<'static> {
    ToServer::Finger {
        number,
        x,
        y,
        is_down,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finger_keeps_its_number_until_it_is_up() {
        let mut fingers = Fingers::default();
        assert_eq!(fingers.start(70, (1, 2)), Some(message(0, (1, 2), true)));
        assert_eq!(fingers.start(90, (3, 4)), Some(message(1, (3, 4), true)));
        assert_eq!(fingers.end(70), Some(message(0, (1, 2), false)));
        assert_eq!(fingers.go(70, (5, 5)), None);
        assert_eq!(fingers.start(50, (6, 6)), Some(message(0, (6, 6), true)));
        assert_eq!(fingers.go(90, (7, 7)), Some(message(1, (7, 7), true)));
    }
}
