//! Accepts connections from the network, whatever is behind them.

use super::certificates::{Certificates, hash};
use super::network::{self, OfPeople, Port};
use super::strangers::{Origin, Place, Places, Room};
use super::system;
use super::web_transport::{self, HTTP3};
use fae_network::lanes::{self, Heard, Packets};
use fae_protocol::VERSION;
use fae_protocol::link::Fingerprint;
use fae_web::{Asked, Call, Pages, Status};
use quinn::crypto::rustls::HandshakeData;
use quinn::{Endpoint, Incoming};
use rustls::pki_types::CertificateDer;
use std::error::Error;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, duplex};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_util::task::TaskTracker;

/// How long someone has to say something after connecting.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// How long someone gets to receive the last messages.
pub const FAREWELL: Duration = Duration::from_secs(1);

/// How much of what is sent may wait before it becomes packets.
const PASSING: usize = 64 << 10;

/// Someone who has connected.
pub struct Stranger {
    pub origin: Origin,
    /// The certificate whose key they have, and those that should vouch for it. Nobody has
    /// checked those. Empty if they have none.
    pub certificates: Vec<CertificateDer<'static>>,
}

/// What someone reads whose client is too old or too new.
pub fn other_version(what: &str, theirs: u16) -> String {
    format!(
        "This {what} speaks version {VERSION} of Fae's protocol and the client version {theirs}. \
         Install the same version of Fae on both"
    )
}

/// Passes on everything until the end. Pictures are large, and nothing here needs to know them.
#[cfg(target_os = "linux")]
pub async fn pass_on(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
) -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut buffer = vec![0; 256 << 10];
    loop {
        match from.read(&mut buffer).await? {
            0 => return Ok(()),
            length => to.write_all(&buffer[..length]).await?,
        }
        to.flush().await?;
    }
}

/// What people connect to.
pub trait Host: Clone + Send + Sync + 'static {
    /// For people who have to prove that they may connect.
    const ROOM: Room = Room { all: 128, each: 8 };

    /// The pages that browsers get.
    fn pages(&self, person: &Stranger) -> Pages<'static>;

    /// Serves someone who has to prove that they may connect. Until then they take one of the
    /// places for strangers. If they never do, this returns it, to keep until the connection has
    /// ended.
    fn serve(
        &self,
        from: &mut (impl AsyncRead + Unpin + Send),
        to: &mut (impl AsyncWrite + Unpin + Send),
        person: Stranger,
        place: Place,
    ) -> impl Future<Output = Option<Place>> + Send;

    /// Where to send the browser that has brought this form from a SAML provider. None if this
    /// has no provider.
    fn receive_form(
        &self,
        _form: &[u8],
        _person: &Stranger,
    ) -> impl Future<Output = Option<String>> + Send {
        std::future::ready(None)
    }

    /// What the console or a program gets that wants to know or do something.
    fn answer_call(
        &self,
        _call: &Call,
        _person: &Stranger,
    ) -> impl Future<Output = (Status, String)> + Send {
        std::future::ready((Status::NotFound, "{}".into()))
    }
}

/// The port that is open to the network.
pub struct Remote<H> {
    quic: Endpoint,
    tcp: TcpListener,
    tls: TlsAcceptor,
    certificates: Arc<Certificates>,
    host: H,
}

impl<H: Host> Remote<H> {
    pub fn listen(
        port: Port,
        certificates: Arc<Certificates>,
        of_people: Option<OfPeople>,
        host: H,
    ) -> Result<Self, Box<dyn Error>> {
        port.tcp.set_nonblocking(true)?;
        Ok(Self {
            quic: network::quic(port.udp, &certificates, of_people.clone())?,
            tcp: TcpListener::from_std(port.tcp)?,
            tls: network::https(&certificates, of_people)?,
            certificates,
            host,
        })
    }

    /// What ends all connections over QUIC. Without a word from here, clients would only notice after a while.
    pub fn farewell(&self) -> impl Future<Output = ()> + use<H> {
        let quic = self.quic.clone();
        async move {
            quic.close(0u32.into(), b"");
            let _ = timeout(FAREWELL, quic.wait_idle()).await;
        }
    }

    /// Lets people in from now on. The result waits until all connections have ended.
    pub fn accept(self) -> impl Future<Output = ()> {
        let Self {
            quic,
            tcp,
            tls,
            certificates,
            host,
        } = self;
        tokio::spawn(certificates.clone().renew());
        let places = Places::new(H::ROOM);
        let over_tcp = TaskTracker::new();
        tokio::spawn(accept_quic(quic.clone(), host.clone(), places.clone()));
        tokio::spawn(accept_https(
            tcp,
            tls,
            certificates,
            host,
            places,
            over_tcp.clone(),
        ));
        async move {
            over_tcp.close();
            tokio::join!(quic.wait_idle(), over_tcp.wait());
        }
    }
}

async fn accept_quic(endpoint: Endpoint, host: impl Host, places: Places) {
    while let Some(incoming) = endpoint.accept().await {
        // It is easy to send a packet with someone else's address on it.
        let origin = incoming.remote_address().ip().into();
        if places.are_scarce(origin) && !incoming.remote_address_validated() {
            let _ = incoming.retry();
            continue;
        }
        match places.take(origin) {
            Some(place) => {
                tokio::spawn(serve_quic(incoming, origin, host.clone(), place));
            }
            None => incoming.refuse(),
        }
    }
}

async fn accept_https(
    listener: TcpListener,
    tls: TlsAcceptor,
    certificates: Arc<Certificates>,
    host: impl Host,
    places: Places,
    running: TaskTracker,
) {
    loop {
        match listener.accept().await {
            Ok((stream, address)) => {
                let origin = address.ip().into();
                // Closes the connection if there is no place.
                if let Some(place) = places.take(origin) {
                    let (tls, host) = (tls.clone(), host.clone());
                    let hash = certificates.short_lived().map(|made| hash(&made));
                    running.spawn(serve_https(stream, tls, hash, origin, host, place));
                }
            }
            Err(reason) => {
                log!("Can't accept a connection: {reason}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn serve_quic(incoming: Incoming, origin: Origin, host: impl Host, place: Place) {
    let connect = async {
        let connection = incoming.await.ok()?;
        let about = connection.handshake_data()?.downcast::<HandshakeData>();
        if about.ok()?.protocol.as_deref() == Some(HTTP3) {
            let (session, to, from) = web_transport::accept(&connection).await.ok()?;
            return Some((connection, Some(session), from, to));
        }
        let (to, from) = connection.accept_bi().await.ok()?;
        Some((connection, None, from, to))
    };
    let Ok(Some((connection, session, from, mut to))) = timeout(PATIENCE, connect).await else {
        return;
    };
    let chain = connection.peer_identity();
    let chain = chain.and_then(|chain| chain.downcast::<Vec<CertificateDer>>().ok());
    let person = Stranger {
        origin,
        certificates: chain.map_or(Vec::new(), |chain| *chain),
    };
    let packets = if session.is_some() {
        Packets::WebTransport
    } else {
        Packets::Plain
    };
    let (mut messages, out) = duplex(PASSING);
    let (mut from, mouth) = Heard::new(from);
    let serving = async {
        let place = host.serve(&mut from, &mut messages, person, place).await;
        drop(messages);
        place
    };
    let sending = lanes::send(&connection, packets, out, &mut to, mouth);
    // If this fails, the connection has ended, and `serve` notices that too.
    let (_place, _) = tokio::join!(serving, sending);
    // Closing it at once would lose what is still on the way.
    if to.finish().is_ok() {
        let _ = timeout(FAREWELL, to.stopped()).await;
    }
    if session.is_some() {
        // A browser can have all of it without having given it to the page yet.
        let _ = timeout(FAREWELL, connection.closed()).await;
    }
    connection.close(0_u32.into(), &[]);
}

async fn serve_https<H: Host>(
    stream: TcpStream,
    tls: TlsAcceptor,
    certificate: Option<Fingerprint>,
    origin: Origin,
    host: H,
    place: Place,
) {
    let connect = async {
        // Otherwise the end of a message can wait for the client to confirm its start.
        stream.set_nodelay(true).ok()?;
        system::speed_up(&stream);
        let stream = tls.accept(stream).await.ok()?;
        let chain = stream.get_ref().1.peer_certificates();
        let person = Stranger {
            origin,
            certificates: chain.map_or(Vec::new(), <[_]>::to_vec),
        };
        let asked = fae_web::answer(stream, &host.pages(&person), certificate.as_ref()).await;
        Some((asked.ok()??, person))
    };
    let Ok(Some((asked, person))) = timeout(PATIENCE, connect).await else {
        return;
    };
    let socket = match asked {
        Asked::Socket(socket) => socket,
        Asked::Form(form) => {
            let answer = async {
                let address = host.receive_form(&form.text, &person).await;
                form.answer(address.as_deref()).await
            };
            let _ = timeout(PATIENCE, answer).await;
            return;
        }
        Asked::Call(call, stream) => {
            let (status, text) = host.answer_call(&call, &person).await;
            let _ = timeout(PATIENCE, fae_web::answer_call(stream, status, &text)).await;
            return;
        }
    };
    let (stream, passing) = socket.open();
    let serving = async {
        let (mut from, mut to) = tokio::io::split(stream);
        host.serve(&mut from, &mut to, person, place).await
    };
    let _place = tokio::join!(serving, passing);
}
