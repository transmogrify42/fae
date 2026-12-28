//! What the page for browsers calls, as WebAssembly. `npm run strips` builds it.

use crate::Unpacker;
use std::cell::RefCell;

#[derive(Default)]
struct Strip {
    packed: Vec<u8>,
    pixels: Vec<u8>,
    unpacker: Unpacker,
}

thread_local! {
    static STRIP: RefCell<Strip> = RefCell::default();
}

/// Returns where so many bytes of a packed strip have to go.
#[unsafe(no_mangle)]
extern "C" fn room(bytes: usize) -> *mut u8 {
    STRIP.with_borrow_mut(|strip| {
        strip.packed.resize(bytes, 0);
        strip.packed.as_mut_ptr()
    })
}

/// Unpacks what is there. Returns where the pixels are, or 0 if the strip is damaged.
#[unsafe(no_mangle)]
extern "C" fn unpack(width: usize, height: usize) -> *const u8 {
    STRIP.with_borrow_mut(|strip| {
        strip.pixels.resize(width * height * 4, 0);
        let Strip {
            packed,
            pixels,
            unpacker,
        } = strip;
        if unpacker.unpack::<false>(packed, width, pixels) {
            pixels.as_ptr()
        } else {
            std::ptr::null()
        }
    })
}
