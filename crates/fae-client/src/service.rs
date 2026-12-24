//! Signs in to the managed service on another computer, and reaches a desktop through it.

use crate::browser::{self, Browser};
use crate::identity::{Identity, Proof};
use crate::kept;
use crate::network::{Connected, From, To, connect};
use crate::session::Route;
use fae_protocol::link::{Fingerprint, Place};
use fae_protocol::names::Which;
use fae_protocol::{Direct, OwnDesktop, Received, ToClient, ToServer, VERSION, receive, send};
use quinn::Endpoint;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;

/// How long saying goodbye may take.
const FAREWELL: Duration = Duration::from_millis(300);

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

    /// Which of several desktops to open. None for a new one.
    fn pick(&mut self, desktops: &[OwnDesktop]) -> Result<Option<u32>, String> {
        Err(format!(
            "You have several desktops there: {}. Add the one to open to the address, such as \
             fae://server/{}",
            titles(desktops),
            title(&desktops[0])
        ))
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
    let connected = connect(&place, expected, identity.as_ref().or(device.as_ref()))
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
    line.send(&ToServer::SignIn {
        version: VERSION,
        account: account.unwrap_or(""),
        token: &[],
        return_to: &return_to,
        response: "",
        uses_certificate: identity.is_some(),
        ticket: &ticket,
        client_port: browser.port,
    })
    .await?;
    let (token, desktops) = loop {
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
                let connected = connect(&place, Some(certificate), device.as_ref()).await?;
                endpoint = connected.endpoint;
                line = Line {
                    from: connected.from,
                    to: connected.to,
                };
                line.send(&ToServer::SignIn {
                    version: VERSION,
                    account: "",
                    token: &[],
                    return_to: "",
                    response: &response,
                    uses_certificate: false,
                    ticket: &[],
                    client_port: 0,
                })
                .await?;
            }
            Some(ToClient::SignedIn { token, desktops }) => {
                let desktops: Vec<_> = desktops.into_iter().map(OwnDesktop::into_owned).collect();
                break (token.to_vec(), desktops);
            }
            Some(ToClient::Refused(reason)) => return Err(reason.to_owned()),
            _ => {}
        }
    };
    let choice = choose(&desktops, desktop, terminal)?;
    let choice = choice.map_or(
        ToServer::StartDesktop {
            width: SIZE.0,
            height: SIZE.1,
            name: "",
        },
        ToServer::OpenDesktop,
    );
    let display = line.open(&choice).await?;
    Ok(Service {
        place,
        certificate,
        token,
        display,
        ready: Some((line.from, line.to)),
        endpoint,
        device,
    })
}

/// The number of the desktop that someone means. None for a new one.
fn choose(
    desktops: &[OwnDesktop],
    wanted: Option<&Which>,
    terminal: &mut impl Terminal,
) -> Result<Option<u32>, String> {
    match (wanted, desktops) {
        (Some(wanted), _) => {
            let found = desktops.iter().find(|desktop| match wanted {
                Which::Display(display) => desktop.display == *display,
                Which::Name(name) => *desktop.name == name.to_string(),
            });
            found.map(|desktop| Some(desktop.display)).ok_or_else(|| {
                if desktops.is_empty() {
                    format!("You have no desktop {wanted} there")
                } else {
                    format!(
                        "You have no desktop {wanted} there, but these: {}",
                        titles(desktops)
                    )
                }
            })
        }
        (None, []) => Ok(None),
        (None, [only]) => Ok(Some(only.display)),
        (None, _) => terminal.pick(desktops),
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

    /// Returns the number of the desktop that this leads to from now on.
    async fn open(&mut self, choice: &ToServer<'_>) -> Result<u32, String> {
        self.send(choice).await?;
        loop {
            match self.receive().await?.to_client() {
                Ok(Some(ToClient::OpenedDesktop(display))) => return Ok(display),
                Ok(Some(ToClient::Refused(reason))) => return Err(reason.to_owned()),
                Ok(_) => {}
                Err(reason) => return Err(reason.to_string()),
            }
        }
    }
}

impl Route for Service {
    type From = From;
    type To = To;

    async fn open(&mut self) -> Result<(From, To), String> {
        if let Some(ready) = self.ready.take() {
            return Ok(ready);
        }
        let connected = connect(&self.place, Some(self.certificate), self.device.as_ref()).await?;
        self.endpoint = connected.endpoint;
        let mut line = Line {
            from: connected.from,
            to: connected.to,
        };
        line.send(&ToServer::SignIn {
            version: VERSION,
            account: "",
            token: &self.token,
            return_to: "",
            response: "",
            uses_certificate: false,
            ticket: &[],
            client_port: 0,
        })
        .await?;
        line.open(&ToServer::OpenDesktop(self.display)).await?;
        Ok((line.from, line.to))
    }

    /// The token is the service's, so the desktop needs none.
    fn welcome(&mut self, _: &[u8], _: Option<Direct>) -> bool {
        true
    }

    async fn close(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            endpoint.close(0_u32.into(), &[]);
            let _ = timeout(FAREWELL, endpoint.wait_idle()).await;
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
        };
        let two = [desktop(3, ""), desktop(32, "work")];
        let choose = |desktops, wanted: &str| {
            let wanted: Option<Which> = (!wanted.is_empty()).then(|| wanted.parse().unwrap());
            choose(desktops, wanted.as_ref(), &mut Nobody)
        };
        assert_eq!(choose(&[], ""), Ok(None));
        assert_eq!(choose(&two[..1], ""), Ok(Some(3)));
        assert_eq!(choose(&two, "work"), Ok(Some(32)));
        assert_eq!(choose(&two, "3"), Ok(Some(3)));
        assert!(choose(&two, "").unwrap_err().contains("3, work"));
        assert!(choose(&two, "home").is_err() && choose(&[], "work").is_err());
    }
}
