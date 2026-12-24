//! A size for the desktop that suits everyone's window. The owner decides whether it is used,
//! because their own windows get smaller.

use super::{List, Viewers};
use fae_protocol::{Access, Fit, ToClient};

/// Nobody's window makes the desktop smaller than this, such as a phone's.
const LEAST: Window = (1024, 640);

/// Width and height.
pub type Window = (u16, u16);

fn smaller(a: Window, b: Window) -> Window {
    (a.0.min(b.0), a.1.min(b.1))
}

impl List {
    /// The largest desktop that everyone sees whole without shrinking it. None if nobody else is
    /// here.
    fn fits_everyone(&self) -> Option<Window> {
        if self.keeps_size {
            return None;
        }
        let windows = |of_owners| {
            let some = self.viewers.iter();
            let some = some.filter(move |v| (v.member.who.access == Access::Owner) == of_owners);
            some.filter_map(|viewer| viewer.window).reduce(smaller)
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
    /// Someone's window has a new size. Returns how large the desktop should be for it.
    pub fn has_window(&self, id: u64, window: Window) -> Window {
        let mut list = self.list();
        if let Some(viewer) = list.find_mut(id) {
            // Some systems do this to a window that is minimized.
            viewer.window = Some(window).filter(|window| window.0 > 0 && window.1 > 0);
        }
        // Owners hear of it with what people show, and so not too often.
        self.shows.notify_one();
        list.most.map_or(window, |most| smaller(window, most))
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

    #[tokio::test]
    async fn the_owner_can_make_it_fit_everyone() {
        let viewers = nobody_with(Policies::standard());
        let (owner, mut to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        assert_eq!(viewers.has_window(owner.id, (1920, 1000)), (1920, 1000));
        assert_eq!(told(&mut to_owner).await, []);

        let guest = Grant::guest("Bo", Access::Watching).unwrap();
        let (guest, mut to_guest) = viewers.join(guest, Client::default(), None);
        viewers.has_window(guest.id, (1280, 1200));
        assert_eq!(told(&mut to_owner).await, []);
        viewers.list().show();
        assert_eq!(told(&mut to_owner).await, [((1280, 1000), false)]);
        // It changes nothing until the owner says so.
        assert_eq!(viewers.has_window(owner.id, (1920, 1000)), (1920, 1000));

        viewers.fit_everyone(true);
        assert_eq!(told(&mut to_owner).await, [((1280, 1000), true)]);
        assert_eq!(viewers.has_window(owner.id, (1920, 1000)), (1280, 1000));
        // Then a phone's window changes nothing by itself.
        viewers.has_window(guest.id, (390, 800));
        viewers.list().show();
        assert_eq!(told(&mut to_owner).await, [((1024, 800), true)]);
        assert_eq!(viewers.has_window(owner.id, (1920, 1000)), (1280, 1000));

        drop(guest);
        assert_eq!(told(&mut to_owner).await, [((0, 0), false)]);
        assert_eq!(viewers.has_window(owner.id, (1920, 1000)), (1920, 1000));
        assert_eq!(told(&mut to_guest).await, []);
    }
}
