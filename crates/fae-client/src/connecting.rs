//! Devices of this computer that the person connects to the desktop.

use crate::session::Remote;
use crate::{serial_port, usb};
use fae_protocol::{Device, DeviceKind, Received, ToClient, ToServer};
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::mpsc::UnboundedSender;

/// Where the threads of the connected devices hear from the desktop, by the devices' numbers. This
/// doesn't wait for the window, because programs often wait for each answer.
#[derive(Clone, Default)]
pub struct Threads(Arc<Mutex<HashMap<u8, Thread>>>);

enum Thread {
    SerialPort(Sender<serial_port::Wish>),
    Usb(UnboundedSender<usb::Wish>),
}

impl Threads {
    /// A program in the desktop does something with a device.
    pub fn tell(&self, message: &Received) {
        let threads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Sending only fails while the device goes away.
        match message.to_client() {
            Ok(Some(ToClient::Serial(serial))) => {
                if let Some(Thread::SerialPort(wishes)) = threads.get(&serial.device)
                    && let Some(wish) = serial_port::Wish::new(&serial.what)
                {
                    let _ = wishes.send(wish);
                }
            }
            Ok(Some(ToClient::Usb(usb))) => {
                if let Some(Thread::Usb(wishes)) = threads.get(&usb.device) {
                    let _ = wishes.send((usb.request, usb.what.into_owned()));
                }
            }
            _ => {}
        }
    }

    fn add(&self, number: u8, thread: Thread) {
        let mut threads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        threads.insert(number, thread);
    }

    /// The others end.
    fn keep(&self, is_kept: impl Fn(u8) -> bool) {
        let mut threads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        threads.retain(|number, _| is_kept(*number));
    }
}

pub struct Connecting {
    remote: Remote,
    threads: Threads,
    may_connect: bool,
    /// Those that there are, for as long as someone looks.
    found: Vec<Found>,
    connected: Vec<Connected>,
    /// The number of the next.
    next: u8,
    /// Called with the number when someone unplugs one.
    on_gone: Arc<dyn Fn(u8) + Send + Sync>,
    /// What the person should know.
    notice: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Found {
    SerialPort(serial_port::Found),
    Usb(usb::Found),
}

impl Found {
    fn name(&self) -> &str {
        match self {
            Self::SerialPort(port) => &port.name,
            Self::Usb(device) => &device.name,
        }
    }

    /// The vendor and the product.
    fn numbers(&self) -> (u16, u16) {
        match self {
            Self::SerialPort(port) => (port.vendor, port.product),
            Self::Usb(device) => (device.vendor, device.product),
        }
    }
}

/// How a device appears in the list.
pub struct Row {
    pub name: String,
    pub kind: &'static str,
    pub is_connected: bool,
}

struct Connected {
    number: u8,
    device: Found,
    /// If this is a USB device.
    usb: Option<usb::Offer>,
}

impl Connecting {
    pub fn new(
        remote: Remote,
        threads: Threads,
        on_gone: impl Fn(u8) + Send + Sync + 'static,
    ) -> Self {
        Self {
            remote,
            threads,
            may_connect: false,
            found: Vec::new(),
            connected: Vec::new(),
            next: 0,
            on_gone: Arc::new(on_gone),
            notice: None,
        }
    }

    /// This also comes after a new connection, and then the desktop knows nothing.
    pub fn set_may_connect(&mut self, may: bool) {
        self.may_connect = may;
        let before = std::mem::take(&mut self.connected);
        self.threads.keep(|_| false);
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
        let mut found = Vec::new();
        if self.may_connect {
            found.extend(usb::find().into_iter().map(Found::Usb));
            found.extend(serial_port::find().into_iter().map(Found::SerialPort));
        }
        let has_changed = found != self.found;
        self.found = found;
        let found = &self.found;
        let is_there = |one: &Connected| found.contains(&one.device);
        if !self.connected.iter().all(is_there) {
            self.connected.retain(is_there);
            self.tell();
        }
        has_changed
    }

    pub fn devices(&self) -> Vec<Row> {
        let devices = self.found.iter().map(|found| {
            let mut connected = self.connected.iter();
            Row {
                name: found.name().to_owned(),
                kind: match found {
                    Found::SerialPort(_) => "Serial port",
                    Found::Usb(_) => "USB device",
                },
                is_connected: connected.any(|one| one.device == *found),
            }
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

    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    fn connect(&mut self, device: Found) {
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        let on_gone = Arc::clone(&self.on_gone);
        let on_gone = move || on_gone(number);
        let remote = self.remote.clone();
        let (thread, usb) = match &device {
            Found::SerialPort(port) => {
                let wishes = serial_port::offer(port.path.clone(), number, remote, on_gone);
                (Thread::SerialPort(wishes), None)
            }
            Found::Usb(found) => match usb::Offer::new(found.clone()) {
                Ok(offer) => {
                    let wishes = offer.start(number, remote, on_gone);
                    (Thread::Usb(wishes), Some(offer))
                }
                Err(notice) => {
                    self.notice = Some(notice);
                    return;
                }
            },
        };
        self.threads.add(number, thread);
        self.connected.push(Connected {
            number,
            device,
            usb,
        });
    }

    /// Tells the desktop which are connected now. The threads of the others end.
    fn tell(&self) {
        let devices = self.connected.iter().map(|one| Device {
            number: one.number,
            name: one.device.name(),
            vendor: one.device.numbers().0,
            product: one.device.numbers().1,
            kind: match &one.usb {
                None => DeviceKind::SerialPort,
                Some(offer) => DeviceKind::Usb(offer.about()),
            },
        });
        self.remote.send(ToServer::Devices(devices.collect()));
        let is_kept = |number| self.connected.iter().any(|one| one.number == number);
        self.threads.keep(is_kept);
    }
}
