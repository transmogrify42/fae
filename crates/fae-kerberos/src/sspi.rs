//! Tickets from Windows, which has one for everyone who signs in to it with Active Directory.

use windows::Win32::Security::Authentication::Identity::{
    AcquireCredentialsHandleW, DeleteSecurityContext, FreeContextBuffer, FreeCredentialsHandle,
    ISC_REQ_ALLOCATE_MEMORY, InitializeSecurityContextW, SECBUFFER_TOKEN, SECBUFFER_VERSION,
    SECPKG_CRED_OUTBOUND, SECURITY_NATIVE_DREP, SecBuffer, SecBufferDesc,
};
use windows::Win32::Security::Credentials::SecHandle;
use windows::core::{HSTRING, w};

struct Credentials(SecHandle);

impl Drop for Credentials {
    fn drop(&mut self) {
        // SAFETY: nothing else uses them.
        let _ = unsafe { FreeCredentialsHandle(&self.0) };
    }
}

/// `service` is like `HTTP/computer`.
pub fn ticket_for(service: &str) -> Result<Vec<u8>, String> {
    let told = |reason: windows::core::Error| reason.message();
    let mut own = Credentials(SecHandle::default());
    // SAFETY: the handle has room for the answer. The rest means whoever runs this.
    unsafe {
        AcquireCredentialsHandleW(
            None,
            w!("Kerberos"),
            SECPKG_CRED_OUTBOUND,
            None,
            None,
            None,
            None,
            &mut own.0,
            None,
        )
    }
    .map_err(told)?;
    let mut ticket = SecBuffer {
        BufferType: SECBUFFER_TOKEN,
        ..SecBuffer::default()
    };
    let mut answer = SecBufferDesc {
        ulVersion: SECBUFFER_VERSION,
        cBuffers: 1,
        pBuffers: &mut ticket,
    };
    let (mut context, mut about) = (SecHandle::default(), 0);
    let service = HSTRING::from(service);
    // SAFETY: Windows makes the ticket's memory itself, as asked. TLS says who the computer is, so
    // it doesn't have to answer, and the context isn't needed any more.
    unsafe {
        let status = InitializeSecurityContextW(
            Some(&own.0),
            None,
            Some(service.as_ptr()),
            ISC_REQ_ALLOCATE_MEMORY,
            0,
            SECURITY_NATIVE_DREP,
            None,
            0,
            Some(&mut context),
            Some(&mut answer),
            &mut about,
            None,
        );
        status.ok().map_err(told)?;
        let _ = DeleteSecurityContext(&context);
        let start = ticket.pvBuffer.cast::<u8>().cast_const();
        if start.is_null() {
            return Err("Windows gave an empty one".into());
        }
        let bytes = std::slice::from_raw_parts(start, ticket.cbBuffer as usize).to_vec();
        let _ = FreeContextBuffer(ticket.pvBuffer);
        Ok(bytes)
    }
}
