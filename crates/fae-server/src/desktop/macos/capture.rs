//! Pictures of a monitor, from ScreenCaptureKit. macOS sends one whenever something changes.

use super::super::attached::{Canvas, Wake};
use block2::RcBlock;
use fae_protocol::Monitor;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGDirectDisplayID, kCGColorSpaceSRGB};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_32BGRA,
    kCVReturnSuccess,
};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamDelegate, SCStreamOutput, SCStreamOutputType,
};
use std::error::Error;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// How long macOS gets to answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// As often as Fae sends pictures.
const EACH: CMTime = CMTime {
    value: 1,
    timescale: 60,
    flags: objc2_core_media::CMTimeFlags::Valid,
    epoch: 0,
};

/// It ends when this is dropped.
pub struct Capture {
    stream: Retained<SCStream>,
    /// The stream doesn't keep it.
    _listener: Retained<Listener>,
    news: Arc<News>,
    place: Monitor,
}

struct News {
    latest: Mutex<Latest>,
    wake: Option<Wake>,
}

enum Latest {
    Nothing,
    Picture(Picture),
    /// The capture has ended, for example because the monitor is gone.
    Problem(String),
}

/// Something that macOS may use on any thread, which Rust can't know.
struct Anywhere<T>(T);

// SAFETY: what these hold can be used on any thread, by Apple's documentation: the monitors that
// can be captured, and the pictures of them, which nobody changes any more.
unsafe impl<T> Send for Anywhere<T> {}

type Picture = Anywhere<CFRetained<CVPixelBuffer>>;

impl News {
    fn put(&self, latest: Latest) {
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner) = latest;
        if let Some(wake) = &self.wake {
            wake.ping();
        }
    }
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "FaeCaptureListener"]
    #[ivars = Arc<News>]
    struct Listener;

    // SAFETY: it asks for nothing else.
    unsafe impl NSObjectProtocol for Listener {}

    // SAFETY: the method has the type that Apple says.
    unsafe impl SCStreamOutput for Listener {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn picture(&self, _: &SCStream, sample: &CMSampleBuffer, _: SCStreamOutputType) {
            // Without a picture, it only says that nothing has changed.
            // SAFETY: the sample is complete.
            if let Some(picture) = unsafe { sample.image_buffer() } {
                self.ivars().put(Latest::Picture(Anywhere(picture)));
            }
        }
    }

    // SAFETY: as above.
    unsafe impl SCStreamDelegate for Listener {
        #[unsafe(method(stream:didStopWithError:))]
        unsafe fn stopped(&self, _: &SCStream, reason: &NSError) {
            self.ivars().put(Latest::Problem(told(reason)));
        }
    }
);

impl Listener {
    fn new(news: Arc<News>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(news);
        // SAFETY: this is how NSObject starts.
        unsafe { msg_send![super(this), init] }
    }
}

fn told(reason: &NSError) -> String {
    reason.localizedDescription().to_string()
}

/// What an error from macOS says, if there is one.
///
/// # Safety
/// It is one, or null.
unsafe fn problem(reason: *mut NSError) -> Option<String> {
    // SAFETY: the caller sees to it.
    unsafe { reason.as_ref() }.map(told)
}

impl Capture {
    pub fn start(id: CGDirectDisplayID, place: Monitor, wake: Option<Wake>) -> Result<Self> {
        let news = Arc::new(News {
            latest: Mutex::new(Latest::Nothing),
            wake,
        });
        let listener = Listener::new(Arc::clone(&news));
        let monitor = find(id)?;
        // SAFETY: all of these are complete, and macOS keeps the ones that it needs for longer.
        // The listener stays until the stream is gone.
        let stream = unsafe {
            let nothing = NSArray::new();
            let what = SCContentFilter::initWithDisplay_excludingWindows(
                SCContentFilter::alloc(),
                &monitor.0,
                &nothing,
            );
            let how = SCStreamConfiguration::new();
            how.setWidth(place.width.into());
            how.setHeight(place.height.into());
            how.setPixelFormat(kCVPixelFormatType_32BGRA);
            how.setColorSpaceName(kCGColorSpaceSRGB);
            how.setMinimumFrameInterval(EACH);
            // People see their own.
            how.setShowsCursor(false);
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &what,
                &how,
                Some(ProtocolObject::from_ref(&*listener)),
            );
            let output = ProtocolObject::from_ref(&*listener);
            let kind = SCStreamOutputType::Screen;
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(output, kind, None)
                .map_err(|reason| told(&reason))?;
            stream
        };
        let (send, started) = channel();
        let done = RcBlock::new(move |reason: *mut NSError| {
            // SAFETY: macOS says what went wrong, or nothing.
            let _ = send.send(unsafe { problem(reason) });
        });
        // SAFETY: the block takes what macOS gives it.
        unsafe { stream.startCaptureWithCompletionHandler(Some(&done)) };
        let capture = Self {
            stream,
            _listener: listener,
            news,
            place,
        };
        match started.recv_timeout(PATIENCE)? {
            Some(reason) => Err(reason.into()),
            None => Ok(capture),
        }
    }

    /// Brings its part of the picture up to date. Returns whether anything is new.
    pub fn look(&mut self, canvas: &mut Canvas) -> Result<bool> {
        let latest = {
            let mut latest = self.news.latest.lock();
            let latest = latest.as_mut().map_err(|_| "Something else failed")?;
            std::mem::replace(&mut **latest, Latest::Nothing)
        };
        match latest {
            Latest::Nothing => Ok(false),
            Latest::Problem(reason) => Err(reason.into()),
            Latest::Picture(Anywhere(picture)) => copy(&picture, self.place, canvas),
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: this only fails if it has ended already.
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}

/// What macOS calls the monitor with this number.
fn find(id: CGDirectDisplayID) -> Result<Anywhere<Retained<SCDisplay>>> {
    let (send, found) = channel();
    let done = RcBlock::new(
        move |content: *mut SCShareableContent, reason: *mut NSError| {
            // SAFETY: macOS gives one of the two.
            let answer = unsafe {
                match content.as_ref() {
                    Some(content) => {
                        let monitors = content.displays();
                        let monitor = monitors.iter().find(|monitor| monitor.displayID() == id);
                        let monitor = monitor.map(Anywhere);
                        monitor.ok_or_else(|| "The monitor is gone".to_owned())
                    }
                    None => Err(problem(reason).unwrap_or_else(|| "It doesn't say why".into())),
                }
            };
            let _ = send.send(answer);
        },
    );
    // SAFETY: the block takes what macOS gives it.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&done) };
    Ok(found.recv_timeout(PATIENCE)??)
}

fn copy(picture: &CVPixelBuffer, place: Monitor, canvas: &mut Canvas) -> Result<bool> {
    let how = CVPixelBufferLockFlags::ReadOnly;
    // SAFETY: it is unlocked below, once for this.
    let locked = unsafe { CVPixelBufferLockBaseAddress(picture, how) };
    if locked != kCVReturnSuccess {
        return Err(format!("macOS keeps the picture: {locked}").into());
    }
    let (width, height) = (
        CVPixelBufferGetWidth(picture),
        CVPixelBufferGetHeight(picture),
    );
    let gap = CVPixelBufferGetBytesPerRow(picture);
    let start: *const u8 = CVPixelBufferGetBaseAddress(picture).cast();
    let mut is_new = false;
    if !start.is_null() && gap >= width * 4 {
        for y in 0..height.min(place.height.into()) {
            // SAFETY: the picture is locked, and each of its rows is this long.
            let row = unsafe { std::slice::from_raw_parts(start.add(y * gap), width * 4) };
            is_new |= canvas.put(place.x.into(), i32::from(place.y) + y as i32, row);
        }
    }
    // SAFETY: it was locked the same way.
    unsafe { CVPixelBufferUnlockBaseAddress(picture, how) };
    Ok(is_new)
}
