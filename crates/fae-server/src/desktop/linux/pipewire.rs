//! Receives pictures through PipeWire, which is how all Wayland desktops give them to other
//! programs. Its library is only loaded when it is needed, because many servers don't have it.

use super::gpu::Takes;
use super::pods::{self, Object, Values};
use super::turns::{Points, Turns};
use libloading::Library;
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::{Fourcc, Modifier};
use std::collections::HashMap;
use std::error::Error;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ops::Range;
use std::os::fd::{BorrowedFd, IntoRawFd};
use std::os::unix::net::UnixStream;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

type Any = *mut c_void;

macro_rules! functions {
    ($($name:ident($($argument:ty),*) $(-> $result:ty)?;)*) => {
        struct Functions {
            $($name: unsafe extern "C" fn($($argument),*) $(-> $result)?,)*
            // They are a part of this.
            _library: Library,
        }

        impl Functions {
            fn load() -> Result<Self, libloading::Error> {
                // SAFETY: the types are those in PipeWire's headers.
                unsafe {
                    let library = Library::new("libpipewire-0.3.so.0")?;
                    Ok(Self {
                        $($name: *library.get(stringify!($name).as_bytes())?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}

functions! {
    pw_init(*mut c_int, Any);
    pw_main_loop_new(*const c_void) -> Any;
    pw_main_loop_get_loop(Any) -> *mut Loop;
    pw_main_loop_destroy(Any);
    pw_context_new(*mut Loop, Any, usize) -> Any;
    pw_context_destroy(Any);
    pw_context_connect_fd(Any, c_int, Any, usize) -> Any;
    pw_core_disconnect(Any) -> c_int;
    pw_properties_new_string(*const c_char) -> Any;
    pw_stream_new(Any, *const c_char, Any) -> Any;
    pw_stream_destroy(Any);
    pw_stream_add_listener(Any, *mut Hook, *const Listener, Any);
    pw_stream_connect(Any, c_int, u32, c_int, *mut *const u8, u32) -> c_int;
    pw_stream_update_params(Any, *mut *const u8, u32) -> c_int;
    pw_stream_dequeue_buffer(Any) -> *mut Buffer;
    pw_stream_queue_buffer(Any, *mut Buffer) -> c_int;
    pw_stream_set_active(Any, bool) -> c_int;
}

fn functions() -> Result<&'static Functions, Box<dyn Error>> {
    static FUNCTIONS: OnceLock<Result<Functions, String>> = OnceLock::new();
    let load = || {
        let functions = Functions::load().map_err(|reason| reason.to_string())?;
        // SAFETY: this happens once, before everything else.
        unsafe { (functions.pw_init)(null_mut(), null_mut()) };
        Ok(functions)
    };
    let functions = FUNCTIONS.get_or_init(load).as_ref();
    Ok(functions.map_err(|reason| format!("PipeWire can't be used: {reason}"))?)
}

// These are as PipeWire's headers describe them.

#[repr(C)]
struct Loop {
    system: Any,
    data: Any,
    control: *const Control,
}

#[repr(C)]
struct Control {
    kind: *const c_char,
    version: u32,
    methods: *const Methods,
    object: Any,
}

#[repr(C)]
struct Methods {
    version: u32,
    get_fd: unsafe extern "C" fn(Any) -> c_int,
    add_hook: Any,
    enter: unsafe extern "C" fn(Any),
    leave: unsafe extern "C" fn(Any),
    iterate: unsafe extern "C" fn(Any, c_int) -> c_int,
}

/// Belongs to PipeWire while it calls the listener.
type Hook = [Any; 6];

#[repr(C)]
struct Listener {
    version: u32,
    destroy: Any,
    state_changed: unsafe extern "C" fn(*mut State, c_int, c_int, *const c_char),
    control_info: Any,
    io_changed: Any,
    param_changed: unsafe extern "C" fn(*mut State, u32, *const u32),
    add_buffer: Any,
    remove_buffer: unsafe extern "C" fn(*mut State, *mut Buffer),
    process: unsafe extern "C" fn(*mut State),
    others: [Any; 3],
}

// SAFETY: nobody changes it.
unsafe impl Sync for Listener {}

#[repr(C)]
struct Buffer {
    buffer: *const Parts,
}

#[repr(C)]
struct Parts {
    details: u32,
    pictures: u32,
    detail: *const Detail,
    picture: *const Picture,
}

#[repr(C)]
struct Detail {
    kind: u32,
    size: u32,
    data: *const u8,
}

#[repr(C)]
struct Picture {
    kind: u32,
    flags: u32,
    fd: i64,
    offset: u32,
    size: u32,
    data: *const u8,
    chunk: *const Chunk,
}

#[repr(C)]
struct Chunk {
    offset: u32,
    size: u32,
    stride: i32,
    flags: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Region {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CursorDetail {
    /// Zero if there is nothing new.
    id: u32,
    flags: u32,
    position: [i32; 2],
    hotspot: [i32; 2],
    /// Zero if it still looks the same.
    bitmap: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Bitmap {
    format: u32,
    width: u32,
    height: u32,
    stride: i32,
    offset: u32,
}

/// The chunk has no picture, or a damaged one.
const CORRUPTED: i32 = 1;

const DAMAGE: u32 = 3;
const CURSOR: u32 = 5;
const POINTS: u32 = 9;

/// Where a picture can be.
const ON_GPU: u32 = 3;
/// Not a picture, but its timeline.
const TIMELINE: u32 = 5;

const FORMAT: u32 = 0x4_0003;
const BUFFERS: u32 = 0x4_0004;
const DETAILS: u32 = 0x4_0005;

const ALL_FORMATS: u32 = 3;
const CHOSEN_FORMAT: u32 = 4;
const CHOSEN_BUFFERS: u32 = 5;
const CHOSEN_DETAILS: u32 = 6;

const PIXELS: u32 = 0x2_0001;
const MODIFIER: u32 = 0x2_0002;
const FORMAT_SIZE: u32 = 0x2_0003;

/// Blue first, then green, red, and a byte that means nothing or how opaque it is.
const BGRX: u32 = 8;
const BGRA: u32 = 12;
const RGBA: u32 = 11;

/// The largest cursor that Wayland desktops give out.
const LARGEST_CURSOR: i32 = 384;

/// A picture comes much faster than this.
const LONG: Duration = Duration::from_millis(500);

/// How the cursor looks. Nothing if it is hidden.
#[derive(Debug, Default)]
pub struct Cursor {
    pub width: u16,
    pub height: u16,
    pub hotspot: (u16, u16),
    /// Red, green, blue and how opaque it is.
    pub pixels: Vec<u8>,
}

/// What Fae's own monitors are like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wanted {
    pub size: (u32, u32),
    /// Pictures per second.
    pub rate: u16,
}

/// Pictures of a desktop.
pub struct Stream {
    functions: &'static Functions,
    main_loop: Any,
    control: &'static Control,
    context: Any,
    core: Any,
    stream: Any,
    _hook: Box<Hook>,
    /// PipeWire has its address too.
    state: *mut State,
    wanted: Option<Wanted>,
    /// None if the pictures have to come through the main memory.
    takes: Option<Takes>,
    is_active: bool,
    pub can_pause: bool,
    /// When it was told to go on, if no picture has come since.
    asked: Option<Instant>,
}

/// What PipeWire has said.
struct State {
    functions: &'static Functions,
    stream: Any,
    size: (u32, u32),
    /// How the pictures are in the GPU's memory. None if they are in the main memory.
    on_gpu: Option<(Fourcc, Modifier)>,
    /// The GPU's pictures that have come before. They come again and again.
    known: HashMap<*mut Buffer, Dmabuf>,
    turns: Option<Turns>,
    has_begun: bool,
    /// The latest picture. Null if it has been read.
    picture: *mut Buffer,
    /// The rows that have changed since the last one that was read.
    changed: Range<u32>,
    cursor: Option<Cursor>,
    problem: Option<String>,
}

static LISTENER: Listener = Listener {
    version: 0,
    destroy: null_mut(),
    state_changed,
    control_info: null_mut(),
    io_changed: null_mut(),
    param_changed,
    add_buffer: null_mut(),
    remove_buffer,
    process,
    others: [null_mut(); 3],
};

impl Stream {
    /// Receives what `node` sends. The socket leads to a PipeWire server. Without `wanted`, it takes
    /// pictures of any size. `takes` says which ones it can have from the GPU's memory.
    pub fn open(
        socket: UnixStream,
        node: u32,
        wanted: Option<Wanted>,
        takes: Option<Takes>,
    ) -> Result<Self, Box<dyn Error>> {
        const INPUT: c_int = 0;
        const CONNECT_ITSELF: c_int = 1;
        const MAP: c_int = 1 << 2;
        const ONLY_THIS: c_int = 1 << 7;
        let functions = functions()?;
        let failed = |what: &str| format!("PipeWire can't make {what}");
        // SAFETY: these are PipeWire's rules for making a stream. Whatever is made is in `made`,
        // which takes it apart if something fails.
        unsafe {
            let main_loop = (functions.pw_main_loop_new)(null());
            if main_loop.is_null() {
                return Err(failed("a loop").into());
            }
            let inner = (functions.pw_main_loop_get_loop)(main_loop);
            let control = &*(*inner).control;
            ((*control.methods).enter)(control.object);
            let state = State {
                functions,
                stream: null_mut(),
                size: (0, 0),
                on_gpu: None,
                known: HashMap::new(),
                turns: takes.as_ref().and_then(|gpu| Turns::open(&gpu.render_node)),
                has_begun: false,
                picture: null_mut(),
                changed: 0..0,
                cursor: None,
                problem: None,
            };
            let mut made = Self {
                functions,
                main_loop,
                control,
                context: (functions.pw_context_new)(inner, null_mut(), 0),
                core: null_mut(),
                stream: null_mut(),
                _hook: Box::new([null_mut(); 6]),
                state: Box::into_raw(Box::new(state)),
                wanted,
                takes,
                is_active: true,
                can_pause: true,
                asked: None,
            };
            if made.context.is_null() {
                return Err(failed("a context").into());
            }
            let socket = socket.into_raw_fd();
            made.core = (functions.pw_context_connect_fd)(made.context, socket, null_mut(), 0);
            if made.core.is_null() {
                return Err(failed("a connection").into());
            }
            let about = c"media.type=Video media.category=Capture media.role=Screen";
            let about = (functions.pw_properties_new_string)(about.as_ptr());
            made.stream = (functions.pw_stream_new)(made.core, c"Fae".as_ptr(), about);
            if made.stream.is_null() {
                return Err(failed("a stream").into());
            }
            (*made.state).stream = made.stream;
            let (hook, state) = (&raw mut *made._hook, made.state.cast());
            (functions.pw_stream_add_listener)(made.stream, hook, &raw const LISTENER, state);
            let formats = formats(wanted, made.takes.as_ref());
            let mut wanted: Vec<_> = formats.iter().map(Object::as_ptr).collect();
            let how = CONNECT_ITSELF | MAP | ONLY_THIS;
            let (list, count) = (wanted.as_mut_ptr(), wanted.len() as u32);
            let result = (functions.pw_stream_connect)(made.stream, INPUT, node, how, list, count);
            if result < 0 {
                return Err(failed("a way to the desktop's picture").into());
            }
            Ok(made)
        }
    }

    /// Asks a desktop that makes a monitor for this to change it.
    pub fn ask_for(&mut self, wanted: Wanted) {
        self.wanted = Some(wanted);
        self.ask();
    }

    /// Asks for pictures in the main memory from now on.
    pub fn leave_gpu(&mut self) {
        self.takes = None;
        self.ask();
    }

    fn ask(&self) {
        let formats = formats(self.wanted, self.takes.as_ref());
        let mut list: Vec<_> = formats.iter().map(Object::as_ptr).collect();
        let (list, count) = (list.as_mut_ptr(), list.len() as u32);
        // SAFETY: the stream is there, and PipeWire copies the list.
        unsafe { (self.functions.pw_stream_update_params)(self.stream, list, count) };
    }

    /// Can be read when there is something to take in.
    pub fn socket(&self) -> BorrowedFd<'_> {
        // SAFETY: the loop has it as long as `self` is there.
        unsafe { BorrowedFd::borrow_raw(((*self.control.methods).get_fd)(self.control.object)) }
    }

    /// Takes in what is there, without waiting.
    pub fn hear(&mut self) -> Result<(), String> {
        // SAFETY: only this thread has the loop. It calls the functions below meanwhile, and
        // nobody has a reference to the state.
        unsafe {
            ((*self.control.methods).iterate)(self.control.object, 0);
        }
        if self.has_picture() {
            self.asked = None;
        } else if self.asked.is_some_and(|asked| asked.elapsed() > LONG) {
            // The desktop can lose the first one, and sends no other while nothing changes.
            self.set_active(false);
            self.set_active(true);
        }
        self.state().problem.take().map_or(Ok(()), Err)
    }

    /// Lets the desktop rest while nobody needs its picture. A stream that is told so before its
    /// first picture ends.
    pub fn set_active(&mut self, is_active: bool) {
        if self.can_pause && self.is_active != is_active && self.state_now().has_begun {
            self.is_active = is_active;
            self.asked = is_active.then(Instant::now);
            // SAFETY: the stream is there.
            unsafe { (self.functions.pw_stream_set_active)(self.stream, is_active) };
        }
    }

    /// How large the picture is. Nothing if that isn't known yet.
    pub fn size(&self) -> (u32, u32) {
        self.state_now().size
    }

    pub fn new_cursor(&mut self) -> Option<Cursor> {
        self.state().cursor.take()
    }

    pub fn has_picture(&self) -> bool {
        !self.state_now().picture.is_null()
    }

    /// Whether the pictures come in the GPU's memory.
    pub fn is_on_gpu(&self) -> bool {
        self.state_now().on_gpu.is_some()
    }

    /// The latest picture in the GPU's memory, once the desktop has drawn it. `give_back` has to
    /// follow. None if there is no new one.
    pub fn picture_on_gpu(&mut self) -> Result<Option<Dmabuf>, String> {
        let state = self.state();
        if state.picture.is_null() {
            return Ok(None);
        }
        // SAFETY: the picture is this program's until it is given back.
        unsafe { state.picture_on_gpu(state.picture) }.map(Some)
    }

    /// Lets the desktop draw over the latest picture.
    pub fn give_back(&mut self) {
        let state = self.state();
        let picture = std::mem::replace(&mut state.picture, null_mut());
        state.changed = 0..0;
        if !picture.is_null() {
            // SAFETY: it came from there, and nothing uses it any more.
            unsafe { state.give_back(picture) };
        }
    }

    /// Copies what has changed to this place in a picture with rows of this many bytes.
    pub fn read(&mut self, to: &mut [u8], row: usize, (x, y): (u32, u32)) {
        let state = self.state();
        if state.picture.is_null() {
            return;
        }
        // SAFETY: the picture is this program's until it is given back. The desktop has filled it
        // before.
        let (pixels, stride) = unsafe { pixels(state.picture) };
        let changed = state.changed.start as usize..state.changed.end as usize;
        let (x, y) = (x as usize * 4, y as usize);
        let rows = to.chunks_exact_mut(row).skip(y);
        let rows = rows.zip(pixels.chunks(stride.max(1)));
        for (to, from) in rows.take(changed.end).skip(changed.start) {
            let to = to.get_mut(x..).unwrap_or_default();
            let both = to.len().min(from.len());
            to[..both].copy_from_slice(&from[..both]);
        }
        self.give_back();
    }

    fn state(&mut self) -> &mut State {
        // SAFETY: PipeWire only uses it during `hear` and while the stream is made or ends.
        unsafe { &mut *self.state }
    }

    fn state_now(&self) -> &State {
        // SAFETY: as above.
        unsafe { &*self.state }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: this is the opposite order from making them.
        unsafe {
            if !self.stream.is_null() {
                (self.functions.pw_stream_destroy)(self.stream);
            }
            if !self.core.is_null() {
                (self.functions.pw_core_disconnect)(self.core);
            }
            if !self.context.is_null() {
                (self.functions.pw_context_destroy)(self.context);
            }
            ((*self.control.methods).leave)(self.control.object);
            (self.functions.pw_main_loop_destroy)(self.main_loop);
            drop(Box::from_raw(self.state));
        }
    }
}

/// What pictures Fae takes. The first ones are better.
fn formats(wanted: Option<Wanted>, takes: Option<&Takes>) -> Vec<Object> {
    let on_gpu = [BGRX, BGRA].into_iter().filter_map(|pixels| {
        let formats = takes?.formats.iter();
        let same = formats.filter(|format| Some(format.code) == code(pixels));
        let modifiers: Vec<u64> = same.map(|format| format.modifier.into()).collect();
        (!modifiers.is_empty()).then(|| format(wanted, &[pixels], &modifiers))
    });
    let in_memory = format(wanted, &[BGRX, BGRA], &[]);
    on_gpu.chain([in_memory]).collect()
}

/// The GPU's name for how pixels are.
fn code(pixels: u32) -> Option<Fourcc> {
    match pixels {
        BGRX => Some(Fourcc::Xrgb8888),
        BGRA => Some(Fourcc::Argb8888),
        _ => None,
    }
}

/// Without `modifiers`, the pictures are in the main memory.
fn format(wanted: Option<Wanted>, pixels: &[u32], modifiers: &[u64]) -> Object {
    const VIDEO: u32 = 2;
    const NOT_COMPRESSED: u32 = 1;
    // Zero means whenever something changes.
    const CHANGES: (u32, u32) = (0, 1);
    let mut values = vec![
        (1, Values::Id(VIDEO)),
        (2, Values::Id(NOT_COMPRESSED)),
        (PIXELS, Values::OneOfIds(pixels)),
    ];
    if !modifiers.is_empty() {
        values.push((MODIFIER, Values::Modifiers(modifiers)));
    }
    if let Some(Wanted { size, rate }) = wanted {
        values.extend([
            (FORMAT_SIZE, Values::Rectangle(size)),
            (0x2_0004, Values::Fraction(CHANGES)),
            (0x2_0005, Values::Fraction((rate.into(), 1))),
        ]);
    } else {
        let sizes = [(1920, 1080), (1, 1), (16384, 16384)];
        values.extend([
            (FORMAT_SIZE, Values::Rectangles(sizes)),
            (0x2_0004, Values::Fractions([(60, 1), CHANGES, (1000, 1)])),
        ]);
    }
    pods::object(FORMAT, ALL_FORMATS, &values)
}

/// How the pictures come: where they are, with what has changed and with the cursor.
fn details(is_on_gpu: bool, takes_turns: bool) -> Vec<Object> {
    const MEMORY: i32 = 1 << 1 | 1 << 2;
    let cursor = |size: i32| {
        let head = size_of::<CursorDetail>() + size_of::<Bitmap>();
        head as i32 + size * size * 4
    };
    let region = size_of::<Region>() as i32;
    let detail = |kind, sizes| {
        let values = [(1, Values::Id(kind)), (2, Values::Ints(sizes))];
        pods::object(DETAILS, CHOSEN_DETAILS, &values)
    };
    // Some desktops offer the GPU's memory, and only find out later that they can't get any.
    let place = MEMORY | if is_on_gpu { 1 << ON_GPU } else { 0 };
    let count = || (1, Values::Ints([4, 2, 8]));
    let place = || (6, Values::IntFlags(place));
    let mut all = vec![
        pods::object(BUFFERS, CHOSEN_BUFFERS, &[count(), place()]),
        detail(DAMAGE, [region * 16, region, region * 16]),
        detail(CURSOR, [cursor(64), cursor(1), cursor(LARGEST_CURSOR)]),
    ];
    if is_on_gpu && takes_turns {
        // Two timelines come with each picture. This counts before the one without.
        let with_turns = [
            count(),
            (2, Values::Int(3)),
            place(),
            (7, Values::MandatoryInt(1 << POINTS)),
        ];
        all.insert(0, pods::object(BUFFERS, CHOSEN_BUFFERS, &with_turns));
        let points = size_of::<Points>() as i32;
        all.push(detail(POINTS, [points; 3]));
    }
    all
}

/// # Safety
/// The picture has to be this program's at the moment.
unsafe fn pixels<'a>(picture: *mut Buffer) -> (&'a [u8], usize) {
    // SAFETY: the pointers in it are right as long as it is this program's.
    unsafe {
        let parts = &*(*picture).buffer;
        if parts.pictures == 0 {
            return (&[], 0);
        }
        let picture = &*parts.picture;
        let chunk = &*picture.chunk;
        if picture.data.is_null() || picture.kind == ON_GPU || chunk.flags & CORRUPTED != 0 {
            return (&[], 0);
        }
        let start = chunk.offset.min(picture.size);
        let size = chunk.size.min(picture.size - start);
        let pixels = std::slice::from_raw_parts(picture.data.add(start as usize), size as usize);
        (pixels, chunk.stride.max(0) as usize)
    }
}

unsafe extern "C" fn state_changed(state: *mut State, _: c_int, now: c_int, why: *const c_char) {
    const FAILED: c_int = -1;
    const NOT_CONNECTED: c_int = 0;
    let problem = match now {
        // SAFETY: PipeWire gives a text along.
        FAILED if !why.is_null() => unsafe { CStr::from_ptr(why) }.to_string_lossy().into(),
        FAILED | NOT_CONNECTED => "the desktop has ended the picture".to_owned(),
        _ => return,
    };
    // SAFETY: nobody else uses it now.
    unsafe { (*state).problem = Some(problem) };
}

unsafe extern "C" fn param_changed(state: *mut State, id: u32, value: *const u32) {
    if id != CHOSEN_FORMAT || value.is_null() {
        return;
    }
    // SAFETY: the first number says how many bytes follow the first two, and nobody else uses the
    // state now.
    unsafe {
        let value = std::slice::from_raw_parts(value, *value as usize / 4 + 2);
        if let Some([width, height]) = pods::find(value, FORMAT_SIZE) {
            (*state).size = (width, height);
        }
        let pixels = pods::find(value, PIXELS).and_then(|both| code(both[0]));
        let modifier = pods::find(value, MODIFIER);
        let modifier = modifier.map(|[low, high]| u64::from(high) << 32 | u64::from(low));
        (*state).on_gpu = pixels.zip(modifier.map(Modifier::from));
        let (is_on_gpu, takes_turns) = ((*state).on_gpu.is_some(), (*state).turns.is_some());
        let details = details(is_on_gpu, takes_turns);
        let mut list: Vec<_> = details.iter().map(Object::as_ptr).collect();
        let functions = (*state).functions;
        (functions.pw_stream_update_params)((*state).stream, list.as_mut_ptr(), list.len() as u32);
    }
}

unsafe extern "C" fn remove_buffer(state: *mut State, buffer: *mut Buffer) {
    // SAFETY: nobody else uses it now.
    let state = unsafe { &mut *state };
    state.known.remove(&buffer);
    if state.picture == buffer {
        state.picture = null_mut();
    }
}

/// Keeps the latest picture, and gives back the others.
unsafe extern "C" fn process(state: *mut State) {
    // SAFETY: nobody else uses it now, and the pictures are this program's until they are given
    // back.
    unsafe {
        let state = &mut *state;
        loop {
            let new = (state.functions.pw_stream_dequeue_buffer)(state.stream);
            if new.is_null() {
                return;
            }
            // Sometimes only the cursor is new.
            let is_on_gpu = is_on_gpu(new);
            let has_picture = is_on_gpu || !pixels(new).0.is_empty();
            if has_picture && !is_on_gpu {
                state.on_gpu = None;
            }
            state.look_at_details(&*(*new).buffer, has_picture);
            state.has_begun |= has_picture;
            let old = if has_picture {
                std::mem::replace(&mut state.picture, new)
            } else {
                new
            };
            if !old.is_null() {
                state.give_back(old);
            }
        }
    }
}

/// Whether this is a picture in the GPU's memory.
///
/// # Safety
/// The picture has to be this program's at the moment.
unsafe fn is_on_gpu(picture: *mut Buffer) -> bool {
    // SAFETY: the pointers in it are right as long as it is this program's.
    unsafe {
        let parts = &*(*picture).buffer;
        let first = (parts.pictures > 0).then(|| &*parts.picture);
        first.is_some_and(|first| {
            first.kind == ON_GPU && first.fd >= 0 && (*first.chunk).flags & CORRUPTED == 0
        })
    }
}

/// The timelines of a picture: when it is drawn, and when it is free again.
///
/// # Safety
/// The picture has to be this program's at the moment, and so long as the result is used.
unsafe fn timelines<'a>(picture: *mut Buffer) -> Option<([BorrowedFd<'a>; 2], Points)> {
    // SAFETY: the pointers in it are right as long as it is this program's, and there are as many
    // details and parts as it says.
    unsafe {
        let parts = &*(*picture).buffer;
        let mut details = std::slice::from_raw_parts(parts.detail, parts.details as usize).iter();
        let points = details
            .find(|detail| detail.kind == POINTS && detail.size as usize >= size_of::<Points>())?;
        let all = std::slice::from_raw_parts(parts.picture, parts.pictures as usize);
        let [.., drawn, free] = all else {
            return None;
        };
        let timeline = |part: &Picture| {
            let is_there = part.kind == TIMELINE && part.fd >= 0;
            is_there.then(|| BorrowedFd::borrow_raw(part.fd as c_int))
        };
        let points = points.data.cast::<Points>().read_unaligned();
        Some(([timeline(drawn)?, timeline(free)?], points))
    }
}

impl State {
    /// Waits until it is drawn.
    ///
    /// # Safety
    /// The picture has to be this program's at the moment.
    unsafe fn picture_on_gpu(&mut self, picture: *mut Buffer) -> Result<Dmabuf, String> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            if let Some(([drawn, _], points)) = timelines(picture) {
                let turns = self
                    .turns
                    .as_ref()
                    .ok_or("nobody has asked for timelines")?;
                let waited = turns.wait(drawn, points, LONG);
                waited.map_err(|reason| format!("the picture is never drawn: {reason}"))?;
            }
            if let Some(known) = self.known.get(&picture) {
                return Ok(known.clone());
            }
            let (code, modifier) = self.on_gpu.ok_or("it isn't in the GPU's memory")?;
            let size = (self.size.0 as i32, self.size.1 as i32);
            let mut made = Dmabuf::builder(size, code, modifier, DmabufFlags::empty());
            let parts = &*(*picture).buffer;
            let planes = std::slice::from_raw_parts(parts.picture, parts.pictures as usize);
            let planes = planes.iter().filter(|plane| plane.kind == ON_GPU);
            for (index, plane) in (0..).zip(planes) {
                let file = BorrowedFd::borrow_raw(plane.fd as c_int).try_clone_to_owned();
                let file = file.map_err(|reason| reason.to_string())?;
                let chunk = &*plane.chunk;
                let stride = u32::try_from(chunk.stride).unwrap_or(0);
                made.add_plane(file, index, chunk.offset, stride);
            }
            let made = made.build().ok_or("it is empty")?;
            self.known.insert(picture, made.clone());
            Ok(made)
        }
    }

    /// # Safety
    /// The picture has to be this program's at the moment, and nothing may use it any more.
    unsafe fn give_back(&mut self, picture: *mut Buffer) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            // Without a new picture, its time is over already.
            if is_on_gpu(picture)
                && let Some(turns) = &self.turns
                && let Some(([_, free], points)) = timelines(picture)
                && let Err(reason) = turns.pass_on(free, points)
            {
                self.problem = Some(format!("the GPU can't take turns: {reason}"));
            }
            (self.functions.pw_stream_queue_buffer)(self.stream, picture);
        }
    }

    /// # Safety
    /// They have to be this program's at the moment.
    unsafe fn look_at_details(&mut self, parts: &Parts, has_picture: bool) {
        let mut damage = None;
        // SAFETY: there are as many as it says, each with as many bytes as it says.
        unsafe {
            for detail in std::slice::from_raw_parts(parts.detail, parts.details as usize) {
                let data = std::slice::from_raw_parts(detail.data, detail.size as usize);
                match detail.kind {
                    DAMAGE => damage = Some(self.damaged_rows(data)),
                    CURSOR => {
                        if let Some(cursor) = read_cursor(data) {
                            self.cursor = Some(cursor);
                        }
                    }
                    _ => {}
                }
            }
        }
        if !has_picture {
            return;
        }
        let new = damage.flatten().unwrap_or(0..self.size.1);
        self.changed = if self.changed.is_empty() {
            new
        } else {
            self.changed.start.min(new.start)..self.changed.end.max(new.end)
        };
    }

    /// None if it isn't known.
    fn damaged_rows(&self, data: &[u8]) -> Option<Range<u32>> {
        let regions = data.as_chunks::<{ size_of::<Region>() }>().0.iter();
        // SAFETY: a region is only numbers.
        let regions =
            regions.map(|region| unsafe { region.as_ptr().cast::<Region>().read_unaligned() });
        // The first empty one ends the list.
        let regions = regions.take_while(|region| region.width > 0 && region.height > 0);
        let rows = regions.map(|region| {
            let start = u32::try_from(region.y).unwrap_or(0);
            start..start.saturating_add(region.height)
        });
        rows.reduce(|all, one| all.start.min(one.start)..all.end.max(one.end))
    }
}

/// None if it still looks the same.
fn read_cursor(data: &[u8]) -> Option<Cursor> {
    let part = |from: usize, size: usize| data.get(from..from.checked_add(size)?);
    let cursor = part(0, size_of::<CursorDetail>())?;
    // SAFETY: both are only numbers.
    let cursor = unsafe { cursor.as_ptr().cast::<CursorDetail>().read_unaligned() };
    if cursor.id == 0 || cursor.bitmap == 0 {
        return None;
    }
    let place = cursor.bitmap as usize;
    let bitmap = part(place, size_of::<Bitmap>())?;
    // SAFETY: as above.
    let bitmap = unsafe { bitmap.as_ptr().cast::<Bitmap>().read_unaligned() };
    let is_known = matches!(bitmap.format, RGBA | BGRA);
    if !is_known || bitmap.offset == 0 || bitmap.width == 0 || bitmap.height == 0 {
        return Some(Cursor::default());
    }
    let (row, stride) = (bitmap.width as usize * 4, bitmap.stride.max(0) as usize);
    let start = place + bitmap.offset as usize;
    let mut pixels = Vec::new();
    for y in 0..bitmap.height as usize {
        pixels.extend(part(start + y * stride, row)?);
    }
    if bitmap.format == BGRA {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    let [x, y] = cursor
        .hotspot
        .map(|place| u16::try_from(place).unwrap_or(0));
    Some(Cursor {
        width: u16::try_from(bitmap.width).ok()?,
        height: u16::try_from(bitmap.height).ok()?,
        hotspot: (x, y),
        pixels,
    })
}
