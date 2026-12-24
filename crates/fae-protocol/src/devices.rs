//! Devices of people's own computers, for programs in the desktop.

use crate::messages_capnp::{FlowControl as WireFlow, Parity as WireParity};
use crate::messages_capnp::{device, serial, serial_settings, usb_device};
use capnp::Error;

/// One that a person has connected to the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Device<'a> {
    /// It stays the same while the device is connected.
    pub number: u8,
    pub name: &'a str,
    /// The numbers from USB, or zero.
    pub vendor: u16,
    pub product: u16,
    pub kind: DeviceKind<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind<'a> {
    SerialPort,
    Usb(UsbDevice<'a>),
}

/// Programs talk to it themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbDevice<'a> {
    /// That of the device, and then those of all its configurations.
    pub descriptors: &'a [u8],
    /// The one that it is in, or zero.
    pub configuration: u8,
    /// In kilobits per second.
    pub speed: u32,
    pub manufacturer: &'a str,
    pub serial_number: &'a str,
}

/// Something that happens at a serial port. The person's client does it in this order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Serial<'a> {
    pub device: u8,
    pub what: SerialEvent<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SerialEvent<'a> {
    /// To the client, also when the settings change. The answer is `Lines`.
    Open(SerialSettings),
    /// To the client. To the desktop, it says that this can't be opened.
    Close,
    Data(&'a [u8]),
    /// To the desktop: how many bytes the port has sent since the last time.
    Taken(u32),
    /// Those that are on. To the client, from [`DTR`], [`RTS`] and [`BREAK`]. To the desktop, from
    /// [`CTS`], [`DSR`], [`RI`] and [`CD`].
    Lines(u8),
}

pub const DTR: u8 = 1;
pub const RTS: u8 = 2;
pub const BREAK: u8 = 4;

pub const CTS: u8 = 1;
pub const DSR: u8 = 2;
pub const RI: u8 = 4;
pub const CD: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SerialSettings {
    /// In bits per second.
    pub speed: u32,
    /// In each character, from 5 to 8.
    pub bits: u8,
    /// 1 or 2.
    pub stop_bits: u8,
    pub parity: Parity,
    pub flow: FlowControl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parity {
    None,
    Odd,
    Even,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowControl {
    None,
    /// With the characters XON and XOFF.
    Software,
    /// With RTS and CTS.
    Hardware,
}

impl<'a> Device<'a> {
    /// None if this version doesn't know what it is.
    pub(crate) fn read(device: device::Reader<'a>) -> Result<Option<Self>, Error> {
        let kind = match device.which() {
            Ok(device::Which::SerialPort(())) => DeviceKind::SerialPort,
            Ok(device::Which::Usb(usb)) => DeviceKind::Usb(UsbDevice::read(usb?)?),
            Err(_) => return Ok(None),
        };
        Ok(Some(Self {
            number: device.get_number(),
            name: device.get_name()?.to_str()?,
            vendor: device.get_vendor(),
            product: device.get_product(),
            kind,
        }))
    }

    pub(crate) fn write(&self, mut to: device::Builder) {
        to.set_number(self.number);
        to.set_name(self.name);
        to.set_vendor(self.vendor);
        to.set_product(self.product);
        match self.kind {
            DeviceKind::SerialPort => to.set_serial_port(()),
            DeviceKind::Usb(usb) => usb.write(to.init_usb()),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        let more = match self.kind {
            DeviceKind::SerialPort => 0,
            DeviceKind::Usb(usb) => {
                usb.descriptors.len() + usb.manufacturer.len() + usb.serial_number.len()
            }
        };
        self.name.len() + more + 64
    }
}

impl<'a> UsbDevice<'a> {
    fn read(from: usb_device::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            descriptors: from.get_descriptors()?,
            configuration: from.get_configuration(),
            speed: from.get_speed(),
            manufacturer: from.get_manufacturer()?.to_str()?,
            serial_number: from.get_serial_number()?.to_str()?,
        })
    }

    fn write(self, mut to: usb_device::Builder) {
        to.set_descriptors(self.descriptors);
        to.set_configuration(self.configuration);
        to.set_speed(self.speed);
        to.set_manufacturer(self.manufacturer);
        to.set_serial_number(self.serial_number);
    }
}

impl<'a> Serial<'a> {
    /// None if this version doesn't know what happens.
    pub(crate) fn read(serial: serial::Reader<'a>) -> Result<Option<Self>, Error> {
        use serial::Which;
        let what = match serial.which() {
            Ok(Which::Open(settings)) => SerialEvent::Open(SerialSettings::read(settings?)?),
            Ok(Which::Close(())) => SerialEvent::Close,
            Ok(Which::Data(data)) => SerialEvent::Data(data?),
            Ok(Which::Taken(bytes)) => SerialEvent::Taken(bytes),
            Ok(Which::Lines(lines)) => SerialEvent::Lines(lines),
            Err(_) => return Ok(None),
        };
        let device = serial.get_device();
        Ok(Some(Self { device, what }))
    }

    pub(crate) fn write(&self, mut to: serial::Builder) {
        to.set_device(self.device);
        match self.what {
            SerialEvent::Open(settings) => settings.write(to.init_open()),
            SerialEvent::Close => to.set_close(()),
            SerialEvent::Data(data) => to.set_data(data),
            SerialEvent::Taken(bytes) => to.set_taken(bytes),
            SerialEvent::Lines(lines) => to.set_lines(lines),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self.what {
            SerialEvent::Data(data) => data.len(),
            _ => 0,
        }
    }
}

impl SerialSettings {
    fn read(settings: serial_settings::Reader) -> Result<Self, Error> {
        Ok(Self {
            speed: settings.get_speed(),
            bits: settings.get_bits(),
            stop_bits: settings.get_stop_bits(),
            parity: match settings.get_parity()? {
                WireParity::None => Parity::None,
                WireParity::Odd => Parity::Odd,
                WireParity::Even => Parity::Even,
            },
            flow: match settings.get_flow()? {
                WireFlow::None => FlowControl::None,
                WireFlow::Software => FlowControl::Software,
                WireFlow::Hardware => FlowControl::Hardware,
            },
        })
    }

    fn write(self, mut to: serial_settings::Builder) {
        to.set_speed(self.speed);
        to.set_bits(self.bits);
        to.set_stop_bits(self.stop_bits);
        to.set_parity(match self.parity {
            Parity::None => WireParity::None,
            Parity::Odd => WireParity::Odd,
            Parity::Even => WireParity::Even,
        });
        to.set_flow(match self.flow {
            FlowControl::None => WireFlow::None,
            FlowControl::Software => WireFlow::Software,
            FlowControl::Hardware => WireFlow::Hardware,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ToClient, ToServer, receive};

    #[tokio::test]
    async fn everything_at_a_serial_port_arrives() {
        let settings = SerialSettings {
            speed: 115_200,
            bits: 7,
            stop_bits: 2,
            parity: Parity::Even,
            flow: FlowControl::Hardware,
        };
        for what in [
            SerialEvent::Open(settings),
            SerialEvent::Close,
            SerialEvent::Data(b"hello"),
            SerialEvent::Taken(5),
            SerialEvent::Lines(DTR | RTS),
        ] {
            let serial = Serial { device: 3, what };
            let sent = ToClient::Serial(serial).to_bytes();
            let received = receive(&mut &sent[..]).await.unwrap().unwrap();
            let expected = Some(ToClient::Serial(serial));
            assert_eq!(received.to_client().unwrap(), expected);
            let sent = ToServer::Serial(serial).to_bytes();
            let received = receive(&mut &sent[..]).await.unwrap().unwrap();
            let expected = Some(ToServer::Serial(serial));
            assert_eq!(received.to_server().unwrap(), expected);
        }
    }
}
