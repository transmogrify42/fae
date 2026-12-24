//! Lets people connect over the network with QUIC, or with HTTPS where UDP is blocked.

use super::certificates::{Certificates, provider};
use super::web_transport::HTTP3;
use fae_protocol::ALPN;
use fae_protocol::web::HTTP;
use quinn::congestion::BbrConfig;
use quinn::crypto::rustls::QuicServerConfig;
use quinn::{Endpoint, EndpointConfig, ServerConfig, TokioRuntime, VarInt};
use rustls::server::NoClientAuth;
use rustls::server::danger::ClientCertVerifier;
use socket2::{Domain, Socket, Type};
use std::error::Error;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, UdpSocket};
use std::sync::Arc;
use std::time::Duration;
use tokio_rustls::TlsAcceptor;

/// How many bytes of packets QUIC may keep until it can send them.
const PACKETS: usize = 64 << 10;

/// The same number for UDP and TCP.
pub struct Port {
    pub udp: UdpSocket,
    pub tcp: TcpListener,
}

/// Takes a port, on every address that this computer has.
pub fn open_port(port: u16) -> io::Result<Port> {
    let open = |address: IpAddr| -> io::Result<Port> {
        let address = SocketAddr::new(address, port);
        let socket = |kind| {
            let socket = Socket::new(Domain::for_address(address), kind, None)?;
            if address.is_ipv6() {
                // Otherwise Windows takes only IPv6.
                socket.set_only_v6(false)?;
            }
            // On Windows, this would let other programs take the port too.
            if cfg!(unix) && kind == Type::STREAM {
                // A desktop that has just ended leaves connections behind for a while.
                socket.set_reuse_address(true)?;
            }
            socket.bind(&address.into())?;
            io::Result::Ok(socket)
        };
        let tcp = socket(Type::STREAM)?;
        tcp.listen(128)?;
        Ok(Port {
            udp: socket(Type::DGRAM)?.into(),
            tcp: tcp.into(),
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

/// Checks the certificates that people have for themselves.
pub type OfPeople = Arc<dyn ClientCertVerifier>;

fn encryption(
    certificates: &Arc<Certificates>,
    of_people: Option<OfPeople>,
    protocols: &[&[u8]],
) -> Result<rustls::ServerConfig, rustls::Error> {
    let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(of_people.unwrap_or_else(|| Arc::new(NoClientAuth)))
        .with_cert_resolver(certificates.clone());
    tls.alpn_protocols = protocols.iter().map(|name| name.to_vec()).collect();
    Ok(tls)
}

/// Encrypts connections over TCP.
pub fn https(
    certificates: &Arc<Certificates>,
    of_people: Option<OfPeople>,
) -> Result<TlsAcceptor, rustls::Error> {
    let tls = encryption(certificates, of_people, &[HTTP])?;
    Ok(TlsAcceptor::from(Arc::new(tls)))
}

/// Starts answering with QUIC. Must be called while a runtime is running.
pub fn quic(
    port: UdpSocket,
    certificates: &Arc<Certificates>,
    of_people: Option<OfPeople>,
) -> Result<Endpoint, Box<dyn Error>> {
    let tls = encryption(certificates, of_people, &[ALPN, HTTP3])?;
    let mut config = ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
    let mut transport = quinn::TransportConfig::default();
    // Everything goes through one stream that the client opens. Browsers need another one to
    // start with, and three for HTTP/3 itself.
    transport
        // It measures how much the network carries. The usual ones slow down whenever
        // something is lost, which is most of the time on some wireless networks.
        .congestion_controller_factory(Arc::new(BbrConfig::default()))
        // Sound goes ahead of pictures, but not of what is in here already.
        .datagram_send_buffer_size(PACKETS)
        .max_concurrent_bidi_streams(VarInt::from_u32(2))
        .max_concurrent_uni_streams(VarInt::from_u32(3))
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
