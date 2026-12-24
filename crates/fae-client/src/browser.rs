//! Signs in with the person's own browser. The provider's page sends it back to a small server
//! here, which only this computer can reach.

use std::ffi::OsStr;
use std::net::Ipv4Addr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use url::Url;

/// How long the person can take.
const SIGNING_IN: Duration = Duration::from_secs(10 * 60);

/// How long a browser can take to send what it wants, and how much that can be.
const PATIENCE: Duration = Duration::from_secs(5);
const LARGEST: usize = 32 << 10;

const DONE: &str = "<!doctype html><meta charset=utf-8><title>Fae</title>\
    <style>:root{color-scheme:light dark;font:1.25rem/1.5 system-ui}\
    body{display:grid;place-content:center;height:90vh}</style>\
    <p>You can close this tab and go back to Fae.";

pub struct Browser {
    listener: TcpListener,
    /// Where the service's page sends the browser.
    address: String,
    pub port: u16,
}

impl Browser {
    pub async fn new() -> Result<Self, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await;
        let problem = |reason| format!("Can't wait for your browser: {reason}");
        let listener = listener.map_err(problem)?;
        let port = listener.local_addr().map_err(problem)?.port();
        Ok(Self {
            listener,
            address: format!("http://localhost:{port}/"),
            port,
        })
    }

    /// Waits until the person has signed in at this page. Returns what the provider has added
    /// to the address.
    pub async fn wait(&self, page: &str) -> Result<String, String> {
        let page = Url::parse(page).ok();
        let state = page.as_ref().and_then(state_of);
        let state = state.ok_or("The server sent a wrong address for signing in")?;
        let answer = async {
            loop {
                let Ok((stream, _)) = self.listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                // Browsers also ask for other things, such as an icon.
                if let Ok(Some(answer)) = timeout(PATIENCE, self.serve(stream, &state)).await {
                    return answer;
                }
            }
        };
        let answer = timeout(SIGNING_IN, answer).await;
        answer.map_err(|_| "You didn't sign in within ten minutes".into())
    }

    async fn serve(&self, mut stream: TcpStream, state: &str) -> Option<String> {
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            if request.len() > LARGEST || stream.read_buf(&mut request).await.ok()? == 0 {
                return None;
            }
        }
        let request = std::str::from_utf8(&request).ok()?;
        let path = request.strip_prefix("GET /")?.split(' ').next()?;
        let whole = Url::parse(&self.address).ok()?.join(path).ok()?;
        // Another page could send the browser here to get the person into a wrong account.
        let answer = (state_of(&whole).as_deref() == Some(state)).then(|| whole.query())?;
        let (status, text) = match answer {
            Some(_) => ("200 OK", DONE),
            None => ("404 Not Found", ""),
        };
        let page = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
             Referrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{text}",
            text.len()
        );
        let _ = stream.write_all(page.as_bytes()).await;
        let _ = stream.shutdown().await;
        answer.map(Into::into)
    }
}

/// With SAML it has another name on the way to the provider.
fn state_of(address: &Url) -> Option<String> {
    let mut parts = address.query_pairs();
    let (_, state) = parts.find(|(name, _)| name == "state" || name == "RelayState")?;
    (!state.is_empty()).then(|| state.into_owned())
}

/// The number that the service's page shows too. None if the server doesn't make one.
pub fn number_in(page: &str) -> Option<String> {
    let state = state_of(&Url::parse(page).ok()?)?;
    let number = state.split('.').nth(1)?;
    let is_right = number.len() == 6 && number.bytes().all(|digit| digit.is_ascii_digit());
    is_right.then(|| format!("{} {}", &number[..3], &number[3..]))
}

/// Opens a page in the person's browser, if that is possible here. The server has sent the
/// address, so nothing but a web page can be opened.
pub fn open(page: &str) {
    let Some(page) = Url::parse(page)
        .ok()
        .filter(|page| ["https", "http"].contains(&page.scheme()))
    else {
        return;
    };
    start(page.as_str());
}

/// Opens a file in the program that the person has for it.
pub fn open_file(file: &Path) {
    start(file);
}

fn start(what: impl AsRef<OsStr>) {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        Command::new("xdg-open")
    };
    let nothing = Stdio::null;
    let command = command.arg(what).stdin(nothing());
    if let Ok(mut child) = command.stdout(nothing()).stderr(nothing()).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_right_answer_counts() {
        let browser = Browser::new().await.unwrap();
        let port = browser.listener.local_addr().unwrap().port();
        let ask = async |path: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .unwrap();
            let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut answer = String::new();
            let _ = stream.read_to_string(&mut answer).await;
            answer
        };
        let visit = async {
            for wrong in ["/favicon.ico", "/?code=1", "/?code=1&state=other"] {
                assert!(!ask(wrong).await.contains("200 OK"), "{wrong}");
            }
            assert!(ask("/?code=3&state=right").await.contains("200 OK"));
        };
        let page = "https://id.example.com/?client=fae&state=right";
        let (answer, ()) = tokio::join!(browser.wait(page), visit);
        assert_eq!(answer.unwrap(), "code=3&state=right");
        assert!(browser.wait("https://id.example.com/").await.is_err());
        let page = |state: &str| number_in(&format!("https://id.example.com/?RelayState={state}"));
        assert_eq!(page("4321.012345.abc").as_deref(), Some("012 345"));
        assert_eq!((page("abc"), page("1.\u{1b}[2J.a")), (None, None));
    }
}
