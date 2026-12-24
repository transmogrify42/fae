//! What programs find about USB devices, and what they send when they use one. Each file that a
//! program opens is a connection to Fae, and so is each request that it waits for. The numbers are
//! those of this computer.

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
