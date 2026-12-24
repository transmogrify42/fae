//! Signs in to the managed service on another computer, and reaches a desktop through it.

use crate::browser::{self, Browser};
use crate::identity::{Identity, Proof};
use crate::kept;
use crate::session::{Problem, Route};
use fae_network::{Connected, Endpoint, From, To, close, connect};
use fae_protocol::link::{Fingerprint, Place};
use fae_protocol::names::Which;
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
             compare this fingerprint with the one from your administrator:\n\n  {fingerprint}\n"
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

    /// Which of several desktops to open, by its place in the list. None for a new one. There could
    /// be more on the servers that are missing.
    fn pick(
        &mut self,
        desktops: &[OwnDesktop],
        missing: &[String],
    ) -> Result<Option<usize>, String> {
        if let Some(text) = about_missing(missing) {
            self.tell(&format!("{text}\n"));
        }
        let mut list = String::from("Your desktops there:\n\n");
        for (number, desktop) in (1..).zip(desktops) {
            let kind = if desktop.name.is_empty() {
                "Desktop "
            } else {
                ""
            };
            let title = title(desktop);
            list += &format!("  {number}. {kind}{title}: {}\n", details(desktop));
        }
        list += &format!("  {}. A new desktop\n", desktops.len() + 1);
        self.tell(&list);
        let answer = self.ask("Which one? Type its number in this list: ", false)?;
        match answer.trim().parse() {
            Ok(number @ 1..) if number <= desktops.len() => Ok(Some(number - 1)),
            Ok(number) if number == desktops.len() + 1 => Ok(None),
            _ => Err("There is nothing with that number in the list".into()),
        }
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
    let known = Known::new(&place)?;
    let expected = known.certificate()?;
    let connected = connect(
        &place,
        expected,
        shown(identity.as_ref().or(device.as_ref())),
    )
    .await
    .map_err(|reason| {
        if expected.is_some() {
            format!(
                "{reason}. If its certificate was replaced, remove {}",
                known.file.display()
            )
        } else {
            reason
        }
    })?;
    let Connected {
        certificate,
        endpoint,
        from,
        to,
    } = connected;
    let certificate = certificate.ok_or("The server has no certificate")?;
    // Before the password goes there.
    if expected.is_none() {
        let hash: String = certificate
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if !terminal.trusts(&place.computer, &hash)? {
            return Err("Not connected, because you didn't confirm the fingerprint".into());
        }
        known.keep(&certificate)?;
    }
    let mut line = Line { from, to };
    let mut endpoint = endpoint;
    let browser = Browser::new().await?;
    let ticket = if uses_kerberos {
        fae_kerberos::ticket_for(&place.computer).map_err(|reason| {
            let advice = if cfg!(windows) {
                "Sign in to Windows with your organization's account first"
            } else {
                "Try kinit first"
            };
            format!("There is no Kerberos ticket: {reason}. {advice}")
        })?
    } else {
        Vec::new()
    };
    // Its page sends the browser on to this client.
    let return_to = match place.port {
        443 => format!("https://{}/", place.computer),
        port => format!("https://{}:{port}/", place.computer),
    };
    line.send(&ToServer::SignIn(SignIn {
        account: account.unwrap_or(""),
        return_to: &return_to,
        uses_certificate: identity.is_some(),
        ticket: &ticket,
        client_port: browser.port,
        ..SignIn::default()
    }))
    .await?;
    let (token, desktops, missing) = loop {
        let message = line.receive().await?;
        match message.to_client().map_err(|reason| reason.to_string())? {
            Some(ToClient::Banner(text)) => terminal.tell(&format!("{}\n", text.trim())),
            Some(ToClient::Question { text, is_secret }) => {
                let answer = terminal.ask(&format!("{text} "), is_secret)?;
                line.send(&ToServer::Answer(&answer)).await?;
            }
            Some(ToClient::SignInAt(page)) => {
                let number = browser::number_in(page).ok_or("The server is too old")?;
                terminal.sign_in_at(page, &number);
                browser::open(page);
                let response = browser.wait(page).await?;
                let connected = connect(&place, Some(certificate), shown(device.as_ref())).await?;
                endpoint = connected.endpoint;
                line = Line {
                    from: connected.from,
                    to: connected.to,
                };
                line.send(&ToServer::SignIn(SignIn {
                    response: &response,
                    ..SignIn::default()
                }))
                .await?;
            }
            Some(ToClient::SignedIn {
                token,
                desktops,
                missing,
                ..
            }) => {
                let desktops: Vec<_> = desktops.into_iter().map(OwnDesktop::into_owned).collect();
                let missing: Vec<_> = missing.into_iter().map(String::from).collect();
                break (token.to_vec(), desktops, missing);
            }
            Some(ToClient::Refused(reason)) => return Err(reason.to_owned()),
            _ => {}
        }
    };
    let choice = choose(&desktops, &missing, desktop, terminal)?;
    let choice = choice.map_or(
        ToServer::StartDesktop {
            width: SIZE.0,
            height: SIZE.1,
            name: "",
            elsewhere: 0,
        },
        |index| ToServer::OpenDesktop(desktops[index].spot()),
    );
    let (server, display) = line.open(&choice).await?;
    Ok(Service {
        place,
        certificate,
        token,
        server,
        display,
        ready: Some((line.from, line.to)),
        endpoint,
        device,
    })
}

fn shown(identity: Option<&Arc<Identity>>) -> Option<Arc<dyn ResolvesClientCert>> {
    identity.map(|identity| Arc::clone(identity) as _)
}

/// The place in the list of the desktop that someone means. None for a new one.
fn choose(
    desktops: &[OwnDesktop],
    missing: &[String],
    wanted: Option<&Which>,
    terminal: &mut impl Terminal,
) -> Result<Option<usize>, String> {
    match (wanted, desktops) {
        (Some(wanted), _) => {
            let is_right = |&index: &usize| match wanted {
                Which::Display(display) => desktops[index].display == *display,
                Which::Name(name) => *desktops[index].name == name.to_string(),
            };
            let found: Vec<_> = (0..desktops.len()).filter(is_right).collect();
            // Two servers can have the same number, and the right one may be missing.
            if let [first, ..] = found[..]
                && (found.len() > 1 || !missing.is_empty())
            {
                let those: Vec<_> = found.iter().map(|&index| desktops[index].clone()).collect();
                let picked = terminal.pick(&those, missing)?;
                return Ok(picked.map(|index| found.get(index).copied().unwrap_or(first)));
            }
            found.first().map(|&index| Some(index)).ok_or_else(|| {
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
        (None, []) if missing.is_empty() => Ok(None),
        (None, [_]) if missing.is_empty() => Ok(Some(0)),
        (None, _) => terminal.pick(desktops, missing),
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
    async fn open(&mut self, choice: &ToServer<'_>) -> Result<(String, u32), Problem> {
        self.send(choice).await?;
        loop {
            match self.receive().await?.to_client() {
                Ok(Some(ToClient::OpenedDesktop(spot))) => {
                    return Ok((spot.server.to_owned(), spot.display));
                }
                Ok(Some(ToClient::Refused(reason))) => {
                    return Err(Problem::Refused(reason.to_owned()));
                }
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
        line.open(&ToServer::OpenDesktop(spot)).await?;
        Ok((line.from, line.to))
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

/// The certificate that a service had the first time, as SSH remembers keys. There is a file
/// for each.
struct Known {
    file: PathBuf,
}

impl Known {
    fn new(place: &Place) -> Result<Self, String> {
        let folder = kept::folder()?;
        // Names of computers can't have anything that is special in a path, but the person can
        // have written something else. Windows doesn't allow colons.
        let is_safe = |letter: char| letter.is_alphanumeric() || ".-_".contains(letter);
        let computer = place.computer.to_lowercase();
        let computer = computer.replace(|letter| !is_safe(letter), "_");
        let file = format!("{computer} {}", place.port);
        Ok(Self {
            file: folder.join("known").join(file),
        })
    }

    fn certificate(&self) -> Result<Option<Fingerprint>, String> {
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

    fn keep(&self, certificate: &Fingerprint) -> Result<(), String> {
        let folder = self.file.parent().expect("it is in a folder");
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&self.file, certificate))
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
            choose(desktops, &[], wanted.as_ref(), &mut Nobody)
        };
        assert_eq!(choose(&[], ""), Ok(None));
        assert_eq!(choose(&two[..1], ""), Ok(Some(0)));
        assert_eq!(choose(&two, "work"), Ok(Some(1)));
        assert_eq!(choose(&two, "3"), Ok(Some(0)));
        assert!(choose(&two, "").is_err());
        let same = [desktop(3, "work"), desktop(4, "work")];
        assert!(choose(&same, "work").is_err());
        assert_eq!(choose(&same, "4"), Ok(Some(1)));
        // Nobody should get a new one because the server with their old one is away.
        let away = ["render-2".to_owned()];
        let found = super::choose(&[], &away, Some(&"work".parse().unwrap()), &mut Nobody);
        assert!(found.unwrap_err().contains("render-2"));
        assert!(choose(&two, "home").is_err() && choose(&[], "work").is_err());
    }
}
