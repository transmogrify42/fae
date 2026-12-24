//! What people's cameras see, for apps in the desktop.

use super::{List, Viewers};
use fae_protocol::{ToClient, WantedCamera};
use serde_json::json;
use tokio::sync::mpsc;

/// More than any whole picture in H.264 needs.
const LARGEST: usize = 1 << 20;

/// A picture from someone's camera.
pub struct Shot {
    pub person: u64,
    /// It doesn't need the one before.
    pub is_whole: bool,
    pub data: Vec<u8>,
}

/// What an app wants to film.
#[derive(Default)]
pub(super) struct Camera {
    /// Empty if none does.
    app: String,
    size: (u16, u16),
    shots: Option<mpsc::Sender<Shot>>,
}

impl Camera {
    pub fn wanted(&self) -> WantedCamera<'_> {
        WantedCamera {
            app: &self.app,
            width: self.size.0,
            height: self.size.1,
        }
    }
}

impl Viewers {
    /// An app films now, and gets everything from `shots`. Without a name, none does any more.
    pub fn want_camera(&self, app: &str, size: (u16, u16), shots: &mpsc::Sender<Shot>) {
        let mut list = self.list();
        let has_other = list.camera.app != app;
        list.camera = Camera {
            app: app.to_owned(),
            size,
            shots: (!app.is_empty()).then(|| shots.clone()),
        };
        let List {
            viewers, camera, ..
        } = &mut *list;
        for viewer in viewers {
            viewer.member.has_filmed &= !has_other;
            if viewer.member.may_film {
                viewer.tell(&ToClient::WantCamera(camera.wanted()));
            }
        }
    }

    /// Passes on what someone's camera sees.
    pub fn film(&self, id: u64, number: u64, is_whole: bool, data: &[u8]) {
        let mut list = self.list();
        let Some(shots) = list.camera.shots.clone() else {
            return;
        };
        let app = list.camera.app.clone();
        let viewer = list.viewers.iter_mut().find(|viewer| viewer.id == id);
        let Some(viewer) = viewer.filter(|viewer| viewer.member.may_film) else {
            return;
        };
        viewer.tell(&ToClient::Filmed(number));
        if data.len() > LARGEST {
            return;
        }
        if !std::mem::replace(&mut viewer.member.has_filmed, true) {
            self.note(viewer, "used the camera", json!({ "app": app }));
        }
        // The app gets everything, or whole pictures would be damaged. There is always room,
        // because the person waits for the answers.
        let _ = shots.try_send(Shot {
            person: id,
            is_whole,
            data: data.to_vec(),
        });
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::tests::{join, nobody};
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;

    #[test]
    fn only_the_owner_films_and_only_while_an_app_does() {
        let viewers = nobody();
        let (owner, mut to_owner) = join(&viewers);
        let guest = Grant::guest("Bo", fae_protocol::Access::Control).unwrap();
        let (guest, mut to_guest) = viewers.join(guest, Client::default(), None);
        while to_owner.try_recv().is_ok() || to_guest.try_recv().is_ok() {}
        let (shots, mut arrived) = mpsc::channel(9);
        viewers.film(owner.id, 1, true, b"early");
        viewers.want_camera("Meeting", (640, 480), &shots);
        let wanted = WantedCamera {
            app: "Meeting",
            width: 640,
            height: 480,
        };
        let wants = ToClient::WantCamera(wanted).to_bytes();
        assert_eq!(*to_owner.try_recv().unwrap(), *wants);
        assert!(to_guest.try_recv().is_err());
        viewers.film(guest.id, 2, true, b"me too");
        viewers.film(owner.id, 3, true, b"hello");
        assert_eq!(arrived.try_recv().unwrap().data, b"hello");
        let seen = ToClient::Filmed(3).to_bytes();
        assert_eq!(*to_owner.try_recv().unwrap(), *seen);
        viewers.want_camera("", (0, 0), &shots);
        viewers.film(owner.id, 4, true, b"late");
        assert!(arrived.try_recv().is_err());
    }
}
