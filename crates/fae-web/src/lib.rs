//! Answers browsers: with the page that shows the desktop, or with the WebSocket that this
//! page and other clients ask for. The page's source is in `page/`, and `built/` has what
//! becomes of it.

use fae_protocol::link::{self, Secret};
use fae_protocol::web::WebSocket;
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The largest request that gets an answer.
const LARGEST: usize = 16 << 10;

const MOST_HEADERS: usize = 64;

/// The page can only load and reach what comes from the same desktop, and no other page can
/// show it as a part of its own.
const RULES: &str = "default-src 'none'; script-src 'self'; worker-src 'self'; \
    style-src 'self'; connect-src 'self'; img-src blob: data:; base-uri 'none'; \
    form-action 'none'; frame-ancestors 'none'";

/// The kind of a file and what is in it.
fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/" => ("text/html", include_bytes!("../built/index.html")),
        "/page.css" => ("text/css", include_bytes!("../built/page.css")),
        "/page.js" => ("text/javascript", include_bytes!("../built/page.js")),
        "/worker.js" => ("text/javascript", include_bytes!("../built/worker.js")),
        _ => return None,
    })
}

/// Where a browser finds the page over HTTP, on this computer only. Browsers allow what the page
/// needs there without a certificate.
pub fn address(place: &str, secret: &Secret) -> String {
    format!("http://{place}/#{}", link::encode(secret))
}

/// None if this was a request for a file, which has its answer then.
pub async fn answer<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
) -> io::Result<Option<WebSocket<impl AsyncRead + AsyncWrite + Unpin>>> {
    let request = read_request(&mut stream).await?;
    let mut headers = [httparse::EMPTY_HEADER; MOST_HEADERS];
    let mut parsed = httparse::Request::new(&mut headers);
    parsed.parse(&request).map_err(io::Error::other)?;
    let wants_socket = parsed
        .headers
        .iter()
        .any(|header| header.name.eq_ignore_ascii_case("upgrade"));
    if wants_socket {
        let (from, to) = tokio::io::split(stream);
        // It reads the request again.
        let stream = tokio::io::join(io::Cursor::new(request).chain(from), to);
        let socket = WebSocket::accept(stream).await;
        return socket.map(Some).map_err(io::Error::other);
    }
    let found = parsed
        .path
        .filter(|_| parsed.method == Some("GET"))
        .and_then(file);
    let (status, (kind, body)) = match found {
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
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.shutdown().await?;
    Ok(None)
}

/// Returns everything up to the empty line at the end, and maybe more.
async fn read_request(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let mut request = Vec::new();
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        if request.len() >= LARGEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if stream.read_buf(&mut request).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    async fn ask(request: &str) -> String {
        let (mut browser, desktop) = duplex(1000);
        let mut text = String::new();
        let (answered, _) = tokio::join!(answer(desktop), async {
            browser.write_all(request.as_bytes()).await?;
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
        for wrong in ["GET /../secret", "GET /page.js/", "POST /"] {
            let answer = ask(&format!("{wrong} HTTP/1.1\r\n\r\n")).await;
            assert!(answer.starts_with("HTTP/1.1 404 "), "{wrong}");
        }
    }

    #[tokio::test]
    async fn clients_get_a_socket() {
        let (client, desktop) = duplex(100);
        let (client, desktop) =
            tokio::join!(WebSocket::connect(client, "server:8032"), answer(desktop));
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
        let (answered, ()) = tokio::join!(answer(desktop), sending);
        assert!(answered.is_err());
    }
}
