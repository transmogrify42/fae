//! Turns servers on when people need them, and off when nobody does. The administrator's own command
//! does it, so this works with any cloud and any machine.

use super::api::{self, Report};
use super::gateway::{Gateway, Servers};
use super::login::Asker;
use super::now;
use super::orders::Order;
use super::pools::{self, Pool};
use crate::desktop::remote::Stranger;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A server that uses more than this has no room for another desktop.
pub const FULL: f32 = 0.8;

/// How long a server may take to turn on, before it counts as missing.
pub const TURNING_ON: Duration = Duration::from_secs(10 * 60);

/// How long one may take to turn off. If it is there after that, someone else has turned it on.
const TURNING_OFF: u64 = 10 * 60;

/// What `servers.toml` says about it.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Settings {
    /// Gets "on" or "off" and the server's name as its last arguments.
    pub command: Vec<String>,
    /// How many minutes a server has no desktops before it goes off.
    pub idle_minutes: u64,
    /// How many servers of each pool stay on with room for another desktop.
    pub ready: usize,
    /// A server with this many desktops is full.
    #[serde(rename = "desktops")]
    pub most: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            command: Vec::new(),
            idle_minutes: 30,
            ready: 1,
            most: usize::MAX,
        }
    }
}

/// None if servers are always on.
pub fn settings() -> Option<Settings> {
    Servers::load().ok().flatten()?.power
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// It should be there.
    On,
    TurningOn,
    Off,
    /// It should be there, but doesn't answer. Turning it on may help.
    Missing,
}

/// Which servers are off or going on.
#[derive(Clone)]
pub struct Power {
    /// Remembers which are off when the gateway starts again.
    file: PathBuf,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    kept: Kept,
    turning_on: BTreeMap<String, Instant>,
    /// Since when servers don't answer that should.
    missing: BTreeMap<String, Instant>,
    /// How many people wait for each server.
    waiting: BTreeMap<String, usize>,
    /// Since when servers have no desktops.
    idle: BTreeMap<String, Instant>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    /// Since when, in seconds.
    off: BTreeMap<String, u64>,
    /// Those that have answered before.
    known: BTreeSet<String>,
}

impl Power {
    pub fn kept_in(file: PathBuf) -> Self {
        let kept = fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok());
        let state = State {
            kept: kept.unwrap_or_default(),
            ..State::default()
        };
        Self {
            file,
            state: Arc::new(Mutex::new(state)),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("nothing panics")
    }

    pub fn phase(&self, server: &str) -> Phase {
        let state = self.state();
        let turning_on = state.turning_on.get(server);
        if state.kept.off.contains_key(server) {
            Phase::Off
        } else if turning_on.is_some_and(|since| since.elapsed() < TURNING_ON) {
            Phase::TurningOn
        } else if state.missing.contains_key(server) {
            Phase::Missing
        } else {
            Phase::On
        }
    }

    /// Notes that a server goes on or off.
    pub fn turns(&self, server: &str, on: bool) {
        self.change(|state| {
            state.idle.remove(server);
            state.missing.remove(server);
            if on {
                state.kept.off.remove(server);
                state.turning_on.insert(server.into(), Instant::now());
            } else {
                state.turning_on.remove(server);
                state.kept.off.insert(server.into(), now());
            }
        });
    }

    /// Notes that it is there.
    pub fn is_there(&self, server: &str) {
        self.change(|state| {
            state.kept.off.remove(server);
            state.turning_on.remove(server);
            state.missing.remove(server);
        });
    }

    /// Notes whether it has answered. One that has been away for long counts as off, such as a machine
    /// that a cloud has taken back, and so does one that has never been there.
    pub fn has_answered(&self, server: &str, answered: bool) {
        if answered {
            self.change(|state| {
                state.missing.remove(server);
                state.kept.known.insert(server.into());
            });
        } else if matches!(self.phase(server), Phase::On | Phase::Missing) {
            self.change(|state| {
                let since = state.missing.entry(server.into());
                let is_gone = since.or_insert_with(Instant::now).elapsed() > TURNING_ON;
                if is_gone || !state.kept.known.contains(server) {
                    state.missing.remove(server);
                    // So that it counts as soon as it answers.
                    state.kept.off.insert(server.into(), 0);
                }
            });
        }
    }

    /// The first of these that someone can wait for, because it is turning on and not too many wait for it.
    fn wait_for(&self, servers: &[&str], most: usize) -> Option<Awaited> {
        let is_right = |server: &&&str| self.phase(server) == Phase::TurningOn;
        let mut turning_on = servers.iter().filter(is_right);
        let server = turning_on.find(|server| self.waiting(server) < most)?;
        let mut state = self.state();
        *state.waiting.entry((*server).into()).or_default() += 1;
        Some(Awaited {
            server: (*server).into(),
            power: self.clone(),
        })
    }

    fn waiting(&self, server: &str) -> usize {
        self.state().waiting.get(server).copied().unwrap_or(0)
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state();
        let before = state.kept.clone();
        change(&mut state);
        if state.kept != before {
            let text = serde_json::to_vec(&state.kept).expect("it has only text and numbers");
            // The old one stays if the disk is full.
            let new = self.file.with_extension("new");
            let written = fs::write(&new, text).and_then(|()| fs::rename(new, &self.file));
            if let Err(reason) = written {
                log!("Can't write {}: {reason}", self.file.display());
            }
        }
    }

    /// For how long a server had no desktops. None if it has some, or isn't there.
    fn idle(&self, server: &str, has_none: bool) -> Option<Duration> {
        let mut state = self.state();
        if has_none {
            let since = state.idle.entry(server.into()).or_insert_with(Instant::now);
            Some(since.elapsed())
        } else {
            state.idle.remove(server);
            None
        }
    }
}

/// A server that someone waits for, until this is dropped.
pub struct Awaited {
    pub server: String,
    power: Power,
}

impl Drop for Awaited {
    fn drop(&mut self) {
        if let Some(count) = self.power.state().waiting.get_mut(&self.server) {
            *count -= 1;
        }
    }
}

/// Looks at what all servers say, and turns some on or off.
pub async fn care(gateway: &Gateway, service: &Stranger, report: &Report) {
    let power = &gateway.power;
    let Some(settings) = settings() else {
        // They are always on now.
        let off: Vec<_> = power.state().kept.off.keys().cloned().collect();
        off.iter().for_each(|server| power.is_there(server));
        return;
    };
    let pools = match pools::load() {
        Ok(pools) => pools.unwrap_or_else(|| vec![Pool::default()]),
        Err(reason) => {
            log!("{reason}");
            return;
        }
    };
    let mut servers = Vec::new();
    for (name, about) in &report.servers {
        power.has_answered(name, about.is_ok());
        if about.is_ok() {
            let off = power.state().kept.off.get(name).copied();
            if off.is_none_or(|since| since + TURNING_OFF < now()) {
                power.is_there(name);
            }
        }
        let has_none = about.as_ref().is_ok_and(|about| desktops_in(about) == 0);
        let idle = power.idle(name, has_none && !gateway.starts_on(name));
        servers.push(Seen {
            name,
            phase: power.phase(name),
            has_room: about.as_ref().is_ok_and(|about| {
                let parts = ["processor", "memory", "graphics", "encoder"];
                let mut parts = parts.iter().filter_map(|part| about["load"][part].as_f64());
                about["isResting"] != true
                    && parts.all(|used| used < FULL.into())
                    && desktops_in(about) < settings.most
            }),
            is_idle: idle.is_some_and(|idle| idle.as_secs() >= settings.idle_minutes * 60),
        });
    }
    for (server, on) in decide(&servers, &pools, settings.ready) {
        log!("Turning {server} {}", if on { "on" } else { "off" });
        if let Err(reason) = turn(gateway, service, &server, on).await {
            log!(
                "Can't turn {server} {}: {reason}",
                if on { "on" } else { "off" }
            );
        }
    }
}

fn desktops_in(about: &Value) -> usize {
    about["desktops"].as_array().map_or(0, Vec::len)
}

/// Fails if it doesn't work, or if someone wants a server that should go off.
async fn turn(gateway: &Gateway, service: &Stranger, server: &str, on: bool) -> Result<(), String> {
    let was_missing = gateway.power.phase(server) == Phase::Missing;
    let ask = |order| api::ask(gateway, service, Asker::Service, order, Some(server.into()));
    // Nothing starts there from now on.
    gateway.power.turns(server, on);
    let work = async {
        if !on {
            let report = ask(Order::Status).await?;
            let is_empty = |about: &Value| desktops_in(about) == 0;
            let mut abouts = report.servers.iter().map(|(_, about)| about.as_ref());
            if gateway.starts_on(server) || !abouts.all(|about| about.is_ok_and(is_empty)) {
                return Err("someone uses it".into());
            }
        }
        ask(Order::Turn { on }).await.map(drop)
    };
    let done = work.await;
    if done.is_err() {
        if on && !was_missing {
            gateway.power.turns(server, false);
        } else {
            gateway.power.is_there(server);
        }
    }
    done
}

/// Finds a server that someone can wait for, because none has room for them now, and turns it on
/// if nobody has. `pool` is empty if there are no kinds. Those in `late` have taken too long.
pub async fn turn_one_on(
    gateway: &Gateway,
    service: &Stranger,
    pool: &str,
    late: &[String],
) -> Result<Option<Awaited>, String> {
    let Some(Servers {
        servers,
        power: Some(settings),
    }) = Servers::load()?
    else {
        return Ok(None);
    };
    let pools = pools::load()?.unwrap_or_default();
    let pool = pools.into_iter().find(|one| one.name == pool);
    let pool = pool.unwrap_or_default();
    let names = servers.iter().map(|server| &*server.name);
    let of_pool = names.filter(|name| pool.has(name));
    let names: Vec<_> = of_pool
        .filter(|name| !late.iter().any(|one| one == name))
        .collect();
    if let Some(awaited) = gateway.power.wait_for(&names, settings.most) {
        return Ok(Some(awaited));
    }
    let find = |phase| names.iter().find(|name| gateway.power.phase(name) == phase);
    if let Some(name) = find(Phase::Off).or_else(|| find(Phase::Missing)) {
        turn(gateway, service, name, true).await?;
    }
    // Without another one, more people wait than there is room for. Someone may leave.
    Ok(gateway.power.wait_for(&names, usize::MAX))
}

struct Seen<'a> {
    name: &'a str,
    phase: Phase,
    has_room: bool,
    is_idle: bool,
}

/// Which servers to turn on (true) or off.
fn decide(servers: &[Seen], pools: &[Pool], ready: usize) -> BTreeMap<String, bool> {
    let mut turned: BTreeMap<String, bool> = BTreeMap::new();
    let count = |pool: &Pool, turned: &BTreeMap<String, bool>| {
        let will_have_room = |server: &&Seen| match (turned.get(server.name), server.phase) {
            (Some(on), _) => *on,
            (None, Phase::On) => server.has_room,
            (None, phase) => phase == Phase::TurningOn,
        };
        let of_pool = servers.iter().filter(|server| pool.has(server.name));
        of_pool.filter(will_have_room).count()
    };
    for pool in pools {
        let of_pool = servers.iter().filter(|server| pool.has(server.name));
        for server in of_pool.filter(|server| matches!(server.phase, Phase::Off | Phase::Missing)) {
            if count(pool, &turned) >= ready {
                break;
            }
            turned.insert(server.name.into(), true);
        }
    }
    // The last ones first, so that people come together on the others.
    let idle = servers.iter().rev().filter(|server| server.is_idle);
    for server in idle.filter(|server| server.phase == Phase::On) {
        let mut later = turned.clone();
        later.insert(server.name.into(), false);
        // One without room, such as one that rests, doesn't count either way.
        let is_enough = |pool: &Pool| !server.has_room || count(pool, &later) >= ready;
        let mut its = pools.iter().filter(|pool| pool.has(server.name));
        if its.all(is_enough) {
            turned = later;
        }
    }
    turned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_go_on_and_off_as_pools_need_them() {
        let pool = |name: &str, servers: &[&str]| Pool {
            name: name.into(),
            servers: servers.iter().map(ToString::to_string).collect(),
            ..Pool::default()
        };
        let seen = |name, phase, has_room, is_idle| Seen {
            name,
            phase,
            has_room,
            is_idle,
        };
        let full = |name| seen(name, Phase::On, false, false);
        let idle = |name| seen(name, Phase::On, true, true);
        let off = |name| seen(name, Phase::Off, false, false);
        let decide = |servers: &[Seen], pools: &[Pool], ready| {
            let turned = super::decide(servers, pools, ready).into_iter();
            let text = turned.map(|(name, on)| format!("{name} {on}"));
            text.collect::<Vec<_>>().join(", ")
        };
        let all = [pool("", &[])];

        // The only one is full, and one of the others goes on, once.
        assert_eq!(decide(&[full("a"), off("b"), off("c")], &all, 1), "b true");
        let turning = seen("b", Phase::TurningOn, false, false);
        assert_eq!(decide(&[full("a"), turning, off("c")], &all, 1), "");

        // As many stay as the administrator wants.
        let servers = [idle("a"), idle("b"), idle("c")];
        assert_eq!(decide(&servers, &all, 1), "b false, c false");
        assert_eq!(decide(&servers, &all, 0), "a false, b false, c false");
        assert_eq!(decide(&servers, &all, 3), "");
        let resting = seen("c", Phase::On, false, true);
        assert_eq!(decide(&[idle("a"), resting], &all, 1), "c false");

        // Each pool keeps one, and one server can be in both.
        let pools = [pool("CAD", &["a", "b"]), pool("Office", &["b", "c"])];
        assert_eq!(decide(&servers, &pools, 1), "a false, c false");
        let servers = [off("a"), full("b"), idle("c")];
        assert_eq!(decide(&servers, &pools, 1), "a true");
    }

    #[test]
    fn only_as_many_wait_for_a_server_as_it_takes() {
        let power = Power::kept_in("/nowhere".into());
        let next = |most| power.wait_for(&["a", "b", "c"], most);
        assert!(next(2).is_none());
        power.turns("a", true);
        power.turns("c", true);
        let all: Vec<_> = (0..4).filter_map(|_| next(2)).collect();
        let names: Vec<_> = all.iter().map(|one| &*one.server).collect();
        assert_eq!(names, ["a", "a", "c", "c"]);
        assert!(next(2).is_none());
        assert_eq!(next(usize::MAX).unwrap().server, "a");
        drop(all);
        assert_eq!(next(2).unwrap().server, "a");
    }

    #[test]
    fn servers_stay_off_when_the_gateway_starts_again() {
        let file = std::env::temp_dir().join(format!("fae-power-{}", std::process::id()));
        let power = Power::kept_in(file.clone());
        power.turns("a", false);
        power.turns("b", true);
        let phases = |power: &Power| ["a", "b", "c"].map(|name| power.phase(name));
        assert_eq!(phases(&power), [Phase::Off, Phase::TurningOn, Phase::On]);
        let later = Power::kept_in(file.clone());
        assert_eq!(phases(&later), [Phase::Off, Phase::On, Phase::On]);
        later.has_answered("b", true);
        later.has_answered("b", false);
        later.has_answered("c", false);
        assert_eq!(phases(&later), [Phase::Off, Phase::Missing, Phase::Off]);
        later.is_there("a");
        assert_eq!(Power::kept_in(file.clone()).phase("a"), Phase::On);
        fs::remove_file(file).unwrap();
    }
}
