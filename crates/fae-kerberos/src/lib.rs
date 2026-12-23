//! Kerberos tickets, with which people prove who they are without a password. The system's library
//! for them is opened while running, so that Fae itself doesn't need it.

#[cfg(target_os = "linux")]
mod gssapi;

/// A ticket that proves to one computer who the person is that runs this. It works once.
/// Browsers ask for tickets for the same service, so the computer only needs one key.
#[cfg(target_os = "linux")]
pub fn ticket_for(computer: &str) -> Result<Vec<u8>, String> {
    gssapi::ticket_for(&format!("HTTP@{computer}"))
}

#[cfg(not(target_os = "linux"))]
pub fn ticket_for(_computer: &str) -> Result<Vec<u8>, String> {
    Err("Fae can only use Kerberos on Linux so far".into())
}

/// Who a ticket is from, such as `zoe@EXAMPLE.COM`. The computer's keys are in `keytab`, or
/// where they usually are.
#[cfg(target_os = "linux")]
pub use gssapi::check;
