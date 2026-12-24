//! The rooms of the managed service, over a connection of their own, so that no desktop and no
//! server behind a gateway sees what people write there.

use crate::identity::Identity;
use crate::service::shown;
use crate::session::{Event, Remote, read_chat};
use fae_network::{Connected, close, connect};
use fae_protocol::link::{Fingerprint, Place};
use fae_protocol::{InRoom, Received, ToClient, ToServer, receive, send};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{interval, sleep, timeout};

/// How long to wait before coming back.
const PAUSE: Duration = Duration::from_secs(5);

/// How often to ask whether the service is still there, and how long to wait for any sign of it.
const LOOK: Duration = Duration::from_secs(20);
const SILENCE: Duration = Duration::from_secs(60);

/// Where they are, for someone who has signed in.
pub struct Rooms {
    pub place: Place,
    pub certificate: Fingerprint,
    pub token: Vec<u8>,
    /// Shows that this computer is managed.
    pub device: Option<Arc<Identity>>,
}

/// Why a connection ended.
enum End {
    Lost,
    /// There are no rooms for this person, or they have to sign in again.
    Over,
}

impl Rooms {
    /// Says what happens there, until there is nothing more to hear.
    pub async fn follow(self, on_event: impl Fn(Event)) {
        // What people write while the connection is lost waits here.
        let (remote, mut to_send) = Remote::new();
        while matches!(
            self.visit(&remote, &mut to_send, &on_event).await,
            Ok(End::Lost) | Err(_)
        ) {
            sleep(PAUSE).await;
        }
    }

    async fn visit(
        &self,
        remote: &Remote,
        to_send: &mut UnboundedReceiver<Vec<u8>>,
        on_event: &impl Fn(Event),
    ) -> Result<End, String> {
        let device = shown(self.device.as_ref());
        let Connected {
            endpoint,
            mut from,
            mut to,
            ..
        } = connect(&self.place, Some(self.certificate), device).await?;
        let ask = async {
            let mut message = ToServer::JoinRooms(&self.token).to_bytes();
            let mut looks = interval(LOOK);
            while send(&mut to, &message).await.is_ok() {
                message = tokio::select! {
                    Some(message) = to_send.recv() => message,
                    _ = looks.tick() => ToServer::AreYouThere.to_bytes(),
                };
            }
        };
        let listen = async {
            while let Ok(Ok(Some(message))) = timeout(SILENCE, receive(&mut from)).await {
                match message.to_client() {
                    Ok(Some(ToClient::Rooms(names))) => {
                        let names: Vec<_> = names.into_iter().map(String::from).collect();
                        let has_none = names.is_empty();
                        let service = self.place.to_string();
                        on_event(Event::Rooms(service, names, remote.clone()));
                        if has_none {
                            return End::Over;
                        }
                    }
                    Ok(Some(ToClient::InRoom(InRoom { room, message }))) => {
                        let inner = Received::read(message);
                        let inner = inner
                            .as_ref()
                            .and_then(|one| one.to_client().ok().flatten());
                        if let Some(event) = inner.and_then(read_chat) {
                            on_event(Event::InRoom(room.to_owned(), Box::new(event)));
                        }
                    }
                    Ok(Some(ToClient::Refused(_))) => return End::Over,
                    _ => {}
                }
            }
            End::Lost
        };
        let end = tokio::select! {
            () = ask => End::Lost,
            end = listen => end,
        };
        if let Some(endpoint) = endpoint {
            close(endpoint).await;
        }
        Ok(end)
    }
}
