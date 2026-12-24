//! The gamepads of this computer, for games in the desktop.

use crate::session::Remote;
use fae_protocol::{Gamepad, STILL_DOWN, Shake, ToServer};
use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Repeat, Replay, Ticks};
use gilrs::{Axis, Button, GamepadId, Gilrs};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

/// How long a game's wish can wait, and how long this can take to notice a new gamepad.
const SOON: Duration = Duration::from_millis(10);
const LATER: Duration = Duration::from_millis(250);

/// In the protocol's order.
const BUTTONS: [Button; 17] = [
    Button::South,
    Button::East,
    Button::West,
    Button::North,
    Button::LeftTrigger,
    Button::RightTrigger,
    Button::LeftTrigger2,
    Button::RightTrigger2,
    Button::Select,
    Button::Start,
    Button::LeftThumb,
    Button::RightThumb,
    Button::DPadUp,
    Button::DPadDown,
    Button::DPadLeft,
    Button::DPadRight,
    Button::Mode,
];

pub enum Change {
    /// Whether the window has this person's attention, and they may control the desktop.
    Plays(bool),
    /// There is a new connection, and the desktop there knows nothing.
    Connected,
    Shake(Shake),
}

/// Tells the desktop about them until the other end of the channel is gone.
pub fn start(remote: Remote) -> Sender<Change> {
    let (changes, arriving) = channel();
    let run = move || match Gilrs::new() {
        Ok(gilrs) => Watch::new(gilrs, remote).run(&arriving),
        Err(reason) => eprintln!("Gamepads don't work: {reason}"),
    };
    let thread = std::thread::Builder::new().name("gamepads".into());
    if let Err(reason) = thread.spawn(run) {
        eprintln!("Gamepads don't work: {reason}");
    }
    changes
}

struct Watch {
    gilrs: Gilrs,
    remote: Remote,
    plays: bool,
    /// What the desktop knows.
    sent: BTreeMap<u8, Gamepad>,
    confirm_at: Instant,
    /// They end when these are dropped.
    shaking: BTreeMap<u8, Effect>,
}

impl Watch {
    fn new(gilrs: Gilrs, remote: Remote) -> Self {
        Self {
            gilrs,
            remote,
            plays: false,
            sent: BTreeMap::new(),
            confirm_at: Instant::now(),
            shaking: BTreeMap::new(),
        }
    }

    fn run(mut self, arriving: &Receiver<Change>) {
        loop {
            let wait = if self.sent.is_empty() { LATER } else { SOON };
            // This also keeps its own state up to date.
            if self.gilrs.next_event_blocking(Some(wait)).is_some() {
                while self.gilrs.next_event().is_some() {
                    // Each press counts, even a very short one.
                    self.tell();
                }
            }
            loop {
                match arriving.try_recv() {
                    Ok(Change::Plays(plays)) => self.plays = plays,
                    Ok(Change::Connected) => self.sent.clear(),
                    Ok(Change::Shake(shake)) => self.shake(&shake),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            self.tell();
            self.confirm();
        }
    }

    /// Sends what is new.
    fn tell(&mut self) {
        let now: BTreeMap<_, _> = (self.gilrs.gamepads())
            .filter_map(|(id, pad)| Some((number(id)?, read(&pad))))
            .collect();
        for (number, pad) in &now {
            let old = self.sent.get(number);
            let pad = if self.plays {
                pad.clone()
            } else if old.is_some() {
                Gamepad::default()
            } else {
                // The desktop gets it with the first look at the window.
                continue;
            };
            if old != Some(&pad) {
                self.sent.insert(*number, pad.clone());
                self.remote.send(ToServer::Gamepad {
                    number: *number,
                    now: Some(pad),
                });
            }
        }
        self.sent.retain(|&number, _| {
            let is_there = now.contains_key(&number);
            if !is_there {
                self.remote.send(ToServer::Gamepad { number, now: None });
            }
            is_there
        });
    }

    /// Says again what is held.
    fn confirm(&mut self) {
        if self.confirm_at > Instant::now() {
            return;
        }
        self.confirm_at = Instant::now() + STILL_DOWN;
        for (&number, pad) in &self.sent {
            if *pad != Gamepad::default() {
                self.remote.send(ToServer::Gamepad {
                    number,
                    now: Some(pad.clone()),
                });
            }
        }
    }

    fn shake(&mut self, shake: &Shake) {
        self.shaking.remove(&shake.number);
        let id = (self.gilrs.gamepads()).find(|(id, _)| number(*id) == Some(shake.number));
        let Some((id, _)) = id.filter(|(_, pad)| pad.is_ff_supported()) else {
            return;
        };
        if (shake.slow, shake.fast) == (0, 0) || shake.millis == 0 {
            return;
        }
        let time = Ticks::from_ms(shake.millis.into());
        let effect = |kind| BaseEffect {
            kind,
            scheduling: Replay {
                play_for: time,
                ..Replay::default()
            },
            ..BaseEffect::default()
        };
        let slow = BaseEffectType::Strong {
            magnitude: shake.slow,
        };
        let fast = BaseEffectType::Weak {
            magnitude: shake.fast,
        };
        let effect = EffectBuilder::new()
            .add_effect(effect(slow))
            .add_effect(effect(fast))
            .repeat(Repeat::For(time))
            .gamepads(&[id])
            .finish(&mut self.gilrs);
        // Nobody misses it much.
        if let Ok(effect) = effect
            && effect.play().is_ok()
        {
            self.shaking.insert(shake.number, effect);
        }
    }
}

fn number(id: GamepadId) -> Option<u8> {
    usize::from(id).try_into().ok()
}

fn read(pad: &gilrs::Gamepad) -> Gamepad {
    let buttons = (BUTTONS.into_iter().enumerate())
        .filter(|(_, button)| pad.is_pressed(*button))
        .map(|(place, _)| 1 << place)
        .sum();
    let stick = |across, up| (part(pad.value(across)), part(-pad.value(up)));
    let trigger = |button| {
        let value = pad.button_data(button).map_or(0.0, |data| data.value());
        (value * 255.0).round() as u8
    };
    Gamepad {
        buttons,
        left: stick(Axis::LeftStickX, Axis::LeftStickY),
        right: stick(Axis::RightStickX, Axis::RightStickY),
        triggers: (
            trigger(Button::LeftTrigger2),
            trigger(Button::RightTrigger2),
        ),
    }
}

/// From minus one to one.
fn part(value: f32) -> i16 {
    (value * f32::from(i16::MAX)).round() as i16
}
