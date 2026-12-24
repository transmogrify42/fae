//! How programs on Linux talk about 3D mice with a service named spacenavd. The desktop answers in
//! its place, and Fae's client on Linux asks the real one.

/// Programs look for the service at what this variable says, or else there.
pub const VARIABLE: &str = "SPNAV_SOCKET";
pub const USUAL: &str = "/var/run/spnav.sock";

/// Everything after the first exchange is eight numbers, as this computer writes them: what it is,
/// and seven about it.
pub type Packet = [i32; 8];

pub const PACKET: usize = size_of::<Packet>();

/// How far it is pushed and turned, and how many milliseconds ago the last was.
pub const MOVED: i32 = 0;
/// With the number of the button.
pub const PRESSED: i32 = 1;
pub const RELEASED: i32 = 2;
/// A device has come or gone.
pub const DEVICE: i32 = 3;

/// What programs ask, always with this mark in the upper half. The answer has the same.
pub const MARK: i32 = 0x7faa_0000;
/// The first, alone, with a version. Programs that don't send this only ever say how fast everything
/// should be, as a floating point number.
pub const VERSION: i32 = MARK | 0x5500;
pub const SET_NAME: i32 = 0x1000;
pub const SET_SPEED: i32 = 0x1001;
pub const GET_SPEED: i32 = 0x1002;
/// A bit for each kind of news.
pub const SET_WANTED: i32 = 0x1003;
pub const GET_WANTED: i32 = 0x1004;
pub const GET_NAME: i32 = 0x2000;
pub const GET_AXES: i32 = 0x2002;
pub const GET_BUTTONS: i32 = 0x2003;
/// The vendor and the product.
pub const GET_USB: i32 = 0x2004;

pub fn read(bytes: [u8; PACKET]) -> Packet {
    let (numbers, _) = bytes.as_chunks();
    std::array::from_fn(|at| i32::from_ne_bytes(numbers[at]))
}

pub fn write(packet: Packet) -> [u8; PACKET] {
    let mut bytes = [0; PACKET];
    for (to, number) in bytes.as_chunks_mut().0.iter_mut().zip(packet) {
        *to = number.to_ne_bytes();
    }
    bytes
}
