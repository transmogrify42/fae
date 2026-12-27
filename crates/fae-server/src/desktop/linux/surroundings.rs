//! What Fae gives to the programs in a desktop of its own besides the picture: sound, printers and
//! the devices of the people who are connected.

use super::camera::Camera;
use super::cards::Cards;
use super::connections::Controllers;
use super::devices;
use super::gamepads::{Gamepads, Offered};
use super::monitors;
use super::mouse3d::{self, Mice};
use super::printing::Printing;
use super::records::Record;
use super::security_keys::SecurityKeys;
use super::serial_ports::SerialPorts;
use super::sound::Sound;
use super::usb_devices::UsbDevices;
use super::viewers::Viewers;
use std::process::Command;

/// Each ends when it is dropped. None if it can't start, because the others still work then.
pub struct Surroundings {
    _sound: Option<Sound>,
    _printing: Option<Printing>,
    _camera: Option<Camera>,
    _cards: Option<Cards>,
    _keys: Option<SecurityKeys>,
    _ports: Option<SerialPorts>,
    _usb: Option<UsbDevices>,
    _mouse3d: Option<mouse3d::Offered>,
    _gamepads: Option<Offered>,
}

impl Surroundings {
    /// Everything that `command` starts finds them.
    pub fn start(command: &mut Command, record: &Record, viewers: &Viewers) -> (Self, Controllers) {
        let folder = &record.folder;
        if let Err(reason) = monitors::prepare(command, folder) {
            log!("The desktop can ask about new monitors: {reason}");
        }
        let sound = Sound::start(folder, viewers.clone());
        match &sound {
            Ok(sound) => drop(command.env("PULSE_SERVER", sound.server())),
            Err(reason) => log!("This desktop has no sound: {reason}"),
        }
        let printing = Printing::start(folder, viewers.clone());
        match &printing {
            Ok(printing) => drop(command.env("CUPS_SERVER", printing.server())),
            Err(reason) => log!("Apps can't print on people's own computers: {reason}"),
        }
        let camera = Camera::start(folder, viewers.clone());
        match &camera {
            Ok(camera) => camera.prepare(command),
            Err(reason) => log!("Apps have no camera: {reason}"),
        }
        let cards = Cards::start(folder, viewers.clone());
        match &cards {
            Ok(cards) => cards.prepare(command),
            Err(reason) => log!("Apps have no smart cards: {reason}"),
        }
        let keys = SecurityKeys::start(folder, viewers.clone());
        match &keys {
            Ok(keys) => keys.prepare(command),
            Err(reason) => log!("Apps have no security keys: {reason}"),
        }
        let ports = SerialPorts::start(folder, viewers.clone());
        match &ports {
            Ok(ports) => ports.prepare(command),
            Err(reason) => log!("Apps have no serial ports: {reason}"),
        }
        let usb = UsbDevices::start(folder, viewers.clone());
        match &usb {
            Ok(usb) => usb.prepare(command),
            Err(reason) => log!("Apps have no USB devices: {reason}"),
        }
        let gamepads = Gamepads::new(folder);
        let offered = gamepads.offer(folder, viewers.clone());
        match &offered {
            Ok(offered) => offered.prepare(command),
            Err(reason) => log!("Apps have no gamepads: {reason}"),
        }
        let mice = Mice::new();
        let mouse3d = mice.offer(folder);
        match &mouse3d {
            Ok(mouse3d) => mouse3d.prepare(command),
            Err(reason) => log!("Apps have no 3D mouse: {reason}"),
        }
        if let Err(reason) = devices::prepare(command, folder) {
            log!("Apps have no camera and no gamepads: {reason}");
        }
        let all = Self {
            _sound: sound.ok(),
            _printing: printing.ok(),
            _camera: camera.ok(),
            _cards: cards.ok(),
            _keys: keys.ok(),
            _ports: ports.ok(),
            _usb: usb.ok(),
            _mouse3d: mouse3d.ok(),
            _gamepads: offered.ok(),
        };
        (all, Controllers { gamepads, mice })
    }
}
