//! The certificates that Windows keeps, also those on smart cards. Keys never leave their place.
//! Windows asks for a card's PIN itself.

use super::Whose;
use rustls::sign::CertifiedKey;
use rustls_cng::signer::CngSigningKey;
use rustls_cng::store::{CertStore, CertStoreType};
use std::sync::Arc;

pub fn certificates(whose: Whose) -> Result<Vec<CertifiedKey>, String> {
    let place = match whose {
        Whose::Person => CertStoreType::CurrentUser,
        Whose::Computer => CertStoreType::LocalMachine,
    };
    let problem = |reason| format!("Windows doesn't show its certificates: {reason}");
    let store = CertStore::open(place, "My").map_err(problem)?;
    let certificates = store.find_all().map_err(problem)?;
    let certificates = certificates.iter().filter_map(|one| {
        // Some have no key here, or one that only administrators may use.
        let key = CngSigningKey::new(one.acquire_key(true).ok()?).ok()?;
        let chain = one.as_chain_der().ok()?;
        let chain = chain.into_iter().map(Into::into).collect();
        Some(CertifiedKey::new(chain, Arc::new(key)))
    });
    Ok(certificates.collect())
}
