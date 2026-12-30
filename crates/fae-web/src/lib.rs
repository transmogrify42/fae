//! Answers browsers: with the page that shows the desktop, or with the WebSocket that this
//! page and other clients ask for. The page's source is in `page/`, and `built/` has what
//! becomes of it.

use fae_protocol::link::{self, Fingerprint, Secret};
use fae_protocol::web::WebSocket;
use flate2::Compression;
use flate2::write::GzEncoder;
use pulldown_cmark::{Event, Options, Parser};
use serde::Deserialize;
use std::borrow::Cow;
use std::io::{self, Write};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

/// The largest request that gets an answer. Kerberos tickets can be long.
const LARGEST: usize = 64 << 10;

/// The service's part that reads it doesn't take longer first messages.
const LARGEST_FORM: usize = 60 << 10;

const MOST_HEADERS: usize = 64;

/// The page can only load and reach what comes from the same desktop, WebAssembly too, and no other page can
/// show it as a part of its own.
const RULES: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; \
    style-src 'self'; connect-src 'self'; img-src 'self' blob: data:; frame-src blob:; font-src 'self'; base-uri 'none'; \
    form-action 'none'; frame-ancestors 'none'";

/// How long a connection stays open for another request. Strangers can only have a few.
const PAUSE: Duration = Duration::from_secs(3);

/// The page for a single desktop, without a place to sign in.
pub const DESKTOP: &str = include_str!("../built/index.html");

/// Where administrators see all desktops of the managed service.
pub const CONSOLE: &str = include_str!("../built/console.html");

/// The pages of a desktop or a service.
pub struct Pages<'a> {
    pub main: Cow<'a, str>,
    pub console: Option<&'a str>,
}

/// The page where people sign in. `banner` is what
/// they should read before, in Markdown.
pub fn service_page(banner: Option<&str>, theme: Theme, ways: &Ways) -> String {
    let mut page = include_str!("../built/service.html").to_owned();
    if let Some(banner) = banner {
        page = page.replacen(BANNER, &format!("<article>{}</article>", render(banner)), 1);
    }
    let mut html = String::from("<html");
    html += match theme {
        Theme::Foxglove => " data-theme=\"foxglove\"",
        Theme::Sunrise => " data-theme=\"sunrise\"",
        Theme::Coast => "",
        Theme::Mist => " data-theme=\"mist\"",
        Theme::Lake => " data-theme=\"lake\"",
        Theme::Sunset => " data-theme=\"sunset\"",
        Theme::Shore => " data-theme=\"shore\"",
        Theme::Mountain => " data-theme=\"mountain\"",
    };
    if let Some(name) = ways.provider {
        html += " data-provider=\"";
        pulldown_cmark_escape::escape_html(&mut html, name)
            .expect("writing to a string can't fail");
        html.push('"');
    }
    html += match ways.certificate {
        Certificate::NotUsed => "",
        Certificate::Missing => " data-certificate=\"missing\"",
        Certificate::Here => " data-certificate=\"here\"",
    };
    if ways.has_device {
        html += " data-device";
    }
    if ways.has_kerberos {
        html += " data-kerberos";
    }
    if !ways.has_passwords {
        html += " data-no-passwords";
    }
    if ways.has_guests {
        html += " data-guests";
    }
    page.replacen("<html", &html, 1)
}

/// What the page looks like until someone picks another in their browser.
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    Coast,
    Foxglove,
    Sunrise,
    Mist,
    Lake,
    Sunset,
    Shore,
    Mountain,
}

/// How people can sign in.
pub struct Ways<'a> {
    /// The name of the organization's provider, if there is one.
    pub provider: Option<&'a str>,
    pub certificate: Certificate,
    /// Whether the browser has sent a certificate that may show that its computer is managed.
    pub has_device: bool,
    pub has_kerberos: bool,
    pub has_passwords: bool,
    /// Whether anyone gets in without signing in.
    pub has_guests: bool,
}

/// Whether this person's browser has sent a certificate.
pub enum Certificate {
    NotUsed,
    Missing,
    Here,
}

/// Where that goes in the page.
const BANNER: &str = "<!-- banner -->";

fn render(markdown: &str) -> String {
    // HTML in it is shown as text. It has no place in a page where people type passwords.
    let events = Parser::new_ext(markdown, Options::ENABLE_TABLES).map(|event| match event {
        Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
        other => other,
    });
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events);
    html
}

/// What a request gets.
struct Answer<'a> {
    /// It can have headers after it.
    status: &'a str,
    kind: &'static str,
    body: &'a [u8],
}

const NOT_FOUND: Answer = Answer {
    status: "404 Not Found",
    kind: "text/plain",
    body: b"Not found\n",
};

fn file<'a>(
    path: &str,
    pages: &'a Pages,
    certificate: Option<&'a Fingerprint>,
) -> Option<Answer<'a>> {
    // What follows the question mark is for the page itself.
    let path = path.split('?').next()?;
    let (kind, body): (_, &[u8]) = match path {
        "/" => ("text/html", pages.main.as_bytes()),
        "/console" => ("text/html", pages.console?.as_bytes()),
        "/console.css" => ("text/css", include_bytes!("../built/console.css")),
        "/console.js" => ("text/javascript", include_bytes!("../built/console.js")),
        "/page.css" => ("text/css", include_bytes!("../built/page.css")),
        "/page.js" => ("text/javascript", include_bytes!("../built/page.js")),
        "/speaker.js" => ("text/javascript", include_bytes!("../built/speaker.js")),
        "/canvas.wasm" => ("application/wasm", include_bytes!("../built/canvas.wasm")),
        "/worker.js" => ("text/javascript", include_bytes!("../built/worker.js")),
        "/atkinson.woff2" => ("font/woff2", include_bytes!("../fonts/atkinson.woff2")),
        "/atkinson-ext.woff2" => ("font/woff2", include_bytes!("../fonts/atkinson-ext.woff2")),
        "/atkinson-mono.woff2" => ("font/woff2", include_bytes!("../fonts/atkinson-mono.woff2")),
        "/foxglove.webp" => ("image/webp", include_bytes!("../pictures/foxglove.webp")),
        "/coast.webp" => ("image/webp", include_bytes!("../pictures/coast.webp")),
        "/mist.webp" => ("image/webp", include_bytes!("../pictures/mist.webp")),
        "/lake.webp" => ("image/webp", include_bytes!("../pictures/lake.webp")),
        "/sunset.webp" => ("image/webp", include_bytes!("../pictures/sunset.webp")),
        "/shore.webp" => ("image/webp", include_bytes!("../pictures/shore.webp")),
        "/mountain.webp" => ("image/webp", include_bytes!("../pictures/mountain.webp")),
        "/sunrise.webp" => ("image/webp", include_bytes!("../pictures/sunrise.webp")),
        "/certificate" => ("application/octet-stream", certificate?),
        _ => return None,
    };
    Some(Answer {
        status: "200 OK",
        kind,
        body,
    })
}

/// A page can't ask the browser for a Kerberos ticket, but a server can. This gives it back to
/// the page, which signs in with it. Pages from elsewhere can't read the answer.
fn ticket<'a>(headers: &[httparse::Header<'a>]) -> Answer<'a> {
    let mut found = headers.iter();
    let header = found.find(|header| header.name.eq_ignore_ascii_case("authorization"));
    let ticket = header.and_then(|header| {
        let (kind, ticket) = header.value.split_at_checked(NEGOTIATE.len())?;
        kind.eq_ignore_ascii_case(NEGOTIATE)
            .then(|| ticket.trim_ascii())
    });
    match ticket {
        Some(ticket) => Answer {
            status: "200 OK",
            kind: "text/plain",
            body: ticket,
        },
        None => Answer {
            status: "401 Unauthorized\r\nWWW-Authenticate: Negotiate",
            kind: "text/plain",
            body: b"No ticket\n",
        },
    }
}

const NEGOTIATE: &[u8] = b"negotiate ";

/// Where a browser finds the page over HTTP, on this computer only. Browsers allow what the page
/// needs there without a certificate.
pub fn address(place: &str, secret: &Secret) -> String {
    format!("http://{place}/#{}", link::encode(secret))
}

/// What a browser wants apart from files.
pub enum Asked<Socket, Stream> {
    Socket(Socket),
    Form(Form<Stream>),
    Call(Call, Stream),
}

/// What an organization's SAML provider has made a browser send.
pub struct Form<Stream> {
    stream: Stream,
    pub text: Vec<u8>,
}

impl<S: AsyncWrite + Unpin> Form<S> {
    /// Sends the browser to another address. None if this isn't a place for forms.
    pub async fn answer(mut self, address: Option<&str>) -> io::Result<()> {
        let status = address.map(|address| format!("303 See Other\r\nLocation: {address}"));
        let answer = status.as_deref().map(|status| Answer {
            status,
            kind: "text/plain",
            body: b"",
        });
        send(&mut self.stream, answer.unwrap_or(NOT_FOUND)).await?;
        self.stream.shutdown().await
    }
}

/// What the console or another program wants from the service.
pub struct Call {
    /// With what follows the question mark.
    pub path: String,
    pub token: Option<String>,
    /// None if it only wants to know something.
    pub body: Option<Vec<u8>>,
}

/// How it went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Fine,
    Wrong,
    /// Nobody knows who asks.
    Unknown,
    NotAllowed,
    NotFound,
    TooMany,
    Broken,
}

/// Answers a call with JSON, and closes the connection.
pub async fn answer_call(
    mut stream: impl AsyncWrite + Unpin,
    status: Status,
    text: &str,
) -> io::Result<()> {
    let status = match status {
        Status::Fine => "200 OK",
        Status::Wrong => "400 Bad Request",
        Status::Unknown => "401 Unauthorized",
        Status::NotAllowed => "403 Forbidden",
        Status::NotFound => "404 Not Found",
        Status::TooMany => "429 Too Many Requests",
        Status::Broken => "502 Bad Gateway",
    };
    let answer = Answer {
        status: &format!("{status}\r\nConnection: close"),
        kind: "application/json",
        body: text.as_bytes(),
    };
    send(&mut stream, answer).await?;
    stream.shutdown().await
}

/// Answers requests for files until one asks for something else. None if the browser closes the
/// connection before. `certificate` is the hash of the one for WebTransport, if the page can use
/// that.
pub async fn answer<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    pages: &Pages<'_>,
    certificate: Option<&Fingerprint>,
) -> io::Result<Option<Asked<WebSocket<impl AsyncRead + AsyncWrite + Unpin + use<S>>, S>>> {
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
        if wants_socket && is_from_elsewhere(request.headers) {
            // Browsers use someone's certificate no matter which page asks.
            send(&mut stream, NOT_FOUND).await?;
            return Ok(None);
        }
        if wants_socket {
            let (from, to) = tokio::io::split(stream);
            // It reads the request again.
            let stream = tokio::io::join(io::Cursor::new(received).chain(from), to);
            let socket = WebSocket::accept(stream).await;
            let socket = socket.map_err(io::Error::other)?;
            return Ok(Some(Asked::Socket(socket)));
        }
        let posts = request.method == Some("POST");
        if posts && request.path == Some("/saml") {
            let size = size_of_form(request.headers).ok_or(io::ErrorKind::InvalidData)?;
            let text = receive_form(&mut stream, received.split_off(length), size).await?;
            return Ok(Some(Asked::Form(Form { stream, text })));
        }
        let api = request.path.filter(|path| path.starts_with("/api/"));
        if let Some(path) = api.filter(|_| posts || request.method == Some("GET")) {
            let path = path.to_owned();
            let token = find(request.headers, "authorization");
            let token = token.and_then(|token| token.strip_prefix("Bearer "));
            let token = token.map(|token| token.trim().to_owned());
            let size =
                posts.then(|| size_of_form(request.headers).ok_or(io::ErrorKind::InvalidData));
            let body = match size.transpose()? {
                Some(size) => {
                    Some(receive_form(&mut stream, received.split_off(length), size).await?)
                }
                None => None,
            };
            let call = Call { path, token, body };
            return Ok(Some(Asked::Call(call, stream)));
        }
        let found = request
            .path
            .filter(|_| request.method == Some("GET"))
            .and_then(|path| match path {
                "/ticket" => Some(ticket(request.headers)),
                path => file(path, pages, certificate),
            });
        let mut found = found.unwrap_or(NOT_FOUND);
        let packed;
        if matches!(found.kind, "text/css" | "text/javascript") && takes_gzip(request.headers) {
            packed = gzip(found.body)?;
            found.body = &packed;
            found.status = "200 OK\r\nContent-Encoding: gzip";
        }
        send(&mut stream, found).await?;
        received.drain(..length);
        // A new connection takes several round trips, so it is worth waiting for the next one.
        let more = timeout(PAUSE, receive_request(&mut stream, &mut received)).await;
        next = more.unwrap_or(Ok(None))?;
    }
    stream.shutdown().await?;
    Ok(None)
}

async fn receive_form(
    stream: &mut (impl AsyncRead + Unpin),
    mut text: Vec<u8>,
    size: usize,
) -> io::Result<Vec<u8>> {
    while text.len() < size {
        if stream.read_buf(&mut text).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    text.truncate(size);
    Ok(text)
}

fn find<'a>(headers: &[httparse::Header<'a>], name: &str) -> Option<&'a str> {
    let mut found = headers.iter();
    let header = found.find(|header| header.name.eq_ignore_ascii_case(name))?;
    std::str::from_utf8(header.value).ok()
}

fn takes_gzip(headers: &[httparse::Header]) -> bool {
    let ways = find(headers, "accept-encoding").unwrap_or_default();
    ways.split(',').any(|way| way.trim() == "gzip")
}

/// Only for files that are the same for everyone. The size of anything else could give away what is in it.
fn gzip(body: &[u8]) -> io::Result<Vec<u8>> {
    let mut packed = GzEncoder::new(Vec::new(), Compression::default());
    packed.write_all(body)?;
    packed.finish()
}

/// None if it doesn't say so, or if it is too large.
fn size_of_form(headers: &[httparse::Header]) -> Option<usize> {
    let size: usize = find(headers, "content-length")?.trim().parse().ok()?;
    (size <= LARGEST_FORM).then_some(size)
}

async fn send(stream: &mut (impl AsyncWrite + Unpin), answer: Answer<'_>) -> io::Result<()> {
    let Answer { status, kind, body } = answer;
    // Browsers refuse WebAssembly with one.
    let charset = if kind.starts_with("text/") {
        "; charset=utf-8"
    } else {
        ""
    };
    let head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {kind}{charset}\r\n\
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

/// Whether a page from another place asks. Browsers say where a page is from, and Fae's own client
/// doesn't.
fn is_from_elsewhere(headers: &[httparse::Header]) -> bool {
    let origin =
        find(headers, "origin").map(|origin| origin.split_once("://").map(|(_, place)| place));
    origin.is_some_and(|place| place != find(headers, "host"))
}

/// Reads until there is a whole request, and returns its length. None if there are no more.
async fn receive_request(
    stream: &mut (impl AsyncRead + Unpin),
    received: &mut Vec<u8>,
) -> io::Result<Option<usize>> {
    const END: &[u8] = b"\r\n\r\n";
    let mut searched = 0;
    loop {
        let rest = &received[searched..];
        if let Some(start) = rest.windows(END.len()).position(|end| end == END) {
            return Ok(Some(searched + start + END.len()));
        }
        searched = received.len().saturating_sub(END.len() - 1);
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
    use flate2::read::GzDecoder;
    use std::io::Read;
    use tokio::io::duplex;

    fn page() -> Pages<'static> {
        Pages {
            main: DESKTOP.into(),
            console: None,
        }
    }

    async fn ask(request: &str) -> String {
        let (mut browser, desktop) = duplex(1000);
        let page = page();
        let mut text = String::new();
        let (answered, _) = tokio::join!(answer(desktop, &page, Some(&[b'7'; 32])), async {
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
    async fn scripts_are_packed_for_browsers_that_can_read_that() {
        let (mut browser, desktop) = duplex(1 << 20);
        let ask = "GET /worker.js HTTP/1.1\r\nAccept-Encoding: deflate, gzip, br\r\n\r\n";
        browser.write_all(ask.as_bytes()).await.unwrap();
        browser.shutdown().await.unwrap();
        answer(desktop, &page(), None).await.unwrap();
        let mut bytes = Vec::new();
        browser.read_to_end(&mut bytes).await.unwrap();
        let end = bytes.windows(4).position(|part| part == b"\r\n\r\n");
        let (head, body) = bytes.split_at(end.unwrap() + 4);
        assert!(String::from_utf8_lossy(head).contains("\r\nContent-Encoding: gzip\r\n"));
        let mut script = Vec::new();
        let mut unpacked = GzDecoder::new(body);
        unpacked.read_to_end(&mut script).unwrap();
        assert!(script == include_bytes!("../built/worker.js"));
        assert!(body.len() * 3 < script.len());
    }

    #[test]
    fn a_banner_is_rendered_without_its_html() {
        let page = service_page(
            Some("# Notice\n\nBe *kind* <script>x()</script>\n\n<b>x</b>"),
            Theme::Sunrise,
            &Ways {
                provider: Some("\"><b>"),
                certificate: Certificate::Here,
                has_device: true,
                has_kerberos: true,
                has_passwords: false,
                has_guests: false,
            },
        );
        assert!(page.contains(
            "<html data-theme=\"sunrise\" data-provider=\"&quot;&gt;&lt;b&gt;\" data-certificate=\"here\" \
             data-device data-kerberos data-no-passwords"
        ));
        assert!(page.contains("<article><h1>Notice</h1>\n<p>Be <em>kind</em> &lt;script&gt;x()"));
        assert!(!page.contains("<b>") && !page.contains(BANNER));
        let plain = Ways {
            provider: None,
            certificate: Certificate::NotUsed,
            has_device: false,
            has_kerberos: false,
            has_passwords: true,
            has_guests: false,
        };
        assert!(!service_page(None, Theme::default(), &plain).contains("<article>"));
    }

    #[tokio::test]
    async fn a_connection_can_get_several_files() {
        let request = "GET /page.css?x=1 HTTP/1.1\r\n\r\nGET /page.js HTTP/1.1\r\n\r\n";
        assert_eq!(ask(request).await.matches("HTTP/1.1 200 OK\r\n").count(), 2);
    }

    #[tokio::test]
    async fn providers_can_send_forms() {
        let post = async |size: usize, address| {
            let (mut browser, service) = duplex(1000);
            let request = format!("POST /saml HTTP/1.1\r\nContent-Length: {size}\r\n\r\na=1&b");
            browser.write_all(request.as_bytes()).await.unwrap();
            browser.shutdown().await.unwrap();
            let Ok(Some(Asked::Form(form))) = answer(service, &page(), None).await else {
                return None;
            };
            assert_eq!(form.text, b"a=1");
            form.answer(address).await.unwrap();
            let mut text = String::new();
            browser.read_to_string(&mut text).await.unwrap();
            Some(text)
        };
        let sent = post(3, Some("/?state=a")).await.unwrap();
        assert!(sent.starts_with("HTTP/1.1 303 See Other\r\nLocation: /?state=a\r\n"));
        assert!(post(3, None).await.unwrap().starts_with("HTTP/1.1 404"));
        assert_eq!(post(6, None).await, None);
        assert_eq!(post(LARGEST_FORM + 1, None).await, None);
    }

    #[tokio::test]
    async fn pages_get_the_ticket_of_the_browser() {
        let asks = async |header: &str| ask(&format!("GET /ticket HTTP/1.1\r\n{header}\r\n")).await;
        let without = asks("").await;
        assert!(
            without.starts_with("HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Negotiate\r\n")
        );
        assert_eq!(asks("Authorization: Basic abc=\r\n").await, without);
        let with = asks("Authorization: Negotiate YIIabc=\r\n").await;
        assert!(with.starts_with("HTTP/1.1 200 OK\r\n") && with.ends_with("\r\n\r\nYIIabc="));
    }

    #[tokio::test]
    async fn clients_get_a_socket() {
        let (client, desktop) = duplex(100);
        let page = page();
        let (client, desktop) = tokio::join!(
            WebSocket::connect(client, "server:8032"),
            answer(desktop, &page, None)
        );
        let (mut client, passing) = client.unwrap().open();
        tokio::spawn(passing);
        let Ok(Some(Asked::Socket(desktop))) = desktop else {
            panic!("it asked for one");
        };
        let (mut desktop, passing) = desktop.open();
        tokio::spawn(passing);
        client.write_all(b"hello").await.unwrap();
        let mut hello = [0; 5];
        desktop.read_exact(&mut hello).await.unwrap();
        assert_eq!(&hello, b"hello");
    }

    #[tokio::test]
    async fn other_pages_get_no_socket() {
        let asks = async |origin: &str| {
            let (mut browser, desktop) = duplex(1000);
            let request = format!(
                "GET / HTTP/1.1\r\nHost: server:8032\r\n{origin}Connection: Upgrade\r\n\
                 Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
            );
            browser.write_all(request.as_bytes()).await.unwrap();
            answer(desktop, &page(), None).await.unwrap().is_some()
        };
        assert!(asks("").await);
        assert!(asks("Origin: https://server:8032\r\n").await);
        for other in ["https://evil.com", "https://server", "null", ""] {
            assert!(!asks(&format!("Origin: {other}\r\n")).await, "{other}");
        }
    }

    #[tokio::test]
    async fn endless_requests_end() {
        let (mut stranger, desktop) = duplex(1000);
        let sending = async move { while stranger.write_all(&[b'a'; 1000]).await.is_ok() {} };
        let page = page();
        let (answered, ()) = tokio::join!(answer(desktop, &page, None), sending);
        assert!(answered.is_err());
    }
}
