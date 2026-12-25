//! Remembers how desktops were used and how busy the servers were. There is a file for each day,
//! with a line for every quarter of an hour. Nothing else needs them, so they can go at any time.

use super::api;
use super::gateway::Gateway;
use super::login::Asker;
use super::orders::Order;
use super::{accounts, now, power};
use crate::desktop::remote::Stranger;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SETTINGS: &str = "/etc/fae/history.toml";

const DAY: u64 = 24 * 60 * 60;

/// How often to look, and how much goes into one line, in seconds.
const OFTEN: u64 = 60;
const LINE: u64 = 15 * 60;

/// The most points in time that someone gets, so that they fit on a screen.
const MOST: u64 = 168;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    /// How long to keep it. Zero for not at all.
    days: u64,
}

/// An average that can go on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Mean {
    sum: f64,
    count: u32,
}

impl Mean {
    fn add(&mut self, value: &Value) {
        if let Some(value) = value.as_f64() {
            self.merge(Self {
                sum: value,
                count: 1,
            });
        }
    }

    fn merge(&mut self, other: Self) {
        self.sum += other.sum;
        self.count += other.count;
    }

    fn value(self) -> Option<f64> {
        let mean = self.sum / f64::from(self.count);
        (self.count > 0).then(|| (mean * 1000.0).round() / 1000.0)
    }
}

/// How busy a server was.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Server {
    processor: Mean,
    memory: Mean,
    graphics: Mean,
    encoder: Mean,
    desktops: Mean,
    people: Mean,
}

impl Server {
    fn merge(&mut self, other: &Self) {
        self.processor.merge(other.processor);
        self.memory.merge(other.memory);
        self.graphics.merge(other.graphics);
        self.encoder.merge(other.encoder);
        self.desktops.merge(other.desktops);
        self.people.merge(other.people);
    }
}

/// What someone did with their desktops, and how well it worked.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Person {
    /// For how many minutes they had a desktop, and for how many they were connected to one.
    open: u32,
    connected: u32,
    delay: Mean,
    kilobits: Mean,
    pictures: Mean,
    /// The processors that their programs kept busy, and the part of the GPU.
    processor: Mean,
    memory: Mean,
    graphics: Mean,
}

impl Person {
    fn merge(&mut self, other: &Self) {
        self.open += other.open;
        self.connected += other.connected;
        self.delay.merge(other.delay);
        self.kilobits.merge(other.kilobits);
        self.pictures.merge(other.pictures);
        self.processor.merge(other.processor);
        self.memory.merge(other.memory);
        self.graphics.merge(other.graphics);
    }
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Line {
    /// When it began, in seconds.
    time: u64,
    servers: BTreeMap<String, Server>,
    people: BTreeMap<String, Person>,
}

impl Line {
    /// Adds what all servers say at one moment.
    fn add(&mut self, servers: &[(String, Result<Value, String>)]) {
        let nothing = Vec::new();
        let mut open = HashSet::new();
        let mut connected = HashSet::new();
        let mut accounts = HashSet::new();
        for (name, about) in servers {
            let Ok(about) = about else { continue };
            let desktops = about["desktops"].as_array().unwrap_or(&nothing);
            let mut people = 0;
            for desktop in desktops {
                let owner = desktop["owner"].as_str().unwrap_or_default();
                let person = self.people.entry(owner.into()).or_default();
                open.insert(owner);
                // It is about all programs of the account, however many desktops it has.
                if accounts.insert((name, desktop["account"].as_str())) {
                    person.processor.add(&desktop["use"]["processors"]);
                    person.memory.add(&desktop["use"]["memory"]);
                    person.graphics.add(&desktop["use"]["graphics"]);
                }
                let viewers = desktop["people"].as_array().unwrap_or(&nothing);
                people += viewers.len();
                let own = viewers.iter().find(|viewer| viewer["role"] == "owner");
                if let Some(own) = own {
                    connected.insert(owner);
                    person.delay.add(&own["milliseconds"]);
                    person.kilobits.add(&own["kilobits"]);
                    person.pictures.add(&own["pictures"]);
                }
            }
            let server = self.servers.entry(name.clone()).or_default();
            let load = &about["load"];
            server.processor.add(&load["processor"]);
            server.memory.add(&load["memory"]);
            server.graphics.add(&load["graphics"]);
            server.encoder.add(&load["encoder"]);
            server.desktops.add(&desktops.len().into());
            server.people.add(&people.into());
        }
        for (owner, person) in &mut self.people {
            person.open += u32::from(open.contains(owner.as_str()));
            person.connected += u32::from(connected.contains(owner.as_str()));
        }
    }
}

/// How many days to keep. Changes count at once.
fn days_kept() -> u64 {
    let settings: Result<Option<Settings>, _> = accounts::load(Path::new(SETTINGS), |_| Ok(()));
    match settings {
        Ok(settings) => settings.map_or(90, |settings| settings.days),
        Err(reason) => {
            log!("{reason}");
            0
        }
    }
}

/// Looks after the servers for as long as the service runs, and writes down how they were.
pub async fn keep(gateway: Gateway, folder: PathBuf) {
    let service = Stranger {
        origin: IpAddr::from(Ipv4Addr::LOCALHOST).into(),
        certificates: Vec::new(),
    };
    let mut line = Line::default();
    loop {
        tokio::time::sleep(Duration::from_secs(OFTEN)).await;
        let report = api::ask(&gateway, &service, Asker::Service, Order::Status, None).await;
        if let Ok(report) = &report {
            power::care(&gateway, &service, report).await;
        }
        let days = days_kept();
        if days == 0 {
            line = Line::default();
            continue;
        }
        let begins = now() / LINE * LINE;
        if line.time != begins {
            let old = std::mem::take(&mut line);
            line.time = begins;
            if old.time > 0
                && let Err(reason) = write(&folder, &old, days)
            {
                log!("Can't write the history to {}: {reason}", folder.display());
            }
        }
        if let Ok(report) = &report {
            line.add(&report.servers);
        }
    }
}

fn file(folder: &Path, day: u64) -> PathBuf {
    folder.join(format!("{day}.jsonl"))
}

fn write(folder: &Path, line: &Line, days: u64) -> std::io::Result<()> {
    let mut maker = fs::DirBuilder::new();
    maker.recursive(true).mode(0o700).create(folder)?;
    let today = line.time / DAY;
    for file in fs::read_dir(folder)?.flatten() {
        let path = file.path();
        let day = path
            .file_stem()
            .and_then(|name| name.to_str()?.parse().ok());
        if day.is_some_and(|day: u64| day + days <= today) {
            fs::remove_file(path)?;
        }
    }
    let mut text = serde_json::to_vec(line)?;
    // A line that wasn't finished, on a full disk for example, only spoils itself.
    text.insert(0, b'\n');
    let mut options = fs::OpenOptions::new();
    let mut file = options
        .append(true)
        .create(true)
        .mode(0o600)
        .open(file(folder, today))?;
    file.write_all(&text)
}

/// The history of the last days. Several lines become one point if there are many.
pub fn read(folder: &Path, days: u64) -> Value {
    read_until(folder, days, now())
}

fn read_until(folder: &Path, days: u64, now: u64) -> Value {
    let step = (days * DAY / MOST).next_multiple_of(LINE);
    let first = now.saturating_sub(days * DAY) / step * step;
    let mut points: BTreeMap<u64, BTreeMap<String, Server>> = BTreeMap::new();
    let mut people: BTreeMap<String, Person> = BTreeMap::new();
    for day in first / DAY..=now / DAY {
        let text = fs::read(file(folder, day)).unwrap_or_default();
        let lines = text.split(|byte| *byte == b'\n');
        for line in lines.filter_map(|line| serde_json::from_slice::<Line>(line).ok()) {
            if line.time < first {
                continue;
            }
            let point = points.entry(line.time / step * step).or_default();
            for (name, server) in &line.servers {
                point.entry(name.clone()).or_default().merge(server);
            }
            for (name, person) in &line.people {
                people.entry(name.clone()).or_default().merge(person);
            }
        }
    }
    let points = points.into_iter().map(|(time, servers)| {
        let servers = servers.into_iter().map(|(name, server)| {
            let about = json!({
                "processor": server.processor.value(),
                "memory": server.memory.value(),
                "graphics": server.graphics.value(),
                "encoder": server.encoder.value(),
                "desktops": server.desktops.value(),
                "people": server.people.value(),
            });
            (name, about)
        });
        json!({ "time": time, "servers": servers.collect::<serde_json::Map<_, _>>() })
    });
    let people = people.into_iter().map(|(name, person)| {
        json!({
            "name": name,
            "minutesOpen": person.open,
            "minutesConnected": person.connected,
            "milliseconds": person.delay.value(),
            "kilobits": person.kilobits.value(),
            "pictures": person.pictures.value(),
            "processors": person.processor.value(),
            "memory": person.memory.value(),
            "graphics": person.graphics.value(),
        })
    });
    json!({
        "from": first,
        "to": now,
        "step": step,
        "points": points.collect::<Vec<_>>(),
        "people": people.collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_remembers_servers_and_people() {
        let desktop = |account, delay: u32| {
            json!({
                "owner": "zoe",
                "account": account,
                "use": {"processors": 2.0, "memory": 100},
                "people": [{"role": "owner", "milliseconds": delay, "kilobits": 5}, {}],
            })
        };
        let about = json!({
            "load": {"processor": 0.5, "memory": 0.25, "graphics": null},
            "desktops": [desktop("zoe", 10), desktop("zoe", 30)],
        });
        let servers = [("s1".into(), Ok(about)), ("s2".into(), Err("gone".into()))];
        let folder = std::env::temp_dir().join(format!("fae-history-{}", std::process::id()));
        let today = 20_000 * DAY;
        for quarter in 0..2 {
            let mut line = Line {
                time: today + quarter * LINE,
                ..Line::default()
            };
            line.add(&servers);
            write(&folder, &line, 90).unwrap();
        }
        fs::write(file(&folder, 19_000), "old").unwrap();
        let mut spoiled = fs::read(file(&folder, 20_000)).unwrap();
        spoiled.extend(b"\n{\"time\": 172");
        fs::write(file(&folder, 20_000), spoiled).unwrap();
        let next = Line {
            time: today + 2 * LINE,
            ..Line::default()
        };
        write(&folder, &next, 90).unwrap();
        assert!(!file(&folder, 19_000).exists());

        let history = read_until(&folder, 1, today + 3 * LINE);
        assert_eq!(history["points"].as_array().unwrap().len(), 3);
        let s1 = &history["points"][0]["servers"]["s1"];
        assert_eq!(
            (&s1["processor"], &s1["people"]),
            (&json!(0.5), &json!(4.0))
        );
        assert_eq!(s1["graphics"], Value::Null);
        assert_eq!(history["points"][0]["servers"].get("s2"), None);
        let zoe = &history["people"][0];
        assert_eq!(
            (&zoe["minutesOpen"], &zoe["minutesConnected"]),
            (&json!(2), &json!(2))
        );
        assert_eq!(
            (&zoe["milliseconds"], &zoe["processors"]),
            (&json!(20.0), &json!(2.0))
        );
        let all = read_until(&folder, 90, today + 3 * LINE);
        assert_eq!(all["points"].as_array().unwrap().len(), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
