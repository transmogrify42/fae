//! How large the desktop is. It follows the window of its owner, on the device that they use now.
//!
//! There is also a size that suits everyone's window. The owner decides whether it is used,
//! because their own windows get smaller.

use super::{List, Viewers};
use crate::desktop::input::Input;
use fae_protocol::{Access, Fit, Monitor, ToClient};

/// Nobody's window makes the desktop smaller than this, such as a phone's.
const LEAST: Window = (1024, 640);

/// Width and height.
pub type Window = (u16, u16);

fn smaller(a: Window, b: Window) -> Window {
    (a.0.min(b.0), a.1.min(b.1))
}

/// Someone's window, or all of their monitors.
#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    window: Window,
    /// How large things should be there. Zero if that isn't known.
    percent: u16,
    /// Empty for a window.
    monitors: Vec<Monitor>,
}

impl Room {
    pub fn window(width: u16, height: u16) -> Self {
        Self {
            window: (width, height),
            percent: 0,
            monitors: Vec::new(),
        }
    }

    pub fn with_percent(self, percent: u16) -> Self {
        Self { percent, ..self }
    }

    pub fn monitors(monitors: Vec<Monitor>) -> Self {
        Self {
            window: Monitor::whole(&monitors),
            percent: 0,
            monitors,
        }
    }
}

impl List {
    /// What gives the desktop this person's size.
    fn follow(&mut self, id: u64) -> Option<Input> {
        let room = self.find(id)?.room.clone()?;
        self.follows = id;
        let window = room.window;
        let (width, height) = self.most.map_or(window, |most| smaller(window, most));
        Some(if room.monitors.is_empty() || (width, height) != window {
            Input::Resize {
                width,
                height,
                percent: room.percent,
            }
        } else {
            Input::Arrange(room.monitors)
        })
    }

    /// The largest desktop that everyone sees whole without shrinking it. None if nobody else is
    /// here.
    fn fits_everyone(&self) -> Option<Window> {
        if self.keeps_size {
            return None;
        }
        let windows = |of_owners| {
            let some = self.viewers.iter();
            let some = some.filter(move |v| (v.member.who.access == Access::Owner) == of_owners);
            some.filter_map(|viewer| Some(viewer.room.as_ref()?.window))
                .reduce(smaller)
        };
        let (width, height) = windows(false)?;
        let guests = (width.max(LEAST.0), height.max(LEAST.1));
        Some(windows(true).map_or(guests, |owners| smaller(owners, guests)))
    }

    /// Tells owners who don't know yet.
    pub(super) fn offer_fit(&mut self) {
        let fit = self.fits_everyone();
        if fit.is_none() && self.has_owner() {
            self.most = None;
        }
        let (width, height) = fit.unwrap_or_default();
        let fit = Fit {
            width,
            height,
            is_on: self.most.is_some(),
        };
        for viewer in &mut self.viewers {
            if viewer.member.who.access == Access::Owner && viewer.knows_fit != fit {
                viewer.knows_fit = fit;
                viewer.tell(&ToClient::Fit(fit));
            }
        }
    }
}

impl Viewers {
    /// Someone's window has a new size. Returns what to do to the desktop for it, if anything.
    pub fn has_room(&self, id: u64, room: Room) -> Option<Input> {
        let may_control = self.may_control(id);
        let mut list = self.list();
        // Some systems do this to a window that is minimized.
        let room = Some(room).filter(|room| room.window.0 > 0 && room.window.1 > 0);
        let viewer = list.find_mut(id)?;
        let is_new = viewer.room != room;
        viewer.room = room;
        // Owners hear of it with what people show, and so not too often.
        self.shows.notify_one();
        // Guests don't decide how large the owner's windows are. Clients always say this, so it
        // isn't an attempt to do something forbidden.
        let may = may_control && (list.is_owner(id) || !list.has_owner());
        // All devices say it again when it is to suit everyone.
        (may && (is_new || list.follows == id))
            .then(|| list.follow(id))
            .flatten()
    }

    /// Someone does something. If it is the owner on another device than before, this returns what
    /// gives the desktop the size of that one.
    pub fn uses(&self, id: u64) -> Option<Input> {
        let mut list = self.list();
        (list.follows != id && list.is_owner(id))
            .then(|| list.follow(id))
            .flatten()
    }

    /// Someone has left. If the desktop had their size, this returns what gives it that of another
    /// device of the owner.
    pub fn follow_another(&self, left: u64) -> Option<Input> {
        let mut list = self.list();
        if list.follows != left {
            return None;
        }
        let mut others = list.viewers.iter().rev();
        let other = others.find(|viewer| {
            viewer.member.who.access == Access::Owner && viewer.room.is_some() && viewer.id != left
        })?;
        let other = other.id;
        list.follow(other)
    }

    /// Whether the desktop has to suit everyone from now on. The owner's client then says again how
    /// large its window is.
    pub fn fit_everyone(&self, is_on: bool) {
        let mut list = self.list();
        list.most = if is_on { list.fits_everyone() } else { None };
        list.offer_fit();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::nobody_with;
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;
    use crate::desktop::policies::Policies;
    use fae_protocol::Received;
    use std::sync::Arc;
    use tokio::sync::mpsc::Receiver;

    async fn told(messages: &mut Receiver<Arc<[u8]>>) -> Vec<(Window, bool)> {
        let mut fits = Vec::new();
        while let Ok(bytes) = messages.try_recv() {
            let message: Received = fae_protocol::receive(&mut &*bytes).await.unwrap().unwrap();
            if let Ok(Some(ToClient::Fit(fit))) = message.to_client() {
                fits.push(((fit.width, fit.height), fit.is_on));
            }
        }
        fits
    }

    fn resize(width: u16, height: u16) -> Option<Input> {
        Some(Input::Resize {
            width,
            height,
            percent: 0,
        })
    }

    #[test]
    fn the_desktop_follows_the_device_that_its_owner_uses() {
        let viewers = nobody_with(Policies::standard());
        let says = |id, width, height| viewers.has_room(id, Room::window(width, height));
        let (laptop, _a) = viewers.join(Grant::owner(), Client::default(), None);
        assert_eq!(says(laptop.id, 1920, 1000), resize(1920, 1000));
        let (phone, _b) = viewers.join(Grant::owner(), Client::default(), None);
        // A new device is the one in use.
        assert_eq!(says(phone.id, 390, 800), resize(390, 800));
        assert_eq!(viewers.uses(phone.id), None);
        assert_eq!(says(laptop.id, 1920, 1000), None);

        assert_eq!(viewers.uses(laptop.id), resize(1920, 1000));
        assert_eq!(viewers.uses(laptop.id), None);
        let guest = Grant::guest("Bo", Access::Control).unwrap();
        let (guest, _c) = viewers.join(guest, Client::default(), None);
        assert_eq!(says(guest.id, 800, 600), None);
        assert_eq!(viewers.uses(guest.id), None);

        assert_eq!(viewers.uses(phone.id), resize(390, 800));
        assert_eq!(viewers.follow_another(guest.id), None);
        let left = phone.id;
        drop(phone);
        assert_eq!(viewers.follow_another(left), resize(1920, 1000));
    }

    #[tokio::test]
    async fn the_owner_can_make_it_fit_everyone() {
        let viewers = nobody_with(Policies::standard());
        let says = |id, width, height| viewers.has_room(id, Room::window(width, height));
        let (owner, mut to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        assert_eq!(says(owner.id, 1920, 1000), resize(1920, 1000));
        assert_eq!(told(&mut to_owner).await, []);

        let guest = Grant::guest("Bo", Access::Watching).unwrap();
        let (guest, mut to_guest) = viewers.join(guest, Client::default(), None);
        assert_eq!(says(guest.id, 1280, 1200), None);
        assert_eq!(told(&mut to_owner).await, []);
        viewers.list().show();
        assert_eq!(told(&mut to_owner).await, [((1280, 1000), false)]);
        // It changes nothing until the owner says so.
        assert_eq!(says(owner.id, 1920, 1000), resize(1920, 1000));

        viewers.fit_everyone(true);
        assert_eq!(told(&mut to_owner).await, [((1280, 1000), true)]);
        assert_eq!(says(owner.id, 1920, 1000), resize(1280, 1000));
        // Then a phone's window changes nothing by itself.
        assert_eq!(says(guest.id, 390, 800), None);
        viewers.list().show();
        assert_eq!(told(&mut to_owner).await, [((1024, 800), true)]);
        assert_eq!(says(owner.id, 1920, 1000), resize(1280, 1000));

        drop(guest);
        assert_eq!(told(&mut to_owner).await, [((0, 0), false)]);
        assert_eq!(says(owner.id, 1920, 1000), resize(1920, 1000));
        assert_eq!(told(&mut to_guest).await, []);
    }
}
