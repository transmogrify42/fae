//! Links that someone clicks elsewhere. macOS hands them to the app as an event, not as an
//! argument.

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};

/// The event and its kind have the same name, and the link is the main thing in it.
const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
const MAIN: u32 = u32::from_be_bytes(*b"----");

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "FaeLinks"]
    #[ivars = Box<dyn Fn(String)>]
    pub struct Links;

    impl Links {
        #[unsafe(method(open:reply:))]
        fn open(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            // SAFETY: It takes a keyword of 32 bits and returns a descriptor or nothing.
            let link: Option<Retained<NSAppleEventDescriptor>> =
                unsafe { msg_send![event, paramDescriptorForKeyword: MAIN] };
            if let Some(link) = link.and_then(|link| link.stringValue()) {
                self.ivars()(link.to_string());
            }
        }
    }
);

impl Links {
    /// Tells every link until this is dropped. Must be called on the main thread, before the
    /// program starts, or the link that has started it is lost.
    pub fn listen(tell: impl Fn(String) + 'static) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Box::new(tell));
        // SAFETY: This is how every NSObject begins.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: The method has the arguments that the manager gives it. The manager doesn't
        // keep the object, and the caller does while events arrive.
        let () = unsafe {
            msg_send![
                &manager,
                setEventHandler: &*this,
                andSelector: sel!(open:reply:),
                forEventClass: GET_URL,
                andEventID: GET_URL,
            ]
        };
        this
    }
}
