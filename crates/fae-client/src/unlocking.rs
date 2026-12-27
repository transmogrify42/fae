//! What opens a sealed history here. Nobody else has its key, so the desktop keeps that encrypted for
//! each certificate and each device that may have it.
//!
//! Someone's certificate opens it wherever they sign in with it. Without one, or with one that can only
//! sign, this computer has a key of its own, and another device has to let it in once.

use crate::identity::{Identity, Opener};
use crate::{kept, keychain};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use fae_clippings::{Device, KeyBytes, code, holder_id, wrap};
use fae_protocol::Holder;
use std::sync::Arc;

pub struct Unlocking {
    /// What they have signed in with.
    identity: Option<Arc<Identity>>,
    /// None until something needs it.
    device: Option<Device>,
}

impl Unlocking {
    pub fn new(identity: Option<Arc<Identity>>) -> Self {
        Self {
            identity,
            device: None,
        }
    }

    fn openers(&self) -> &[Opener] {
        (self.identity.as_ref()).map_or(&[], |identity| &identity.openers)
    }

    pub fn has_certificate(&self) -> bool {
        !self.openers().is_empty()
    }

    fn device(&mut self) -> Result<&Device, String> {
        if self.device.is_none() {
            let kept = || keychain::device_key().or_else(kept::device_key);
            let known = kept().and_then(|key| Device::from_secret(&key));
            let device = match known {
                Some(device) => device,
                None => {
                    let device = Device::make()?;
                    let key = device.secret()?;
                    keychain::keep_device_key(&key);
                    if keychain::device_key().is_none() {
                        kept::keep_device_key(&key);
                    }
                    if kept().as_ref() != Some(&key) {
                        return Err("This computer has no safe place for a key".into());
                    }
                    device
                }
            };
            self.device = Some(device);
        }
        Ok(self.device.as_ref().expect("it is there now"))
    }

    /// The history's key, if one of these is for this computer or for the certificate.
    pub fn open(&mut self, holders: &[Holder]) -> Option<KeyBytes> {
        let find = |public: &[u8]| {
            let id = holder_id(public);
            let holder = holders.iter().find(|holder| holder.id == id)?;
            let wrapped = BASE64.decode(&holder.wrapped).ok()?;
            (!wrapped.is_empty()).then_some(wrapped)
        };
        for opener in self.openers() {
            let key = find(&opener.public).map(|wrapped| opener.unwrap(&wrapped));
            if let Some(Ok(key)) = key {
                return Some(key);
            }
        }
        let device = self.device().ok()?;
        let wrapped = find(&device.public().ok()?)?;
        device.unwrap(&wrapped).ok()
    }

    /// What asks for the key here: the certificate if it can open something, and this computer
    /// otherwise.
    pub fn own(&mut self) -> Result<Holder, String> {
        if let Some(opener) = self.openers().iter().find(|opener| opener.works()) {
            return Ok(holder(&opener.public, opener.name.clone(), true));
        }
        let name = match computer() {
            Some(computer) => format!("Fae on {computer}"),
            None => "Fae".into(),
        };
        Ok(holder(&self.device()?.public()?, name, false))
    }

    /// Whether this is the certificate here, or this computer.
    pub fn is_own(&self, holder: &Holder) -> bool {
        let device = self.device.as_ref().and_then(|device| device.public().ok());
        let openers = self.openers().iter().map(|opener| &opener.public);
        openers
            .chain(&device)
            .any(|public| holder_id(public) == holder.id)
    }
}

fn holder(public: &[u8], name: String, is_certificate: bool) -> Holder {
    Holder {
        id: holder_id(public),
        name,
        is_certificate,
        public: BASE64.encode(public),
        wrapped: String::new(),
    }
}

/// Lets them open the history that has this key.
pub fn allow(key: &KeyBytes, holder: Holder) -> Result<Holder, String> {
    let public = BASE64.decode(&holder.public);
    let public = public.map_err(|_| "This device has no key")?;
    Ok(Holder {
        // Otherwise someone could have compared the code of another one.
        id: holder_id(&public),
        wrapped: BASE64.encode(wrap(key, &public)?),
        ..holder
    })
}

/// What someone compares before they allow it.
pub fn code_of(holder: &Holder) -> String {
    code(&BASE64.decode(&holder.public).unwrap_or_default())
}

fn computer() -> Option<String> {
    #[cfg(unix)]
    let name = rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned();
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok()?;
    let name = name.trim_end_matches(".local");
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_is_allowed_opens_it() {
        let (one, other) = (Device::make().unwrap(), Device::make().unwrap());
        let mut unlocking = Unlocking {
            identity: None,
            device: Some(other),
        };
        let asks = unlocking.own().unwrap();
        assert!(unlocking.is_own(&asks) && asks.wrapped.is_empty());
        assert_eq!(unlocking.open(std::slice::from_ref(&asks)), None);
        let key = [9; 32];
        let first = holder(&one.public().unwrap(), "One".into(), false);
        let all = [first, asks].map(|holder| allow(&key, holder).unwrap());
        assert_eq!(unlocking.open(&all), Some(key));
        assert_eq!(unlocking.open(&all[..1]), None);
    }
}
