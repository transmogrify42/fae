//! The 3D mouse of this computer, such as a SpaceMouse, for design programs in the desktop.

use crate::session::Remote;
use fae_protocol::{Mouse3d, STILL_DOWN, ToServer};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Weak};
use std::time::Duration;

/// How long it can take to notice a new one, and that nobody wants to know any more.
const LATER: Duration = Duration::from_secs(2);

pub enum Change {
    /// Whether the window has this person's attention, and they may control the desktop.
    Plays(bool),
    /// There is a new connection, and the desktop there knows nothing.
    Connected,
    /// The mouse says where it is.
    Is(Mouse3d),
}

/// Tells the desktop about it until this is dropped.
pub struct Mouse {
    changes: Sender<Change>,
    _is_wanted: Arc<()>,
}

impl Mouse {
    pub fn tell(&self, change: Change) {
        // This only fails if there can't be another thread.
        let _ = self.changes.send(change);
    }
}

pub fn start(remote: Remote) -> Mouse {
    let (changes, arriving) = channel();
    let is_wanted = Arc::new(());
    let (watch, tell) = (Arc::downgrade(&is_wanted), changes.clone());
    let watching = std::thread::Builder::new().name("3d-mouse".into());
    let watching = watching.spawn(move || {
        while watch.strong_count() > 0 {
            // It is usual that there is none.
            let _ = source::watch(&watch, &tell);
            std::thread::sleep(LATER);
        }
    });
    if let Err(reason) = watching {
        eprintln!("3D mice don't work: {reason}");
    }
    let telling = std::thread::Builder::new().name("tell-3d-mouse".into());
    let telling = telling.spawn(move || {
        let mut hand = Hand {
            remote,
            plays: false,
            now: None,
            told: Mouse3d::default(),
        };
        hand.follow(&arriving);
    });
    if let Err(reason) = telling {
        eprintln!("3D mice don't work: {reason}");
    }
    Mouse {
        changes,
        _is_wanted: is_wanted,
    }
}

struct Hand {
    remote: Remote,
    plays: bool,
    /// None if there is no mouse.
    now: Option<Mouse3d>,
    /// What the desktop knows.
    told: Mouse3d,
}

impl Hand {
    fn follow(&mut self, arriving: &Receiver<Change>) {
        loop {
            let change = if self.told.is_at_rest() {
                arriving.recv().map_err(RecvTimeoutError::from)
            } else {
                arriving.recv_timeout(STILL_DOWN)
            };
            match change {
                // Every report counts, because programs move something a little with each.
                Ok(Change::Is(mouse)) => {
                    self.now = Some(mouse);
                    if self.plays {
                        self.tell(mouse);
                    }
                }
                Ok(Change::Plays(plays)) if plays != self.plays => {
                    self.plays = plays;
                    match self.now {
                        Some(mouse) if plays => self.tell(mouse),
                        _ if !self.told.is_at_rest() => self.tell(self.told.at_rest()),
                        _ => {}
                    }
                }
                Ok(Change::Plays(_)) => {}
                Ok(Change::Connected) => {
                    self.told = Mouse3d::default();
                    if let Some(mouse) = self.now.filter(|_| self.plays) {
                        self.tell(mouse);
                    }
                }
                Err(RecvTimeoutError::Timeout) => self.tell(self.told),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn tell(&mut self, mouse: Mouse3d) {
        self.told = mouse;
        self.remote.send(ToServer::Mouse3d(mouse));
    }
}

/// Linux has a service that reads all kinds of them. It has the rights, and people with a 3D mouse
/// have it.
#[cfg(target_os = "linux")]
mod source {
    use super::*;
    use fae_protocol::spacenav::{
        DEVICE, GET_USB, MARK, MOVED, PACKET, PRESSED, RELEASED, USUAL, VARIABLE, VERSION, read,
        write,
    };
    use std::io::{self, ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;

    /// How long the service can take to say its version. An older one doesn't.
    const PATIENCE: Duration = Duration::from_millis(300);

    pub fn watch(is_wanted: &Weak<()>, tell: &Sender<Change>) -> io::Result<()> {
        let path = std::env::var_os(VARIABLE).unwrap_or_else(|| USUAL.into());
        let mut service = UnixStream::connect(path)?;
        service.set_read_timeout(Some(PATIENCE))?;
        service.write_all(&(VERSION | 1).to_ne_bytes())?;
        let ask = write([MARK | GET_USB, 0, 0, 0, 0, 0, 0, 0]);
        let mut first = [0; 4];
        match service.read_exact(&mut first) {
            Ok(()) => service.write_all(&ask)?,
            // The older one has taken that for a speed.
            Err(reason) if is_timeout(&reason) => service.write_all(&1.0_f32.to_ne_bytes())?,
            Err(reason) => return Err(reason),
        }
        service.set_read_timeout(Some(LATER))?;
        let mut mouse = Mouse3d::default();
        while is_wanted.strong_count() > 0 {
            let mut bytes = [0; PACKET];
            match service.read_exact(&mut bytes) {
                Ok(()) => {}
                Err(reason) if is_timeout(&reason) => continue,
                Err(reason) => return Err(reason),
            }
            let [what, about @ ..] = read(bytes);
            let small = |at: usize| about[at].clamp(i16::MIN.into(), i16::MAX.into()) as i16;
            match what {
                MOVED => {
                    mouse.pushed = [0, 1, 2].map(small);
                    mouse.turned = [3, 4, 5].map(small);
                }
                PRESSED | RELEASED => {
                    let button = u32::try_from(about[0]).ok();
                    let bit = button.and_then(|button| 1_u32.checked_shl(button));
                    let bit = bit.unwrap_or_default();
                    mouse.buttons &= !bit;
                    if what == PRESSED {
                        mouse.buttons |= bit;
                    }
                }
                DEVICE => {
                    service.write_all(&ask)?;
                    continue;
                }
                what if what == MARK | GET_USB && about[6] == 0 => {
                    mouse.vendor = about[0] as u16;
                    mouse.product = about[1] as u16;
                }
                _ => continue,
            }
            if tell.send(Change::Is(mouse)).is_err() {
                break;
            }
        }
        Ok(())
    }

    fn is_timeout(reason: &io::Error) -> bool {
        matches!(reason.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
    }
}

/// Others let programs read it.
#[cfg(not(target_os = "linux"))]
mod source {
    use super::*;
    use async_hid::{AsyncHidRead, Device, HidBackend};
    use futures_util::StreamExt;
    use std::error::Error;
    use tokio::time::timeout;

    /// What every 3D mouse says about itself, and who makes them.
    const USAGE: (u16, u16) = (1, 8);
    const VENDORS: [u16; 2] = [0x046d, 0x256f];

    pub fn watch(is_wanted: &Weak<()>, tell: &Sender<Change>) -> Result<(), Box<dyn Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let backend = HidBackend::default();
            let mut devices = backend.enumerate().await?;
            while let Some(device) = devices.next().await {
                let usage = (device.usage_page, device.usage_id);
                if usage == USAGE && VENDORS.contains(&device.vendor_id) {
                    return read(&device, is_wanted, tell).await;
                }
            }
            Ok(())
        })
    }

    async fn read(
        device: &Device,
        is_wanted: &Weak<()>,
        tell: &Sender<Change>,
    ) -> Result<(), Box<dyn Error>> {
        let mut reader = device.open_readable().await?;
        let mut mouse = Mouse3d {
            vendor: device.vendor_id,
            product: device.product_id,
            ..Mouse3d::default()
        };
        tell.send(Change::Is(mouse))?;
        let mut report = [0; 64];
        while is_wanted.strong_count() > 0 {
            let Ok(length) = timeout(LATER, reader.read_input_report(&mut report)).await else {
                continue;
            };
            if take(&report[..length?], &mut mouse) {
                tell.send(Change::Is(mouse))?;
            }
        }
        Ok(())
    }
}

/// Reads what a 3D mouse sends. Returns whether that is all for now: older ones say in two parts
/// where they are.
#[cfg(any(test, not(target_os = "linux")))]
fn take(report: &[u8], mouse: &mut Mouse3d) -> bool {
    let Some((kind, data)) = report.split_first() else {
        return false;
    };
    // Theirs are to the right, towards the person, and down.
    let place = |data: &[u8]| {
        let (parts, _) = data.as_chunks();
        let [x, y, z] = *parts.first_chunk()?;
        let [x, y, z] = [x, y, z].map(i16::from_le_bytes);
        Some([x, z.saturating_neg(), y.saturating_neg()])
    };
    match kind {
        1 => {
            mouse.pushed = place(data).unwrap_or(mouse.pushed);
            let turned = data.get(6..).and_then(place);
            mouse.turned = turned.unwrap_or(mouse.turned);
            turned.is_some()
        }
        2 => {
            mouse.turned = place(data).unwrap_or(mouse.turned);
            true
        }
        3 => {
            let mut bits = [0; 4];
            let length = data.len().min(bits.len());
            bits[..length].copy_from_slice(&data[..length]);
            mouse.buttons = u32::from_le_bytes(bits);
            true
        }
        // Batteries and such.
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_kinds_of_mice_say_the_same() {
        let (mut old, mut new) = (Mouse3d::default(), Mouse3d::default());
        assert!(!take(&[1, 10, 0, 20, 0, 0xe2, 0xff], &mut old));
        assert!(take(&[2, 1, 0, 2, 0, 3, 0], &mut old));
        let all = [1, 10, 0, 20, 0, 0xe2, 0xff, 1, 0, 2, 0, 3, 0];
        assert!(take(&all, &mut new));
        assert_eq!(old, new);
        assert_eq!((old.pushed, old.turned), ([10, 30, -20], [1, -3, -2]));
        assert!(take(&[3, 2, 0x80], &mut new));
        assert_eq!(new.buttons, 0x8002);
        assert!(!take(&[0x17, 90], &mut new));
        assert!(!take(&[], &mut new));
    }
}
