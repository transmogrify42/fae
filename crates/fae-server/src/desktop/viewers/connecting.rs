//! Devices that people connect to the desktop, for programs there.

use super::{List, Viewers};
use fae_devices::UsbAbout;
use fae_protocol::{Device, DeviceKind, Serial, SerialEvent, ToClient, Usb, UsbEvent};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

/// The most that one person can connect.
const MOST: usize = 8;
const LONGEST_NAME: usize = 100;

/// The longest descriptors that a device can have.
const LONGEST_ABOUT: usize = 64 << 10;

/// One that someone has connected. The fields are those of [`Device`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connected {
    pub person: u64,
    pub number: u8,
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    SerialPort,
    Usb(Arc<UsbAbout>),
}

/// Something that happens at a device.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    Port(PortNews),
    /// With the number of the request.
    Usb(u32, UsbEvent<'static>),
}

/// The same as [`SerialEvent`], as far as it goes to the desktop.
#[derive(Debug, Clone, PartialEq)]
pub enum PortNews {
    Failed,
    Data(Vec<u8>),
    Taken(u32),
    Lines(u8),
}

#[derive(Default)]
pub(super) struct Devices {
    /// Someone may have connected others now.
    pub changed: watch::Sender<()>,
}

/// Of one person.
#[derive(Default)]
pub struct OwnDevices {
    pub(super) may_connect: bool,
    /// With who wants to know what happens there.
    devices: Vec<(Connected, Option<mpsc::UnboundedSender<News>>)>,
}

impl OwnDevices {
    pub fn set_may_connect(&mut self, may: bool) {
        self.may_connect = may;
        self.devices.clear();
    }
}

impl Viewers {
    /// What this returns changes with the devices.
    pub fn watch_devices(&self) -> watch::Receiver<()> {
        self.list().devices.changed.subscribe()
    }

    /// Everyone's.
    pub fn devices(&self) -> Vec<Connected> {
        let list = self.list();
        let devices = list.viewers.iter().flat_map(|v| &v.member.devices.devices);
        devices.map(|(device, _)| device.clone()).collect()
    }

    pub fn set_devices(&self, id: u64, all: &[Device]) {
        let mut list = self.list();
        let List {
            viewers, devices, ..
        } = &mut *list;
        let viewer = viewers.iter_mut().find(|viewer| viewer.id == id);
        let Some(viewer) = viewer.filter(|viewer| viewer.member.devices.may_connect) else {
            return;
        };
        let mut before = std::mem::take(&mut viewer.member.devices.devices);
        for device in all.iter().take(MOST) {
            let kind = match device.kind {
                DeviceKind::SerialPort => Kind::SerialPort,
                DeviceKind::Usb(usb) if usb.descriptors.len() > LONGEST_ABOUT => continue,
                DeviceKind::Usb(usb) => Kind::Usb(Arc::new(UsbAbout {
                    descriptors: usb.descriptors.to_vec(),
                    configuration: usb.configuration,
                    speed: usb.speed,
                    manufacturer: clean(usb.manufacturer),
                    product: clean(device.name),
                    serial_number: clean(usb.serial_number),
                })),
            };
            let device = Connected {
                person: id,
                number: device.number,
                name: clean(device.name),
                vendor: device.vendor,
                product: device.product,
                kind,
            };
            let place = before.iter().position(|(one, _)| *one == device);
            let device = match place {
                Some(place) => before.swap_remove(place),
                None => {
                    let about = json!({ "device": device.name });
                    self.note(viewer, "connected a device", about);
                    (device, None)
                }
            };
            viewer.member.devices.devices.push(device);
        }
        devices.changed.send_replace(());
    }

    /// What happens at this device from now on. It ends when the device is gone.
    pub fn listen_to_device(&self, device: &Connected) -> mpsc::UnboundedReceiver<News> {
        let (tell, told) = mpsc::unbounded_channel();
        let mut list = self.list();
        let viewer = list.find_mut(device.person);
        let mut devices = viewer
            .into_iter()
            .flat_map(|v| &mut v.member.devices.devices);
        if let Some((_, listener)) = devices.find(|(one, _)| one == device) {
            *listener = Some(tell);
        }
        told
    }

    pub fn tell_port(&self, port: &Connected, what: SerialEvent) {
        let device = port.number;
        self.tell(port.person, &ToClient::Serial(Serial { device, what }));
    }

    pub fn tell_usb(&self, usb: &Connected, request: u32, what: UsbEvent) {
        let device = usb.number;
        self.tell(
            usb.person,
            &ToClient::Usb(Usb {
                device,
                request,
                what,
            }),
        );
    }

    pub fn port_tells(&self, id: u64, serial: &Serial) {
        let news = match serial.what {
            SerialEvent::Close => PortNews::Failed,
            SerialEvent::Data(data) => PortNews::Data(data.to_vec()),
            SerialEvent::Taken(bytes) => PortNews::Taken(bytes),
            SerialEvent::Lines(lines) => PortNews::Lines(lines),
            // Only the desktop opens ports.
            SerialEvent::Open(_) => return,
        };
        self.device_tells(id, serial.device, News::Port(news));
    }

    pub fn usb_tells(&self, id: u64, usb: Usb) {
        let news = News::Usb(usb.request, usb.what.into_owned());
        self.device_tells(id, usb.device, news);
    }

    fn device_tells(&self, id: u64, number: u8, news: News) {
        let list = self.list();
        let viewer = list.find(id);
        let mut devices = viewer.into_iter().flat_map(|v| &v.member.devices.devices);
        if let Some((_, Some(listener))) = devices.find(|(device, _)| device.number == number) {
            // The desktop may be about to end.
            let _ = listener.send(news);
        }
    }
}

fn clean(name: &str) -> String {
    let letters = name.chars().filter(|letter| !letter.is_control());
    letters.take(LONGEST_NAME).collect()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::tests::nobody;
    use super::*;
    use crate::desktop::client::Client;
    use crate::desktop::keys::Grant;

    #[test]
    fn only_the_owner_connects_devices_and_only_while_they_are_there() {
        let viewers = nobody();
        let (owner, _to_owner) = viewers.join(Grant::owner(), Client::default(), None);
        let guest = Grant::guest("Bo", fae_protocol::Access::Control).unwrap();
        let (guest, _to_guest) = viewers.join(guest, Client::default(), None);
        let device = Device {
            number: 2,
            name: "A board\n",
            vendor: 1,
            product: 2,
            kind: DeviceKind::SerialPort,
        };
        viewers.set_devices(guest.id, &[device]);
        assert!(viewers.devices().is_empty());
        viewers.set_devices(owner.id, &[device]);
        let [port] = &viewers.devices()[..] else {
            panic!("there is one");
        };
        assert_eq!((port.person, port.name.as_str()), (owner.id, "A board"));

        let mut news = viewers.listen_to_device(port);
        let data = Serial {
            device: 2,
            what: SerialEvent::Data(b"abc"),
        };
        viewers.port_tells(guest.id, &data);
        // It stays the same device.
        viewers.set_devices(owner.id, &[device]);
        viewers.port_tells(owner.id, &data);
        assert_eq!(
            news.try_recv(),
            Ok(News::Port(PortNews::Data(b"abc".to_vec())))
        );
        drop(owner);
        assert_eq!(
            news.try_recv(),
            Err(mpsc::error::TryRecvError::Disconnected)
        );
        assert!(viewers.devices().is_empty());
    }
}
