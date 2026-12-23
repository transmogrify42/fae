//! Lets people connect over the network with QUIC, or with HTTPS where UDP is blocked.
//!
//! A desktop makes its own certificate when it starts. Links carry its fingerprint, so
//! the client knows that it reached the right desktop without anyone vouching for it.

use aws_lc_rs::digest::{SHA256, digest};
use fae_protocol::ALPN;
use fae_protocol::link::Fingerprint;
use fae_protocol::web::HTTP;
use quinn::congestion::BbrConfig;
use quinn::crypto::rustls::QuicServerConfig;
use quinn::{Endpoint, EndpointConfig, ServerConfig, TokioRuntime, VarInt};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::error::Error;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, UdpSocket};
use std::sync::Arc;
use std::time::Duration;
use tokio_rustls::TlsAcceptor;

/// The same number for UDP and TCP.
pub struct Port {
    pub udp: UdpSocket,
    pub tcp: TcpListener,
}

pub struct Certificate {
    certificate: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
}

impl Certificate {
    pub fn new() -> Result<Self, String> {
        let made = rcgen::generate_simple_self_signed(["fae".into()])
            .map_err(|reason| format!("Can't make a certificate: {reason}"))?;
        Ok(Self {
            certificate: made.cert.into(),
            key: PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()).into(),
        })
    }

    pub fn fingerprint(&self) -> Fingerprint {
        let hash = digest(&SHA256, &self.certificate);
        hash.as_ref().try_into().expect("SHA-256 has 32 bytes")
    }
}

/// Takes a port, on every address that this computer has.
pub fn open_port(port: u16) -> io::Result<Port> {
    let open = |address: IpAddr| -> io::Result<Port> {
        Ok(Port {
            udp: UdpSocket::bind((address, port))?,
            tcp: TcpListener::bind((address, port))?,
        })
    };
    // This also takes IPv4, unless IPv6 is turned off.
    open(Ipv6Addr::UNSPECIFIED.into()).or_else(|reason| {
        if reason.kind() == io::ErrorKind::AddrInUse {
            return Err(reason);
        }
        open(Ipv4Addr::UNSPECIFIED.into())
    })
}

fn encryption(
    certificate: &Certificate,
    protocol: &[u8],
) -> Result<rustls::ServerConfig, rustls::Error> {
    let Certificate { certificate, key } = certificate;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key.clone_key())?;
    tls.alpn_protocols = vec![protocol.to_vec()];
    Ok(tls)
}

/// Encrypts connections over TCP.
pub fn https(certificate: &Certificate) -> Result<TlsAcceptor, rustls::Error> {
    let tls = encryption(certificate, HTTP)?;
    Ok(TlsAcceptor::from(Arc::new(tls)))
}

/// Starts answering with QUIC. Must be called while a runtime is running.
pub fn quic(port: UdpSocket, certificate: &Certificate) -> Result<Endpoint, Box<dyn Error>> {
    let tls = encryption(certificate, ALPN)?;
    let mut config = ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
    let mut transport = quinn::TransportConfig::default();
    // Everything goes through one stream that the client opens.
    transport
        // It measures how much the network carries. The usual ones slow down whenever
        // something is lost, which is most of the time on some wireless networks.
        .congestion_controller_factory(Arc::new(BbrConfig::default()))
        .max_concurrent_bidi_streams(VarInt::from_u32(1))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .max_idle_timeout(Some(Duration::from_secs(15).try_into()?));
    config.transport_config(Arc::new(transport));
    let endpoint = Endpoint::new(
        EndpointConfig::default(),
        Some(config),
        port,
        Arc::new(TokioRuntime),
    )?;
    Ok(endpoint)
}
