//! What programs find about USB devices, and what they send when they use one. Each file that a
//! program opens is a connection to Fae, and so is each request that it waits for. The numbers are
//! those of this computer.

use std::fs::Permissions;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// The name of the bus in the folders.
const BUS: &str = "250";

/// The most that can be in one transfer.
pub const LARGEST_TRANSFER: u32 = 16 << 20;

/// The size of [`UsbHello`], [`UsbRequest`] and [`UsbResult`] in bytes.
pub const USB_HELLO: usize = 8;
pub const USB_REQUEST: usize = 32;
pub const USB_RESULT: usize = 16;

/// What comes first. The answer is an `i32`: the number of the file, or an error below zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsbHello {
    pub device: u32,
    /// Zero if this is a new one. Then an `eventfd` comes with the answer. The program can't write to
    /// it until Fae reads from it, which says that something is done.
    pub file: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UsbWish {
    /// The data follows if it goes to the device.
    Transfer,
    /// The one with the same number. This has no result.
    Cancel,
    Claim,
    Release,
    Choose,
    Configure,
    Clear,
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsbRequest {
    pub what: UsbWish,
    /// Or the interface for `Choose`.
    pub endpoint: u8,
    /// An interface, a setting or a configuration.
    pub value: u8,
    pub length: u32,
    /// The program chooses it.
    pub number: u64,
    pub setup: [u8; 8],
}

/// The data follows if it comes from the device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsbResult {
    pub number: u64,
    /// Zero, or an error below it.
    pub status: i32,
    pub length: u32,
}

fn number(bytes: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(std::array::from_fn(|index| bytes[at + index]))
}

impl UsbHello {
    pub fn read(bytes: [u8; USB_HELLO]) -> Self {
        Self {
            device: number(&bytes, 0),
            file: number(&bytes, 4),
        }
    }
}

impl UsbRequest {
    /// None if this is something else.
    pub fn read(bytes: [u8; USB_REQUEST]) -> Option<Self> {
        use UsbWish::*;
        let all = [
            Transfer, Cancel, Claim, Release, Choose, Configure, Clear, Reset,
        ];
        Some(Self {
            what: *all.get(number(&bytes, 0) as usize)?,
            endpoint: number(&bytes, 4).try_into().ok()?,
            value: number(&bytes, 8).try_into().ok()?,
            length: number(&bytes, 12),
            number: u64::from_ne_bytes(std::array::from_fn(|index| bytes[16 + index])),
            setup: std::array::from_fn(|index| bytes[24 + index]),
        })
    }
}

impl UsbResult {
    pub fn write(self) -> [u8; USB_RESULT] {
        let mut bytes = [0; USB_RESULT];
        bytes[..8].copy_from_slice(&self.number.to_ne_bytes());
        bytes[8..12].copy_from_slice(&self.status.to_ne_bytes());
        bytes[12..].copy_from_slice(&self.length.to_ne_bytes());
        bytes
    }
}

/// What the files say about a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbAbout {
    /// That of the device, and then those of all its configurations.
    pub descriptors: Vec<u8>,
    /// The one that it is in, or zero.
    pub configuration: u8,
    /// In kilobits per second.
    pub speed: u32,
    pub manufacturer: String,
    pub product: String,
    pub serial_number: String,
}

/// How long the descriptor of a device is.
const DEVICE: usize = 18;

impl UsbAbout {
    /// Makes the files. `number` is the one in the name of the file that says that it is there, which
    /// has to come after this.
    pub fn write(&self, folder: &Path, number: u16) -> io::Result<()> {
        let Some((about, configurations)) = self.descriptors.split_first_chunk::<DEVICE>() else {
            return Err(io::Error::other("it says nothing about itself"));
        };
        let address = number - super::FIRST + 1;
        let own = folder.join(format!("devices/{BUS}-{address}"));
        std::fs::create_dir_all(&own)?;
        std::fs::create_dir_all(folder.join("bus").join(BUS))?;
        let node = node(folder, address);
        std::fs::write(&node, &self.descriptors)?;
        // The library knows it by this when a program has it open.
        std::fs::set_permissions(node, Permissions::from_mode(0o1600))?;
        std::fs::write(own.join("descriptors"), &self.descriptors)?;
        let word = |at: usize| u16::from_le_bytes([about[at], about[at + 1]]);
        let speed = match self.speed {
            1500 => "1.5".to_owned(),
            speed => (speed / 1000).to_string(),
        };
        let [class, subclass, protocol] = [about[4], about[5], about[6]];
        let mut files = vec![
            ("idVendor", format!("{:04x}", word(8))),
            ("idProduct", format!("{:04x}", word(10))),
            ("bcdDevice", format!("{:04x}", word(12))),
            ("version", format!("{:2x}.{:02x}", about[3], about[2])),
            ("bDeviceClass", format!("{class:02x}")),
            ("bDeviceSubClass", format!("{subclass:02x}")),
            ("bDeviceProtocol", format!("{protocol:02x}")),
            ("bMaxPacketSize0", about[7].to_string()),
            ("bNumConfigurations", about[17].to_string()),
            ("busnum", BUS.to_owned()),
            ("devnum", address.to_string()),
            ("devpath", address.to_string()),
            ("speed", speed),
            ("manufacturer", self.manufacturer.clone()),
            ("product", self.product.clone()),
            ("serial", self.serial_number.clone()),
        ];
        if let Some(now) = find(configurations, self.configuration) {
            files.extend([
                ("bNumInterfaces", format!("{:2}", now[4])),
                ("bConfigurationValue", now[5].to_string()),
                ("bmAttributes", format!("{:02x}", now[7])),
            ]);
        }
        for (name, text) in files {
            // Devices don't have to have names.
            if !text.is_empty() {
                std::fs::write(own.join(name), text + "\n")?;
            }
        }
        Ok(())
    }

    /// Takes them away again.
    pub fn remove(folder: &Path, number: u16) {
        let address = number - super::FIRST + 1;
        // The desktop may have ended, and its folder is gone.
        let _ = std::fs::remove_dir_all(folder.join(format!("devices/{BUS}-{address}")));
        let _ = std::fs::remove_file(node(folder, address));
    }
}

fn node(folder: &Path, address: u16) -> std::path::PathBuf {
    folder.join(format!("bus/{BUS}/{address:03}"))
}

/// The first descriptor of the configuration with this number.
fn find(mut configurations: &[u8], number: u8) -> Option<&[u8]> {
    while configurations.len() >= 9 {
        if configurations[5] == number {
            return Some(configurations);
        }
        let length = u16::from_le_bytes([configurations[2], configurations[3]]);
        configurations = configurations.get(usize::from(length.max(9))..)?;
    }
    None
}
