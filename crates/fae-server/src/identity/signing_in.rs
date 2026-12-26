//! The conversation in which someone proves who they are.

use super::people::{GUEST, People};
use super::{
    Proven, Recognized, VOUCHED_FOR, Way, decode, everyone, now, own, read_passwords, recognized,
    ssh, started,
};
use crate::desktop::certificates::hash_of;
use crate::desktop::remote::Stranger;
use crate::desktop::strangers::{Guesses, Origin};
#[cfg(target_os = "linux")]
use crate::service::{
    certificates,
    login::{check_return, make_state},
    openid,
};
use fae_protocol::link::Fingerprint;
use fae_protocol::password::Record;
use fae_protocol::{Received, SignIn, ToClient, ToServer, keys};
use rustls::pki_types::CertificateDer;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const EXPIRED: &str = "Your session has expired. Please sign in again.";

const WRONG: &str = "Incorrect username or password";

const NOBODY: &str =
    "Nobody can sign in here yet. To set it up, run `fae auth add` on this computer";

/// Someone on the other side.
pub trait Line: Send {
    fn tell(&mut self, message: &ToClient<'_>) -> impl Future<Output = Result<(), String>> + Send;

    /// The next thing that they say about signing in.
    fn next(&mut self) -> impl Future<Output = Result<Received, String>> + Send;

    fn ask(
        &mut self,
        text: &str,
        is_secret: bool,
    ) -> impl Future<Output = Result<String, String>> + Send {
        async move {
            self.tell(&ToClient::Question { text, is_secret }).await?;
            match self.next().await?.to_server() {
                Ok(Some(ToServer::Answer(answer))) => Ok(answer.to_owned()),
                _ => Err("The client didn't answer".into()),
            }
        }
    }
}

/// How it ended.
pub enum Outcome {
    SignedIn {
        proven: Proven,
        /// With this, the same computer is recognized next time.
        credential: Vec<u8>,
        /// They didn't have to do anything.
        is_recognized: bool,
    },
    /// They have gone to the provider's page.
    Left,
}

/// Where people sign in to one person's Fae.
pub struct Door {
    certificate: Fingerprint,
    guesses: Mutex<Guesses>,
    /// Held while a password is checked, because that needs memory.
    checking: tokio::sync::Mutex<()>,
    /// For names that nobody has, so that strangers don't find out which exist.
    nobody: OnceLock<Vec<u8>>,
}

/// The ways that are set up. The files that have them are read each time, so that changes apply at
/// once.
#[derive(Default)]
pub struct Ways {
    #[cfg(target_os = "linux")]
    pub oauth: Option<openid::Settings>,
    #[cfg(target_os = "linux")]
    pub pki: Option<certificates::Settings>,
    pub has_passwords: bool,
    pub has_keys: bool,
    /// Whether anyone gets in somewhere without signing in.
    pub has_guests: bool,
}

impl Ways {
    pub fn load() -> Result<Self, String> {
        let folder = own()?;
        let people = super::read_people(&folder)?;
        Ok(Self {
            #[cfg(target_os = "linux")]
            oauth: openid::Settings::load_from(&folder)?,
            #[cfg(target_os = "linux")]
            pki: certificates::Settings::load_from(&folder)?,
            has_passwords: !read_passwords(&folder)?.is_empty(),
            has_guests: people.has_guests(),
            has_keys: people.users.values().any(|user| !user.keys.is_empty()),
        })
    }

    /// Whether someone else vouches for people, whom Fae then doesn't know in advance.
    pub fn others_vouch(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.oauth.is_some() || self.pki.is_some();
        #[cfg(not(target_os = "linux"))]
        false
    }

    /// What the page for browsers offers. `has_shown` says whether this one has sent a certificate.
    pub fn of_page(&self, has_shown: bool) -> fae_web::Ways<'_> {
        use fae_web::Certificate;
        #[cfg(target_os = "linux")]
        let (provider, uses_pki) = {
            let provider = self.oauth.as_ref().map(|oauth| oauth.name.as_str());
            (provider, self.pki.is_some())
        };
        #[cfg(not(target_os = "linux"))]
        let (provider, uses_pki) = (None, false);
        fae_web::Ways {
            provider,
            certificate: match uses_pki {
                true if has_shown => Certificate::Here,
                true => Certificate::Missing,
                false => Certificate::NotUsed,
            },
            has_device: false,
            has_kerberos: false,
            // If there is nothing at all, the answer to one says what to do.
            has_passwords: self.has_passwords || self.is_empty() && !self.has_guests,
            has_guests: self.has_guests,
        }
    }

    /// The page itself.
    pub fn page(person: &Stranger) -> String {
        let ways = Self::load().unwrap_or_else(|reason| {
            log!("{reason}");
            Self::default()
        });
        let ways = ways.of_page(!person.certificates.is_empty());
        fae_web::service_page(None, fae_web::Theme::default(), &ways)
    }

    pub fn is_empty(&self) -> bool {
        !self.others_vouch() && !self.has_passwords && !self.has_keys
    }
}

impl Door {
    pub fn new(certificate: Fingerprint) -> Self {
        Self {
            certificate,
            guesses: Mutex::default(),
            checking: tokio::sync::Mutex::default(),
            nobody: OnceLock::new(),
        }
    }

    /// Finds out who someone is. `chain` is the certificate that they have shown, if any.
    pub async fn sign_in(
        &self,
        line: &mut impl Line,
        request: SignIn<'_>,
        chain: &[CertificateDer<'static>],
        origin: Origin,
    ) -> Result<Outcome, String> {
        if !request.token.is_empty() {
            let credential = request.token.to_vec();
            let proven = {
                let credential = credential.clone();
                in_background(move || recognize(&credential)).await?
            };
            return Ok(Outcome::SignedIn {
                proven: proven.ok_or(EXPIRED)?,
                credential,
                is_recognized: true,
            });
        }
        let ways = Ways::load()?;
        let people = everyone()?;
        let found = self.prove(line, request, chain, origin, &ways, &people);
        let (proven, mark) = match found.await? {
            Proof::Found(proven, mark) => (proven, mark),
            Proof::Left => return Ok(Outcome::Left),
        };
        let credential = remember(&proven, mark)?;
        Ok(Outcome::SignedIn {
            proven,
            credential,
            is_recognized: false,
        })
    }

    async fn prove(
        &self,
        line: &mut impl Line,
        request: SignIn<'_>,
        chain: &[CertificateDer<'static>],
        origin: Origin,
        ways: &Ways,
        people: &People,
    ) -> Result<Proof, String> {
        #[cfg(target_os = "linux")]
        if !request.response.is_empty() {
            let oauth = ways.oauth.clone().ok_or("OAuth isn't set up here")?;
            let response = openid::Response::read(request.response)?;
            let proven = in_background(move || {
                let begun = started()?.take(response.state.as_bytes());
                oauth.finish(
                    response,
                    begun.ok_or("Your sign-in expired. Please try again.")?,
                    None,
                )
            })
            .await;
            let identity = proven.map_err(broken)??;
            let proven = Proven {
                way: Way::OAuth,
                name: identity.person,
                groups: identity.groups,
                picture: identity.picture,
            };
            return Ok(Proof::Found(proven, None));
        }
        #[cfg(target_os = "linux")]
        if let Some(pki) = &ways.pki
            && request.uses_certificate
        {
            let proven = pki.prove(chain).map_err(broken)??;
            return Ok(Proof::Found(proven, None));
        }
        if request.uses_certificate {
            // Nobody has looked at it.
            let _ = chain;
            return Err("PKI isn't set up here".into());
        }
        if let Some(found) = self.prove_key(line, &request, people).await? {
            return Ok(found);
        }
        #[cfg(target_os = "linux")]
        if let Some(oauth) = &ways.oauth
            && request.account.is_empty()
            && !request.return_to.is_empty()
        {
            check_return(request.return_to)?;
            let state = make_state(request.client_port)?;
            let (oauth, return_to) = (oauth.clone(), request.return_to.to_owned());
            let page = in_background(move || {
                let (page, begun) = oauth.start(&return_to, &state)?;
                started()?.keep(state.as_bytes(), &begun)?;
                Ok(page)
            })
            .await;
            line.tell(&ToClient::SignInAt(page.map_err(broken)?.as_str()))
                .await?;
            return Ok(Proof::Left);
        }
        let has_guests = people.has_guests();
        if has_guests && request.account == GUEST {
            return Ok(Proof::Found(Proven::guest(), None));
        }
        if ways.has_passwords {
            return self
                .prove_password(line, &request, origin, has_guests)
                .await;
        }
        if has_guests {
            return Ok(Proof::Found(Proven::guest(), None));
        }
        #[cfg(target_os = "linux")]
        if ways.pki.is_some() {
            return Err(
                "Sign in here with your certificate, such as `fae connect --certificate me.pem`"
                    .into(),
            );
        }
        #[cfg(target_os = "linux")]
        if ways.oauth.is_some() {
            return Err("Sign in here with OAuth, without a username".into());
        }
        if ways.has_keys {
            return Err("None of your SSH keys is known here".into());
        }
        Err(NOBODY.into())
    }

    async fn prove_key(
        &self,
        line: &mut impl Line,
        request: &SignIn<'_>,
        people: &People,
    ) -> Result<Option<Proof>, String> {
        let is_wanted = |name: &str| request.account.is_empty() || request.account == name;
        let users = people.users.iter().filter(|(name, _)| is_wanted(name));
        let known = users.flat_map(|(name, user)| {
            let keys = user.keys.iter().filter_map(|key| ssh::read(key).ok());
            keys.map(move |key| (name, key))
        });
        let known: Vec<_> = known
            .map(|(name, key)| (name, ssh::bytes(&key), key))
            .collect();
        let found = keys(request.keys)
            .find_map(|theirs| known.iter().find(|(_, bytes, _)| bytes == theirs));
        let Some((name, bytes, key)) = found else {
            return Ok(None);
        };
        let mut challenge = [0; 32];
        aws_lc_rs::rand::fill(&mut challenge).map_err(|_| "Can't make a challenge")?;
        line.tell(&ToClient::Sign {
            key: bytes,
            challenge: &challenge,
        })
        .await?;
        let answer = line.next().await?;
        let signature = match answer.to_server() {
            // For example because the key needs a passphrase that they don't have.
            Ok(Some(ToServer::Signature([]))) => return Ok(None),
            Ok(Some(ToServer::Signature(signature))) => signature,
            _ => return Err("The client didn't sign".into()),
        };
        if !ssh::is_right(key, signature, &self.certificate, &challenge) {
            return Err("The signature with your SSH key is wrong".into());
        }
        let proven = Proven::local(Way::SshKey, name);
        Ok(Some(Proof::Found(proven, Some(hash_of(bytes)))))
    }

    async fn prove_password(
        &self,
        line: &mut impl Line,
        request: &SignIn<'_>,
        origin: Origin,
        has_guests: bool,
    ) -> Result<Proof, String> {
        let question = match has_guests {
            true => "Username, or nothing to join as a guest:",
            false => "Username:",
        };
        let account = match request.account {
            "" => line.ask(question, false).await?.trim().to_owned(),
            account => account.to_owned(),
        };
        if account.is_empty() && has_guests {
            return Ok(Proof::Found(Proven::guest(), None));
        }
        let kept = read_passwords(&own()?)?.remove(&account);
        let kept = kept.and_then(|kept| decode(&kept));
        let mark = kept.as_deref().map(hash_of);
        let read = |bytes: &[u8]| Record::from_bytes(bytes).ok_or("A password's file is damaged");
        let is_right = if request.proves_password {
            line.tell(&ToClient::AskPassword).await?;
            let first = line.next().await?;
            let Ok(Some(ToServer::PasswordStart(first))) = first.to_server() else {
                return Err("The client gave no password".into());
            };
            self.guess(origin)?;
            let record = read(&self.or_nobody(kept).await?)?;
            let answered = record.answer(first, &self.certificate);
            let (check, answer) = answered.map_err(|_| "The client sent something damaged")?;
            line.tell(&ToClient::PasswordAnswer(&answer)).await?;
            let proof = line.next().await?;
            match proof.to_server() {
                Ok(Some(ToServer::PasswordProof(proof))) => {
                    check.is_right(proof, &self.certificate)
                }
                _ => false,
            }
        } else {
            let password = line.ask("Password:", true).await?;
            self.guess(origin)?;
            let record = read(&self.or_nobody(kept).await?)?;
            // One at a time, so that strangers can't use up this computer's memory.
            let _turn = self.checking.lock().await;
            in_background(move || Ok(record.accepts(&password))).await?
        };
        if !is_right || mark.is_none() {
            return Err(WRONG.into());
        }
        self.guesses
            .lock()
            .expect("nothing panics")
            .give_back(origin);
        Ok(Proof::Found(Proven::local(Way::Password, &account), mark))
    }

    /// Counts a try. It is given back if it was right.
    fn guess(&self, origin: Origin) -> Result<(), String> {
        if self.guesses.lock().expect("nothing panics").take(origin) {
            Ok(())
        } else {
            Err("Too many wrong passwords. Wait a minute and try again".into())
        }
    }

    /// What checks this password. For a name that nobody has, it is one that nobody knows.
    async fn or_nobody(&self, kept: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
        if let Some(kept) = kept.or_else(|| self.nobody.get().cloned()) {
            return Ok(kept);
        }
        let made = in_background(|| {
            let password = super::encode(&super::kept::make_secret()?);
            let record = Record::new(&password).map_err(|reason| reason.to_string())?;
            Ok(record.to_bytes())
        });
        let made = made.await?;
        Ok(self.nobody.get_or_init(|| made).clone())
    }
}

enum Proof {
    /// With the mark of what they have used, if that is kept here.
    Found(Proven, Option<[u8; 32]>),
    Left,
}

/// Everything here that uses the disk, the network or the processor for a while.
async fn in_background<R: Send + 'static>(
    what: impl FnOnce() -> Result<R, String> + Send + 'static,
) -> Result<R, String> {
    let done = tokio::task::spawn_blocking(what).await;
    done.unwrap_or_else(|reason| Err(reason.to_string()))
}

/// What is wrong with the settings is for the log, not for a stranger.
fn broken(reason: String) -> String {
    log!("Someone couldn't sign in: {reason}");
    "Sign-in is unavailable. The log on this computer says why".into()
}

fn remember(proven: &Proven, mark: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
    let credential = super::kept::make_secret()?;
    let what = Recognized {
        proven: proven.clone(),
        since: now(),
        mark,
    };
    recognized()?.keep(&credential, &what)?;
    Ok(credential)
}

/// Finds out whose credential this is, if it still counts.
pub(crate) fn recognize(credential: &[u8]) -> Result<Option<Proven>, String> {
    let kept = recognized()?;
    let Some(found) = kept.find::<Recognized>(credential) else {
        return Ok(None);
    };
    let name = &found.proven.name;
    let counts = match found.proven.way {
        Way::OAuth | Way::Pki => {
            Duration::from_secs(now().saturating_sub(found.since)) < VOUCHED_FOR
        }
        Way::Link | Way::Guest => true,
        Way::Password => {
            let password = read_passwords(&own()?)?.remove(name);
            let mark = password
                .and_then(|kept| decode(&kept))
                .map(|kept| hash_of(&kept));
            mark.is_some() && mark == found.mark
        }
        Way::SshKey => {
            let people = everyone()?;
            let keys = people
                .users
                .get(name)
                .into_iter()
                .flat_map(|user| &user.keys);
            let mut marks =
                keys.filter_map(|key| Some(hash_of(&ssh::bytes(&ssh::read(key).ok()?))));
            marks.any(|mark| Some(mark) == found.mark)
        }
    };
    if !counts {
        kept.take::<Recognized>(credential);
        return Ok(None);
    }
    kept.renew(credential);
    Ok(Some(found.proven))
}
