//! Kerberos tickets, with which people prove who they are without a password. The system's library
//! for them is opened while running, so that Fae itself doesn't need it.

#[cfg(unix)]
mod gssapi;
#[cfg(windows)]
mod sspi;

/// A ticket that proves to one computer who the person is that runs this. It works once.
/// Browsers ask for tickets for the same service, so the computer only needs one key.
pub fn ticket_for(computer: &str) -> Result<Vec<u8>, String> {
    #[cfg(unix)]
    return gssapi::ticket_for(&format!("HTTP@{computer}"));
    #[cfg(windows)]
    return sspi::ticket_for(&format!("HTTP/{computer}"));
}

/// Who a ticket is from, such as `zoe@EXAMPLE.COM`. The computer's keys are in `keytab`, or
/// where they usually are.
#[cfg(target_os = "linux")]
pub use gssapi::check;
