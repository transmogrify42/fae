//! What the page for browsers calls, as WebAssembly. `npm run canvas` builds it.

use crate::{Canvas, Plane, Shape};
use fae_strips::Unpacker;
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

/// The page gives it back with `end`, and doesn't use it after that.
#[unsafe(no_mangle)]
extern "C" fn begin() -> *mut Canvas {
    Box::into_raw(Box::default())
}

/// # Safety
/// Like all that follow, it needs what `begin` returned, before `end`.
#[unsafe(no_mangle)]
unsafe extern "C" fn end(canvas: *mut Canvas) {
    // SAFETY: as above.
    drop(unsafe { Box::from_raw(canvas) });
}

/// Returns where so many bytes of the next picture have to go.
#[unsafe(no_mangle)]
unsafe extern "C" fn room_for(canvas: *mut Canvas, is_details: bool, bytes: usize) -> *mut u8 {
    // SAFETY: as above.
    unsafe { &mut *canvas }.room(is_details, bytes).as_mut_ptr()
}

/// Says what is there. Returns false if that can't be right.
#[unsafe(no_mangle)]
unsafe extern "C" fn set(
    canvas: *mut Canvas,
    is_details: bool,
    width: usize,
    height: usize,
    is_full: bool,
    step: usize,
    y: usize,
    y_stride: usize,
    u: usize,
    u_stride: usize,
    v: usize,
    v_stride: usize,
) -> bool {
    // SAFETY: as above.
    let canvas = unsafe { &mut *canvas };
    let shape = Shape {
        width,
        height,
        is_full,
        planes: [(y, y_stride), (u, u_stride), (v, v_stride)]
            .map(|(offset, stride)| Plane { offset, stride }),
        step,
    };
    if is_details {
        canvas.set_details(Some(shape))
    } else {
        canvas.set_video(shape)
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn forget_details(canvas: *mut Canvas) {
    // SAFETY: as above.
    unsafe { &mut *canvas }.set_details(None);
}

/// Says what so many blocks show, with a byte for each where `room` said.
#[unsafe(no_mangle)]
unsafe extern "C" fn set_blocks(canvas: *mut Canvas, blocks: usize) {
    STRIP.with_borrow(|strip| {
        // SAFETY: as above.
        unsafe { &mut *canvas }.set_blocks(&strip.packed[..blocks]);
    });
}

/// For so many rows of blocks. Returns where a byte for each of them says whether it is new, with 1.
#[unsafe(no_mangle)]
unsafe extern "C" fn draw(canvas: *mut Canvas, first: usize, rows: usize) -> *const u8 {
    // SAFETY: as above.
    unsafe { &mut *canvas }.draw(first..first + rows).as_ptr()
}

/// Returns where the pixels of those rows are.
#[unsafe(no_mangle)]
unsafe extern "C" fn pixels(canvas: *const Canvas) -> *const u8 {
    // SAFETY: as above.
    unsafe { &*canvas }.pixels().as_ptr()
}
