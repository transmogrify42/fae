//! The part that the network can reach. It encrypts, and passes everything on to where people
//! sign in.

use super::{SOCKET, Ways, accounts, certificates};
use crate::desktop::certificates::{Certificates, Files};
use crate::desktop::network;
use crate::desktop::remote::{FAREWELL, Host, PATIENCE, Remote, Stranger};
use crate::desktop::strangers::{EACH, Guesses, Limit, Place};
use fae_protocol::{Received, ToClient, ToServer, VERSION, receive, receive_first, send};
use fae_web::{Certificate, Theme};
use serde::Deserialize;
use std::borrow::Cow;
use std::io;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::timeout;

/// How long signing in and choosing a desktop may take. Some people have to find their phone
/// first.
const SIGNING_IN: Duration = Duration::from_secs(5 * 60);

/// What people should read before they sign in, in Markdown.
const BANNER: &str = "/etc/fae/banner.md";

/// What the page looks like.
const PAGE: &str = "/etc/fae/page.toml";

const LONGEST_BANNER: u64 = 64 << 10;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    #[serde(default)]
    theme: Theme,
}

impl Page {
    fn load() -> Result<Self, String> {
        Ok(accounts::load(Path::new(PAGE), |_| Ok(()))?.unwrap_or_default())
    }
}

pub struct Settings {
    pub port: u16,
    /// What browsers get instead of a certificate that nobody vouches for.
    pub certificate: Option<Files>,
    /// Keeps the service's own certificate.
    pub folder: PathBuf,
}

/// Lets people sign in until this program is ended.
pub fn run(settings: Settings) -> Result<(), String> {
    let Settings {
        port,
        certificate,
        folder,
    } = settings;
    let certificates = Arc::new(Certificates::kept_in(&folder, certificate)?);
    let fingerprint = certificates.fingerprint();
    let fingerprint: String = fingerprint
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let socket =
        network::open_port(port).map_err(|reason| format!("Can't use port {port}: {reason}"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|reason| format!("Can't start: {reason}"))?;
    if let Err(reason) = Page::load() {
        log!("{reason}");
    }
    runtime.block_on(async {
        // Unlike other settings, these only count from the next start.
        let names = Ways::load().and_then(|ways| {
            let names: Result<Vec<_>, _> = ways.authorities().map(|one| one.names()).collect();
            Ok(names?.concat())
        });
        let names = names.unwrap_or_else(|reason| {
            log!("{reason}");
            Vec::new()
        });
        let of_people = (!names.is_empty()).then(|| certificates::verifier(names));
        let remote = Remote::listen(socket, certificates, of_people, Front::default());
        let remote = remote.map_err(|reason| format!("Can't accept connections: {reason}"))?;
        let _finish = remote.accept();
        log!("People can sign in on port {port}");
        log!("Fae's own client shows this fingerprint the first time: {fingerprint}");
        std::future::pending().await
    })
}

/// What people should read before they sign in, if the administrator has written something.
/// Changes count at once.
fn banner() -> Option<String> {
    let mut text = String::new();
    let file = std::fs::File::open(BANNER).ok()?;
    file.take(LONGEST_BANNER).read_to_string(&mut text).ok()?;
    (!text.trim().is_empty()).then_some(text)
}

/// How often people from the same network can use something that nobody can guess, or start to sign
/// in at the provider. Large offices have one address for everyone.
const WITHOUT_PASSWORD: Limit = (300.0, Duration::from_secs(1));

#[derive(Clone)]
struct Front {
    guesses: Arc<Mutex<Guesses>>,
    /// Attempts without a password.
    others: Arc<Mutex<Guesses>>,
}

impl Default for Front {
    fn default() -> Self {
        let attempts = |limit| Arc::new(Mutex::new(Guesses::of_each(limit)));
        Self {
            guesses: attempts(EACH),
            others: attempts(WITHOUT_PASSWORD),
        }
    }
}

impl Host for Front {
    fn page(&self, person: &Stranger) -> Cow<'static, str> {
        // The part that signs people in has it in its log if these are wrong.
        let here = Ways::load().unwrap_or_default();
        let Page { theme } = Page::load().unwrap_or_default();
        let ways = fae_web::Ways {
            provider: here.provider_name(),
            certificate: match &here.certificates {
                Some(_) if person.certificates.is_empty() => Certificate::Missing,
                Some(_) => Certificate::Here,
                None => Certificate::NotUsed,
            },
            has_device: !person.certificates.is_empty()
                && here
                    .devices
                    .as_ref()
                    .is_some_and(|devices| devices.authorities().is_some()),
            has_kerberos: here.kerberos.is_some(),
            has_passwords: here.has_passwords(),
        };
        fae_web::service_page(banner().as_deref(), theme, &ways).into()
    }

    async fn receive_form(&self, form: &[u8], person: &Stranger) -> Option<String> {
        // The page says to try again.
        const FAILED: &str = "/?state=";
        if !count(&self.others).take(person.origin) {
            return Some(FAILED.into());
        }
        let ask = async {
            let mut login = connect_login(person).await?;
            send(&mut login, &ToServer::SamlForm(form).to_bytes()).await?;
            receive(&mut login).await
        };
        let answer = ask
            .await
            .inspect_err(|reason| log!("Can't reach {SOCKET}: {reason}"));
        let answer = answer.ok().flatten();
        let Some(Ok(Some(ToClient::SignInAt(page)))) = answer.as_ref().map(Received::to_client)
        else {
            return Some(FAILED.into());
        };
        count(&self.others).give_back(person.origin);
        Some(page.into())
    }

    async fn serve(
        &self,
        from: &mut (impl AsyncRead + Unpin + Send),
        to: &mut (impl AsyncWrite + Unpin + Send),
        person: Stranger,
        place: Place,
    ) -> Option<Place> {
        let origin = person.origin;
        let (login, attempts) = match timeout(PATIENCE, self.introduce(from, to, person)).await {
            Ok(Ok(introduced)) => introduced,
            Ok(Err(reason)) => {
                let refused = ToClient::Refused(&reason).to_bytes();
                let _ = timeout(FAREWELL, send(to, &refused)).await;
                return Some(place);
            }
            Err(_) => return Some(place),
        };
        let mut place = Some(place);
        let not_a_guess = || {
            count(&attempts).give_back(origin);
            place = None;
        };
        // It fails when either side has gone.
        let _ = pass_on(from, to, login, not_a_guess).await;
        place
    }
}

/// Those who have tried something, until it is right.
type Attempts = Arc<Mutex<Guesses>>;

fn count(attempts: &Attempts) -> std::sync::MutexGuard<'_, Guesses> {
    attempts.lock().expect("nothing panics")
}

impl Front {
    /// Starts signing someone in.
    async fn introduce(
        &self,
        from: &mut (impl AsyncRead + Unpin),
        to: &mut (impl AsyncWrite + Unpin),
        person: Stranger,
    ) -> Result<(UnixStream, Attempts), String> {
        let first = receive_first(from)
            .await
            .map_err(|reason| reason.to_string())?
            .ok_or("Nothing was sent")?;
        let ways = Ways::load().unwrap_or_default();
        let (wants_banner, has_password) = match first.to_server() {
            Ok(Some(ToServer::SignIn {
                version,
                token,
                response,
                account,
                return_to,
                uses_certificate,
                ticket,
                ..
            })) if version == VERSION => {
                // The others have seen it before they went to the provider.
                let wants_banner = token.is_empty() && response.is_empty();
                let has_password = wants_banner
                    && ticket.is_empty()
                    && !uses_certificate
                    && !ways.leads_away(account, return_to);
                (wants_banner, has_password)
            }
            Ok(Some(ToServer::SignIn { version, .. })) => {
                return Err(format!(
                    "This service speaks version {VERSION} of Fae's protocol and the client \
                     version {version}. Install the same version of Fae on both"
                ));
            }
            _ => {
                return Err(
                    "Sign in here with your username, such as fae://me@server. Links to desktops \
                     don't work."
                        .into(),
                );
            }
        };
        if wants_banner && let Some(banner) = banner() {
            let banner = ToClient::Banner(&banner).to_bytes();
            send(to, &banner)
                .await
                .map_err(|reason| reason.to_string())?;
        }
        let attempts = if has_password {
            &self.guesses
        } else {
            &self.others
        };
        if !count(attempts).take(person.origin) {
            return Err("Too many attempts. Try again in a minute.".into());
        }
        let introduce = async {
            let mut login = connect_login(&person).await?;
            if !person.certificates.is_empty() {
                let chain = person.certificates.iter().map(AsRef::as_ref);
                let chain = ToServer::Certificates(chain.collect());
                send(&mut login, &chain.to_bytes()).await?;
            }
            send(&mut login, &first.into_bytes()).await?;
            Ok((login, attempts.clone()))
        };
        introduce.await.map_err(|reason: io::Error| {
            log!("Can't reach {SOCKET}: {reason}");
            "Sign-in is unavailable. Contact your administrator.".into()
        })
    }
}

/// Reaches the part that signs people in.
async fn connect_login(person: &Stranger) -> io::Result<UnixStream> {
    let mut login = UnixStream::connect(SOCKET).await?;
    let address = person.origin.to_string();
    send(&mut login, &ToServer::ComesFrom(&address).to_bytes()).await?;
    Ok(login)
}

/// Passes on what both sides say, until one of them ends it. Calls `not_a_guess` once the person
/// has signed in.
async fn pass_on(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    login: UnixStream,
    not_a_guess: impl FnOnce(),
) -> io::Result<()> {
    let (mut from_login, mut to_login) = login.into_split();
    let to = AsyncMutex::new(to);
    let has_desktop = AtomicBool::new(false);
    // Whole messages, because there is no desktop yet to say that it is still there.
    let to_desktop = async {
        loop {
            let has_desktop = has_desktop.load(Ordering::Relaxed);
            let message = if has_desktop {
                receive(from).await?
            } else {
                receive_first(from).await?
            };
            let Some(message) = message else {
                return Ok(());
            };
            if !has_desktop && matches!(message.to_server(), Ok(Some(ToServer::AreYouThere))) {
                send(&mut *to.lock().await, &ToClient::Here.to_bytes()).await?;
            } else if send(&mut to_login, &message.into_bytes()).await.is_err() {
                // It has ended. What it said last may still be on its way to the person.
                return std::future::pending().await;
            }
        }
    };
    let to_person = async {
        let begin = async {
            let mut not_a_guess = Some(not_a_guess);
            while let Some(message) = receive(&mut from_login).await? {
                let is_desktop = match message.to_client() {
                    // Going to a provider isn't given back, because root keeps something for it.
                    Ok(Some(ToClient::SignedIn { .. })) => {
                        if let Some(not_a_guess) = not_a_guess.take() {
                            not_a_guess();
                        }
                        false
                    }
                    Ok(Some(ToClient::Welcome { .. })) => true,
                    _ => false,
                };
                send(&mut *to.lock().await, &message.into_bytes()).await?;
                if is_desktop {
                    return Ok(true);
                }
            }
            Ok::<_, io::Error>(false)
        };
        if timeout(SIGNING_IN, begin).await?? {
            has_desktop.store(true, Ordering::Relaxed);
            // Pictures are large, and nothing here needs to know them.
            let mut to = to.lock().await;
            let mut buffer = vec![0; 256 << 10];
            loop {
                match tokio::io::AsyncReadExt::read(&mut from_login, &mut buffer).await? {
                    0 => break,
                    length => to.write_all(&buffer[..length]).await?,
                }
                to.flush().await?;
            }
        }
        Ok(())
    };
    tokio::select! {
        result = to_desktop => result,
        result = to_person => result,
    }
}
