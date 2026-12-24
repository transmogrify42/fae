//! Gamepads for the programs in the desktop, one for each that people hold. Programs load Fae's
//! library, which talks to a socket here instead of a device, so this needs neither root nor a
//! kernel module.

use super::sockets::Served;
use super::viewers::Viewers;
use fae_devices::{EVENT, Event, IS, SHAKES};
use fae_protocol::{Gamepad, Shake, ToClient};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast::{self, error::RecvError};

/// The most at once.
const MOST: u16 = 16;

/// The number of the first in its name. Computers don't have as many devices themselves.
const FIRST: u16 = 500;

/// How many changes a slow program can miss before it only gets what is pressed now.
const CHANGES: usize = 256;

/// From Linux's `input-event-codes.h`.
const KEY: u16 = 1;
const AXIS: u16 = 3;
const SHAKE: u16 = 0x15;
/// From `joystick.h`.
const OLD_KEY: u8 = 1;
const OLD_AXIS: u8 = 2;
const OLD_STATE: u8 = 0x80;
/// Codes from here on aren't numbers of what programs have prepared.
const SETTINGS: u16 = 0x60;

/// What Linux calls each button, in the protocol's order. The triggers and the cross are axes.
const KEYS: [Option<u16>; 17] = [
    Some(0x130),
    Some(0x131),
    Some(0x133),
    Some(0x134),
    Some(0x136),
    Some(0x137),
    None,
    None,
    Some(0x13a),
    Some(0x13b),
    Some(0x13d),
    Some(0x13e),
    None,
    None,
    None,
    None,
    Some(0x13c),
];

/// Where the cross is in that order.
const CROSS: [u16; 4] = [12, 13, 14, 15];

/// Someone's gamepad.
struct Pad {
    person: u64,
    /// Which of theirs.
    number: u8,
    now: Gamepad,
    changes: broadcast::Sender<Gamepad>,
}

/// Those that there are, by the numbers in their names.
type List = BTreeMap<u16, Pad>;

/// What people press.
#[derive(Clone)]
pub struct Gamepads {
    /// Programs look there. It has a file for each.
    folder: PathBuf,
    list: Arc<Mutex<List>>,
}

/// Offers them to programs until it is dropped.
pub struct Offered {
    served: Served,
    folder: PathBuf,
}

impl Gamepads {
    /// `folder` is one that only this person can open.
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.join("input"),
            list: Arc::default(),
        }
    }

    pub fn offer(&self, folder: &Path, viewers: Viewers) -> io::Result<Offered> {
        // Some could be left from the last desktop with this number.
        let _ = std::fs::remove_dir_all(&self.folder);
        std::fs::create_dir(&self.folder)?;
        let pads = self.clone();
        Ok(Offered {
            served: Served::start(folder, "gamepads", |listener| pads.serve(listener, viewers))?,
            folder: self.folder.clone(),
        })
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What this person presses there now. They get a new gamepad if they have none with this
    /// number.
    pub fn set(&self, person: u64, number: u8, now: Gamepad) {
        let mut list = self.list();
        let pad = list
            .values_mut()
            .find(|pad| (pad.person, pad.number) == (person, number));
        if let Some(pad) = pad {
            if pad.now != now {
                pad.now = now.clone();
                // Nobody has to listen.
                let _ = pad.changes.send(now);
            }
            return;
        }
        let free = (FIRST..FIRST + MOST).find(|name| !list.contains_key(name));
        if let Some(name) = free {
            let pad = Pad {
                person,
                number,
                now,
                changes: broadcast::channel(CHANGES).0,
            };
            list.insert(name, pad);
            if let Err(reason) = std::fs::write(self.file(name), "") {
                log!("Programs can't find a gamepad: {reason}");
            }
        }
    }

    /// Takes this one of theirs away, or all without a number.
    pub fn remove(&self, person: u64, number: Option<u8>) {
        self.list().retain(|name, pad| {
            let stays = pad.person != person || number.is_some_and(|number| pad.number != number);
            if !stays {
                let _ = std::fs::remove_file(self.file(*name));
            }
            stays
        });
    }

    fn file(&self, name: u16) -> PathBuf {
        self.folder.join(format!("event{name}"))
    }

    async fn serve(self, listener: UnixListener, viewers: Viewers) {
        while let Ok((stream, _)) = listener.accept().await {
            let (pads, viewers) = (self.clone(), viewers.clone());
            tokio::task::spawn_local(async move {
                // Programs go whenever they want.
                let _ = pads.talk(stream, &viewers).await;
            });
        }
    }

    async fn talk(&self, mut stream: UnixStream, viewers: &Viewers) -> io::Result<()> {
        let (mut from, mut to) = stream.split();
        let first = receive(&mut from).await?;
        let found = (self.list().get(&first.code))
            .filter(|_| first.kind == IS)
            .map(|pad| {
                (
                    pad.person,
                    pad.number,
                    pad.now.clone(),
                    pad.changes.subscribe(),
                )
            });
        let Some((person, number, now, mut changes)) = found else {
            return Ok(());
        };
        let is_old = first.value == 1;
        let tell = async {
            let mut shown = Gamepad::default();
            if is_old {
                to.write_all(&old_start()).await?;
            }
            let mut next = now;
            loop {
                let events = differences(&shown, &next);
                let events = if is_old { old_events(&events) } else { events };
                if !events.is_empty() {
                    to.write_all(&events).await?;
                    shown = next;
                }
                next = loop {
                    match changes.recv().await {
                        Ok(next) => break next,
                        // The oldest that is left comes next, with everything that was missed.
                        Err(RecvError::Lagged(_)) => {}
                        // The gamepad is gone. This stays open, because programs would end if they
                        // wrote to something that isn't.
                        Err(RecvError::Closed) => std::future::pending().await,
                    }
                };
            }
        };
        let hear = async {
            let mut ways = BTreeMap::new();
            let mut is_shaking = false;
            loop {
                let event = receive(&mut from).await?;
                let strengths = event.value as u32;
                let shake = match event.kind {
                    SHAKES => {
                        let shake = Shake {
                            number,
                            slow: (strengths >> 16) as u16,
                            fast: strengths as u16,
                            millis: event.micros.try_into().unwrap_or(u16::MAX),
                        };
                        if ways.len() < usize::from(MOST) || ways.contains_key(&event.code) {
                            ways.insert(event.code, shake);
                        }
                        continue;
                    }
                    SHAKE if event.code >= SETTINGS => None,
                    SHAKE if event.value > 0 => ways.get(&event.code).cloned(),
                    SHAKE => Some(Shake {
                        number,
                        ..Shake::default()
                    }),
                    _ => None,
                };
                // Some games say all the time that it should stop.
                let was_shaking = is_shaking;
                if let Some(shake) = shake {
                    is_shaking = (shake.slow, shake.fast) != (0, 0);
                    if !is_shaking && !was_shaking {
                        continue;
                    }
                    viewers.tell(person, &ToClient::Shake(shake));
                }
            }
        };
        tokio::select! {
            result = tell => result,
            result = hear => result,
        }
    }
}

impl Offered {
    /// Tells the programs that `command` starts about them.
    pub fn prepare(&self, command: &mut Command) {
        let variable = fae_devices::gamepads(&self.folder, self.served.path());
        command.env(fae_devices::GAMEPADS, variable);
    }
}

async fn receive(from: &mut (impl AsyncReadExt + Unpin)) -> io::Result<Event> {
    let mut bytes = [0; EVENT];
    from.read_exact(&mut bytes).await?;
    Ok(Event::read(bytes))
}

/// What programs have to hear so that they know the new state. Nothing if it is the same.
fn differences(old: &Gamepad, new: &Gamepad) -> Vec<u8> {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let micros = since.unwrap_or_default().as_micros() as u64;
    let mut events = Vec::new();
    let mut tell = |kind, code, value| {
        let event = Event {
            micros,
            kind,
            code,
            value,
        };
        event.write(&mut events);
    };
    for (place, code) in KEYS.into_iter().enumerate() {
        let is_down = |pad: &Gamepad| pad.buttons >> place & 1;
        if let Some(code) = code.filter(|_| is_down(old) != is_down(new)) {
            tell(KEY, code, is_down(new) as i32);
        }
    }
    for ((code, old), (_, new)) in axes(old).into_iter().zip(axes(new)) {
        if old != new {
            tell(AXIS, code, new);
        }
    }
    if !events.is_empty() {
        // Now they belong together.
        let mut end = Vec::new();
        Event {
            micros,
            kind: 0,
            code: 0,
            value: 0,
        }
        .write(&mut end);
        events.extend(end);
    }
    events
}

/// What programs with the older kind of name hear for these events: the kernel's `js_event`.
fn old_events(events: &[u8]) -> Vec<u8> {
    let mut told = Vec::new();
    for event in events.as_chunks::<EVENT>().0 {
        let event = Event::read(*event);
        let millis = (event.micros / 1000) as u32;
        match event.kind {
            KEY => {
                let is_before = |code: &&u16| **code < event.code;
                let number = KEYS.iter().flatten().filter(is_before).count();
                write_old(&mut told, millis, event.value as i16, OLD_KEY, number);
            }
            AXIS => {
                let place = axes(&Gamepad::default())
                    .iter()
                    .position(|(code, _)| *code == event.code);
                let Some(number) = place else { continue };
                // All axes have the same range there.
                let value = match event.code {
                    2 | 5 => event.value * 2 * i32::from(i16::MAX) / 255 - i32::from(i16::MAX),
                    0x10 | 0x11 => event.value * i32::from(i16::MAX),
                    _ => event.value,
                };
                write_old(&mut told, millis, value as i16, OLD_AXIS, number);
            }
            _ => {}
        }
    }
    told
}

/// They first hear about everything there is, with nothing pressed.
fn old_start() -> Vec<u8> {
    let mut told = Vec::new();
    for number in 0..KEYS.iter().flatten().count() {
        write_old(&mut told, 0, 0, OLD_KEY | OLD_STATE, number);
    }
    for (number, (code, _)) in axes(&Gamepad::default()).into_iter().enumerate() {
        let value = if matches!(code, 2 | 5) { -i16::MAX } else { 0 };
        write_old(&mut told, 0, value, OLD_AXIS | OLD_STATE, number);
    }
    told
}

fn write_old(to: &mut Vec<u8>, millis: u32, value: i16, kind: u8, number: usize) {
    to.extend(millis.to_ne_bytes());
    to.extend(value.to_ne_bytes());
    to.extend([kind, number as u8]);
}

/// With Linux's numbers.
fn axes(pad: &Gamepad) -> [(u16, i32); 8] {
    let is_down = |place: u16| (pad.buttons >> place & 1) as i32;
    let [up, down, left, right] = CROSS.map(is_down);
    [
        (0, pad.left.0.into()),
        (1, pad.left.1.into()),
        (2, pad.triggers.0.into()),
        (3, pad.right.0.into()),
        (4, pad.right.1.into()),
        (5, pad.triggers.1.into()),
        (0x10, right - left),
        (0x11, down - up),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_only_hear_what_is_new() {
        let old = Gamepad {
            buttons: 1 | 1 << 14,
            left: (5, -7),
            ..Gamepad::default()
        };
        let new = Gamepad {
            buttons: 1 << 1 | 1 << 14,
            left: (5, 9),
            triggers: (0, 255),
            ..Gamepad::default()
        };
        assert!(differences(&old, &old).is_empty());
        let all = differences(&old, &new);
        let told: Vec<_> = (all.as_chunks::<EVENT>().0.iter())
            .map(|bytes| Event::read(*bytes))
            .map(|event| (event.kind, event.code, event.value))
            .collect();
        let expected = [
            (KEY, 0x130, 0),
            (KEY, 0x131, 1),
            (AXIS, 1, 9),
            (AXIS, 5, 255),
            (0, 0, 0),
        ];
        assert_eq!(told, expected);
        // The older kind, with a number for each button and axis.
        let kinds: Vec<_> = (old_events(&all).as_chunks::<8>().0.iter())
            .map(|bytes| (i16::from_ne_bytes([bytes[4], bytes[5]]), bytes[6], bytes[7]))
            .collect();
        assert_eq!(kinds, [(0, 1, 0), (1, 1, 1), (9, 2, 1), (i16::MAX, 2, 5)]);
        // The cross.
        assert_eq!(axes(&old)[6..], [(0x10, -1), (0x11, 0)]);
    }
}
