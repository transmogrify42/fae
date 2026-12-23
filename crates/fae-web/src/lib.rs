//! Answers browsers: with the page that shows the desktop, or with the WebSocket that this
//! page and other clients ask for. The page's source is in `page/`, and `built/` has what
//! becomes of it.

use fae_protocol::link::{self, Fingerprint, Secret};
use fae_protocol::web::WebSocket;
use std::io;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

/// The largest request that gets an answer.
const LARGEST: usize = 16 << 10;

const MOST_HEADERS: usize = 64;

/// The page can only load and reach what comes from the same desktop, and no other page can
/// show it as a part of its own.
const RULES: &str = "default-src 'none'; script-src 'self'; worker-src 'self'; \
    style-src 'self'; connect-src 'self'; img-src blob: data:; base-uri 'none'; \
    form-action 'none'; frame-ancestors 'none'";

/// How long a connection stays open for another request. Strangers can only have a few.
const PAUSE: Duration = Duration::from_secs(3);

/// The kind of a file and what is in it.
fn file<'a>(path: &str, certificate: Option<&'a Fingerprint>) -> Option<(&'static str, &'a [u8])> {
    Some(match path {
        "/" => ("text/html", include_bytes!("../built/index.html")),
        "/page.css" => ("text/css", include_bytes!("../built/page.css")),
        "/page.js" => ("text/javascript", include_bytes!("../built/page.js")),
        "/worker.js" => ("text/javascript", include_bytes!("../built/worker.js")),
        "/certificate" => ("application/octet-stream", certificate?),
        _ => return None,
    })
}

/// Where a browser finds the page over HTTP, on this computer only. Browsers allow what the page
/// needs there without a certificate.
pub fn address(place: &str, secret: &Secret) -> String {
    format!("http://{place}/#{}", link::encode(secret))
}

/// Answers requests for files until one asks for a WebSocket. None if the browser closes the
/// connection before. `certificate` is the hash of the one for WebTransport, if the page can use
/// that.
pub async fn answer<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    certificate: Option<&Fingerprint>,
) -> io::Result<Option<WebSocket<impl AsyncRead + AsyncWrite + Unpin>>> {
    let mut received = Vec::new();
    let mut next = receive_request(&mut stream, &mut received).await?;
    while let Some(length) = next {
        let mut headers = [httparse::EMPTY_HEADER; MOST_HEADERS];
        let mut request = httparse::Request::new(&mut headers);
        let parsed = request.parse(&received).map_err(io::Error::other)?;
        if parsed.is_partial() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let wants_socket = request
            .headers
            .iter()
            .any(|header| header.name.eq_ignore_ascii_case("upgrade"));
        if wants_socket {
            let (from, to) = tokio::io::split(stream);
            // It reads the request again.
            let stream = tokio::io::join(io::Cursor::new(received).chain(from), to);
            let socket = WebSocket::accept(stream).await;
            return socket.map(Some).map_err(io::Error::other);
        }
        let found = request
            .path
            .filter(|_| request.method == Some("GET"))
            .and_then(|path| file(path, certificate));
        send(&mut stream, found).await?;
        received.drain(..length);
        // A new connection takes several round trips, so it is worth waiting for the next one.
        let more = timeout(PAUSE, receive_request(&mut stream, &mut received)).await;
        next = more.unwrap_or(Ok(None))?;
    }
    stream.shutdown().await?;
    Ok(None)
}

async fn send(
    stream: &mut (impl AsyncWrite + Unpin),
    file: Option<(&str, &[u8])>,
) -> io::Result<()> {
    let (status, (kind, body)) = match file {
        Some(file) => ("200 OK", file),
        None => ("404 Not Found", ("text/plain", &b"Not found\n"[..])),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {kind}; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Content-Security-Policy: {RULES}\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\n\
         Cache-Control: no-store\r\n\r\n",
        body.len()
    );
    stream.write_all(&[head.as_bytes(), body].concat()).await?;
    stream.flush().await
}

/// Reads until there is a whole request, and returns its length. None if there are no more.
async fn receive_request(
    stream: &mut (impl AsyncRead + Unpin),
    received: &mut Vec<u8>,
) -> io::Result<Option<usize>> {
    const END: &[u8] = b"\r\n\r\n";
    loop {
        if let Some(start) = received.windows(END.len()).position(|end| end == END) {
            return Ok(Some(start + END.len()));
        }
        if received.len() >= LARGEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if stream.read_buf(received).await? == 0 {
            return if received.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    async fn ask(request: &str) -> String {
        let (mut browser, desktop) = duplex(1000);
        let mut text = String::new();
        let (answered, _) = tokio::join!(answer(desktop, Some(&[b'7'; 32])), async {
            browser.write_all(request.as_bytes()).await?;
            browser.shutdown().await?;
            browser.read_to_string(&mut text).await
        });
        assert!(answered.is_ok_and(|socket| socket.is_none()), "{request}");
        text
    }

    #[tokio::test]
    async fn browsers_get_the_page_and_nothing_else() {
        let page = ask("GET / HTTP/1.1\r\nHost: server:8032\r\n\r\n").await;
        assert!(page.starts_with("HTTP/1.1 200 OK\r\n"));
        for part in ["/page.css", "/page.js"] {
            assert!(page.contains(part));
            let request = format!("GET {part} HTTP/1.1\r\n\r\n");
            assert!(ask(&request).await.starts_with("HTTP/1.1 200 OK\r\n"));
        }
        let certificate = ask("GET /certificate HTTP/1.1\r\n\r\n").await;
        assert!(certificate.ends_with(&"7".repeat(32)));
        for wrong in ["GET /../secret", "GET /page.js/", "POST /"] {
            let answer = ask(&format!("{wrong} HTTP/1.1\r\n\r\n")).await;
            assert!(answer.starts_with("HTTP/1.1 404 "), "{wrong}");
        }
    }

    #[tokio::test]
    async fn a_connection_can_get_several_files() {
        let request = "GET /page.css HTTP/1.1\r\n\r\nGET /page.js HTTP/1.1\r\n\r\n";
        assert_eq!(ask(request).await.matches("HTTP/1.1 200 OK\r\n").count(), 2);
    }

    #[tokio::test]
    async fn clients_get_a_socket() {
        let (client, desktop) = duplex(100);
        let (client, desktop) = tokio::join!(
            WebSocket::connect(client, "server:8032"),
            answer(desktop, None)
        );
        let (mut client, passing) = client.unwrap().open();
        tokio::spawn(passing);
        let (mut desktop, passing) = desktop.unwrap().expect("it asked for one").open();
        tokio::spawn(passing);
        client.write_all(b"hello").await.unwrap();
        let mut hello = [0; 5];
        desktop.read_exact(&mut hello).await.unwrap();
        assert_eq!(&hello, b"hello");
    }

    #[tokio::test]
    async fn endless_requests_end() {
        let (mut stranger, desktop) = duplex(1000);
        let sending = async move { while stranger.write_all(&[b'a'; 1000]).await.is_ok() {} };
        let (answered, ()) = tokio::join!(answer(desktop, None), sending);
        assert!(answered.is_err());
    }
}
