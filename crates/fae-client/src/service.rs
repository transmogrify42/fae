//! Signs in on another computer, and reaches a desktop there.

use crate::browser::{self, Browser};
use crate::identity::{Identity, Proof};
use crate::kept;
use crate::keychain;
use crate::rooms::Rooms;
use crate::session::{Problem, Route};
use crate::signing::Signer;
use fae_network::{Endpoint, From, To, close, connect};
use fae_protocol::link::{self, Fingerprint, Place};
use fae_protocol::names::Which;
use fae_protocol::password::Login;
use fae_protocol::{Direct, OwnDesktop, Received, SignIn, Spot, ToClient, ToServer, receive, send};
use rustls::client::ResolvesClientCert;
use std::path::PathBuf;
use std::sync::Arc;

/// A new desktop's size, until the window tells it another one.
const SIZE: (u16, u16) = (1920, 1080);

/// What signing in needs from the person.
pub trait Terminal {
    /// Shows something.
    fn tell(&mut self, text: &str);

    /// Asks something, and hides what they type if it is a secret.
    fn ask(&mut self, question: &str, is_secret: bool) -> Result<String, String>;

    /// Whether a computer that this one has never seen has the right fingerprint.
    fn trusts(&mut self, computer: &str, fingerprint: &str) -> Result<bool, String> {
        self.tell(&format!(
            "This is your first connection to {computer}. To be sure that it is the right computer,\n\
             compare this fingerprint with the one that `fae service status` shows on it, or that\n\
             your administrator has given you:\n\n  {fingerprint}\n"
        ));
        self.confirm("Is it the same?")
    }

    /// Asks whether to go on.
    fn confirm(&mut self, question: &str) -> Result<bool, String> {
        let answer = self.ask(&format!("{question} Type yes or no: "), false)?;
        Ok(answer.trim() == "yes")
    }

    /// The person signs in at this page. Its last step has to show the number.
    fn sign_in_at(&mut self, page: &str, number: &str) {
        self.tell(&format!(
            "Sign in with your browser. Check that it shows this number at the end:\n\n  \
             {number}\n\nIf it doesn't open, go to this address on this computer:\n\n  \
             {page}\n"
        ));
    }

    /// Something takes longer than usual.
    fn wait(&mut self, text: &str) {
        self.tell(text);
    }

    /// Which desktop to open, by its place in the list. After them come new ones, one of each kind.
    /// There could be more on the servers that are missing.
    fn pick(
        &mut self,
        desktops: &[OwnDesktop],
        kinds: &[String],
        missing: &[String],
    ) -> Result<usize, String> {
        if let Some(text) = about_missing(missing) {
            self.tell(&format!("{text}\n"));
        }
        let mut list = String::from("Choose a desktop:\n\n");
        for (number, desktop) in (1..).zip(desktops) {
            let kind = if desktop.name.is_empty() {
                "Desktop "
            } else {
                ""
            };
            let title = title(desktop);
            list += &format!("  {number}. {kind}{title}: {}\n", details(desktop));
        }
        for (number, kind) in (desktops.len() + 1..).zip(kinds) {
            list += &format!("  {number}. {}\n", new_title(kind));
        }
        self.tell(&list);
        let answer = self.ask("Which one? Type its number in this list: ", false)?;
        match answer.trim().parse() {
            Ok(number @ 1..) if number <= desktops.len() + kinds.len() => Ok(number - 1),
            _ => Err("There is nothing with that number in the list".into()),
        }
    }
}

/// What people call a new desktop of this kind. The kind is empty if there is only one.
pub fn new_title(kind: &str) -> String {
    match kind {
        "" => "New desktop".into(),
        kind => format!("New desktop: {kind}"),
    }
}

/// What people should know if some servers don't answer.
pub fn about_missing(missing: &[String]) -> Option<String> {
    (!missing.is_empty()).then(|| {
        format!(
            "Can't reach {} right now. Your desktops there aren't in the list.",
            missing.join(", ")
        )
    })
}

/// What a desktop runs, and where.
pub fn details(desktop: &OwnDesktop) -> String {
    match &*desktop.server {
        "" => desktop.program.clone().into_owned(),
        server => format!("{} on {server}", desktop.program),
    }
}

/// What people call a desktop.
pub fn title(desktop: &OwnDesktop) -> String {
    match &*desktop.name {
        "" => desktop.display.to_string(),
        name => name.to_owned(),
    }
}

fn titles(desktops: &[OwnDesktop]) -> String {
    desktops.iter().map(title).collect::<Vec<_>>().join(", ")
}

/// A desktop of someone who has signed in.
pub struct Service {
    place: Place,
    certificate: Fingerprint,
    /// For coming back.
    token: Vec<u8>,
    /// Empty without a gateway.
    server: String,
    display: u32,
    /// The first connection, until it is used.
    ready: Option<(From, To)>,
    /// None if the last connection uses HTTPS.
    endpoint: Option<Endpoint>,
    /// Shows that this computer is managed, each time.
    device: Option<Arc<Identity>>,
}

/// Signs in and opens a desktop. Without a name or number that is the only one, or a new one if
/// there is none. Without an account the server asks for one, or for the organization's own
/// sign-in. With a proof, that says who they are. `device` is this computer's own certificate, which
/// only counts if they don't sign in with another one.
pub async fn sign_in(
    place: Place,
    account: Option<&str>,
    desktop: Option<&Which>,
    proof: Option<Proof>,
    device: Option<Arc<Identity>>,
    terminal: &mut impl Terminal,
) -> Result<Service, String> {
    let (identity, uses_kerberos) = match proof {
        Some(Proof::Certificate(identity)) => (Some(identity), false),
        Some(Proof::Kerberos) => (None, true),
        None => (None, false),
    };
    let is_own_port = own_port(desktop) == Some(place.port);
    let known = Known::new(&place, is_own_port)?;
    let expected = known.expected()?;
    let device_shown = shown(identity.as_ref().or(device.as_ref()));
    let connected = connect(&place, expected, device_shown).await;
    let connected = connected.map_err(|reason| match expected {
        Some(_) => format!(
            "{reason}. If its certificate was replaced, remove {}",
            known.file.display()
        ),
        None => reason,
    })?;
    let certificate = connected.certificate;
    let certificate = certificate.ok_or("The server has no certificate")?;
    let ticket = if uses_kerberos {
        kerberos_ticket(&place)?
    } else {
        Vec::new()
    };
    // Whoever shows a certificate or a ticket does so each time.
    let proves_otherwise = identity.is_some() || uses_kerberos;
    let signer = match proves_otherwise {
        true => Signer::default(),
        false => Signer::find().await,
    };
    let mut visit = Visit {
        is_trusted: expected.is_some() || known.has(&certificate),
        known,
        certificate,
        account: account.unwrap_or(""),
        identity,
        device,
        ticket,
        browser: Browser::new().await?,
        signer,
        endpoint: connected.endpoint,
        line: Line {
            from: connected.from,
            to: connected.to,
        },
        place,
    };
    let tokens = match proves_otherwise {
        true => Vec::new(),
        false => visit.recall().await,
    };
    // They are from this very computer.
    visit.is_trusted |= !tokens.is_empty();
    let mut tokens = tokens.into_iter();
    let mut token = tokens.next();
    visit.request(token.as_deref()).await?;
    let (token, desktops, missing, mut kinds) = loop {
        let message = visit.line.receive().await?;
        match message.to_client().map_err(|reason| reason.to_string())? {
            Some(ToClient::Banner(text)) => terminal.tell(&format!("{}\n", text.trim())),
            Some(ToClient::Question { text, is_secret }) => {
                if is_secret {
                    visit.make_sure(terminal)?;
                }
                let answer = terminal.ask(&format!("{text} "), is_secret)?;
                visit.line.send(&ToServer::Answer(&answer)).await?;
            }
            Some(ToClient::AskPassword) => visit.prove_password(terminal).await?,
            Some(ToClient::Sign { key, challenge }) => {
                visit.make_sure(terminal)?;
                visit.sign(key, challenge, terminal).await?;
            }
            Some(ToClient::GoTo(port)) => {
                visit.place.port = port;
                visit.known = Known::new(&visit.place, false)?;
                visit.reconnect().await?;
                visit.request(None).await?;
            }
            Some(ToClient::SignInAt(page)) => {
                visit.make_sure(terminal)?;
                let number = browser::number_in(page).ok_or("The server is too old")?;
                terminal.sign_in_at(page, &number);
                browser::open(page);
                let response = visit.browser.wait(page).await?;
                visit.reconnect().await?;
                let request = SignIn {
                    response: &response,
                    ..SignIn::default()
                };
                visit.line.send(&ToServer::SignIn(request)).await?;
            }
            Some(ToClient::SignedIn {
                token,
                desktops,
                missing,
                pools,
                ..
            }) => {
                let desktops: Vec<_> = desktops.into_iter().map(OwnDesktop::into_owned).collect();
                let missing: Vec<_> = missing.into_iter().map(String::from).collect();
                let kinds: Vec<_> = pools.into_iter().map(String::from).collect();
                break (token.to_vec(), desktops, missing, kinds);
            }
            // That was too long ago, so the person signs in again.
            Some(ToClient::Refused(_)) if token.is_some() => {
                token = tokens.next();
                visit.reconnect().await?;
                visit.request(token.as_deref()).await?;
            }
            Some(ToClient::Refused(reason)) => return Err(reason.to_owned()),
            _ => {}
        }
    };
    visit.make_sure(terminal)?;
    if !proves_otherwise {
        let name = keychain::with_account(&visit.place, account);
        keychain::keep(name, &certificate, &token);
    }
    if kinds.is_empty() {
        kinds.push(String::new());
    }
    let index = choose(&desktops, &kinds, &missing, desktop, terminal)?;
    let choice = match desktops.get(index) {
        Some(desktop) => ToServer::OpenDesktop(desktop.spot()),
        None => ToServer::StartDesktop {
            width: SIZE.0,
            height: SIZE.1,
            name: "",
            elsewhere: 0,
            pool: &kinds[index - desktops.len()],
        },
    };
    let opened = visit.line.open(&choice, |text| terminal.wait(text)).await;
    let (server, display) = opened?;
    Ok(Service {
        place: visit.place,
        certificate,
        token,
        server,
        display,
        ready: Some((visit.line.from, visit.line.to)),
        endpoint: visit.endpoint,
        device: visit.device,
    })
}

/// The port where this desktop answers by itself.
fn own_port(desktop: Option<&Which>) -> Option<u16> {
    match desktop? {
        Which::Display(display) => display.checked_add(8000)?.try_into().ok(),
        Which::Name(_) => None,
    }
}

fn kerberos_ticket(place: &Place) -> Result<Vec<u8>, String> {
    fae_kerberos::ticket_for(&place.computer).map_err(|reason| {
        let advice = if cfg!(windows) {
            "Sign in to Windows with your organization's account first"
        } else {
            "Try kinit first"
        };
        format!("There is no Kerberos ticket: {reason}. {advice}")
    })
}

/// Someone who signs in.
struct Visit<'a> {
    place: Place,
    known: Known,
    certificate: Fingerprint,
    /// Whether this is the right computer.
    is_trusted: bool,
    account: &'a str,
    /// Theirs, if they sign in with it.
    identity: Option<Arc<Identity>>,
    device: Option<Arc<Identity>>,
    ticket: Vec<u8>,
    browser: Browser,
    signer: Signer,
    endpoint: Option<Endpoint>,
    line: Line,
}

impl Visit<'_> {
    async fn reconnect(&mut self) -> Result<(), String> {
        let shown = shown(self.identity.as_ref().or(self.device.as_ref()));
        let connected = connect(&self.place, Some(self.certificate), shown).await?;
        self.endpoint = connected.endpoint;
        self.line = Line {
            from: connected.from,
            to: connected.to,
        };
        Ok(())
    }

    /// What this computer has from earlier, for this server alone.
    async fn recall(&self) -> Vec<Vec<u8>> {
        let account = Some(self.account).filter(|account| !account.is_empty());
        let names = [
            keychain::with_account(&self.place, account),
            // From a one-time link to this desktop.
            self.place.to_string(),
        ];
        let kept = tokio::task::spawn_blocking(move || {
            let kept = names.iter().filter_map(|name| keychain::recall(name));
            kept.collect::<Vec<_>>()
        });
        let kept = kept.await.unwrap_or_default().into_iter();
        let kept = kept.filter(|(certificate, _)| *certificate == self.certificate);
        kept.map(|(_, token)| token).collect()
    }

    async fn request(&mut self, token: Option<&[u8]>) -> Result<(), String> {
        // The browser comes back there, and the page sends it on to this client.
        let return_to = match self.place.port {
            443 => format!("https://{}/", self.place.computer),
            port => format!("https://{}:{port}/", self.place.computer),
        };
        let keys = self.signer.keys();
        let request = match token {
            Some(token) => SignIn {
                token,
                ..SignIn::default()
            },
            None => SignIn {
                account: self.account,
                return_to: &return_to,
                uses_certificate: self.identity.is_some(),
                ticket: &self.ticket,
                client_port: self.browser.port,
                keys: &keys,
                proves_password: true,
                ..SignIn::default()
            },
        };
        self.line.send(&ToServer::SignIn(request)).await
    }

    /// Nobody else gets a password or a signature.
    fn make_sure(&mut self, terminal: &mut impl Terminal) -> Result<(), String> {
        if self.is_trusted {
            return Ok(());
        }
        if !terminal.trusts(&self.place.computer, &link::shown(&self.certificate))? {
            return Err("Not connected, because you didn't confirm the fingerprint".into());
        }
        self.trust()
    }

    fn trust(&mut self) -> Result<(), String> {
        self.is_trusted = true;
        self.known.keep(&self.certificate)
    }

    /// The password doesn't go there. Both sides show the other that they know it, which also shows that
    /// this is the right computer.
    async fn prove_password(&mut self, terminal: &mut impl Terminal) -> Result<(), String> {
        let password = terminal.ask("Password: ", true)?;
        let started = Login::start(&password);
        let (login, first) =
            started.map_err(|reason| format!("Can't use this password: {reason}"))?;
        self.line.send(&ToServer::PasswordStart(&first)).await?;
        let answer = self.line.receive().await?;
        let answer = match answer.to_client() {
            Ok(Some(ToClient::PasswordAnswer(answer))) => answer,
            Ok(Some(ToClient::Refused(reason))) => return Err(reason.to_owned()),
            _ => return Err("The server sent something unexpected".into()),
        };
        let proof = login.finish(answer, &self.certificate);
        let proof = proof.ok_or("Incorrect username or password")?;
        self.line.send(&ToServer::PasswordProof(&proof)).await?;
        if self.is_trusted {
            Ok(())
        } else {
            self.trust()
        }
    }

    async fn sign(
        &mut self,
        key: &[u8],
        challenge: &[u8],
        terminal: &mut impl Terminal,
    ) -> Result<(), String> {
        // The certificate, so that nobody in between can pass the signature on.
        let text = [&self.certificate[..], challenge].concat();
        let signature = self.signer.sign(key, &text).await.unwrap_or_else(|reason| {
            terminal.tell(&format!("Can't sign in with your SSH key: {reason}\n"));
            Vec::new()
        });
        self.line.send(&ToServer::Signature(&signature)).await
    }
}

pub fn shown(identity: Option<&Arc<Identity>>) -> Option<Arc<dyn ResolvesClientCert>> {
    identity.map(|identity| Arc::clone(identity) as _)
}

/// The place of the desktop that someone means in the list that `Terminal::pick` describes.
fn choose(
    desktops: &[OwnDesktop],
    kinds: &[String],
    missing: &[String],
    wanted: Option<&Which>,
    terminal: &mut impl Terminal,
) -> Result<usize, String> {
    match (wanted, desktops) {
        (Some(wanted), _) => {
            let is_right = |&index: &usize| match wanted {
                Which::Display(display) => desktops[index].display == *display,
                Which::Name(name) => *desktops[index].name == name.to_string(),
            };
            let found: Vec<_> = (0..desktops.len()).filter(is_right).collect();
            // Two servers can have the same number, and the right one may be missing.
            if found.len() > 1 || (found.len() == 1 && !missing.is_empty()) {
                let those: Vec<_> = found.iter().map(|&index| desktops[index].clone()).collect();
                let picked = terminal.pick(&those, kinds, missing)?;
                let new = desktops.len() + picked.saturating_sub(found.len());
                return Ok(found.get(picked).copied().unwrap_or(new));
            }
            found.first().copied().ok_or_else(|| {
                if let Some(text) = about_missing(missing) {
                    text
                } else if desktops.is_empty() {
                    format!("You have no desktop {wanted} there")
                } else {
                    format!(
                        "You have no desktop {wanted} there, but these: {}",
                        titles(desktops)
                    )
                }
            })
        }
        // Theirs isn't the only one that someone could mean, because they can have one too.
        (None, [one]) if one.name.contains('/') => terminal.pick(desktops, kinds, missing),
        // The only desktop, or the first new one.
        (None, [] | [_]) if missing.is_empty() && kinds.len() == 1 => Ok(0),
        (None, _) => terminal.pick(desktops, kinds, missing),
    }
}

struct Line {
    from: From,
    to: To,
}

impl Line {
    async fn send(&mut self, message: &ToServer<'_>) -> Result<(), String> {
        let sent = send(&mut self.to, &message.to_bytes()).await;
        sent.map_err(|reason| format!("The connection was lost: {reason}"))
    }

    async fn receive(&mut self) -> Result<Received, String> {
        let received = receive(&mut self.from).await;
        let received = received.map_err(|reason| format!("The connection was lost: {reason}"))?;
        received.ok_or_else(|| "The server closed the connection".into())
    }

    /// Returns the server and the number of the desktop that this leads to from now on.
    async fn open(
        &mut self,
        choice: &ToServer<'_>,
        mut wait: impl FnMut(&str),
    ) -> Result<(String, u32), Problem> {
        self.send(choice).await?;
        loop {
            match self.receive().await?.to_client() {
                Ok(Some(ToClient::OpenedDesktop(spot))) => {
                    return Ok((spot.server.to_owned(), spot.display));
                }
                Ok(Some(ToClient::Refused(reason))) => {
                    return Err(Problem::Refused(reason.to_owned()));
                }
                Ok(Some(ToClient::Waiting(text))) => wait(text),
                Ok(_) => {}
                Err(reason) => return Err(reason.to_string().into()),
            }
        }
    }
}

impl Route for Service {
    type From = From;
    type To = To;

    async fn open(&mut self) -> Result<(From, To), Problem> {
        if let Some(ready) = self.ready.take() {
            return Ok(ready);
        }
        let device = shown(self.device.as_ref());
        let connected = connect(&self.place, Some(self.certificate), device).await?;
        self.endpoint = connected.endpoint;
        let mut line = Line {
            from: connected.from,
            to: connected.to,
        };
        line.send(&ToServer::SignIn(SignIn {
            token: &self.token,
            ..SignIn::default()
        }))
        .await?;
        let spot = Spot {
            server: &self.server,
            display: self.display,
        };
        line.open(&ToServer::OpenDesktop(spot), |_| {}).await?;
        Ok((line.from, line.to))
    }

    fn rooms(&self) -> Option<Rooms> {
        Some(Rooms {
            place: self.place.clone(),
            certificate: self.certificate,
            token: self.token.clone(),
            device: self.device.clone(),
        })
    }

    /// The token is the service's, so the desktop needs none.
    fn welcome(&mut self, _: &[u8], _: Option<Direct>) -> bool {
        true
    }

    async fn close(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            close(endpoint).await;
        }
    }
}

/// The certificates that this computer has seen on another one, as SSH remembers keys.
struct Known {
    file: PathBuf,
    /// The start of all the files about that computer.
    computer: String,
    /// Several people can run Fae there, and any of them can have the next desktop with a number.
    is_shared: bool,
}

impl Known {
    fn new(place: &Place, is_shared: bool) -> Result<Self, String> {
        let folder = kept::folder()?;
        // Names of computers can't have anything that is special in a path, but the person can
        // have written something else. Windows doesn't allow colons.
        let is_safe = |letter: char| letter.is_alphanumeric() || ".-_".contains(letter);
        let computer = place.computer.to_lowercase();
        let computer = computer.replace(|letter| !is_safe(letter), "_") + " ";
        let file = match is_shared {
            true => format!("{computer}desktops"),
            false => format!("{computer}{}", place.port),
        };
        Ok(Self {
            file: folder.join("known").join(file),
            computer,
            is_shared,
        })
    }

    /// The only one that is right, if that is known.
    fn expected(&self) -> Result<Option<Fingerprint>, String> {
        if self.is_shared {
            return Ok(None);
        }
        let file = self.file.display();
        match std::fs::read(&self.file) {
            Ok(kept) => {
                let kept = kept.try_into();
                kept.map(Some)
                    .map_err(|_| format!("{file} is damaged. Remove it"))
            }
            Err(reason) if reason.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(reason) => Err(format!("Can't read {file}: {reason}")),
        }
    }

    /// Whether this person has trusted it before, at any port of that computer. Everything that one
    /// person runs there has the same.
    fn has(&self, certificate: &Fingerprint) -> bool {
        let folder = self.file.parent().expect("it is in a folder");
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut files = files.filter(|file| {
            let name = file.file_name();
            name.to_string_lossy().starts_with(&self.computer)
        });
        files.any(|file| {
            let kept = std::fs::read(file.path()).unwrap_or_default();
            kept.chunks(certificate.len()).any(|one| one == certificate)
        })
    }

    fn keep(&self, certificate: &Fingerprint) -> Result<(), String> {
        let folder = self.file.parent().expect("it is in a folder");
        let mut kept = match self.is_shared {
            true => std::fs::read(&self.file).unwrap_or_default(),
            false => Vec::new(),
        };
        kept.extend(certificate);
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&self.file, kept))
            .map_err(|reason| format!("Can't write {}: {reason}", self.file.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nobody;

    impl Terminal for Nobody {
        fn tell(&mut self, _: &str) {}

        fn ask(&mut self, question: &str, _: bool) -> Result<String, String> {
            Err(question.into())
        }
    }

    #[test]
    fn people_can_say_which_desktop() {
        let desktop = |display, name: &str| OwnDesktop {
            display,
            name: name.to_owned().into(),
            program: "xterm".into(),
            server: if display == 4 { "b" } else { "a" }.into(),
        };
        let two = [desktop(3, ""), desktop(32, "work")];
        let choose = |desktops, wanted: &str| {
            let wanted: Option<Which> = (!wanted.is_empty()).then(|| wanted.parse().unwrap());
            choose(
                desktops,
                &[String::new()],
                &[],
                wanted.as_ref(),
                &mut Nobody,
            )
        };
        assert_eq!(choose(&[], ""), Ok(0));
        assert_eq!(choose(&two[..1], ""), Ok(0));
        assert_eq!(choose(&two, "work"), Ok(1));
        assert_eq!(choose(&two, "3"), Ok(0));
        assert!(choose(&two, "").is_err());
        let same = [desktop(3, "work"), desktop(4, "work")];
        assert!(choose(&same, "work").is_err());
        assert_eq!(choose(&same, "4"), Ok(1));
        // Nobody should get a new one because the server with their old one is away.
        let away = ["render-2".to_owned()];
        let found = super::choose(&[], &[], &away, Some(&"work".parse().unwrap()), &mut Nobody);
        let kinds = ["CAD".to_owned(), "Office".to_owned()];
        assert!(super::choose(&[], &kinds, &[], None, &mut Nobody).is_err());
        assert!(found.unwrap_err().contains("render-2"));
        assert!(choose(&two, "home").is_err() && choose(&[], "work").is_err());
    }
}
