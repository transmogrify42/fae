//! Devices of this computer that the person connects to the desktop.

use crate::serial_port::{Found, Wish, find, offer};
use crate::session::Remote;
use fae_protocol::{Device, DeviceKind, Received, ToClient, ToServer};
use std::sync::Arc;
use std::sync::mpsc::Sender;

pub struct Connecting {
    remote: Remote,
    may_connect: bool,
    /// Those that there are, for as long as someone looks.
    found: Vec<Found>,
    connected: Vec<Connected>,
    /// The number of the next.
    next: u8,
    /// Called with the number when someone unplugs one.
    on_gone: Arc<dyn Fn(u8) + Send + Sync>,
}

struct Connected {
    number: u8,
    device: Found,
    wishes: Sender<Wish>,
}

impl Connecting {
    pub fn new(remote: Remote, on_gone: impl Fn(u8) + Send + Sync + 'static) -> Self {
        Self {
            remote,
            may_connect: false,
            found: Vec::new(),
            connected: Vec::new(),
            next: 0,
            on_gone: Arc::new(on_gone),
        }
    }

    /// This also comes after a new connection, and then the desktop knows nothing.
    pub fn set_may_connect(&mut self, may: bool) {
        self.may_connect = may;
        let before = std::mem::take(&mut self.connected);
        if may && !before.is_empty() {
            for one in before {
                self.connect(one.device);
            }
            self.tell();
        }
    }

    pub fn may_connect(&self) -> bool {
        self.may_connect
    }

    /// Looks which there are now. Returns whether that has changed.
    pub fn look(&mut self) -> bool {
        let found = if self.may_connect { find() } else { Vec::new() };
        let has_changed = found != self.found;
        self.found = found;
        let before = self.connected.len();
        self.connected
            .retain(|one| self.found.contains(&one.device));
        if self.connected.len() < before {
            self.tell();
        }
        has_changed
    }

    /// Each with its name, and whether it is connected.
    pub fn devices(&self) -> Vec<(String, bool)> {
        let devices = self.found.iter().map(|found| {
            let mut connected = self.connected.iter();
            let is_connected = connected.any(|one| one.device == *found);
            (found.name.clone(), is_connected)
        });
        devices.collect()
    }

    /// Connects this one from the list, or takes it away.
    pub fn switch(&mut self, index: usize) {
        let Some(found) = self.found.get(index).cloned() else {
            return;
        };
        let before = self.connected.len();
        self.connected.retain(|one| one.device != found);
        if self.connected.len() == before {
            self.connect(found);
        }
        self.tell();
    }

    pub fn is_gone(&mut self, number: u8) {
        self.connected.retain(|one| one.number != number);
        self.tell();
    }

    /// Something happens at a serial port in the desktop.
    pub fn at_port(&self, message: &Received) {
        let Ok(Some(ToClient::Serial(serial))) = message.to_client() else {
            return;
        };
        let mut connected = self.connected.iter();
        let port = connected.find(|one| one.number == serial.device);
        if let Some(port) = port
            && let Some(wish) = Wish::new(&serial.what)
        {
            // This only fails while the port goes away.
            let _ = port.wishes.send(wish);
        }
    }

    fn connect(&mut self, device: Found) {
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        let on_gone = Arc::clone(&self.on_gone);
        let on_gone = move || on_gone(number);
        let wishes = offer(device.path.clone(), number, self.remote.clone(), on_gone);
        self.connected.push(Connected {
            number,
            device,
            wishes,
        });
    }

    fn tell(&self) {
        let devices = self.connected.iter().map(|one| Device {
            number: one.number,
            name: &one.device.name,
            vendor: one.device.vendor,
            product: one.device.product,
            kind: DeviceKind::SerialPort,
        });
        self.remote.send(ToServer::Devices(devices.collect()));
    }
}
