//! Lets browsers use QUIC, through WebTransport. That is a small part of HTTP/3: both sides
//! send their settings, the browser asks for a session, and then opens a stream in it.

use quinn::{Connection, RecvStream, SendStream};
use std::error::Error;
use web_transport_proto::{ConnectRequest, ConnectResponse, Frame, Settings, VarInt};

/// The name of HTTP/3 while setting up encryption.
pub const HTTP3: &[u8] = b"h3";

/// What has to stay open for as long as the connection is used.
pub struct Session {
    _settings: (SendStream, RecvStream),
}

/// Returns the first stream that the browser opens.
pub async fn accept(
    connection: &Connection,
) -> Result<(Session, SendStream, RecvStream), Box<dyn Error + Send + Sync>> {
    let mut settings = Settings::default();
    settings.enable_webtransport(1);
    let mut our_settings = connection.open_uni().await?;
    settings.write(&mut our_settings).await?;
    let mut their_settings = connection.accept_uni().await?;
    Settings::read(&mut their_settings).await?;

    let (mut answer, mut request) = connection.accept_bi().await?;
    // There is only one thing to ask for here, whatever its address is. Browsers say which page
    // asks, and only the one from here may.
    let asked = ConnectRequest::read(&mut request).await?;
    let page = asked.headers.get("origin");
    if page
        .is_none_or(|page| page.as_bytes() != asked.url.origin().ascii_serialization().as_bytes())
    {
        return Err("Another page asked".into());
    }
    ConnectResponse::default().write(&mut answer).await?;

    let (to, mut from) = connection.accept_bi().await?;
    if VarInt::read(&mut from).await? != Frame::WEBTRANSPORT.0 {
        return Err("The browser asked for something else".into());
    }
    // It names the session, and there is only one.
    VarInt::read(&mut from).await?;
    let session = Session {
        _settings: (our_settings, their_settings),
    };
    tokio::spawn(close_after(connection.clone(), answer, request));
    Ok((session, to, from))
}

/// Closes the connection when the browser ends the session, for example with its page. Browsers keep
/// the connection itself for longer, and the desktop would think that someone is still there.
async fn close_after(connection: Connection, _answer: SendStream, mut request: RecvStream) {
    let mut ignored = [0; 256];
    while let Ok(Some(_)) = request.read(&mut ignored).await {}
    connection.close(0_u32.into(), b"");
}
