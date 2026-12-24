//! One place to sign in to the desktops on many servers. The gateway signs people in, asks every
//! server for their desktops, and passes the connection on to the one that they choose. It keeps no
//! list of desktops, so there is none that could be wrong.

use super::accounts;
use super::power::{FULL, Phase, Power, Settings};
use fae_network::{Connected, Exit, From, To, connect_from};
use fae_protocol::link::{Fingerprint, Place};
use fae_protocol::{Load, OwnDesktop, Received, SignIn, Spot, ToClient, ToServer, receive, send};
use futures_util::future::join_all;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::timeout;

const FILE: &str = "/etc/fae/servers.toml";

/// How long a server has to say which desktops someone has. People wait for the slowest.
const PATIENCE: Duration = Duration::from_secs(4);

/// How long a server has to do what an administrator wants. Apps can need a moment to end.
const OBEYING: Duration = Duration::from_secs(20);

/// A server doesn't let in more strangers from one address at a time, and doesn't know yet that this
/// is a gateway.
const AT_ONCE: usize = super::front::ROOM.each / 2;

/// A desktop that nobody uses yet still needs something. This many keep a processor busy.
const DESKTOPS_PER_PROCESSOR: f32 = 8.0;

/// The names of servers, and what each gets.
pub type Notes = Vec<(String, Vec<u8>)>;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub name: String,
    #[serde(deserialize_with = "read_place")]
    pub address: Place,
    #[serde(deserialize_with = "read_fingerprint")]
    pub fingerprint: Fingerprint,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Servers {
    pub servers: Vec<Server>,
    /// How to turn them on and off. None if they are always on.
    pub power: Option<Settings>,
}

fn read_place<'a, D: Deserializer<'a>>(from: D) -> Result<Place, D::Error> {
    let text = String::deserialize(from)?;
    text.parse().map_err(serde::de::Error::custom)
}

fn read_fingerprint<'a, D: Deserializer<'a>>(from: D) -> Result<Fingerprint, D::Error> {
    let text = String::deserialize(from)?;
    let byte = |index| u8::from_str_radix(text.get(index..index + 2)?, 16).ok();
    let bytes: Option<Vec<u8>> = (0..text.len()).step_by(2).map(byte).collect();
    let bytes = bytes.and_then(|bytes| bytes.try_into().ok());
    bytes.ok_or_else(|| serde::de::Error::custom("a fingerprint has 64 letters and digits"))
}

/// Writes a fingerprint as people read it.
pub fn text_of(fingerprint: &Fingerprint) -> String {
    let bytes = fingerprint.iter();
    bytes.map(|byte| format!("{byte:02x}")).collect()
}

impl Servers {
    /// None if this isn't a gateway.
    pub fn load() -> Result<Option<Self>, String> {
        accounts::load(Path::new(FILE), Self::check)
    }

    fn check(&self) -> Result<(), String> {
        let mut names = HashSet::new();
        for server in &self.servers {
            if server.name.is_empty() {
                return Err("servers: each one needs a name".into());
            }
            if !names.insert(&server.name) {
                return Err(format!("servers: {} is there twice", server.name));
            }
        }
        Ok(())
    }
}

/// A server that has let someone in, and waits for what they want.
pub struct Open {
    server: String,
    pub desktops: Vec<OwnDesktop<'static>>,
    load: Load,
    /// The kinds of desktops that the person can start there.
    pools: Vec<String>,
    asked: Instant,
    from: From,
    to: To,
}

/// What a server says to a note.
struct Answer {
    server: String,
    asked: Instant,
    message: Received,
    connected: Connected,
}

impl Open {
    fn new(answer: Answer) -> Result<Self, String> {
        let Answer {
            server,
            asked,
            message,
            connected,
        } = answer;
        let Ok(Some(ToClient::SignedIn {
            desktops,
            load,
            pools,
            ..
        })) = message.to_client()
        else {
            return Err("it has another version of Fae".into());
        };
        let named = |desktop: OwnDesktop| OwnDesktop {
            server: server.clone().into(),
            ..desktop.into_owned()
        };
        Ok(Self {
            desktops: desktops.into_iter().map(named).collect(),
            server: server.clone(),
            load,
            pools: pools.into_iter().map(String::from).collect(),
            asked,
            from: connected.from,
            to: connected.to,
        })
    }
}

/// The connection to a desktop.
pub struct Opened {
    pub server: String,
    pub display: u32,
    pub from: From,
    pub to: To,
}

/// Why there is no connection to a desktop.
pub enum Failed {
    /// All servers that could have it rest, are full or are off. These could still have it, but are
    /// so busy that another one would be better.
    NoRoom(Vec<Open>),
    Refused(String),
}

impl std::convert::From<String> for Failed {
    fn from(reason: String) -> Self {
        Self::Refused(reason)
    }
}

/// What the servers say.
pub struct Answers {
    pub open: Vec<Open>,
    /// The names of those that don't answer.
    pub missing: Vec<String>,
    /// Why the first one didn't let the person in that didn't.
    pub refused: Option<String>,
    /// There are others, which can go on.
    has_off: bool,
}

impl Answers {
    /// Why the person can't go on, if so.
    pub fn problem(&self) -> Option<String> {
        if !self.open.is_empty() || (self.has_off && self.refused.is_none()) {
            return None;
        }
        // One of the others may have an account for them.
        let refused = self.refused.clone().filter(|_| self.missing.is_empty());
        Some(refused.unwrap_or_else(|| {
            "None of your servers can be reached right now. Try again later, or contact your \
             administrator."
                .into()
        }))
    }
}

/// How the gateway gets to a server.
struct Way {
    exit: Exit,
    turns: Semaphore,
}

/// What the gateway remembers about servers while it runs.
#[derive(Clone)]
pub struct Gateway {
    pub power: Power,
    ways: Arc<Mutex<HashMap<String, Arc<Way>>>>,
    /// When it has started desktops, and where. A server that was asked before that doesn't count
    /// them yet.
    started: Arc<Mutex<Vec<(Instant, String)>>>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().expect("nothing panics")
}

impl Gateway {
    pub fn new(power: Power) -> Self {
        Self {
            power,
            ways: Arc::default(),
            started: Arc::default(),
        }
    }

    /// Whether someone may be starting a desktop on this server now.
    pub fn starts_on(&self, server: &str) -> bool {
        let started = lock(&self.started);
        let mut started = started.iter();
        started.any(|(when, name)| name == server && when.elapsed() < super::front::SIGNING_IN)
    }

    fn way_to(&self, server: &Server) -> Arc<Way> {
        let mut ways = lock(&self.ways);
        let new = || Way {
            exit: Exit::default(),
            turns: Semaphore::new(AT_ONCE),
        };
        let way = ways.entry(server.name.clone());
        way.or_insert_with(|| Arc::new(new())).clone()
    }

    /// Whether this server is there.
    pub async fn reaches(&self, server: &str) -> bool {
        let servers = Servers::load().ok().flatten();
        let mut servers = servers.map_or(Vec::new(), |servers| servers.servers);
        servers.retain(|known| known.name == server);
        let Some(server) = servers.pop() else {
            return false;
        };
        let way = self.way_to(&server);
        let connected = connect_from(&way.exit, &server.address, Some(server.fingerprint), None);
        matches!(timeout(PATIENCE, connected).await, Ok(Ok(_)))
    }

    /// Asks the servers that have a note and are on, or only one of them, for someone's desktops.
    pub async fn ask(&self, mut notes: Notes, only: Option<&str>) -> Answers {
        let all = notes.len();
        notes.retain(|(name, _)| match self.power.phase(name) {
            Phase::On | Phase::Missing => true,
            Phase::TurningOn => only == Some(name),
            Phase::Off => false,
        });
        let can_turn = super::power::settings().is_some();
        let mut answers = Answers {
            open: Vec::new(),
            missing: Vec::new(),
            refused: None,
            has_off: notes.len() < all,
        };
        for (name, answer) in self.ask_each(notes, only, PATIENCE).await {
            let open = answer.and_then(|answer| match answer {
                Ok(answer) => Open::new(answer).map(Ok),
                Err(refused) => Ok(Err(refused)),
            });
            if open.is_ok() || can_turn {
                self.power.has_answered(&name, open.is_ok());
            }
            match open {
                Ok(Ok(open)) => answers.open.push(open),
                Ok(Err(reason)) => {
                    log!("{name} doesn't let someone in: {reason}");
                    answers.refused.get_or_insert(reason);
                }
                Err(reason) => {
                    log!("Can't ask {name}: {reason}");
                    // It may never have been there.
                    if self.power.phase(&name) != Phase::Off {
                        answers.missing.push(name);
                    }
                    // Perhaps it can be turned on.
                    answers.has_off |= can_turn;
                }
            }
        }
        answers
    }

    /// Gives an administrator's order to servers. Returns what each says, or the reason why it
    /// doesn't.
    pub async fn order(
        &self,
        notes: Notes,
        is_quick: bool,
    ) -> Vec<(String, Result<Value, String>)> {
        let read = |answer: Answer| match answer.message.to_client() {
            Ok(Some(ToClient::Report(text))) => {
                serde_json::from_str(text).map_err(|reason| reason.to_string())
            }
            _ => Err("it has another version of Fae".into()),
        };
        let answers = self
            .ask_each(notes, None, if is_quick { PATIENCE } else { OBEYING })
            .await;
        let answers = answers.into_iter();
        answers
            .map(|(name, answer)| {
                let report = answer.flatten().and_then(read);
                (name, report)
            })
            .collect()
    }

    /// Fails for those that don't answer. The others can still refuse it.
    async fn ask_each(
        &self,
        notes: Notes,
        only: Option<&str>,
        patience: Duration,
    ) -> Vec<(String, Result<Result<Answer, String>, String>)> {
        let servers = Servers::load().ok().flatten();
        let servers = servers.map_or(Vec::new(), |servers| servers.servers);
        let asked = notes.iter().filter_map(|(name, note)| {
            let server = servers.iter().find(|server| server.name == *name)?;
            only.is_none_or(|only| only == name).then_some(async move {
                let answer = timeout(patience, self.ask_one(server, note)).await;
                let answer = answer.unwrap_or_else(|_| Err("it takes too long to answer".into()));
                (name.clone(), answer)
            })
        });
        join_all(asked).await
    }

    async fn ask_one(
        &self,
        server: &Server,
        note: &[u8],
    ) -> Result<Result<Answer, String>, String> {
        let way = self.way_to(server);
        let _turn = way.turns.acquire().await;
        let asked = Instant::now();
        let mut connected =
            connect_from(&way.exit, &server.address, Some(server.fingerprint), None).await?;
        let sign_in = ToServer::SignIn(SignIn {
            note,
            ..SignIn::default()
        });
        let lost = |reason: std::io::Error| reason.to_string();
        send(&mut connected.to, &sign_in.to_bytes())
            .await
            .map_err(lost)?;
        loop {
            let message = receive(&mut connected.from).await.map_err(lost)?;
            let message = message.ok_or("it has closed the connection")?;
            match message.to_client().map_err(|reason| reason.to_string())? {
                Some(ToClient::SignedIn { .. } | ToClient::Report(_)) => {
                    return Ok(Ok(Answer {
                        server: server.name.clone(),
                        asked,
                        message,
                        connected,
                    }));
                }
                Some(ToClient::Refused(reason)) => return Ok(Err(reason.to_owned())),
                _ => {}
            }
        }
    }

    /// Opens the desktop that someone has chosen, or starts one where there is most room. They have
    /// `own` desktops already. `waits` gets what they should read if it takes long.
    pub async fn open(
        &self,
        open: Vec<Open>,
        choice: &ToServer<'_>,
        own: usize,
        busy_too: bool,
        waits: &UnboundedSender<String>,
    ) -> Result<Opened, Failed> {
        match *choice {
            ToServer::OpenDesktop(Spot { server, display }) => {
                let mut open = open.into_iter();
                let there = open.find(|one| one.server == server);
                let there = there.ok_or_else(|| format!("{server} can't be reached right now."))?;
                let choice = ToServer::OpenDesktop(display.into());
                let opened = there.choose(&choice, waits).await;
                Ok(opened?)
            }
            ToServer::StartDesktop {
                width,
                height,
                name,
                pool,
                ..
            } => {
                let mut problem = None;
                let (free, busy): (Vec<_>, _) = self
                    .with_room_first(open, pool)
                    .into_iter()
                    .partition(|one| busy_too || one.load.used < FULL);
                for one in free {
                    let elsewhere = own.saturating_sub(one.desktops.len());
                    lock(&self.started).push((Instant::now(), one.server.clone()));
                    let start = ToServer::StartDesktop {
                        width,
                        height,
                        name,
                        elsewhere: elsewhere.try_into().unwrap_or(u16::MAX),
                        pool,
                    };
                    match one.choose(&start, waits).await {
                        Ok(opened) => return Ok(opened),
                        // It may be full, or broken. Another one can still do it.
                        Err(reason) => problem.get_or_insert(reason),
                    };
                }
                Err(problem.map_or(Failed::NoRoom(busy), Failed::Refused))
            }
            _ => Err("The client didn't choose a desktop".to_owned().into()),
        }
    }

    fn with_room_first(&self, mut open: Vec<Open>, pool: &str) -> Vec<Open> {
        let most = super::power::settings().map_or(usize::MAX, |power| power.most);
        let mut started = lock(&self.started);
        // Nobody chooses longer than this.
        started.retain(|(when, _)| when.elapsed() < super::front::SIGNING_IN);
        let since = |one: &Open| {
            let started = started.iter();
            let since = started.filter(|(when, server)| *when > one.asked && *server == one.server);
            since.count()
        };
        open.retain(|one| {
            !one.load.is_resting
                && self.power.phase(&one.server) == Phase::On
                && usize::from(one.load.desktops) + since(one) < most
                && (pool.is_empty() || one.pools.iter().any(|name| name == pool))
        });
        open.sort_by_cached_key(|one| (share(one.load, since(one)) * 1000.0) as u64);
        open
    }
}

/// How full a server is, with this many desktops that it doesn't know of yet.
fn share(load: Load, new: usize) -> f32 {
    let desktops = f32::from(load.desktops) + new as f32;
    load.used + desktops / (f32::from(load.processors).max(1.0) * DESKTOPS_PER_PROCESSOR)
}

impl Open {
    /// `waits` gets what the person should read if it takes long.
    async fn choose(
        mut self,
        choice: &ToServer<'_>,
        waits: &UnboundedSender<String>,
    ) -> Result<Opened, String> {
        let lost = |reason: String| {
            log!("Lost the connection to {}: {reason}", self.server);
            format!(
                "The connection to {} was lost. Please try again.",
                self.server
            )
        };
        let sent = send(&mut self.to, &choice.to_bytes()).await;
        sent.map_err(|reason| lost(reason.to_string()))?;
        loop {
            let message = receive(&mut self.from).await;
            let message = message.map_err(|reason| lost(reason.to_string()))?;
            let message = message.ok_or_else(|| lost("it was closed".into()))?;
            match message.to_client() {
                Ok(Some(ToClient::OpenedDesktop(spot))) => {
                    return Ok(Opened {
                        display: spot.display,
                        server: self.server,
                        from: self.from,
                        to: self.to,
                    });
                }
                Ok(Some(ToClient::Refused(reason))) => return Err(reason.to_owned()),
                Ok(Some(ToClient::Waiting(why))) => drop(waits.send(why.to_owned())),
                Ok(_) => {}
                Err(reason) => return Err(lost(reason.to_string())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_desktops_go_where_there_is_room() {
        let load = |used, desktops, processors| Load {
            used,
            desktops,
            processors,
            is_resting: false,
        };
        // An empty one before a busy one, a large one before a small one.
        assert!(share(load(0.1, 0, 8), 0) < share(load(0.6, 0, 8), 0));
        assert!(share(load(0.1, 8, 64), 0) < share(load(0.1, 8, 8), 0));
        // Those that start at the same time spread out.
        assert!(share(load(0.0, 0, 8), 1) > share(load(0.0, 0, 8), 0));
        assert!(share(load(0.0, 0, 0), 0) >= 0.0);
    }

    #[test]
    fn servers_need_an_address_and_a_fingerprint() {
        let read = |text: &str| {
            let servers: Servers = toml::from_str(text).map_err(|reason| reason.to_string())?;
            servers.check().map(|()| servers.servers)
        };
        let one = format!(
            "[[servers]]\nname = \"render-1\"\naddress = \"fae://10.0.0.5:443\"\n\
             fingerprint = \"{}\"\n",
            "0a".repeat(32)
        );
        let servers = read(&one).unwrap();
        assert_eq!(servers[0].fingerprint, [10; 32]);
        assert_eq!(text_of(&servers[0].fingerprint), "0a".repeat(32));
        assert_eq!(servers[0].address.port, 443);
        assert!(read(&one.repeat(2)).is_err());
        assert!(read(&one.replace("0a", "xy")).is_err());
        assert!(read(&one.replace("0a", "0")).is_err());
        assert!(read(&one.replace("render-1", "")).is_err());
        assert!(read(&one.replace("0a0a", "\u{e9}a0a")).is_err());
        assert!(read("servers = []").unwrap().is_empty());
    }
}
