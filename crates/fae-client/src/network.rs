//! Reaches a desktop over the network with QUIC.

use crate::session::Route;
use aws_lc_rs::digest::{SHA256, digest};
use fae_protocol::ALPN;
use fae_protocol::link::{Fingerprint, Link};
use quinn::crypto::rustls::QuicClientConfig;
use quinn::{ClientConfig, Endpoint, RecvStream, SendStream};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};
use std::error::Error;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

/// How long an address gets to answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// Notice that the connection is lost after this long without any sign of life.
const SILENCE: Duration = Duration::from_secs(10);

/// How long saying goodbye may take.
const FAREWELL: Duration = Duration::from_millis(300);

/// The way to the desktop that a link leads to.
pub struct Network {
    link: Link,
    endpoint: Option<Endpoint>,
}

impl Network {
    pub fn new(link: Link) -> Self {
        Self {
            link,
            endpoint: None,
        }
    }
}

impl Route for Network {
    type From = RecvStream;
    type To = SendStream;

    async fn open(&mut self) -> Result<(RecvStream, SendStream), String> {
        let (endpoint, from, to) = connect(&self.link).await?;
        self.endpoint = Some(endpoint);
        Ok((from, to))
    }

    async fn close(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            endpoint.close(0_u32.into(), &[]);
            let _ = tokio::time::timeout(FAREWELL, endpoint.wait_idle()).await;
        }
    }
}

type Connected = (Endpoint, RecvStream, SendStream);

async fn connect(link: &Link) -> Result<Connected, String> {
    let Link { computer, port, .. } = link;
    let config = configure(link.fingerprint)
        .map_err(|reason| format!("Can't set up a secure connection: {reason}"))?;
    let addresses = tokio::net::lookup_host((computer.as_str(), *port)).await;
    let addresses = addresses.map_err(|reason| format!("Can't find {computer}: {reason}"))?;
    let mut problem = format!("Can't find {computer}");
    for address in addresses {
        match connect_to(address, config.clone()).await {
            Ok(connected) => return Ok(connected),
            Err(reason) => problem = format!("Can't reach {computer} on port {port}: {reason}"),
        }
    }
    Err(problem)
}

async fn connect_to(address: SocketAddr, config: ClientConfig) -> Result<Connected, String> {
    let ours: SocketAddr = if address.is_ipv6() {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    };
    let endpoint = Endpoint::client(ours).map_err(|reason| reason.to_string())?;
    // The certificate is known, so its name doesn't matter.
    let connecting = endpoint
        .connect_with(config, address, "fae")
        .map_err(|reason| reason.to_string())?;
    let connecting = tokio::time::timeout(PATIENCE, connecting).await;
    let connection = connecting
        .map_err(|_| "it does not answer. A firewall may block this port for UDP")?
        .map_err(|reason| reason.to_string())?;
    let streams = connection.open_bi().await;
    let (to, from) = streams.map_err(|reason| reason.to_string())?;
    Ok((endpoint, from, to))
}

fn configure(fingerprint: Fingerprint) -> Result<ClientConfig, Box<dyn Error>> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = OnlyThisOne {
        fingerprint,
        provider: Arc::clone(&provider),
    };
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let mut config = ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
    let mut transport = quinn::TransportConfig::default();
    transport
        .keep_alive_interval(Some(SILENCE / 4))
        .max_idle_timeout(Some(SILENCE.try_into()?));
    config.transport_config(Arc::new(transport));
    Ok(config)
}

/// Accepts only the certificate that the link names.
#[derive(Debug)]
struct OnlyThisOne {
    fingerprint: Fingerprint,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for OnlyThisOne {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer,
        _: &[CertificateDer],
        _: &ServerName,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if digest(&SHA256, certificate).as_ref() == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            let problem = CertificateError::ApplicationVerificationFailure;
            Err(rustls::Error::InvalidCertificate(problem))
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("QUIC always uses TLS 1.3".into()))
    }

    /// Checks that the other side has the certificate's key, and not just a copy of it.
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let known = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, certificate, signature, known)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        let known = &self.provider.signature_verification_algorithms;
        known.supported_schemes()
    }
}
