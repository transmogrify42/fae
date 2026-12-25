//! Writes the headers of an H.264 video. Most drivers leave that to the program.

/// How many bits the counters of pictures have.
pub const COUNTER_BITS: u32 = 8;

/// The quantizer that each picture's own is relative to.
pub const QUANTIZER: u8 = 26;

/// The kinds of parts that a video has.
const CHANGES: u8 = 1;
const WHOLE: u8 = 5;
const SEQUENCE: u8 = 7;
const PICTURE: u8 = 8;

/// A picture's place in the video.
#[derive(Debug, Clone, Copy, Default)]
pub struct Place {
    /// How many pictures came since the last whole one. That is 0 itself.
    pub number: u32,
    /// How many whole pictures there were.
    pub whole: u16,
}

impl Place {
    /// Where a picture goes after `last`, which `after` has made.
    pub fn next(last: Option<Self>, whole: bool) -> Self {
        match last {
            Some(place) if !whole => place,
            last => Self {
                number: 0,
                whole: last.map_or(0, |last| last.whole.wrapping_add(1)),
            },
        }
    }

    /// The place of the picture that is based on this one.
    pub fn after(self) -> Self {
        Self {
            // Never 0 again by itself, because that is a whole picture.
            number: self.number.checked_add(1).unwrap_or(1 << COUNTER_BITS),
            ..self
        }
    }

    /// The number as the video has it.
    pub fn counter(self) -> u16 {
        (self.number % (1 << COUNTER_BITS)) as u16
    }

    /// The same for the order of pictures, which counts half pictures.
    pub fn order(self) -> u16 {
        (self.number.wrapping_mul(2) % (1 << COUNTER_BITS)) as u16
    }

    /// Two whole pictures in a row need different numbers.
    pub fn whole_number(self) -> u16 {
        self.whole % 2
    }
}

/// How many blocks of 16 pixels cover this many.
pub fn blocks(pixels: u16) -> u16 {
    pixels.div_ceil(16)
}

/// What a decoder has to manage: 4096x2304 with 60 pictures per second, or more.
pub fn level(width: u16, height: u16) -> u8 {
    let blocks = u32::from(blocks(width)) * u32::from(blocks(height));
    if blocks <= 36_864 { 52 } else { 62 }
}

/// Describes all pictures. Both sides have to be even.
pub fn all(width: u16, height: u16) -> Vec<u8> {
    let mut bits = Bits::new(3, SEQUENCE);
    // High profile.
    bits.put(100, 8);
    bits.put(0, 8);
    bits.put(level(width, height).into(), 8);
    bits.number(0);
    // 4:2:0, with 8 bits for each value.
    bits.number(1);
    bits.number(0);
    bits.number(0);
    bits.put(0, 2);
    bits.number(COUNTER_BITS - 4);
    bits.number(0);
    bits.number(COUNTER_BITS - 4);
    // Pictures only need the one before.
    bits.number(1);
    bits.put(0, 1);
    let (across, down) = (blocks(width), blocks(height));
    bits.number(u32::from(across) - 1);
    bits.number(u32::from(down) - 1);
    bits.put(0b11, 2);
    // What to leave out on the right and at the bottom, in steps of two pixels.
    let right = (across * 16 - width) / 2;
    let bottom = (down * 16 - height) / 2;
    let is_cut = right > 0 || bottom > 0;
    bits.put(is_cut.into(), 1);
    if is_cut {
        for side in [0, right, 0, bottom] {
            bits.number(side.into());
        }
    }
    bits.put(1, 1);
    // No shape of the pixels and no overscan, but BT.709 color with limited range.
    bits.put(0, 2);
    bits.put(1, 1);
    bits.put(5, 3);
    bits.put(0b01, 2);
    for _ in 0..3 {
        bits.put(1, 8);
    }
    // No place of the colors, no times and no buffers.
    bits.put(0, 5);
    // Decoders never have to wait for a later picture.
    bits.put(0b11, 2);
    for value in [0, 0, 15, 15, 0, 1] {
        bits.number(value);
    }
    bits.end();

    bits.start(3, PICTURE);
    bits.number(0);
    bits.number(0);
    // Arithmetic coding.
    bits.put(0b10, 2);
    for _ in 0..3 {
        bits.number(0);
    }
    bits.put(0, 3);
    bits.signed(i32::from(QUANTIZER) - 26);
    bits.signed(0);
    bits.signed(0);
    // Each picture says how its blocks are smoothed. Blocks of 8 pixels are possible.
    bits.put(0b100, 3);
    bits.put(0b10, 2);
    bits.signed(0);
    bits.end();
    bits.bytes
}

/// The start of a picture, and how many bits it has. The blocks follow without a gap.
pub fn picture(place: Place, quantizer: u8) -> (Vec<u8>, u32) {
    let is_whole = place.number == 0;
    let mut bits = Bits::new(3, if is_whole { WHOLE } else { CHANGES });
    bits.number(0);
    bits.number(if is_whole { 7 } else { 5 });
    bits.number(0);
    bits.put(place.counter().into(), COUNTER_BITS);
    if is_whole {
        bits.number(place.whole_number().into());
    }
    bits.put(place.order().into(), COUNTER_BITS);
    if is_whole {
        bits.put(0, 2);
    } else {
        // The usual order of references, and they are forgotten as usual.
        bits.put(0, 3);
        bits.number(0);
    }
    bits.signed(i32::from(quantizer) - i32::from(QUANTIZER));
    for _ in 0..3 {
        bits.number(0);
    }
    bits.take()
}

/// Puts values of any length after each other.
struct Bits {
    bytes: Vec<u8>,
    /// Not in `bytes` yet, because it isn't a whole byte.
    rest: u8,
    used: u32,
    /// How many of the last bytes are zero.
    zeros: u8,
}

impl Bits {
    fn new(importance: u8, kind: u8) -> Self {
        let mut bits = Self {
            bytes: Vec::new(),
            rest: 0,
            used: 0,
            zeros: 0,
        };
        bits.start(importance, kind);
        bits
    }

    /// Starts a part.
    fn start(&mut self, importance: u8, kind: u8) {
        self.bytes.extend([0, 0, 0, 1, importance << 5 | kind]);
        self.zeros = 0;
    }

    fn put(&mut self, value: u32, count: u32) {
        for bit in (0..count).rev() {
            self.rest = self.rest << 1 | (value >> bit & 1) as u8;
            self.used += 1;
            if self.used == 8 {
                self.byte(self.rest);
                (self.rest, self.used) = (0, 0);
            }
        }
    }

    fn byte(&mut self, byte: u8) {
        // Two zeros and a small number would look like the start of a part.
        if self.zeros == 2 && byte <= 3 {
            self.bytes.push(3);
            self.zeros = 0;
        }
        self.zeros = if byte == 0 { self.zeros + 1 } else { 0 };
        self.bytes.push(byte);
    }

    /// Small numbers take fewer bits.
    fn number(&mut self, value: u32) {
        let value = value + 1;
        let length = value.ilog2();
        self.put(0, length);
        self.put(value, length + 1);
    }

    fn signed(&mut self, value: i32) {
        let twice = value.unsigned_abs() * 2;
        self.number(if value > 0 { twice - 1 } else { twice });
    }

    /// Ends a part.
    fn end(&mut self) {
        self.put(1, 1);
        while self.used > 0 {
            self.put(0, 1);
        }
    }

    /// Everything so far, and its bits. The last byte may have some that aren't used.
    fn take(mut self) -> (Vec<u8>, u32) {
        let mut count = self.bytes.len() as u32 * 8;
        if self.used > 0 {
            count += self.used;
            self.bytes.push(self.rest << (8 - self.used));
        }
        (self.bytes, count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_as_the_standard_says() {
        let mut bits = Bits::new(0, 0);
        for value in [0, 1, 2, 3] {
            bits.number(value);
        }
        for value in [1, -1] {
            bits.signed(value);
        }
        // 1 010 011 00100, 010 011
        let (bytes, count) = bits.take();
        assert_eq!(bytes[5..], [0b1010_0110, 0b0100_0100, 0b1100_0000]);
        assert_eq!(count, 40 + 18);
    }

    #[test]
    fn nothing_looks_like_the_start_of_a_part() {
        let mut bits = Bits::new(0, 0);
        bits.put(0, 32);
        bits.put(1, 8);
        assert_eq!(bits.bytes[5..], [0, 0, 3, 0, 0, 3, 1]);
    }

    #[test]
    fn the_counters_start_again() {
        let place = Place {
            number: 257,
            whole: 3,
        };
        assert_eq!((place.counter(), place.order()), (1, 2));
        assert_eq!(place.whole_number(), 1);
    }
}
