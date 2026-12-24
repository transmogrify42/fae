//! Many people who sign in to a service and use a desktop each, for tests. They stay until this is
//! stopped, and come back when they lose their connection. Prints a line whenever something changes.
//!
//! crowd PLACE FIRST COUNT PASSWORD KIND: signs in person-FIRST and those after them, who start
//! desktops of this kind

use fae_network::{Connected, connect};
use fae_protocol::link::Place;
use fae_protocol::{OwnDesktop, SignIn, Spot, ToClient, ToServer, VERSION, receive, send};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::time::{interval, sleep, timeout};

/// Small, so that many fit on one computer.
const SIZE: (u16, u16) = (640, 360);

/// How long after each other they come, as in an office in the morning.
const APART: Duration = Duration::from_millis(500);

/// How long someone takes to type a password, or to find their phone.
const TYPING: Duration = Duration::from_secs(15);

const PAUSE: Duration = Duration::from_secs(1);

/// Nothing at all from the other side for this long means that it is gone.
const SILENCE: Duration = Duration::from_secs(12);

struct Person {
    name: String,
    token: Vec<u8>,
    /// What kind of desktop they want.
    pool: String,
    /// The desktop that they have, once they have one.
    spot: Option<(String, u32)>,
}

/// Where everyone is now.
static HERE: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn tell(person: &str, server: Option<&str>, what: &str) {
    let mut here = HERE.lock().expect("nothing panics");
    match server {
        Some(server) => here.insert(person.into(), server.into()),
        None => here.remove(person),
    };
    println!("{} {person} {what}", here.len());
}

#[tokio::main]
async fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [place, first, count, password, pool] = &words[..] else {
        panic!("crowd PLACE FIRST COUNT PASSWORD KIND");
    };
    let place: Place = place.parse().expect("the first one is a place");
    let first: usize = first.parse().expect("the second one is a number");
    let count: usize = count.parse().expect("the third one is a number");
    let mut all = tokio::task::JoinSet::new();
    for number in first..first + count {
        let (place, password, pool) = (place.clone(), password.clone(), pool.clone());
        all.spawn(async move {
            sleep(APART * u32::try_from(number - first).unwrap()).await;
            let person = Person {
                name: format!("person-{number}"),
                token: Vec::new(),
                pool,
                spot: None,
            };
            stay(person, &place, &password).await;
        });
    }
    all.join_all().await;
}

async fn stay(mut person: Person, place: &Place, password: &str) {
    let mut since = Instant::now();
    loop {
        let result = visit(&mut person, place, password, since).await;
        let reason = result
            .err()
            .unwrap_or_else(|| "the connection ended".into());
        let was_here = HERE.lock().unwrap().contains_key(&person.name);
        if was_here {
            since = Instant::now();
        }
        tell(&person.name, None, &format!("is away: {reason}"));
        sleep(PAUSE).await;
    }
}

/// Uses one connection until it ends.
async fn visit(
    person: &mut Person,
    place: &Place,
    password: &str,
    since: Instant,
) -> Result<(), String> {
    let Connected {
        mut from,
        mut to,
        // The connection needs it.
        endpoint: _endpoint,
        ..
    } = connect(place, None, None).await?;
    let mut say = async |message: ToServer<'_>| {
        let sent = send(&mut to, &message.to_bytes()).await;
        sent.map_err(|reason| reason.to_string())
    };
    say(ToServer::SignIn(SignIn {
        account: &person.name,
        token: &person.token,
        ..SignIn::default()
    }))
    .await?;
    let mut looks = interval(SILENCE / 4);
    let mut is_shown = false;
    loop {
        let message = {
            let mut next = std::pin::pin!(timeout(SILENCE, receive(&mut from)));
            loop {
                tokio::select! {
                    message = &mut next => break message,
                    _ = looks.tick() => say(ToServer::AreYouThere).await?,
                }
            }
        };
        let message = message.map_err(|_| "silence")?;
        let message = message.map_err(|reason| reason.to_string())?;
        let message = message.ok_or("the other side closed the connection")?;
        match message.to_client().map_err(|reason| reason.to_string())? {
            Some(ToClient::Question { .. }) => {
                sleep(TYPING).await;
                say(ToServer::Answer(password)).await?;
            }
            Some(ToClient::SignedIn {
                token, desktops, ..
            }) => {
                person.token = token.to_vec();
                let has = |spot: &(String, u32)| {
                    let is_it = |one: &OwnDesktop| *one.server == spot.0 && one.display == spot.1;
                    desktops.iter().any(is_it)
                };
                if person.spot.is_none() {
                    let own = desktops.first();
                    person.spot = own.map(|one| (one.server.to_string(), one.display));
                }
                match &person.spot {
                    Some(spot) if has(spot) => {
                        let (server, display) = (&*spot.0, spot.1);
                        say(ToServer::OpenDesktop(Spot { server, display })).await?;
                    }
                    spot => {
                        // People don't wait for a server that is away.
                        if let Some((server, display)) = spot {
                            tell(&person.name, None, &format!("lost {server} {display}"));
                        }
                        say(ToServer::StartDesktop {
                            width: SIZE.0,
                            height: SIZE.1,
                            name: "",
                            elsewhere: 0,
                            pool: &person.pool,
                        })
                        .await?;
                    }
                }
            }
            Some(ToClient::OpenedDesktop(spot)) => {
                person.spot = Some((spot.server.to_owned(), spot.display));
                say(ToServer::Hello {
                    version: VERSION,
                    secret: &[],
                    password: &[],
                    plain_password: "",
                    wants_direct: false,
                    blocks_capture: false,
                })
                .await?;
            }
            Some(ToClient::Picture(picture)) => {
                say(ToServer::Arrived {
                    picture: picture.number,
                    waited: Duration::ZERO,
                })
                .await?;
                if let Some((server, display)) = &person.spot
                    && !std::mem::replace(&mut is_shown, true)
                {
                    let took = since.elapsed().as_secs_f32();
                    let what = format!("sees {server} {display} after {took:.1} s");
                    tell(&person.name, Some(server), &what);
                }
            }
            Some(ToClient::Refused(reason) | ToClient::Ended(reason)) => {
                if reason.contains("expired") {
                    person.token.clear();
                }
                return Err(reason.to_owned());
            }
            _ => {}
        }
    }
}
