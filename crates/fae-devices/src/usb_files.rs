//! The files about USB devices, as Linux has them.

use super::{FIRST, UsbAbout};
use std::fs::Permissions;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// The name of the bus in the folders.
const BUS: &str = "250";

/// How long the descriptor of a device is.
const DEVICE: usize = 18;

impl UsbAbout {
    /// Makes the files. `number` is the one in the name of the file that says that it is there, which
    /// has to come after this.
    pub fn write(&self, folder: &Path, number: u16) -> io::Result<()> {
        let Some((about, configurations)) = self.descriptors.split_first_chunk::<DEVICE>() else {
            return Err(io::Error::other("it says nothing about itself"));
        };
        let address = number - FIRST + 1;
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
        let address = number - FIRST + 1;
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
