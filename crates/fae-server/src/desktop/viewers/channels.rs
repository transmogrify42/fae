//! Channels between programs in the desktop and programs on people's own computers.

use super::people::with;
use super::{List, Viewers};
use crate::desktop::policies::{Action, Subject};
use fae_protocol::channels::MOST_WAITING;
use fae_protocol::{Access, Channel, ChannelEvent, ToClient};
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

/// The most that one person can offer, and that can be open on one connection.
const MOST: usize = 32;
const LONGEST_NAME: usize = 64;

/// The largest piece that our clients send.
const LARGEST: usize = 16 << 10;

/// Of one person.
#[derive(Default)]
pub(super) struct OwnChannels {
    may_use: bool,
    /// The names of those that their client can connect.
    offered: Vec<String>,
    /// Known once they offer any.
    to_client: Option<mpsc::WeakSender<Vec<u8>>>,
    /// Those that are open, by their numbers.
    open: Vec<(u32, mpsc::Sender<ChannelEvent<String>>)>,
}

impl OwnChannels {
    /// Whoever may not any more loses those that are open.
    pub fn set_may_use(&mut self, may_use: bool) {
        self.may_use = may_use;
        if !may_use {
            self.open.clear();
        }
    }
}

/// One that is open, until this is dropped.
pub struct OpenChannel {
    viewers: Viewers,
    person: u64,
    number: u32,
    /// Holds up nothing else on the connection.
    to_client: mpsc::WeakSender<Vec<u8>>,
}

impl OpenChannel {
    /// Waits while the connection is busy. Whether it is still there.
    pub async fn tell(&self, what: ChannelEvent<&str>) -> bool {
        let number = self.number;
        let message = ToClient::Channel(Channel { number, what });
        match self.to_client.upgrade() {
            Some(to_client) => to_client.send(message.to_bytes()).await.is_ok(),
            None => false,
        }
    }
}

impl Drop for OpenChannel {
    fn drop(&mut self) {
        let mut list = self.viewers.list();
        if let Some(viewer) = list.find_mut(self.person) {
            let channels = &mut viewer.member.channels;
            channels.open.retain(|(number, _)| *number != self.number);
        }
        drop(list);
        if let Some(to_client) = self.to_client.upgrade()
            && let Ok(runtime) = Handle::try_current()
        {
            let gone = ToClient::Channel(Channel {
                number: self.number,
                what: ChannelEvent::Gone,
            });
            let gone = gone.to_bytes();
            runtime.spawn(async move { to_client.send(gone).await });
        }
    }
}

impl List {
    /// The names of those that anyone offers, in order.
    fn offered(&self) -> Vec<&str> {
        let viewers = self.viewers.iter();
        let mut names: Vec<_> = viewers
            .filter(|viewer| viewer.member.channels.may_use)
            .flat_map(|viewer| viewer.member.channels.offered.iter().map(String::as_str))
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }
}

impl Viewers {
    pub fn offer_channels(&self, id: u64, names: &[&str], to_client: &mpsc::Sender<Vec<u8>>) {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return;
        };
        if !names.is_empty() && !viewer.member.channels.may_use {
            let subject = Subject::new(&viewer.member.who, viewer.member.client);
            let verdict = self.policies.decide(&subject, Action::UseChannel);
            self.note_denied(viewer, Action::UseChannel, &verdict.because);
        }
        let names = names.iter().filter(|name| name.len() <= LONGEST_NAME);
        viewer.member.channels.offered = names.take(MOST).map(|&name| name.to_owned()).collect();
        viewer.member.channels.to_client = Some(to_client.downgrade());
    }

    /// Opens one for a program in the desktop, to the owner if they offer it, and
    /// otherwise to whoever has connected last.
    pub fn open_channel(
        &self,
        name: &str,
    ) -> Result<(OpenChannel, mpsc::Receiver<ChannelEvent<String>>), String> {
        let mut list = self.list();
        let number = list.next_channel;
        let offers = list.viewers.iter_mut().filter_map(|viewer| {
            let channels = &viewer.member.channels;
            let is_offered = channels.may_use && channels.offered.iter().any(|one| one == name);
            let to_client = channels.to_client.clone().filter(|_| is_offered)?;
            Some((viewer, to_client))
        });
        // Nobody else can put themselves between the owner's programs.
        let found = offers.max_by_key(|(viewer, _)| viewer.member.who.access == Access::Owner);
        let Some((viewer, to_client)) = found else {
            return Err(match &list.offered()[..] {
                [] => format!("Nobody who is connected offers the channel {name}"),
                names => format!(
                    "Nobody who is connected offers the channel {name}. There is {}",
                    names.join(", ")
                ),
            });
        };
        if viewer.member.channels.open.len() == MOST {
            return Err(format!("There are already {MOST} open channels"));
        }
        let (tell, heard) = mpsc::channel(MOST_WAITING);
        viewer.member.channels.open.push((number, tell));
        let about = with(viewer.member.about(), json!({ "channel": name }));
        self.audit.write("channel opened", about);
        let person = viewer.id;
        list.next_channel = number.wrapping_add(1);
        let viewers = self.clone();
        let open = OpenChannel {
            viewers,
            person,
            number,
            to_client,
        };
        Ok((open, heard))
    }

    /// Something from the program on a person's computer.
    pub fn channel_tells(&self, id: u64, Channel { number, what }: Channel<&str>) {
        let mut list = self.list();
        let Some(viewer) = list.find_mut(id) else {
            return;
        };
        let open = &mut viewer.member.channels.open;
        let Some(place) = open.iter().position(|(one, _)| *one == number) else {
            return;
        };
        let is_fine = match &what {
            ChannelEvent::Data(data) => data.len() <= LARGEST,
            _ => true,
        };
        // Whoever sends more than there is room for doesn't keep to the pace.
        if !is_fine || open[place].1.try_send(what.into_owned()).is_err() {
            open.swap_remove(place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::nobody;
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;

    #[tokio::test]
    async fn only_the_owner_connects_programs() {
        let viewers = nobody();
        let (owner, _to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        let guest = Grant::guest("Zoë", Access::Control).unwrap();
        let (guest, _to_guest) = viewers.join(guest, Client::default(), None);
        let (to_owner, mut owner_hears) = mpsc::channel(8);
        let (to_guest, _guest_hears) = mpsc::channel(8);
        viewers.offer_channels(owner.id, &["notes"], &to_owner);
        viewers.offer_channels(guest.id, &["notes", "music"], &to_guest);
        let refused = viewers.open_channel("music").err().unwrap();
        assert_eq!(
            refused,
            "Nobody who is connected offers the channel music. There is notes"
        );
        // Also if a policy lets the guest have some.
        let allow = |may| {
            let mut list = viewers.list();
            list.find_mut(guest.id).unwrap().member.channels.may_use = may;
        };
        allow(true);
        assert_eq!(
            viewers.open_channel("music").ok().unwrap().0.person,
            guest.id
        );
        assert_eq!(
            viewers.open_channel("notes").ok().unwrap().0.person,
            owner.id
        );
        allow(false);
        // They still tell the clients that they are gone.
        tokio::task::yield_now().await;
        assert!(owner_hears.recv().await.is_some());
        let (open, mut heard) = viewers.open_channel("notes").ok().unwrap();
        let number = open.number;
        assert!(open.tell(ChannelEvent::Close).await);
        assert!(owner_hears.recv().await.is_some());
        let what = ChannelEvent::Taken(3);
        viewers.channel_tells(guest.id, Channel { number, what });
        let what = ChannelEvent::Data(b"abc".to_vec());
        viewers.channel_tells(owner.id, Channel { number, what });
        assert_eq!(
            heard.recv().await,
            Some(ChannelEvent::Data(b"abc".to_vec()))
        );
        // Leaving ends it.
        drop(owner);
        assert_eq!(heard.recv().await, None);
        drop(to_owner);
        assert!(!open.tell(ChannelEvent::Close).await);
    }
}
