//! The parts of GSSAPI that Fae needs, as RFC 2744 has them. Linux systems have them from MIT
//! Kerberos, and macOS has its own.

use libloading::{Library, Symbol};
use std::ffi::{c_int, c_void};
use std::ptr::{null_mut, slice_from_raw_parts};

const LIBRARY: &str = if cfg!(target_os = "macos") {
    "/System/Library/Frameworks/GSS.framework/GSS"
} else {
    "libgssapi_krb5.so.2"
};

#[cfg(target_os = "linux")]
const COMPLETE: u32 = 0;
/// In a status, what failed. The rest only informs.
const FAILED: u32 = 0xffff_0000;
const OF_GSSAPI: c_int = 1;
const OF_THE_MECHANISM: c_int = 2;

/// 1.2.840.113554.1.2.2
const KERBEROS: &[u8] = b"\x2a\x86\x48\x86\xf7\x12\x01\x02\x02";
#[cfg(target_os = "linux")]
/// Windows also gives it with a digit cut off, 1.2.840.48018.1.2.2.
const KERBEROS_OF_WINDOWS: &[u8] = b"\x2a\x86\x48\x82\xf7\x12\x01\x02\x02";
/// For names like `HTTP@computer`, 1.2.840.113554.1.2.1.4.
const SERVICE: &[u8] = b"\x2a\x86\x48\x86\xf7\x12\x01\x02\x01\x04";

// Apple kept the gaps of older processors.
#[cfg_attr(all(target_os = "macos", target_arch = "x86_64"), repr(C, packed(2)))]
#[cfg_attr(not(all(target_os = "macos", target_arch = "x86_64")), repr(C))]
struct Oid {
    length: u32,
    elements: *const c_void,
}

impl Oid {
    const fn new(bytes: &'static [u8]) -> Self {
        Self {
            length: bytes.len() as u32,
            elements: bytes.as_ptr().cast(),
        }
    }
}

#[repr(C)]
struct Buffer {
    length: usize,
    value: *const c_void,
}

impl Buffer {
    const EMPTY: Self = Self::new(&[]);

    const fn new(bytes: &[u8]) -> Self {
        Self {
            length: bytes.len(),
            value: bytes.as_ptr().cast(),
        }
    }
}

type Release<T> = unsafe extern "C" fn(*mut u32, *mut T) -> u32;
type Handle = *mut c_void;

struct Gssapi(Library);

impl Gssapi {
    fn new() -> Result<Self, String> {
        // SAFETY: loading it only runs its own setup, as for every program that uses it.
        let library = unsafe { Library::new(LIBRARY) };
        library
            .map(Self)
            .map_err(|_| "This computer has no Kerberos library".into())
    }

    /// # Safety
    /// `T` has to be the type of the function with that name.
    unsafe fn get<T>(&self, name: &str) -> Result<Symbol<'_, T>, String> {
        // SAFETY: the caller makes sure.
        let found = unsafe { self.0.get(name) };
        found.map_err(|_| format!("This computer's Kerberos library has no {name}"))
    }

    /// Copies what the library has written, and lets it go.
    fn take(&self, mut buffer: Buffer) -> Result<Vec<u8>, String> {
        if buffer.length == 0 || buffer.value.is_null() {
            return Ok(Vec::new());
        }
        // SAFETY: the library says how long it is, and it isn't released yet.
        unsafe {
            let bytes = (*slice_from_raw_parts(buffer.value.cast::<u8>(), buffer.length)).to_vec();
            let release: Symbol<Release<Buffer>> = self.get("gss_release_buffer")?;
            release(&mut 0, &raw mut buffer);
            Ok(bytes)
        }
    }

    /// In words, if a call has failed.
    fn check(&self, status: u32, detail: u32) -> Result<(), String> {
        if status & FAILED == 0 {
            return Ok(());
        }
        // What the mechanism says is the more exact one.
        let words = match detail {
            0 => self.describe(status, OF_GSSAPI)?,
            detail => self.describe(detail, OF_THE_MECHANISM)?,
        };
        Err(words)
    }

    fn describe(&self, status: u32, kind: c_int) -> Result<String, String> {
        type Display =
            unsafe extern "C" fn(*mut u32, u32, c_int, *const Oid, *mut u32, *mut Buffer) -> u32;
        let mut text = Buffer::EMPTY;
        // SAFETY: as GSSAPI declares it, and all pointers are valid.
        unsafe {
            let display: Symbol<Display> = self.get("gss_display_status")?;
            let mechanism = Oid::new(KERBEROS);
            display(
                &mut 0,
                status,
                kind,
                &raw const mechanism,
                &mut 0,
                &raw mut text,
            );
        }
        Ok(String::from_utf8_lossy(&self.take(text)?).into_owned())
    }

    fn release(&self, name: &str, mut handle: Handle) -> Result<(), String> {
        if !handle.is_null() {
            // SAFETY: the callers give the function that belongs to the handle, and don't use it
            // again.
            unsafe { self.get::<Release<Handle>>(name)?(&mut 0, &raw mut handle) };
        }
        Ok(())
    }

    fn forget(&self, mut context: Handle) -> Result<(), String> {
        type Delete = unsafe extern "C" fn(*mut u32, *mut Handle, *mut Buffer) -> u32;
        if !context.is_null() {
            // SAFETY: as GSSAPI declares it. It doesn't have to write what the other side could
            // be told.
            unsafe {
                let delete: Symbol<Delete> = self.get("gss_delete_sec_context")?;
                delete(&mut 0, &raw mut context, null_mut());
            }
        }
        Ok(())
    }
}

/// `service` is like `HTTP@computer`.
pub fn ticket_for(service: &str) -> Result<Vec<u8>, String> {
    type Import = unsafe extern "C" fn(*mut u32, *const Buffer, *const Oid, *mut Handle) -> u32;
    type Init = unsafe extern "C" fn(
        *mut u32,
        Handle,
        *mut Handle,
        Handle,
        *const Oid,
        u32,
        u32,
        *const c_void,
        *const Buffer,
        *mut *const Oid,
        *mut Buffer,
        *mut u32,
        *mut u32,
    ) -> u32;

    let gssapi = Gssapi::new()?;
    let (mut detail, mut name) = (0, null_mut());
    let text = Buffer::new(service.as_bytes());
    let kind = Oid::new(SERVICE);
    // SAFETY: as GSSAPI declares it, and all pointers are valid.
    let status = unsafe {
        let import: Symbol<Import> = gssapi.get("gss_import_name")?;
        import(&mut detail, &raw const text, &raw const kind, &raw mut name)
    };
    gssapi.check(status, detail)?;

    let (mut context, mut ticket) = (null_mut(), Buffer::EMPTY);
    let mechanism = Oid::new(KERBEROS);
    // SAFETY: as GSSAPI declares it, and all pointers are valid. The others are optional.
    let status = unsafe {
        let init: Symbol<Init> = gssapi.get("gss_init_sec_context")?;
        init(
            &mut detail,
            null_mut(),
            &raw mut context,
            name,
            &raw const mechanism,
            // TLS says who the computer is, so it doesn't have to answer.
            0,
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            &raw mut ticket,
            null_mut(),
            null_mut(),
        )
    };
    let checked = gssapi.check(status, detail);
    let ticket = gssapi.take(ticket)?;
    gssapi.forget(context)?;
    gssapi.release("gss_release_name", name)?;
    checked.map(|()| ticket)
}

#[cfg(target_os = "linux")]
pub fn check(ticket: &[u8], keytab: Option<&std::path::Path>) -> Result<String, String> {
    use std::ffi::{CStr, CString, c_char};
    use std::os::unix::ffi::OsStrExt;
    type Register = unsafe extern "C" fn(*const c_char) -> u32;
    type Accept = unsafe extern "C" fn(
        *mut u32,
        *mut Handle,
        Handle,
        *const Buffer,
        *const c_void,
        *mut Handle,
        *mut *const Oid,
        *mut Buffer,
        *mut u32,
        *mut u32,
        *mut Handle,
    ) -> u32;

    let gssapi = Gssapi::new()?;
    if let Some(keytab) = keytab {
        let file = CString::new(keytab.as_os_str().as_bytes())
            .map_err(|_| "The keytab's name can't be used")?;
        // SAFETY: as MIT Kerberos declares it. It copies the name.
        let status = unsafe {
            let register: Symbol<Register> = gssapi.get("krb5_gss_register_acceptor_identity")?;
            register(CStr::as_ptr(&file))
        };
        gssapi.check(status, 0)?;
    }
    let received = Buffer::new(ticket);
    let (mut detail, mut context, mut name) = (0, null_mut(), null_mut());
    let (mut mechanism, mut answer) = (std::ptr::null(), Buffer::EMPTY);
    // SAFETY: as GSSAPI declares it, and all pointers are valid. The others are optional.
    let status = unsafe {
        let accept: Symbol<Accept> = gssapi.get("gss_accept_sec_context")?;
        accept(
            &mut detail,
            &raw mut context,
            null_mut(),
            &raw const received,
            null_mut(),
            &raw mut name,
            &raw mut mechanism,
            &raw mut answer,
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    let checked = gssapi.check(status, detail).and_then(|()| {
        // The library can have others, whose names could mean something else.
        // SAFETY: it is null or points to one of the library's own, which stay.
        let mechanism = unsafe { mechanism.as_ref() }.map(|oid| {
            // SAFETY: it says itself how long it is.
            unsafe { &*slice_from_raw_parts(oid.elements.cast::<u8>(), oid.length as usize) }
        });
        if status != COMPLETE {
            Err("It isn't complete".into())
        } else if !mechanism.is_some_and(|one| one == KERBEROS || one == KERBEROS_OF_WINDOWS) {
            Err("It isn't from Kerberos".into())
        } else {
            read_name(&gssapi, name)
        }
    });
    gssapi.take(answer)?;
    gssapi.forget(context)?;
    gssapi.release("gss_release_name", name)?;
    checked
}

#[cfg(target_os = "linux")]
fn read_name(gssapi: &Gssapi, name: Handle) -> Result<String, String> {
    type Display = unsafe extern "C" fn(*mut u32, Handle, *mut Buffer, *mut *const Oid) -> u32;
    let (mut detail, mut text) = (0, Buffer::EMPTY);
    // SAFETY: as GSSAPI declares it, and all pointers are valid. The last one is optional.
    let status = unsafe {
        let display: Symbol<Display> = gssapi.get("gss_display_name")?;
        display(&mut detail, name, &raw mut text, null_mut())
    };
    gssapi.check(status, detail)?;
    String::from_utf8(gssapi.take(text)?).map_err(|_| "Its name can't be read".into())
}
