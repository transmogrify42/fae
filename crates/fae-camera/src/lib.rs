//! A camera for programs on Linux that needs no kernel module and no root. Programs load
//! [`LIBRARY`] with LD_PRELOAD. When they open the device with its number, they talk to the socket that
//! FAE_CAMERA names, and everything else works as before.

#![cfg(target_os = "linux")]

use std::ffi::OsString;
use std::path::Path;

/// The library's contents.
pub const LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/camera.so"));

/// The variable with the number of the device and the socket.
pub const VARIABLE: &str = "FAE_CAMERA";

/// The size of `Wish` in bytes.
pub const WISH: usize = 4;

/// The largest picture that a program can ask for.
pub const LARGEST: (u16, u16) = (1920, 1080);

/// What a program sends when it starts to film: how large the pictures should be. It connects again
/// when it stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wish {
    pub width: u16,
    pub height: u16,
}

impl Wish {
    /// None if no picture can have this size.
    pub fn read(bytes: [u8; WISH]) -> Option<Self> {
        let [a, b, c, d] = bytes;
        let (width, height) = (u16::from_ne_bytes([a, b]), u16::from_ne_bytes([c, d]));
        let is_right = |side, most| side >= 16 && side <= most && side % 2 == 0;
        (is_right(width, LARGEST.0) && is_right(height, LARGEST.1))
            .then_some(Self { width, height })
    }

    /// How large each picture is in bytes: all of Y, U and V, one after the other, in 4:2:0.
    pub fn bytes(self) -> usize {
        usize::from(self.width) * usize::from(self.height) * 3 / 2
    }
}

/// What programs need in [`VARIABLE`].
pub fn variable(device: u32, socket: &Path) -> OsString {
    let mut text = OsString::from(format!("{device}:"));
    text.push(socket);
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use std::os::unix::net::UnixListener;
    use std::process::Command;
    use std::{env, fs};

    /// One that no computer has.
    const NUMBER: u32 = 57;

    /// This runs itself again, with the library.
    #[test]
    fn programs_find_a_camera() {
        if env::var_os(VARIABLE).is_some() {
            find_camera();
            return;
        }
        let folder = env::temp_dir().join(format!("fae-camera-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let (library, socket) = (folder.join("camera.so"), folder.join("camera"));
        fs::write(&library, LIBRARY).unwrap();
        let _listener = UnixListener::bind(&socket).unwrap();
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", "tests::programs_find_a_camera"])
            .env("LD_PRELOAD", &library)
            .env(VARIABLE, variable(NUMBER, &socket))
            .output()
            .unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    fn find_camera() {
        let path = format!("/dev/video{NUMBER}");
        let about = fs::metadata(&path).unwrap();
        assert!(about.file_type().is_char_device());
        assert_eq!(about.rdev(), libc::makedev(81, NUMBER));
        let mut devices = fs::read_dir("/dev").unwrap();
        assert!(devices.any(|device| device.unwrap().path() == Path::new(&path)));

        let camera = fs::File::open(&path).unwrap();
        // The kernel calls this VIDIOC_QUERYCAP. The name is after the driver's, in 32 bytes.
        const ABOUT: libc::c_ulong = 0x8068_5600;
        let mut about = [0_u8; 104];
        // SAFETY: it writes as much as this has room for.
        let result = unsafe { libc::ioctl(camera.as_raw_fd(), ABOUT as _, about.as_mut_ptr()) };
        assert_eq!(result, 0);
        assert!(about[16..].starts_with(b"Your camera\0"));
    }
}
