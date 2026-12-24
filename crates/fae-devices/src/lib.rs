//! Devices for programs on Linux that need no kernel module and no root. Programs load [`LIBRARY`]
//! with LD_PRELOAD. When they open one of the devices, they talk to a socket of Fae's instead, and
//! everything else works as before.

mod usb;
#[cfg(target_os = "linux")]
mod usb_files;

pub use usb::{
    LARGEST_TRANSFER, USB_HELLO, USB_REQUEST, USB_RESULT, UsbAbout, UsbHello, UsbRequest,
    UsbResult, UsbWish,
};

use std::ffi::OsString;
use std::path::Path;

/// The library's contents.
#[cfg(target_os = "linux")]
pub const LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/devices.so"));

/// The variable with the number of the camera and its socket.
pub const CAMERA: &str = "FAE_CAMERA";

/// The variable with the folder of the gamepads and their socket.
pub const GAMEPADS: &str = "FAE_GAMEPADS";

/// The variable with the folder of the security keys and their socket. Its type is `SOCK_SEQPACKET`:
/// first comes the key's number in four bytes, and then packets as they go to and from the key.
pub const KEYS: &str = "FAE_KEYS";

/// The variable with the folder of the serial ports and their socket. Its type is `SOCK_SEQPACKET`
/// too, and [`PortRequest`] says what goes through it. The file about each port has the text of
/// [`about_port`].
pub const SERIAL: &str = "FAE_SERIAL";

/// The variable with the folder of the USB devices and their socket. The folder has a file for each,
/// and what [`UsbAbout`] writes.
pub const USB: &str = "FAE_USB";

/// The number of the first device of each kind in its name, and the most of each.
/// Computers don't have as many devices themselves.
pub const FIRST: u16 = 500;
pub const MOST: u16 = 16;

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

/// What programs need in [`CAMERA`].
pub fn camera(device: u32, socket: &Path) -> OsString {
    join(device.to_string().into(), socket)
}

/// What programs need in [`GAMEPADS`], [`KEYS`], [`SERIAL`] and [`USB`]. For each device, the folder has
/// a file with its name: `event`, `hidraw`, `ttyUSB` or `usb`, and a number.
pub fn offered(folder: &Path, socket: &Path) -> OsString {
    join(folder.into(), socket)
}

fn join(mut text: OsString, socket: &Path) -> OsString {
    text.push(":");
    text.push(socket);
    text
}

/// What goes through the socket of a gamepad, in both directions, like the kernel's
/// `input_event`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    /// Programs only see when it happened. For [`SHAKES`], this is how long, in milliseconds.
    pub micros: u64,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// The first event from a program. The code is the gamepad's number. The value is one if the program
/// opened it by its older kind of name, `js`, and expects the kernel's `js_event` from then on.
pub const IS: u16 = 0x101;

/// A program has prepared a way to shake the gamepad. The code is its number, and the value has
/// the strengths of the slow motor in the upper half, and of the fast one in the lower.
pub const SHAKES: u16 = 0x102;

/// What a program asks about a serial port, once for each connection. The answer is an `i32`: a number
/// that isn't negative, or one of the system's errors below zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PortRequest {
    /// The program's end of the terminal comes with the answer.
    Open,
    /// The answer comes once everything that the program has written before is read.
    Set { what: PortSettings, speed: u32 },
    /// Gets the settings back.
    Get,
    /// Turns those in `which` on or off. The lines are in the order of DTR, RTS and a break, from the
    /// lowest bit.
    SetLines { which: u8, on: u8 },
    /// The same lines, and from the ninth bit CTS, DSR, RI and CD.
    GetLines,
}

/// The lowest four bits are how many there are in each character. The others are the constants here.
pub type PortSettings = u32;

pub const TWO_STOPS: PortSettings = 1 << 4;
pub const ODD: PortSettings = 1 << 5;
pub const EVEN: PortSettings = 1 << 6;
pub const SOFTWARE: PortSettings = 1 << 7;
pub const HARDWARE: PortSettings = 1 << 8;

/// The size of [`PortRequest`] in bytes, with the port's number.
pub const PORT_REQUEST: usize = 16;

impl PortRequest {
    /// Returns it with the port's number. None if this is something else.
    pub fn read(bytes: [u8; PORT_REQUEST]) -> Option<(u32, Self)> {
        let (numbers, _) = bytes.as_chunks();
        let [port, what, first, second] = [0, 1, 2, 3].map(|at| u32::from_ne_bytes(numbers[at]));
        let request = match what {
            0 => Self::Open,
            1 => Self::Set {
                what: first,
                speed: second,
            },
            2 => Self::Get,
            3 => Self::SetLines {
                which: first.try_into().ok()?,
                on: second.try_into().ok()?,
            },
            4 => Self::GetLines,
            _ => return None,
        };
        Some((port, request))
    }
}

/// What the file about a serial port says. The first numbers are those that the kernel has for its
/// terminal.
pub fn about_port((major, minor): (u32, u32), vendor: u16, product: u16, name: &str) -> String {
    format!("{major}:{minor} {vendor:x}:{product:x} {name}")
}

/// The size of [`Event`] in bytes.
pub const EVENT: usize = 24;

const SECOND: u64 = 1_000_000;

impl Event {
    pub fn read(bytes: [u8; EVENT]) -> Self {
        let long = |at: usize| u64::from_ne_bytes(std::array::from_fn(|i| bytes[at + i]));
        let short = |at: usize| u16::from_ne_bytes([bytes[at], bytes[at + 1]]);
        Self {
            micros: long(0).wrapping_mul(SECOND).wrapping_add(long(8)),
            kind: short(16),
            code: short(18),
            value: i32::from_ne_bytes(std::array::from_fn(|i| bytes[20 + i])),
        }
    }

    pub fn write(self, to: &mut Vec<u8>) {
        to.extend((self.micros / SECOND).to_ne_bytes());
        to.extend((self.micros % SECOND).to_ne_bytes());
        to.extend(self.kind.to_ne_bytes());
        to.extend(self.code.to_ne_bytes());
        to.extend(self.value.to_ne_bytes());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::ffi::{CStr, c_char, c_void};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::mem::transmute;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use std::os::unix::net::UnixListener;
    use std::process::Command;
    use std::{env, fs};

    /// Numbers that no computer has.
    const VIDEO: u32 = 57;
    const PAD: u16 = FIRST + 7;

    /// This runs itself again, with the library.
    #[test]
    fn programs_find_devices() {
        if env::var_os(CAMERA).is_some() {
            find_camera();
            find_gamepad();
            find_with_udev();
            return;
        }
        let folder = env::temp_dir().join(format!("fae-devices-{}", std::process::id()));
        let names = folder.join("input");
        fs::create_dir_all(&names).unwrap();
        fs::write(names.join(format!("event{PAD}")), "").unwrap();
        let (library, socket) = (folder.join("devices.so"), folder.join("camera"));
        fs::write(&library, LIBRARY).unwrap();
        let _camera = UnixListener::bind(&socket).unwrap();
        let pads = folder.join("gamepads");
        let listener = UnixListener::bind(&pads).unwrap();
        std::thread::spawn(move || serve_gamepad(&listener));
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", "tests::programs_find_devices"])
            .env("LD_PRELOAD", &library)
            .env(CAMERA, camera(VIDEO, &socket))
            .env(GAMEPADS, offered(&names, &pads))
            .output()
            .unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    fn find_camera() {
        let path = format!("/dev/video{VIDEO}");
        let about = fs::metadata(&path).unwrap();
        assert!(about.file_type().is_char_device());
        assert_eq!(about.rdev(), libc::makedev(81, VIDEO));
        for folder in ["/dev", "/sys/class/video4linux"] {
            let name = format!("video{VIDEO}");
            let mut devices = fs::read_dir(folder).unwrap();
            assert!(devices.any(|device| device.unwrap().file_name() == name.as_str()));
        }

        // The kernel calls this VIDIOC_QUERYCAP. The name is after the driver's, in 32 bytes.
        let about: [u8; 104] = ask(&File::open(&path).unwrap(), 0x8068_5600);
        assert!(about[16..].starts_with(b"Your camera\0"));
    }

    fn find_gamepad() {
        let path = format!("/dev/input/event{PAD}");
        assert!(fs::metadata(&path).unwrap().file_type().is_char_device());
        assert!(fs::metadata("/dev/input/event508").is_err());
        let devices = fs::read_dir("/dev/input").unwrap();
        let names: Vec<_> = devices.map(|one| one.unwrap().file_name()).collect();
        assert_eq!(names, [format!("event{PAD}").as_str()]);

        let options = &mut File::options();
        let mut pad = options.read(true).write(true).open(&path).unwrap();
        // EVIOCGNAME, and EVIOCGBIT for the axes.
        assert!(ask::<64>(&pad, 0x8040_4506).starts_with(b"Your gamepad\0"));
        assert_eq!(ask::<8>(&pad, 0x8008_4523), [0x3f, 0, 3, 0, 0, 0, 0, 0]);
        let press = PRESS;
        let mut bytes = [0; EVENT];
        pad.read_exact(&mut bytes).unwrap();
        assert_eq!(Event::read(bytes), press);
        // EVIOCSFF, with 300 ms of both motors.
        let mut effect = [0_u16; 24];
        (effect[0], effect[1], effect[5]) = (0x50, u16::MAX, 300);
        (effect[8], effect[9]) = (0xc000, 0x4000);
        // SAFETY: it reads and writes this one, which is as large as the kernel's `ff_effect`.
        let result = unsafe { libc::ioctl(pad.as_raw_fd(), 0x4030_4580, effect.as_mut_ptr()) };
        assert_eq!((result, effect[1]), (0, 0));
        // It comes back.
        pad.read_exact(&mut bytes).unwrap();
        let shakes = Event {
            micros: 300,
            kind: SHAKES,
            code: 0,
            value: 0xc000_4000_u32 as i32,
        };
        assert_eq!(Event::read(bytes), shakes);
        pad.write_all(&bytes).unwrap();
    }

    /// Browsers look for devices like this.
    fn find_with_udev() {
        // SAFETY: these are the types that libudev's header gives them.
        unsafe {
            let library = libc::dlopen(c"libudev.so.1".as_ptr(), libc::RTLD_NOW);
            if library.is_null() {
                eprintln!("There is no libudev here.");
                return;
            }
            type New = extern "C" fn() -> *mut c_void;
            type Find = extern "C" fn(*mut c_void, c_char, libc::dev_t) -> *mut c_void;
            type Parent = extern "C" fn(*mut c_void) -> *mut c_void;
            type Text = extern "C" fn(*mut c_void) -> *const c_char;
            type Value = extern "C" fn(*mut c_void, *const c_char) -> *const c_char;
            let get = |name: &CStr| libc::dlsym(library, name.as_ptr());
            let new: New = transmute(get(c"udev_new"));
            let find: Find = transmute(get(c"udev_device_new_from_devnum"));
            let parent: Parent = transmute(get(c"udev_device_get_parent"));
            let node: Text = transmute(get(c"udev_device_get_devnode"));
            let value: Value = transmute(get(c"udev_device_get_sysattr_value"));
            let pad = find(new(), b'c' as _, libc::makedev(13, 64 + u32::from(PAD)));
            let path = CStr::from_ptr(node(pad)).to_str().unwrap();
            assert_eq!(path, format!("/dev/input/event{PAD}"));
            let name = CStr::from_ptr(value(parent(pad), c"name".as_ptr()));
            assert_eq!(name, c"Your gamepad");
        }
    }

    const PRESS: Event = Event {
        micros: 7_000_001,
        kind: 1,
        code: 0x130,
        value: 1,
    };

    fn serve_gamepad(listener: &UnixListener) {
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = [0; EVENT];
        stream.read_exact(&mut bytes).unwrap();
        let first = Event::read(bytes);
        assert_eq!((first.kind, first.code), (IS, PAD));
        let mut press = Vec::new();
        PRESS.write(&mut press);
        stream.write_all(&press).unwrap();
        stream.read_exact(&mut bytes).unwrap();
        stream.write_all(&bytes).unwrap();
        // It stays open until the program ends.
        let _ = stream.read(&mut bytes);
    }

    fn ask<const LENGTH: usize>(device: &File, what: u32) -> [u8; LENGTH] {
        let mut about = [0; LENGTH];
        // SAFETY: it writes as much as this has room for.
        let result = unsafe { libc::ioctl(device.as_raw_fd(), what as _, about.as_mut_ptr()) };
        assert!(result >= 0);
        about
    }
}
