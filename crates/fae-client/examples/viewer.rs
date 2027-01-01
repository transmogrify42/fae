//! Connects to a desktop without a window, for tests. Reads commands from standard input:
//! `wait MS`, `settle MS`, `move X Y`, `click`, `right-click`, `resize WIDTH HEIGHT`, `size`, `key CODE`, `hold CODE`, `delay CODE TIMES`, `save FILE`,
//! `scroll X Y`, `swipe X Y ACROSS DOWN`, `text TEXT`, `call`, `control PERSON`, `watch PERSON`, `own PERSON`, `remove PERSON`,
//! `no-av1`, `screen RATE`, `record on`, `record off`, `remember MINUTES`, `ask`, `draw X Y X Y...`, `clear`, `offer TEXT`, `offer-bytes COUNT`, `offer-image FILE`, `silent-offer`. Prints what it measured.
//!
//! viewer SOCKET-OR-ADDRESS < commands

use fae_client::identity::{Identity, Proof};
use fae_client::local::Local;
use fae_client::network::Network;
use fae_client::service;
use fae_client::session::{self, Event, Frame, Remote};
use fae_client::sound::Lane;
use fae_client::ssh::Ssh;
use fae_protocol::link::Link;
use fae_protocol::names::Address;
use fae_protocol::{
    Access, Clipboard, CopiedPart, Gathering, InCall, Kind, Light, Line, Monitor, Person, Point,
    ToClient, ToServer, Tool,
};
use fae_sound::Encoder;
use std::io::BufRead;
#[cfg(windows)]
use std::net::TcpStream as Socket;
#[cfg(unix)]
use std::os::unix::net::UnixStream as Socket;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

struct Seen {
    remote: Remote,
    /// What to answer when the desktop wants the clipboard, and how often that has changed.
    offered: (u64, Option<(Kind, Vec<u8>)>),
    coming: Vec<Gathering>,
    events: Receiver<(Instant, Event)>,
    frames: Vec<Instant>,
    last: Option<Frame>,
    cursors: usize,
}

impl Seen {
    fn offer(&mut self, kind: Kind, data: Vec<u8>) {
        let number = self.offered.0 + 1;
        self.offered = (number, Some((kind, data)));
        self.remote.send(ToServer::Copied(Clipboard::Offer {
            number,
            kinds: vec![kind],
        }));
    }

    fn hear_clipboard(&mut self, what: Clipboard) {
        match what {
            Clipboard::Offer { number, kinds } => {
                let kinds = kinds.into_iter();
                self.coming = kinds.map(|kind| Gathering::new(number, kind)).collect();
            }
            Clipboard::Want {
                number,
                kind,
                start,
            } => {
                if start == 0 {
                    println!("asked for the clipboard");
                }
                if let (offered, Some((_, data))) = &self.offered
                    && *offered == number
                {
                    let part = CopiedPart::of(data, number, kind, start);
                    self.remote.send(ToServer::Copied(Clipboard::Part(part)));
                }
            }
            Clipboard::Part(part) => {
                for coming in self.coming.iter_mut().filter(|one| one.is_about(&part)) {
                    if !coming.add(&part) {
                        println!("the clipboard has nothing");
                    } else if coming.is_whole() {
                        let start =
                            String::from_utf8_lossy(&coming.data[..coming.data.len().min(20)]);
                        println!(
                            "copied {:?}, {} bytes: {start}",
                            coming.kind,
                            coming.data.len()
                        );
                    }
                }
            }
        }
        for coming in &mut self.coming {
            while let Some(want) = coming.want() {
                self.remote.send(ToServer::Copied(want));
            }
        }
    }

    fn wait(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while let Ok((at, event)) = self
            .events
            .recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            match event {
                Event::Files(_) | Event::Wakes => {}
                Event::Asks(text) => {
                    println!("asked: {text}");
                    let password = std::env::var("DESKTOP_PASSWORD").unwrap_or_default();
                    self.remote.send(ToServer::Answer(&password));
                }
                Event::Connected {
                    title,
                    width,
                    height,
                    ..
                } => println!("connected to {title}, {width}x{height}"),
                Event::Code(code) => println!("code: {}", code.link),
                Event::Frame(frame) => {
                    self.frames.push(at);
                    self.last = Some(frame);
                }
                Event::Cursor(cursor) => {
                    self.cursors += 1;
                    let sum = cursor.pixels.iter().fold(0u32, |sum, byte| {
                        sum.wrapping_mul(31).wrapping_add(u32::from(*byte))
                    });
                    println!("cursor {}x{} {sum:08x}", cursor.width, cursor.height);
                }
                Event::People(people) => {
                    let show = |p: &Person| {
                        let you = if p.is_you { " (you)" } else { "" };
                        let asks = if p.asks_for_control { " asks" } else { "" };
                        format!("{} {:?} {}{you}{asks}", p.number, p.access, p.name)
                    };
                    let people: Vec<_> = people.iter().map(show).collect();
                    println!("people: {}", people.join(", "));
                }
                Event::Clipboard(message) => {
                    if let Ok(Some(ToClient::Copied(what))) = message.to_client() {
                        self.hear_clipboard(what);
                    }
                }
                Event::Shown(shown) => println!("shown: {shown:?}"),
                Event::Blocked(reason) => println!("blocked: {reason}"),
                Event::Announcement(text) => println!("message: {text}"),
                Event::Problem(problem) => println!("problem: {problem:?}"),
                Event::Quality(quality, round_trip) => println!("{quality:?} {round_trip:?}"),
                Event::BlockCapture(is_on) => println!("blocks capture: {is_on}"),
                Event::Monitors(monitors) => println!("monitors: {monitors:?}"),
                Event::App(app) => println!(
                    "app: {:?}, icon of {} bytes, full screen {}, wants {:?}",
                    app.title,
                    app.icon.len(),
                    app.is_full_screen,
                    app.wants
                ),
                Event::OnlySsh => println!("only over SSH"),
                Event::Said(all) => {
                    for said in all {
                        println!("{}: {}", said.name, said.text);
                    }
                }
                Event::Sound(Lane::Desktop, number, packet) => {
                    println!("sound {number}: {} bytes", packet.len());
                }
                Event::Fit(_)
                | Event::MayChat(_)
                | Event::MayUseBoard(_)
                | Event::MayListen(_)
                | Event::WantMicrophone(_)
                | Event::WantCamera(..)
                | Event::Filmed(_)
                | Event::Shake(_)
                | Event::WantCards(_)
                | Event::CardCall(_)
                | Event::WantKeys(_)
                | Event::KeyCall(_)
                | Event::MayConnect(_)
                | Event::AtDevice(_)
                | Event::Recording(_)
                | Event::Recordings(_)
                | Event::Board(_)
                | Event::Sound(..)
                | Event::MayCall(_)
                | Event::Callers(_)
                | Event::Face(_)
                | Event::Seen(..)
                | Event::FaceArrived(_)
                | Event::WantFace
                | Event::Clippings(_)
                | Event::Writing(_) => {}
                Event::Lost => println!("lost"),
                Event::Ended(reason) => {
                    println!("ended: {reason}");
                    std::process::exit(0);
                }
            }
        }
    }
}

/// Joins the call, and says something quiet that never ends.
fn talk(remote: Remote) {
    remote.send(ToServer::Call(InCall {
        is_in: true,
        is_muted: false,
        has_camera: false,
    }));
    std::thread::spawn(move || {
        let mut encoder = Encoder::for_voices().unwrap();
        let start = Instant::now();
        let mut noise = 1_u32;
        for number in 0_u64..=u64::MAX {
            let sound = std::array::from_fn(|_| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                [(noise >> 16) as f32 / 65536.0 * 0.0004; 2]
            });
            let packet = &encoder.encode(&sound);
            remote.send(ToServer::Talk { number, packet });
            let next = start + Duration::from_millis(10 * (number + 1));
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    });
}

/// Signs in with what is in PASSWORD, and trusts every computer.
struct Answers;

impl service::Terminal for Answers {
    fn tell(&mut self, text: &str) {
        println!("told: {text}");
    }

    fn ask(&mut self, question: &str, is_secret: bool) -> Result<String, String> {
        println!("asked: {question}");
        Ok(if is_secret {
            std::env::var("PASSWORD").expect("the password in PASSWORD")
        } else if question.contains("name") {
            String::new()
        } else {
            "yes".into()
        })
    }
}

fn main() {
    let place = std::env::args()
        .nth(1)
        .expect("the desktop's socket or a link");
    let (send, events) = channel();
    let on_event = move |event| {
        let _ = send.send((Instant::now(), event));
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    // Such as `notes=cat`, for `fae channel notes`.
    let channels = std::env::var("CHANNEL").map(|one| vec![one.parse().unwrap()]);
    let channels = channels.unwrap_or_default().into();
    // On Windows, it is a place on this computer.
    let is_socket = place.starts_with('/') || cfg!(windows) && !place.contains("//");
    let session = if is_socket {
        let socket = Socket::connect(place).expect("the desktop is running");
        session::start(Local(Some(socket)), channels, on_event)
    } else if let Ok(link) = place.parse::<Link>() {
        session::start(Network::new(link), channels, on_event)
    } else if let Ok(Address::OverSsh { computer, desktop }) = place.parse() {
        session::start(
            Ssh::new(&computer, desktop.as_ref(), None),
            channels,
            on_event,
        )
    } else if let Ok(Address::Service {
        account,
        place,
        desktop,
    }) = place.parse().and_then(fae_client::find)
    {
        let mut answers = Answers;
        let identity = if let Ok(file) = std::env::var("CERTIFICATE") {
            Some(Identity::from_files(file.as_ref(), None))
        } else if let Ok(library) = std::env::var("SMART_CARD") {
            Some(Identity::from_card(Some(library.into()), &mut answers))
        } else {
            None
        };
        let device = std::env::var("DEVICE").ok().map(|file| {
            let device = Identity::from_files(file.as_ref(), None);
            Arc::new(device.expect("DEVICE is a certificate with its key"))
        });
        let proof = match identity.transpose() {
            Ok(Some(identity)) => Some(Proof::Certificate(Arc::new(identity))),
            Ok(None) => std::env::var("KERBEROS").ok().map(|_| Proof::Kerberos),
            Err(reason) => {
                println!("refused: {reason}");
                std::process::exit(1);
            }
        };
        let sign_in = service::sign_in(
            place,
            account.as_deref(),
            desktop.as_ref(),
            proof,
            device,
            &mut answers,
        );
        let service = runtime.block_on(sign_in).unwrap_or_else(|reason| {
            println!("refused: {reason}");
            std::process::exit(1);
        });
        session::start(service, channels, on_event)
    } else {
        panic!("{place} is no socket, link or address");
    }
    .unwrap();
    let remote = session.remote.clone();
    let mut seen = Seen {
        remote: remote.clone(),
        offered: (0, None),
        coming: Vec::new(),
        events,
        frames: Vec::new(),
        last: None,
        cursors: 0,
    };
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |i: usize| words[i].parse::<i32>().unwrap();
        match words[..] {
            ["wait", _] => {
                seen.frames.clear();
                let time = Duration::from_millis(number(1) as u64);
                seen.wait(time);
                let mut gaps: Vec<_> = seen.frames.windows(2).map(|w| w[1] - w[0]).collect();
                gaps.sort_unstable();
                let slow = gaps
                    .get(gaps.len() * 99 / 100)
                    .map_or(0, Duration::as_millis);
                let rate = seen.frames.len() as f64 / time.as_secs_f64();
                println!(
                    "{} frames, {rate:.1} per second, 99% at most {slow} ms apart",
                    seen.frames.len()
                );
            }
            // How long each change takes until the picture is still again.
            ["settle", _] => {
                seen.frames.clear();
                seen.wait(Duration::from_millis(number(1) as u64));
                let is_same = |a: &Instant, b: &Instant| *b - *a < Duration::from_millis(700);
                let changes = seen.frames.chunk_by(is_same);
                let took = changes.map(|change| (change[change.len() - 1] - change[0]).as_millis());
                println!("still after {:?} ms", took.collect::<Vec<_>>());
            }
            ["move", _, _] => remote.send(ToServer::Pointer {
                x: number(1),
                y: number(2),
            }),
            ["resize", _, _] => remote.send(ToServer::Resize {
                width: number(1) as u16,
                height: number(2) as u16,
                percent: 0,
            }),
            // As a screen with more pixels does it.
            ["resize", _, _, _] => remote.send(ToServer::Resize {
                width: number(1) as u16,
                height: number(2) as u16,
                percent: number(3) as u16,
            }),
            ["code"] => remote.send(ToServer::MakeCode("")),
            ["close-app"] => remote.send(ToServer::CloseApp),
            // Such as `arrange 0 0 1280 720 1280 0 1024 768`.
            ["arrange", ..] => {
                let numbers: Vec<u16> = words[1..].iter().filter_map(|n| n.parse().ok()).collect();
                let monitors = numbers.as_chunks().0.iter();
                let monitors = monitors.map(|&[x, y, width, height]| Monitor {
                    x,
                    y,
                    width,
                    height,
                });
                remote.send(ToServer::Arrange(monitors.collect()));
            }
            ["layout", layout] => remote.send(ToServer::Layout(layout)),
            ["limit", _] => remote.send(ToServer::Limit(number(1) as u32)),
            ["control", _] | ["watch", _] => remote.send(ToServer::SetAccess {
                person: number(1) as u64,
                access: if words[0] == "control" {
                    Access::Control
                } else {
                    Access::Watching
                },
            }),
            ["own", _] => remote.send(ToServer::SetAccess {
                person: number(1) as u64,
                access: Access::Owner,
            }),
            ["ask"] => remote.send(ToServer::AskForControl),
            [
                "draw" | "marker" | "arrow" | "rectangle" | "oval",
                ref numbers @ ..,
            ] => {
                let tool = match words[0] {
                    "marker" => Tool::Marker,
                    "arrow" => Tool::Arrow,
                    "rectangle" => Tool::Rectangle,
                    "oval" => Tool::Oval,
                    _ => Tool::Pen,
                };
                let numbers = numbers.iter().map(|n| n.parse().unwrap());
                let numbers: Vec<i32> = numbers.collect();
                remote.send(ToServer::Draw(Line {
                    person: 0,
                    starts: true,
                    tool,
                    number: 0,
                    text: String::new(),
                    size: 0,
                    points: numbers
                        .chunks(2)
                        .map(|p| Point { x: p[0], y: p[1] })
                        .collect(),
                }));
            }
            ["clear"] => remote.send(ToServer::ClearDrawings),
            ["undo"] => remote.send(ToServer::UndoDrawing),
            ["light", _, _, _] => remote.send(ToServer::Light(Light {
                person: 0,
                place: Point {
                    x: number(1),
                    y: number(2),
                },
                radius: number(3) as u16,
            })),
            ["remove", _] => remote.send(ToServer::Remove(number(1) as u64)),
            ["offer", text] => seen.offer(Kind::Text, text.as_bytes().to_vec()),
            ["offer-bytes", _] => seen.offer(Kind::Text, vec![b'x'; number(1) as usize]),
            ["offer-image", file] => seen.offer(Kind::Image, std::fs::read(file).expect("a file")),
            // It says so, but doesn't answer.
            ["silent-offer"] => remote.send(ToServer::Copied(Clipboard::Offer {
                number: u64::MAX,
                kinds: vec![Kind::Text],
            })),
            ["text", text] => remote.send(ToServer::Text(text)),
            ["call"] => talk(remote.clone()),
            ["quality"] => remote.send(ToServer::AskForQuality),
            ["listen"] => remote.send(ToServer::Listen(true)),
            ["no-av1"] => remote.send(ToServer::DecodesAv1(false)),
            ["screen", _] => remote.send(ToServer::ScreenRate(number(1) as u16)),
            ["less"] => remote.send(ToServer::LessData(true)),
            ["size"] => {
                let frame = seen.last.as_ref().expect("a frame");
                println!("{}x{}", frame.width, frame.height);
            }
            ["click"] | ["right-click"] => {
                let code = 0x110 + u16::from(words[0] == "right-click");
                for down in [true, false] {
                    remote.send(ToServer::Button { code, down });
                }
            }
            ["press"] | ["release"] => remote.send(ToServer::Button {
                code: 0x110,
                down: words[0] == "press",
            }),
            // Presses a key many times, and shows how long a new picture takes to come.
            ["delay", _, _] => {
                let mut times = Vec::new();
                for _ in 0..number(2) {
                    while seen.events.recv_timeout(Duration::from_millis(300)).is_ok() {}
                    let start = Instant::now();
                    for down in [true, false] {
                        let code = number(1) as u16;
                        remote.send(ToServer::Key { code, down });
                    }
                    while let Ok((at, event)) = seen.events.recv_timeout(Duration::from_secs(1)) {
                        if matches!(event, Event::Frame(_)) {
                            times.push(at.duration_since(start).as_micros() / 100);
                            break;
                        }
                    }
                }
                times.sort_unstable();
                let at = |i: usize| times.get(i).map_or(0.0, |t| *t as f64 / 10.0);
                let (middle, slowest) = (at(times.len() / 2), at(times.len().max(1) - 1));
                println!(
                    "key to decoded picture: {middle} ms, slowest {slowest} ms, {} times",
                    times.len()
                );
            }
            ["record", "on" | "off"] => remote.send(ToServer::Record(words[1] == "on")),
            ["remember", _] => remote.send(ToServer::Remember(number(1) as u32)),
            // Presses it and never lets go.
            ["hold", _] => remote.send(ToServer::Key {
                code: number(1) as u16,
                down: true,
            }),
            ["let-go", _] => remote.send(ToServer::Key {
                code: number(1) as u16,
                down: false,
            }),
            ["scroll", _, _] => remote.send(ToServer::Scroll {
                x: number(1),
                y: number(2),
            }),
            // One finger, for a fifth of a second.
            ["swipe", _, _, _, _] => {
                const STEPS: i32 = 12;
                for step in 0..=STEPS {
                    let at = |from: i32, way: i32| (from + way * step / STEPS) * 256;
                    remote.send(ToServer::Finger {
                        number: 0,
                        x: at(number(1), number(3)),
                        y: at(number(2), number(4)),
                        is_down: step < STEPS,
                    });
                    seen.wait(Duration::from_millis(16));
                }
            }
            ["key", _] => {
                seen.wait(Duration::from_millis(20));
                seen.frames.clear();
                let start = Instant::now();
                for down in [true, false] {
                    let code = number(1) as u16;
                    remote.send(ToServer::Key { code, down });
                }
                seen.wait(Duration::from_millis(140));
                if let Some(first) = seen.frames.first() {
                    let took = first.duration_since(start).as_secs_f64() * 1000.0;
                    println!("a frame came {took:.0} ms after the key");
                }
            }
            ["save", file] => save(seen.last.as_ref().expect("a frame"), file),
            _ => panic!("what is {line}?"),
        }
    }
    session.leave();
}

fn save(frame: &Frame, file: &str) {
    let mut pixels = Vec::new();
    let shared = if frame.has_full_color() { 0 } else { 1 };
    let mut joiner = frame.join().expect("nothing decodes on the GPU here");
    let (planes, strides) = joiner.rows(0..frame.height as usize);
    for y in 0..frame.height {
        for x in 0..frame.width {
            if let Some(original) = frame.original(x as usize, y as usize) {
                pixels.extend(original);
                continue;
            }
            let [luma, blue, red] =
                [(0, 0), (1, shared), (2, shared)].map(|(plane, shift): (usize, u32)| {
                    let at = (y >> shift) as usize * strides[plane] + (x >> shift) as usize;
                    f32::from(planes[plane][at])
                });
            let (l, b, r) = ((luma - 16.0) * 1.1644, blue - 128.0, red - 128.0);
            for color in [l + 1.7927 * r, l - 0.2132 * b - 0.5329 * r, l + 2.1124 * b] {
                pixels.push(color.round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    let file = std::fs::File::create(file).unwrap();
    let mut png = png::Encoder::new(file, frame.width, frame.height);
    png.set_color(png::ColorType::Rgb);
    png.write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
}
