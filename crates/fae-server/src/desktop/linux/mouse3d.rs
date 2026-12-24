//! 3D mice, such as a SpaceMouse, for the design programs in the desktop. On Linux those ask a
//! service named spacenavd. This speaks its protocol on a socket of the desktop's own.

use super::sockets::Served;
use fae_protocol::Mouse3d;
use fae_protocol::spacenav::{
    GET_AXES, GET_BUTTONS, GET_NAME, GET_SPEED, GET_USB, GET_WANTED, MOVED, PACKET, PRESSED,
    Packet, RELEASED, SET_NAME, SET_SPEED, SET_WANTED, VARIABLE, VERSION, read, write,
};
use std::io;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast::{self, error::RecvError};

/// How many changes a slow program can miss before it only gets what is new.
const CHANGES: usize = 256;

/// A bit for each kind that a program wants to hear about.
const WANTS_MOVES: i32 = 1;
const WANTS_BUTTONS: i32 = 2;

const NAME: &[u8] = b"3D mouse";

/// There is one for programs, and it is whichever someone has moved last.
#[derive(Clone)]
pub struct Mice {
    /// With whose it is.
    now: Arc<Mutex<Option<(u64, Mouse3d)>>>,
    changes: broadcast::Sender<Mouse3d>,
}

/// Offers it to programs until it is dropped.
pub struct Offered(Served);

impl Mice {
    pub fn new() -> Self {
        Self {
            now: Arc::default(),
            changes: broadcast::channel(CHANGES).0,
        }
    }

    /// `folder` is one that only this person can open.
    pub fn offer(&self, folder: &Path) -> io::Result<Offered> {
        let mice = self.clone();
        let served = Served::start(folder, "3d-mouse", |listener| mice.serve(listener))?;
        Ok(Offered(served))
    }

    /// Programs hear about each, even if it is the same: they move something a little each time.
    pub fn set(&self, person: u64, mouse: Mouse3d) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = Some((person, mouse));
        // Nobody has to listen.
        let _ = self.changes.send(mouse);
    }

    /// This person doesn't touch theirs any more.
    pub fn let_go(&self, person: u64) {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((whose, mouse)) = &mut *now
            && *whose == person
            && !mouse.is_at_rest()
        {
            *mouse = mouse.at_rest();
            let _ = self.changes.send(*mouse);
        }
    }

    fn now(&self) -> Option<Mouse3d> {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        now.map(|(_, mouse)| mouse)
    }

    async fn serve(self, listener: UnixListener) {
        while let Ok((stream, _)) = listener.accept().await {
            let mice = self.clone();
            tokio::task::spawn_local(async move {
                // Programs go whenever they want.
                let _ = mice.talk(stream).await;
            });
        }
    }

    async fn talk(&self, mut stream: UnixStream) -> io::Result<()> {
        let mut changes = self.changes.subscribe();
        let (mut from, mut to) = stream.split();
        let mut program = Program::new();
        let mut waiting = Vec::new();
        loop {
            tokio::select! {
                length = from.read_buf(&mut waiting) => {
                    if length? == 0 {
                        return Ok(());
                    }
                    while let Some(answer) = program.hear(&mut waiting, self.now()) {
                        to.write_all(&answer).await?;
                    }
                }
                mouse = changes.recv() => match mouse {
                    Ok(mouse) => to.write_all(&program.see(mouse, Instant::now())).await?,
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return Ok(()),
                },
            }
        }
    }
}

impl Offered {
    /// Tells the programs that `command` starts about it.
    pub fn prepare(&self, command: &mut Command) {
        command.env(VARIABLE, self.0.path());
    }
}

/// One that listens.
struct Program {
    is_newer: bool,
    /// How much faster than the mouse it wants everything.
    speed: f32,
    /// A bit for each kind of news.
    wanted: i32,
    /// What it knows.
    shown: Mouse3d,
    moved: Option<Instant>,
}

impl Program {
    fn new() -> Self {
        Self {
            is_newer: false,
            speed: 1.0,
            wanted: WANTS_MOVES | WANTS_BUTTONS,
            shown: Mouse3d::default(),
            moved: None,
        }
    }

    /// Takes the next request out of what has arrived, and returns the answer, which can be empty.
    /// None if there is no whole one.
    fn hear(&mut self, waiting: &mut Vec<u8>, mouse: Option<Mouse3d>) -> Option<Vec<u8>> {
        if self.is_newer {
            let packet = read(*waiting.first_chunk()?);
            waiting.drain(..PACKET);
            let answer = self.answer(packet, mouse);
            return Some(
                answer
                    .map(|answer| write(answer).to_vec())
                    .unwrap_or_default(),
            );
        }
        let number = i32::from_ne_bytes(*waiting.first_chunk()?);
        waiting.drain(..size_of::<i32>());
        if number & !0xff == VERSION {
            // There is only one newer.
            self.is_newer = number & 0xff > 0;
            let version = VERSION | i32::from(self.is_newer);
            return Some(version.to_ne_bytes().to_vec());
        }
        self.set_speed(number);
        Some(Vec::new())
    }

    fn set_speed(&mut self, number: i32) -> bool {
        let speed = f32::from_bits(number.cast_unsigned());
        if speed.is_finite() {
            self.speed = speed;
        }
        speed.is_finite()
    }

    /// None if the program doesn't expect an answer.
    fn answer(&mut self, mut packet: Packet, mouse: Option<Mouse3d>) -> Option<Packet> {
        let mut is_right = true;
        match packet[0] & 0xffff {
            SET_NAME => return None,
            SET_SPEED => is_right = self.set_speed(packet[1]),
            GET_SPEED => packet[1] = self.speed.to_bits().cast_signed(),
            SET_WANTED => self.wanted = packet[1],
            GET_WANTED => packet[1] = self.wanted,
            GET_NAME if mouse.is_some() => {
                let (letters, _) = NAME.as_chunks();
                for (number, letters) in packet[1..].iter_mut().zip(letters) {
                    *number = i32::from_ne_bytes(*letters);
                }
                // The length is where the others say whether it worked.
                packet[7] = NAME.len() as i32;
                return Some(packet);
            }
            GET_AXES if mouse.is_some() => packet[1] = 6,
            // The mouse doesn't say how many it has. Programs allow for more than there are.
            GET_BUTTONS if mouse.is_some() => packet[1] = u32::BITS as i32,
            GET_USB if mouse.is_some_and(|mouse| mouse.vendor != 0) => {
                let mouse = mouse.unwrap_or_default();
                packet[1] = mouse.vendor.into();
                packet[2] = mouse.product.into();
            }
            // Settings of the service aren't for programs here.
            _ => is_right = false,
        }
        packet[7] = if is_right { 0 } else { -1 };
        Some(packet)
    }

    /// What it hears when the mouse is there now.
    fn see(&mut self, mouse: Mouse3d, at: Instant) -> Vec<u8> {
        let before = std::mem::replace(&mut self.shown, mouse);
        let mut news = Vec::new();
        let rests = |mouse: Mouse3d| mouse.pushed == [0; 3] && mouse.turned == [0; 3];
        if self.wanted & WANTS_MOVES != 0 && !(rests(before) && rests(mouse)) {
            let mut packet = Packet::default();
            packet[0] = MOVED;
            let all = mouse.pushed.into_iter().chain(mouse.turned);
            for (number, value) in packet[1..].iter_mut().zip(all) {
                *number = (f32::from(value) * self.speed) as i32;
            }
            // How many milliseconds ago the last was.
            let last = self.moved.map(|last| at.duration_since(last).as_millis());
            packet[7] = last.map_or(0, |millis| millis as i32);
            news.extend(write(packet));
        }
        self.moved = (!rests(mouse)).then_some(at);
        if self.wanted & WANTS_BUTTONS != 0 {
            let changed = before.buttons ^ mouse.buttons;
            for button in (0..u32::BITS).filter(|button| changed >> button & 1 != 0) {
                let is_down = mouse.buttons >> button & 1;
                let kind = if is_down != 0 { PRESSED } else { RELEASED };
                let packet = [kind, button as i32, is_down as i32, 0, 0, 0, 0, 0];
                news.extend(write(packet));
            }
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fae_protocol::spacenav::MARK;
    use std::time::Duration;

    async fn next(stream: &mut UnixStream) -> Packet {
        let mut packet = Packet::default();
        for part in &mut packet {
            let next = tokio::time::timeout(Duration::from_secs(5), stream.read_i32_le());
            *part = next.await.unwrap().unwrap();
        }
        packet
    }

    #[tokio::test]
    async fn programs_hear_about_the_mouse() {
        let folder = std::env::temp_dir().join(format!("fae-3d-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mice = Mice::new();
        let offered = mice.offer(&folder).unwrap();
        let mouse = Mouse3d {
            vendor: 0x256f,
            product: 0xc635,
            ..Mouse3d::default()
        };
        mice.set(1, mouse);

        let mut old = UnixStream::connect(offered.0.path()).await.unwrap();
        old.write_all(&2.0_f32.to_ne_bytes()).await.unwrap();
        let mut new = UnixStream::connect(offered.0.path()).await.unwrap();
        let version = VERSION | 1;
        new.write_all(&version.to_ne_bytes()).await.unwrap();
        assert_eq!(new.read_i32_le().await.unwrap(), version);
        let ask = |what| write([MARK | what, 0, 0, 0, 0, 0, 0, 0]);
        new.write_all(&ask(GET_USB)).await.unwrap();
        let answer = [MARK | GET_USB, 0x256f, 0xc635, 0, 0, 0, 0, 0];
        assert_eq!(next(&mut new).await, answer);
        new.write_all(&ask(0x3000)).await.unwrap();
        assert_eq!(next(&mut new).await[7], -1);

        let held = Mouse3d {
            pushed: [1, -2, 3],
            turned: [0, 0, 350],
            buttons: 0b10,
            ..mouse
        };
        mice.set(1, held);
        assert_eq!(next(&mut old).await, [MOVED, 2, -4, 6, 0, 0, 700, 0]);
        assert_eq!(next(&mut new).await, [MOVED, 1, -2, 3, 0, 0, 350, 0]);
        assert_eq!(next(&mut new).await[..3], [PRESSED, 1, 1]);
        // Someone else's hand on theirs changes nothing.
        mice.let_go(2);
        mice.let_go(1);
        assert_eq!(next(&mut new).await[..7], [MOVED, 0, 0, 0, 0, 0, 0]);
        assert_eq!(next(&mut new).await[..3], [RELEASED, 1, 0]);
        drop(offered);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
