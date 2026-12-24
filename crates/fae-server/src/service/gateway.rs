//! One place to sign in to the desktops on many servers. The gateway signs people in, asks every
//! server for their desktops, and passes the connection on to the one that they choose. It keeps no
//! list of desktops, so there is none that could be wrong.

use super::accounts;
use fae_network::{Endpoint, From, To, connect};
use fae_protocol::link::{Fingerprint, Place};
use fae_protocol::{Load, OwnDesktop, SignIn, Spot, ToClient, ToServer, receive, send};
use futures_util::future::join_all;
use serde::{Deserialize, Deserializer};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio::time::timeout;

const FILE: &str = "/etc/fae/servers.toml";

/// How long a server has to say which desktops someone has. People wait for the slowest.
const PATIENCE: Duration = Duration::from_secs(4);

/// A server only lets a few strangers from one address in at a time, and doesn't know yet that this
/// is a gateway.
const AT_ONCE: usize = 6;

/// A desktop that nobody uses yet still needs something. This many keep a processor busy.
const DESKTOPS_PER_PROCESSOR: f32 = 8.0;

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
    asked: Instant,
    from: From,
    to: To,
    /// The connection may need it.
    endpoint: Option<Endpoint>,
}

/// The connection to a desktop.
pub struct Opened {
    pub server: String,
    pub display: u32,
    pub from: From,
    pub to: To,
    pub endpoint: Option<Endpoint>,
}

/// What the servers say.
pub struct Answers {
    pub open: Vec<Open>,
    /// The names of those that don't answer.
    pub missing: Vec<String>,
    /// Why the first one didn't let the person in that didn't.
    refused: Option<String>,
}

impl Answers {
    /// Why the person can't go on, if so.
    pub fn problem(&self) -> Option<String> {
        if !self.open.is_empty() {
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

/// What the gateway remembers about servers while it runs.
#[derive(Clone, Default)]
pub struct Gateway {
    turns: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    /// When it has started desktops, and where. A server that was asked before that doesn't count
    /// them yet.
    started: Arc<Mutex<Vec<(Instant, String)>>>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().expect("nothing panics")
}

impl Gateway {
    /// Asks the servers that have a note, or only one of them.
    pub async fn ask(&self, notes: Vec<(String, Vec<u8>)>, only: Option<&str>) -> Answers {
        let servers = Servers::load().ok().flatten();
        let servers = servers.map_or(Vec::new(), |servers| servers.servers);
        let asked = notes.iter().filter_map(|(name, note)| {
            let server = servers.iter().find(|server| server.name == *name)?;
            only.is_none_or(|only| only == name)
                .then_some(async move { (name.clone(), self.ask_one(server, note).await) })
        });
        let mut answers = Answers {
            open: Vec::new(),
            missing: Vec::new(),
            refused: None,
        };
        for (name, answer) in join_all(asked).await {
            match answer {
                Ok(Ok(open)) => answers.open.push(open),
                Ok(Err(reason)) => {
                    log!("{name} doesn't let someone in: {reason}");
                    answers.refused.get_or_insert(reason);
                }
                Err(reason) => {
                    log!("Can't ask {name}: {reason}");
                    answers.missing.push(name);
                }
            }
        }
        answers
    }

    /// Fails if the server doesn't answer. Otherwise it can still refuse this person.
    async fn ask_one(&self, server: &Server, note: &[u8]) -> Result<Result<Open, String>, String> {
        let turns = {
            let mut turns = lock(&self.turns);
            let turns = turns.entry(server.name.clone());
            turns
                .or_insert_with(|| Arc::new(Semaphore::new(AT_ONCE)))
                .clone()
        };
        let ask = async {
            let _turn = turns.acquire().await;
            let asked = Instant::now();
            let mut connected = connect(&server.address, Some(server.fingerprint), None).await?;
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
                    Some(ToClient::SignedIn { desktops, load, .. }) => {
                        let named = |desktop: OwnDesktop| OwnDesktop {
                            server: server.name.clone().into(),
                            ..desktop.into_owned()
                        };
                        let desktops = desktops.into_iter().map(named).collect();
                        return Ok(Ok(Open {
                            server: server.name.clone(),
                            desktops,
                            load,
                            asked,
                            from: connected.from,
                            to: connected.to,
                            endpoint: connected.endpoint,
                        }));
                    }
                    Some(ToClient::Refused(reason)) => return Ok(Err(reason.to_owned())),
                    _ => {}
                }
            }
        };
        timeout(PATIENCE, ask)
            .await
            .unwrap_or_else(|_| Err("it takes too long to answer".into()))
    }

    /// Opens the desktop that someone has chosen, or starts one where there is most room.
    pub async fn open(&self, open: Vec<Open>, choice: &ToServer<'_>) -> Result<Opened, String> {
        match *choice {
            ToServer::OpenDesktop(Spot { server, display }) => {
                let mut open = open.into_iter();
                let there = open.find(|one| one.server == server);
                let there = there.ok_or_else(|| format!("{server} can't be reached right now."))?;
                there.choose(&ToServer::OpenDesktop(display.into())).await
            }
            ToServer::StartDesktop {
                width,
                height,
                name,
                ..
            } => {
                let own: usize = open.iter().map(|one| one.desktops.len()).sum();
                let mut problem = None;
                for one in self.with_room_first(open) {
                    let elsewhere = own - one.desktops.len();
                    lock(&self.started).push((Instant::now(), one.server.clone()));
                    let start = ToServer::StartDesktop {
                        width,
                        height,
                        name,
                        elsewhere: elsewhere.try_into().unwrap_or(u16::MAX),
                    };
                    match one.choose(&start).await {
                        Ok(opened) => return Ok(opened),
                        // It may be full, or broken. Another one can still do it.
                        Err(reason) => problem.get_or_insert(reason),
                    };
                }
                Err(problem.unwrap_or_else(|| "There is no server for a new desktop.".into()))
            }
            _ => Err("The client didn't choose a desktop".into()),
        }
    }

    fn with_room_first(&self, mut open: Vec<Open>) -> Vec<Open> {
        let mut started = lock(&self.started);
        // Nobody chooses longer than this.
        started.retain(|(when, _)| when.elapsed() < super::front::SIGNING_IN);
        open.sort_by_cached_key(|one| {
            let since = started
                .iter()
                .filter(|(when, server)| *when > one.asked && *server == one.server);
            (share(one.load, since.count()) * 1000.0) as u64
        });
        open
    }
}

/// How full a server is, with this many desktops that it doesn't know of yet.
fn share(load: Load, new: usize) -> f32 {
    let desktops = f32::from(load.desktops) + new as f32;
    load.used + desktops / (f32::from(load.processors).max(1.0) * DESKTOPS_PER_PROCESSOR)
}

impl Open {
    async fn choose(mut self, choice: &ToServer<'_>) -> Result<Opened, String> {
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
                        endpoint: self.endpoint,
                    });
                }
                Ok(Some(ToClient::Refused(reason))) => return Err(reason.to_owned()),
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
