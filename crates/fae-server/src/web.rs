//! Asking web servers for something.

use rustls_native_certs::load_native_certs;
use std::sync::Arc;
use std::time::Duration;
use ureq::Agent;
use ureq::tls::{Certificate, RootCerts, TlsConfig};

/// How long a server may take for one answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// Follows this many redirects. After the last one, the redirect itself is the answer.
pub fn agent(redirects: u32) -> Agent {
    // Those of the computer, which can have the organization's own.
    let trusted = load_native_certs().certs;
    let trusted: Vec<_> = trusted
        .iter()
        .map(|certificate| Certificate::from_der(certificate).to_owned())
        .collect();
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::Specific(Arc::new(trusted)))
        .unversioned_rustls_crypto_provider(
            Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
        );
    let config = Agent::config_builder()
        .tls_config(tls.build())
        .timeout_global(Some(PATIENCE))
        .http_status_as_error(false)
        .max_redirects(redirects)
        .max_redirects_will_error(false);
    config.build().into()
}
