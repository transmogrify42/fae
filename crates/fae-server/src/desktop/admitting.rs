//! Lets people in to a desktop, or not. First comes who someone is, then what they may do, and then the
//! desktop's password if it has one.

use super::Network;
use super::account::account;
use super::client::Client;
use super::connections::Shared;
use super::keys::Grant;
use super::remote::{FAREWELL, PATIENCE, Stranger, other_version};
use super::strangers::Origin;
use crate::identity::people::{People, Place};
use crate::identity::signing_in::{Door, Line, Outcome};
use crate::identity::{self, Proven, Way};
use fae_protocol::link::Secret;
use fae_protocol::{
    Access, Direct, Load, OwnDesktop, Received, SignIn, ToClient, ToServer, VERSION, receive_first,
    send,
};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::timeout;

/// How long signing in may take, and then the desktop's password.
const SIGNING_IN: Duration = Duration::from_secs(5 * 60);

/// How often someone can enter the desktop's password before they have to connect again.
const TRIES: usize = 3;

/// What an owner decides about someone else.
pub enum Order {
    SetAccess(u64, Access),
    Remove(u64),
}

/// Decides who may use this desktop.
pub struct Entrance {
    display: u32,
    name: Option<String>,
    /// None if the desktop isn't open to the network.
    door: Option<Door>,
    /// Those whom the owner has disconnected. They stay out until they are allowed in this desktop alone.
    removed: Mutex<HashSet<String>>,
}

impl Entrance {
    pub fn new(display: u32, name: Option<String>, network: Option<&Network>) -> Self {
        Self {
            display,
            name,
            door: network.map(|network| Door::new(network.fingerprint)),
            removed: Mutex::default(),
        }
    }

    fn place(&self) -> Place<'_> {
        Place {
            display: self.display,
            name: self.name.as_deref(),
        }
    }

    /// What someone may do now, or why they may do nothing.
    pub fn decide(&self, people: &People, proven: &Proven) -> Result<Grant, String> {
        let owner = &account().name;
        let known = people.know(proven, owner);
        if people.has_blocked(&known) {
            return Err("You are blocked from this desktop".into());
        }
        let access = if known.name == *owner {
            Some(Access::Owner)
        } else if self
            .removed
            .lock()
            .expect("nothing panics")
            .contains(&known.name)
        {
            people.own_access(&known, self.place())
        } else {
            people.access(&known, self.place())
        };
        let refusal = || match proven.way {
            Way::Guest => format!("Desktop :{} is not open to guests", self.display),
            _ => format!(
                "{0} is not allowed in desktop :{1}. {owner} can change that with \
                 `fae allow {2} {1}`",
                known.name,
                self.display,
                quoted(&known.name)
            ),
        };
        Ok(Grant {
            access: access.ok_or_else(refusal)?,
            name: known.name.clone(),
            known: Some(known),
        })
    }

    /// Keeps what an owner has decided about someone whom Fae knows. It has been done already.
    fn keep(&self, who: &Grant, access: Option<Access>) -> Result<(), String> {
        if !who.is_identified() || who.access == Access::Owner {
            return Ok(());
        }
        let desktop = self.display.to_string();
        identity::change(|people| {
            // It could be written with either.
            for word in [Some(&desktop[..]), self.name.as_deref()]
                .into_iter()
                .flatten()
            {
                people.disallow(&who.name, Some(word));
            }
            if let Some(access) = access {
                people.allow(&who.name, Some(&desktop), access >= Access::Control);
            }
            Ok(())
        })?;
        let mut removed = self.removed.lock().expect("nothing panics");
        match access {
            Some(_) => removed.remove(&who.name),
            None => removed.insert(who.name.clone()),
        };
        Ok(())
    }
}

/// So that someone can paste it into a terminal.
fn quoted(name: &str) -> String {
    let is_plain = |letter: char| letter.is_alphanumeric() || "-_.@".contains(letter);
    match name.chars().all(is_plain) {
        true => name.into(),
        // Someone else may have chosen the name, and nothing in it may do anything.
        false => format!("'{}'", name.replace('\'', r"'\''")),
    }
}

impl Shared {
    /// Does what an owner wants with someone else.
    pub fn obey(&self, order: Order) {
        let kept = match order {
            Order::SetAccess(person, access) => {
                let who = self.viewers.who(person);
                let token = self.viewers.set_access(person, access);
                let kept = token.map_or(Ok(()), |token| self.keys.change(&token, access));
                kept.and_then(|()| self.keep(who, Some(access)))
            }
            Order::Remove(person) => {
                let who = self.viewers.who(person);
                let kept = self.keep(who, None);
                let token = self.viewers.remove(person);
                kept.and(token.map_or(Ok(()), |token| self.keys.revoke(&token)))
            }
        };
        if let Err(reason) = kept {
            log!("{reason}");
        }
    }

    fn keep(&self, who: Option<Grant>, access: Option<Access>) -> Result<(), String> {
        who.map_or(Ok(()), |who| self.entrance.keep(&who, access))
    }
}

/// The connection while someone signs in or enters the desktop's password.
struct Asking<'a, F, T> {
    from: &'a mut F,
    to: &'a mut T,
}

impl<F: AsyncRead + Unpin + Send, T: AsyncWrite + Unpin + Send> Line for Asking<'_, F, T> {
    async fn tell(&mut self, message: &ToClient<'_>) -> Result<(), String> {
        let sent = send(self.to, &message.to_bytes()).await;
        sent.map_err(|reason| reason.to_string())
    }

    async fn next(&mut self) -> Result<Received, String> {
        loop {
            let message = receive_first(self.from).await;
            let message = message.map_err(|reason| reason.to_string())?;
            let message = message.ok_or("They left")?;
            if !matches!(message.to_server(), Ok(Some(ToServer::AreYouThere))) {
                return Ok(message);
            }
            self.tell(&ToClient::Here).await?;
        }
    }
}

/// Someone who may use the desktop.
pub struct Admitted {
    pub who: Grant,
    pub client: Client,
    /// What they can come back with, if they need anything for that.
    pub token: Option<Secret>,
    /// Where, if they asked.
    direct: Option<Direct>,
    /// With which they needn't enter the desktop's password again for a while.
    pub passed: Option<Secret>,
}

/// Lets someone in who has come over the network, or tells them why not.
pub async fn receive(
    from: &mut (impl AsyncRead + Unpin + Send),
    to: &mut (impl AsyncWrite + Unpin + Send),
    shared: &Shared,
    person: &Stranger,
) -> Option<Admitted> {
    let mut first = receive_whole(from).await;
    let mut proven = None;
    if let Ok(message) = &first
        && let Ok(Some(ToServer::SignIn(request))) = message.to_server()
    {
        let signing_in = sign_in(from, to, shared, request, person);
        match timeout(SIGNING_IN, signing_in).await.ok()? {
            Ok(None) => return None,
            Ok(Some(found)) => proven = Some(found),
            Err(reason) => {
                shared.viewers.refused(person.origin, &reason);
                refuse(to, &reason).await;
                return None;
            }
        }
        first = receive_whole(from).await;
    }
    greet(first, from, to, shared, Some((person.origin, proven))).await
}

/// Finds out who someone is, and offers them this desktop as the service does with all of them. None if
/// they have to go on somewhere else.
async fn sign_in(
    from: &mut (impl AsyncRead + Unpin + Send),
    to: &mut (impl AsyncWrite + Unpin + Send),
    shared: &Shared,
    request: SignIn<'_>,
    person: &Stranger,
) -> Result<Option<Proven>, String> {
    if request.version != VERSION {
        return Err(other_version("desktop", request.version));
    }
    let entrance = &shared.entrance;
    let door = entrance.door.as_ref();
    let door = door.ok_or("The network can't reach this desktop")?;
    let mut line = Asking { from, to };
    #[cfg(target_os = "linux")]
    if let Some(port) = other_port(&request)? {
        line.tell(&ToClient::GoTo(port)).await?;
        return Ok(None);
    }
    let signing_in = door.sign_in(&mut line, request, &person.certificates, person.origin);
    let Outcome::SignedIn {
        proven, credential, ..
    } = signing_in.await?
    else {
        return Ok(None);
    };
    entrance.decide(&identity::everyone()?, &proven)?;
    let desktop = OwnDesktop {
        display: entrance.display,
        name: entrance.name.as_deref().unwrap_or_default().into(),
        program: "".into(),
        server: "".into(),
    };
    line.tell(&ToClient::SignedIn {
        token: &credential,
        desktops: vec![desktop],
        missing: Vec::new(),
        load: Load::default(),
        pools: Vec::new(),
    })
    .await?;
    match line.next().await?.to_server() {
        Ok(Some(ToServer::OpenDesktop(spot))) if spot.display == entrance.display => {}
        _ => return Err(format!("There is only desktop :{} here", entrance.display)),
    }
    let opened = ToClient::OpenedDesktop(entrance.display.into());
    line.tell(&opened).await?;
    Ok(Some(proven))
}

/// Providers only send people back to an address that they know, which is that of the service.
#[cfg(target_os = "linux")]
fn other_port(request: &SignIn) -> Result<Option<u16>, String> {
    let needs_page = request.token.is_empty()
        && request.account.is_empty()
        && !request.uses_certificate
        && !request.return_to.is_empty();
    if !needs_page || identity::signing_in::Ways::load()?.oauth.is_none() {
        return Ok(None);
    }
    Ok(crate::daemon::find()?.map(|service| service.port))
}

async fn refuse(to: &mut (impl AsyncWrite + Unpin + Send), reason: &str) {
    // They may never read it.
    let refused = ToClient::Refused(reason).to_bytes();
    let _ = timeout(FAREWELL, send(to, &refused)).await;
}

/// Lets the other side in, or tells it why not. `stranger` is where it comes from, and who it is if it
/// has signed in. None if it comes through the desktop's folder, which only the desktop's owner can
/// open. That is proof enough.
pub async fn greet(
    first: Result<Received, String>,
    from: &mut (impl AsyncRead + Unpin + Send),
    to: &mut (impl AsyncWrite + Unpin + Send),
    shared: &Shared,
    stranger: Option<(Origin, Option<Proven>)>,
) -> Option<Admitted> {
    match timeout(SIGNING_IN, admit(first, from, to, shared, stranger)).await {
        Ok(Ok(None)) => None,
        Ok(Ok(Some(admitted))) => {
            let size = shared.viewers.size();
            let is_owner = admitted.who.access == Access::Owner;
            let cards = is_owner.then(network_cards).unwrap_or_default();
            let bytes = |secret: Option<Secret>| secret.map(|secret| secret.to_vec());
            let welcome = ToClient::Welcome {
                version: VERSION,
                title: &shared.title,
                width: size.width,
                height: size.height,
                token: &bytes(admitted.token).unwrap_or_default(),
                direct: admitted.direct,
                size_stays: shared.viewers.keeps_size(),
                cards: &cards,
                passed: &bytes(admitted.passed).unwrap_or_default(),
            };
            let sent = timeout(PATIENCE, send(to, &welcome.to_bytes())).await;
            sent.ok()?.ok()?;
            Some(admitted)
        }
        Ok(Err(reason)) => {
            refuse(to, &reason).await;
            None
        }
        Err(_) => None,
    }
}

pub async fn receive_whole(from: &mut (impl AsyncRead + Unpin + Send)) -> Result<Received, String> {
    let received = timeout(PATIENCE, receive_first(from)).await;
    let received = received
        .map_err(|late| late.to_string())?
        .map_err(|reason| reason.to_string())?;
    received.ok_or_else(|| "Nothing was sent".into())
}

/// Checks that the other side is a Fae client that this version can talk to, and may connect. None if
/// they only wanted something done, and have their answer.
async fn admit(
    first: Result<Received, String>,
    from: &mut (impl AsyncRead + Unpin + Send),
    to: &mut (impl AsyncWrite + Unpin + Send),
    shared: &Shared,
    stranger: Option<(Origin, Option<Proven>)>,
) -> Result<Option<Admitted>, String> {
    let is_local = stranger.is_none();
    let (mut origin, mut proven) =
        stranger.map_or((None, None), |(origin, proven)| (Some(origin), proven));
    let mut first = first?;
    let mut is_managed = false;
    // The service says these about someone whom it has signed in.
    loop {
        match first.to_server() {
            Ok(Some(ToServer::ManagedDevice)) if is_local => is_managed = true,
            Ok(Some(ToServer::Identified(who))) if is_local => {
                proven = Some(serde_json::from_str(who).map_err(|reason| reason.to_string())?);
            }
            Ok(Some(ToServer::ComesFrom(address))) if is_local => {
                let address: IpAddr = address.parse().map_err(|_| "That is no IP address")?;
                origin = Some(address.into());
            }
            _ => break,
        }
        first = receive_whole(from).await?;
    }
    let (version, secret, wants_direct, blocks_capture, passed) = match first.to_server() {
        Ok(Some(ToServer::Hello {
            version,
            secret,
            wants_direct,
            blocks_capture,
            passed,
        })) => (version, secret, wants_direct, blocks_capture, passed),
        Ok(Some(message)) if is_local && let Some(order) = order(&message) => {
            shared.obey(order);
            let _ = send(to, &shared.viewers.people()).await;
            return Ok(None);
        }
        Ok(Some(ToServer::Announce(text))) if is_local => {
            shared.viewers.tell_everyone(&ToClient::Announcement(text));
            let _ = send(to, &shared.viewers.people()).await;
            return Ok(None);
        }
        Ok(Some(ToServer::AskForPeople)) if is_local => {
            let _ = send(to, &shared.viewers.people()).await;
            return Ok(None);
        }
        _ => return Err("The client did not say hello".into()),
    };
    if version != VERSION {
        return Err(other_version("desktop", version));
    }
    let client = Client {
        origin,
        is_managed,
        blocks_capture,
    };
    let identified = |proven: &Proven| shared.entrance.decide(&identity::everyone()?, proven);
    let found = match (&proven, is_local) {
        (Some(proven), _) => identified(proven).map(|who| (who, None)),
        (None, true) => Ok((Grant::owner(), None)),
        (None, false) => {
            let admitted = shared.keys.admit(secret).ok_or_else(|| {
                "This link was used already, or is too old. Ask whoever sent it for another, or run \
                 “fae url” on the desktop’s computer."
                    .to_owned()
            });
            admitted.and_then(|(token, who)| {
                // What they may do can have changed since.
                let who = match &who.known {
                    Some(known) => identified(&known.proven)?,
                    None => who,
                };
                Ok((who, Some(token)))
            })
        }
    };
    let (mut who, token) = found.inspect_err(|reason: &String| {
        if let Some(origin) = origin {
            shared.viewers.refused(origin, reason);
        }
    })?;
    if let Some(origin) = origin
        && who.known.is_some()
        && !who.is_identified()
    {
        who.name = format!("Guest from {origin}");
    }
    shared.viewers.may_join(&who, client)?;
    if let Some(origin) = origin
        && !is_local
    {
        shared
            .viewers
            .have_room(&who, token.as_ref())
            .inspect_err(|reason| {
                shared.viewers.refused(origin, reason);
            })?;
    }
    let passed = enter_password(&mut Asking { from, to }, shared, passed, origin).await?;
    let network = shared.door.as_ref();
    let network = network.filter(|_| is_local && proven.is_none() && wants_direct);
    Ok(Some(Admitted {
        token: match network {
            Some(_) => shared.keys.new_token(&who).ok(),
            None => token,
        },
        direct: network.map(|network| Direct {
            port: network.port,
            certificate: network.fingerprint,
        }),
        who,
        client,
        passed,
    }))
}

/// Asks for the desktop's password, if it has one. Everyone has to know it, the owner too.
async fn enter_password(
    line: &mut impl Line,
    shared: &Shared,
    passed: &[u8],
    origin: Option<Origin>,
) -> Result<Option<Secret>, String> {
    if !shared.keys.has_password() {
        return Ok(None);
    }
    if let Some(secret) = shared.keys.knows(passed) {
        return Ok(Some(secret));
    }
    let origin = origin.unwrap_or_else(|| IpAddr::from(Ipv4Addr::LOCALHOST).into());
    let mut question = format!("Password of desktop :{}:", shared.entrance.display);
    for _ in 0..TRIES {
        let told = line.ask(&question, true).await?;
        let keys = Arc::clone(&shared.keys);
        let entered = tokio::task::spawn_blocking(move || keys.enter(&told, origin)).await;
        if let Some(secret) = entered.map_err(|reason| reason.to_string())?? {
            return Ok(Some(secret));
        }
        shared
            .viewers
            .refused(origin, "Wrong password of the desktop");
        question = format!(
            "That was wrong. Password of desktop :{}:",
            shared.entrance.display
        );
    }
    Err("Incorrect password".into())
}

/// The addresses of this computer's own network cards, one after another.
fn network_cards() -> Vec<u8> {
    let all = std::fs::read_dir("/sys/class/net").into_iter().flatten();
    // Others, such as bridges, are only made up.
    let real = all.flatten().map(|card| card.path());
    let real = real.filter(|card| card.join("device").exists());
    let addresses = real.filter_map(|card| {
        let text = std::fs::read_to_string(card.join("address")).ok()?;
        let bytes = text.trim().split(':');
        let bytes: Option<Vec<u8>> = bytes
            .map(|byte| u8::from_str_radix(byte, 16).ok())
            .collect();
        // Some kinds of networks have longer ones, and can't do this.
        bytes.filter(|address| address.len() == 6)
    });
    addresses.flatten().collect()
}

pub fn order(message: &ToServer) -> Option<Order> {
    match *message {
        ToServer::SetAccess { person, access } => Some(Order::SetAccess(person, access)),
        ToServer::Remove(person) => Some(Order::Remove(person)),
        _ => None,
    }
}
