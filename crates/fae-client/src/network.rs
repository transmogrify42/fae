//! Reaches a desktop over the network with QUIC, or with HTTPS where UDP is blocked.

use crate::identity::Identity;
use crate::keychain;
use crate::session::{Proof, Route};
use aws_lc_rs::digest::{SHA256, digest};
use fae_protocol::link::{Fingerprint, Link, Place};
use fae_protocol::web::{HTTP, WebSocket};
use fae_protocol::{ALPN, Direct};
use quinn::crypto::rustls::QuicClientConfig;
use quinn::{ClientConfig, ConnectionError, Endpoint, TransportErrorCode};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{AlertDescription, CertificateError, DigitallySignedStruct, SignatureScheme};
use std::error::Error;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

/// How long an address gets to answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// HTTPS is only tried when QUIC takes longer than this, because lost data holds up
/// everything after it there.
const HEAD_START: Duration = Duration::from_secs(1);

/// Notice that the connection is lost after this long without any sign of life.
const SILENCE: Duration = Duration::from_secs(10);

/// How long saying goodbye may take.
const FAREWELL: Duration = Duration::from_millis(300);

/// The way to a desktop's port.
pub struct Network {
    place: Place,
    entry: Entry,
    /// Only a desktop with this certificate is the right one. None while it isn't known.
    expected: Option<Fingerprint>,
    /// From the last connection.
    seen: Option<Fingerprint>,
    /// None if the last connection uses HTTPS.
    endpoint: Option<Endpoint>,
}

impl Network {
    pub fn new(link: Link) -> Self {
        Self {
            place: link.place.clone(),
            expected: Some(link.fingerprint),
            entry: Entry::Link {
                token: keychain::recall(&link),
                link,
            },
            seen: None,
            endpoint: None,
        }
    }

    pub fn with_password(place: Place, password: String) -> Self {
        Self {
            place,
            entry: Entry::Password(password),
            expected: None,
            seen: None,
            endpoint: None,
        }
    }
}

impl Network {
    /// For a session that began in another way and has a token.
    pub(crate) fn with_token(place: Place, certificate: Fingerprint) -> Self {
        Self {
            place,
            entry: Entry::Token,
            expected: Some(certificate),
            seen: None,
            endpoint: None,
        }
    }
}

/// How this person gets in.
enum Entry {
    Link {
        link: Link,
        /// From an earlier session.
        token: Option<Vec<u8>>,
    },
    Password(String),
    /// With a token that the session has.
    Token,
}

impl Route for Network {
    type From = From;
    type To = To;

    async fn open(&mut self) -> Result<(From, To), String> {
        let connected = connect(&self.place, self.expected, None).await?;
        self.seen = connected.certificate;
        self.endpoint = connected.endpoint;
        Ok((connected.from, connected.to))
    }

    /// The link goes first, so that nobody else can use it later. Others may have seen it.
    fn proofs(&self) -> Vec<Proof> {
        match &self.entry {
            Entry::Link { link, token } => {
                let link = link.secret.to_vec();
                let secrets = [link].into_iter().chain(token.clone());
                secrets.map(Proof::Secret).collect()
            }
            Entry::Password(password) => vec![Proof::Password(password.clone())],
            Entry::Token => Vec::new(),
        }
    }

    fn certificate(&self) -> Option<Fingerprint> {
        self.seen
    }

    fn computer(&self) -> Option<&str> {
        Some(&self.place.computer)
    }

    fn port(&self) -> Option<u16> {
        Some(self.place.port)
    }

    fn welcome(&mut self, token: &[u8], _: Option<Direct>) -> bool {
        // Whoever knew the password has this certificate. Nobody else gets the token.
        self.expected = self.seen.or(self.expected);
        if let Entry::Link { link, token: kept } = &self.entry
            && kept.as_deref() != Some(token)
        {
            keychain::keep(link, token);
        }
        true
    }

    async fn close(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            endpoint.close(0_u32.into(), &[]);
            let _ = timeout(FAREWELL, endpoint.wait_idle()).await;
        }
    }
}

pub(crate) type From = Box<dyn AsyncRead + Send + Unpin>;
pub(crate) type To = Box<dyn AsyncWrite + Send + Unpin>;

pub(crate) struct Connected {
    pub certificate: Option<Fingerprint>,
    /// None for HTTPS.
    pub endpoint: Option<Endpoint>,
    pub from: From,
    pub to: To,
}

pub(crate) async fn connect(
    place: &Place,
    expected: Option<Fingerprint>,
    identity: Option<&Arc<Identity>>,
) -> Result<Connected, String> {
    let Place { computer, port } = place;
    let addresses = tokio::net::lookup_host((computer.as_str(), *port)).await;
    let addresses = addresses.map_err(|reason| format!("Can't find {computer}: {reason}"))?;
    let addresses: Vec<SocketAddr> = addresses.collect();
    let problem = |reason| format!("Can't reach {computer} on port {port}: {reason}");

    let quic = |address| with_quic(address, expected, identity);
    let https = |address| with_https(address, expected, identity);
    let mut quic = pin!(first(&addresses, quic));
    let mut https = pin!(first(&addresses, https));
    // If both fail, QUIC's reason is the one to show.
    let connected = match timeout(HEAD_START, &mut quic).await {
        Ok(Ok(connected)) => Ok(connected),
        Ok(Err(reason)) => https.await.map_err(|_| reason),
        Err(_) => tokio::select! {
            result = &mut quic => match result {
                Ok(connected) => Ok(connected),
                Err(reason) => https.await.map_err(|_| reason),
            },
            result = &mut https => match result {
                Ok(connected) => Ok(connected),
                Err(_) => quic.await,
            },
        },
    };
    connected.map_err(problem)
}

/// Tries one address after the other.
async fn first<F: Future<Output = Result<Connected, String>>>(
    addresses: &[SocketAddr],
    connect: impl Fn(SocketAddr) -> F,
) -> Result<Connected, String> {
    let mut problem = "it has no address".into();
    for &address in addresses {
        match timeout(PATIENCE, connect(address)).await {
            Ok(Ok(connected)) => return Ok(connected),
            Ok(Err(reason)) => problem = reason,
            Err(_) => problem = "it does not answer. A firewall may block this port".into(),
        }
    }
    Err(problem)
}

async fn with_quic(
    address: SocketAddr,
    expected: Option<Fingerprint>,
    identity: Option<&Arc<Identity>>,
) -> Result<Connected, String> {
    let ours: SocketAddr = if address.is_ipv6() {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    };
    let config = quic_config(expected, identity).map_err(|reason| reason.to_string())?;
    let endpoint = Endpoint::client(ours).map_err(|reason| reason.to_string())?;
    // The certificate is known, so its name doesn't matter.
    let connecting = endpoint
        .connect_with(config, address, "fae")
        .map_err(|reason| reason.to_string())?;
    let connection = connecting.await.map_err(|reason| explain(&reason))?;
    let streams = connection.open_bi().await;
    let (to, from) = streams.map_err(|reason| reason.to_string())?;
    let identity = connection.peer_identity();
    let chain = identity.and_then(|chain| chain.downcast::<Vec<CertificateDer>>().ok());
    Ok(Connected {
        certificate: chain.and_then(|chain| chain.first().map(fingerprint)),
        endpoint: Some(endpoint),
        from: Box::new(from),
        to: Box::new(to),
    })
}

fn explain(problem: &ConnectionError) -> String {
    let wrong_desktop = TransportErrorCode::crypto(AlertDescription::AccessDenied.into());
    match problem {
        ConnectionError::TransportError(error) if error.code == wrong_desktop => {
            "the desktop there is not the one from the link, which has probably ended".into()
        }
        other => other.to_string(),
    }
}

async fn with_https(
    address: SocketAddr,
    expected: Option<Fingerprint>,
    identity: Option<&Arc<Identity>>,
) -> Result<Connected, String> {
    let connect = async {
        let tls = encryption(expected, identity, HTTP)?;
        let stream = TcpStream::connect(address).await?;
        // Otherwise a key can wait until the server has confirmed the one before.
        stream.set_nodelay(true)?;
        let name = ServerName::try_from("fae")?;
        let connecting = TlsConnector::from(Arc::new(tls)).connect(name, stream);
        let stream = connecting.await?;
        let chain = stream.get_ref().1.peer_certificates();
        let certificate = chain.and_then(|chain| chain.first().map(fingerprint));
        let socket = WebSocket::connect(stream, &address.to_string()).await?;
        Ok((socket, certificate))
    };
    let (socket, certificate) = connect
        .await
        .map_err(|reason: Box<dyn Error + Send + Sync>| reason.to_string())?;
    let (stream, passing) = socket.open();
    tokio::spawn(passing);
    let (from, to) = tokio::io::split(stream);
    Ok(Connected {
        certificate,
        endpoint: None,
        from: Box::new(from),
        to: Box::new(to),
    })
}

fn fingerprint(certificate: &CertificateDer) -> Fingerprint {
    let hash = digest(&SHA256, certificate);
    hash.as_ref().try_into().expect("SHA-256 has 32 bytes")
}

fn encryption(
    expected: Option<Fingerprint>,
    identity: Option<&Arc<Identity>>,
    protocol: &[u8],
) -> Result<rustls::ClientConfig, rustls::Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = OnlyThisOne {
        expected,
        provider: Arc::clone(&provider),
    };
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier));
    let mut tls = match identity {
        Some(identity) => tls.with_client_cert_resolver(Arc::clone(identity) as _),
        None => tls.with_no_client_auth(),
    };
    tls.alpn_protocols = vec![protocol.to_vec()];
    Ok(tls)
}

fn quic_config(
    expected: Option<Fingerprint>,
    identity: Option<&Arc<Identity>>,
) -> Result<ClientConfig, Box<dyn Error>> {
    let tls = encryption(expected, identity, ALPN)?;
    let mut config = ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
    let mut transport = quinn::TransportConfig::default();
    transport
        .keep_alive_interval(Some(SILENCE / 4))
        .max_idle_timeout(Some(SILENCE.try_into()?));
    config.transport_config(Arc::new(transport));
    Ok(config)
}

/// Accepts only the certificate that the link names. With a password there is none yet, and
/// the password then shows whether the certificate is the right one.
#[derive(Debug)]
struct OnlyThisOne {
    expected: Option<Fingerprint>,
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
        if self
            .expected
            .is_none_or(|expected| fingerprint(certificate) == expected)
        {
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
        Err(rustls::Error::General("Fae only uses TLS 1.3".into()))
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
