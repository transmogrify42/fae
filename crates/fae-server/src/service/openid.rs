//! Signing in with an organization's OpenID Connect provider, on its own page.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openidconnect::core::{
    CoreAuthenticationFlow, CoreClient, CoreJwsSigningAlgorithm, CoreProviderMetadata,
};
use openidconnect::url::Url;
use openidconnect::url::form_urlencoded;
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, HttpRequest, HttpResponse, IssuerUrl,
    Nonce, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
};
use rustls_native_certs::load_native_certs;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use ureq::Agent;
use ureq::tls::{Certificate, RootCerts, TlsConfig};

const FILE: &str = "/etc/fae/openid.toml";

/// How long the provider may take for one answer, and how large that may be.
const PATIENCE: Duration = Duration::from_secs(10);
const LARGEST: u64 = 1 << 20;

/// What the administrator has decided.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Settings {
    /// What people call the provider.
    pub name: String,
    issuer: String,
    client: String,
    /// Only root has to be able to read it. Some providers don't need one.
    secret_file: Option<PathBuf>,
    #[serde(default = "default_scopes")]
    scopes: Vec<String>,
    #[serde(default = "default_person_claim")]
    person_claim: String,
    #[serde(default = "default_groups_claim")]
    groups_claim: String,
    /// If the provider says `zoe@example.com` and this is `example.com`, she is `zoe` here.
    domain: Option<String>,
    /// Whether people can also use the password of their account.
    #[serde(default = "yes")]
    pub passwords: bool,
    /// Which account people get. The first one that fits counts. Without any, it is the one
    /// with their name.
    #[serde(default)]
    accounts: Vec<Rule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    person: Option<String>,
    group: Option<String>,
    account: String,
}

fn default_scopes() -> Vec<String> {
    ["profile", "email"].map(Into::into).into()
}

fn default_person_claim() -> String {
    "preferred_username".into()
}

fn default_groups_claim() -> String {
    "groups".into()
}

fn yes() -> bool {
    true
}

/// Who the provider says someone is, and what that means here.
#[derive(Debug, PartialEq)]
pub struct Identity {
    pub person: String,
    pub groups: Vec<String>,
    pub account: String,
}

/// A sign-in that someone has started.
#[derive(Serialize, Deserialize)]
pub struct Started {
    nonce: Nonce,
    verifier: PkceCodeVerifier,
    return_to: RedirectUrl,
}

/// What the browser brings back.
pub struct Response {
    /// Says which sign-in this belongs to.
    pub state: String,
    result: Result<AuthorizationCode, String>,
}

impl Settings {
    /// None if the administrator has set up no provider.
    pub fn load() -> Result<Option<Self>, String> {
        Self::from_file(Path::new(FILE))
    }

    fn from_file(file: &Path) -> Result<Option<Self>, String> {
        let problem = |reason: String| format!("Can't use {}: {reason}", file.display());
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(reason) if reason.kind() == ErrorKind::NotFound => return Ok(None),
            Err(reason) => return Err(problem(reason.to_string())),
        };
        let settings: Self = toml::from_str(&text).map_err(|reason| problem(reason.to_string()))?;
        settings.check().map_err(problem)?;
        Ok(Some(settings))
    }

    fn check(&self) -> Result<(), String> {
        let issuer = Url::parse(&self.issuer).map_err(|reason| format!("issuer: {reason}"))?;
        // Anyone on the way could change what an unencrypted one says.
        let is_here = issuer.host_str() == Some("localhost");
        if issuer.scheme() != "https" && !is_here {
            return Err("issuer: it has to start with https://".into());
        }
        let is_empty = |rule: &Rule| rule.person.is_none() && rule.group.is_none();
        if self.accounts.iter().any(is_empty) {
            return Err("accounts: each one needs a person or a group".into());
        }
        Ok(())
    }

    /// Returns the address of the provider's page for someone, and what has to be kept until
    /// they come back, with the secret that finds it.
    pub fn start(&self, return_to: &str) -> Result<(Url, CsrfToken, Started), String> {
        let return_to = RedirectUrl::new(return_to.into()).map_err(|reason| reason.to_string())?;
        let client = CoreClient::from_provider_metadata(
            self.ask_about_provider()?,
            ClientId::new(self.client.clone()),
            None,
        )
        .set_redirect_uri(return_to.clone());
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (page, state, nonce) = client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scopes(self.scopes.iter().cloned().map(Scope::new))
            .set_pkce_challenge(challenge)
            .url();
        let started = Started {
            nonce,
            verifier,
            return_to,
        };
        Ok((page, state, started))
    }

    /// Finds out who has come back. The outer error is for the administrator, and the inner one
    /// for the person.
    pub fn finish(
        &self,
        response: Response,
        started: Started,
    ) -> Result<Result<Identity, String>, String> {
        let code = match response.result {
            Ok(code) => code,
            Err(reason) => {
                return Ok(Err(format!("{} didn't sign you in: {reason}.", self.name)));
            }
        };
        let client = CoreClient::from_provider_metadata(
            self.ask_about_provider()?,
            ClientId::new(self.client.clone()),
            self.secret()?,
        )
        .set_redirect_uri(started.return_to);
        let answer = client
            .exchange_code(code)
            .map_err(|reason| reason.to_string())?
            .set_pkce_verifier(started.verifier)
            .request(&ask)
            .map_err(|reason| format!("{} refuses the code: {}", self.name, explain(&reason)))?;
        let token = answer
            .id_token()
            .ok_or("The provider sent no ID token. Its client has to use OpenID Connect")?;
        let verifier = client.id_token_verifier().set_allowed_algs(ALGORITHMS);
        token
            .claims(&verifier, &started.nonce)
            .map_err(|reason| format!("The ID token is wrong: {}", explain(&reason)))?;
        // Only now that it is checked. The library doesn't give out claims with other names.
        let claims = read_claims(&token.to_string()).ok_or("The ID token can't be read")?;
        Ok(self.identify(&claims).inspect_err(|reason| {
            log!("Someone from {} has no access: {reason}", self.name);
        }))
    }

    fn ask_about_provider(&self) -> Result<CoreProviderMetadata, String> {
        let issuer = IssuerUrl::new(self.issuer.clone()).map_err(|reason| reason.to_string())?;
        CoreProviderMetadata::discover(&issuer, &ask)
            .map_err(|reason| format!("Can't reach {}: {}", self.issuer, explain(&reason)))
    }

    fn secret(&self) -> Result<Option<ClientSecret>, String> {
        let Some(file) = &self.secret_file else {
            return Ok(None);
        };
        let secret = std::fs::read_to_string(file);
        let secret = secret.map_err(|reason| format!("Can't read {}: {reason}", file.display()))?;
        Ok(Some(ClientSecret::new(secret.trim().into())))
    }

    fn identify(&self, claims: &Value) -> Result<Identity, String> {
        let person = claims[&self.person_claim].as_str().unwrap_or_default();
        let is_name = |letter: char| !letter.is_control();
        if person.is_empty() || !person.chars().all(is_name) {
            return Err(format!(
                "{} didn't say who you are. Your administrator has to add {} to what it says.",
                self.name, self.person_claim
            ));
        }
        // Otherwise someone could sign in with an address that isn't theirs.
        if self.person_claim == "email" && is_false(&claims["email_verified"]) {
            return Err(format!(
                "Confirm your email address at {} first.",
                self.name
            ));
        }
        let groups = match &claims[&self.groups_claim] {
            Value::Array(groups) => groups
                .iter()
                .filter_map(|group| Some(group.as_str()?.to_owned()))
                .collect(),
            // Zitadel has an object with something about each.
            Value::Object(groups) => groups.keys().cloned().collect(),
            Value::String(group) => vec![group.clone()],
            _ => Vec::new(),
        };
        if self.accounts.is_empty() {
            let account = self
                .domain
                .as_ref()
                .and_then(|domain| person.strip_suffix(domain)?.strip_suffix('@'))
                .unwrap_or(person);
            return Ok(Identity {
                person: account.into(),
                account: account.into(),
                groups,
            });
        }
        let fits = |rule: &&Rule| {
            rule.person.as_ref().is_none_or(|wanted| wanted == person)
                && rule
                    .group
                    .as_ref()
                    .is_none_or(|wanted| groups.contains(wanted))
        };
        let rule = self.accounts.iter().find(fits).ok_or_else(|| {
            format!("{person} can't use this computer. Ask your administrator for access.")
        })?;
        Ok(Identity {
            person: person.into(),
            account: rule.account.clone(),
            groups,
        })
    }
}

/// Only those where the provider alone can sign, which leaves out the ones with a shared secret.
const ALGORITHMS: [CoreJwsSigningAlgorithm; 9] = [
    CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
    CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha384,
    CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha512,
    CoreJwsSigningAlgorithm::RsaSsaPssSha256,
    CoreJwsSigningAlgorithm::RsaSsaPssSha384,
    CoreJwsSigningAlgorithm::RsaSsaPssSha512,
    CoreJwsSigningAlgorithm::EcdsaP256Sha256,
    CoreJwsSigningAlgorithm::EcdsaP384Sha384,
    CoreJwsSigningAlgorithm::EdDsa,
];

impl Response {
    pub fn read(text: &str) -> Result<Self, String> {
        let find = |wanted: &str| {
            let mut parts = form_urlencoded::parse(text.as_bytes());
            parts
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| value.into_owned())
        };
        let state = find("state").ok_or("The answer from the provider is incomplete")?;
        let result = match (find("code"), find("error_description").or(find("error"))) {
            (Some(code), _) => Ok(AuthorizationCode::new(code)),
            (None, Some(reason)) => Err(reason.chars().filter(|c| !c.is_control()).collect()),
            (None, None) => return Err("The answer from the provider is incomplete".into()),
        };
        Ok(Self { state, result })
    }
}

/// Some providers write it as text.
fn is_false(claim: &Value) -> bool {
    claim == false || claim == "false"
}

fn read_claims(token: &str) -> Option<Value> {
    let claims = token.split('.').nth(1)?;
    let claims = URL_SAFE_NO_PAD.decode(claims.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&claims).ok()
}

/// All the reasons of an error. The library's own text only has the last one.
fn explain(error: &dyn std::error::Error) -> String {
    let reasons = std::iter::successors(Some(error), |error| error.source());
    let reasons: Vec<_> = reasons.map(ToString::to_string).collect();
    reasons.join(": ")
}

/// Sends a request to the provider.
fn ask(request: HttpRequest) -> Result<HttpResponse, ureq::Error> {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    let agent = AGENT.get_or_init(|| {
        // Those of the computer, which can have the organization's own.
        let trusted = load_native_certs().certs;
        let trusted: Vec<_> = trusted
            .iter()
            .map(|certificate| Certificate::from_der(certificate).to_owned())
            .collect();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::Specific(Arc::new(trusted)))
            .unversioned_rustls_crypto_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ));
        let config = Agent::config_builder()
            .tls_config(tls.build())
            .timeout_global(Some(PATIENCE))
            // The library looks at these itself.
            .http_status_as_error(false)
            // Nobody but the provider should decide where this connects to.
            .max_redirects(0)
            .max_redirects_will_error(false);
        config.build().into()
    });
    let (about, mut body) = agent.run(request)?.into_parts();
    let body = body.with_config().limit(LARGEST).read_to_vec()?;
    Ok(HttpResponse::from_parts(about, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const START: &str = r#"name = "Work"
        issuer = "https://id.example.com"
        client = "fae"
        "#;

    fn settings(more: &str) -> Settings {
        toml::from_str(&format!("{START}{more}")).unwrap()
    }

    fn account(settings: &Settings, claims: Value) -> Option<(String, String)> {
        let found = settings.identify(&claims).ok()?;
        Some((found.person, found.account))
    }

    #[test]
    fn people_get_their_own_account() {
        let named = settings("");
        let same = |name: &str| Some((name.into(), name.into()));
        assert_eq!(
            account(&named, json!({"preferred_username": "zoe"})),
            same("zoe")
        );
        for nobody in [
            json!({}),
            json!({"preferred_username": ""}),
            json!({"preferred_username": 5}),
        ] {
            assert_eq!(account(&named, nobody), None);
        }
        let mail = settings("person-claim = \"email\"\ndomain = \"example.com\"");
        let claims =
            |email: &str, is_verified: bool| json!({"email": email, "email_verified": is_verified});
        assert_eq!(account(&mail, claims("zoe@example.com", true)), same("zoe"));
        assert_eq!(account(&mail, claims("zoe@example.com", false)), None);
        // It isn't the zoe of this organization.
        for other in [
            "zoe@evil.com",
            "zoe@evilexample.com",
            "zoe@evil.com@evil-example.com",
        ] {
            assert_eq!(account(&mail, claims(other, true)), same(other));
        }
    }

    #[test]
    fn rules_decide_the_account() {
        let shared = settings(
            r#"[[accounts]]
            person = "ana"
            group = "admins"
            account = "admin"
            [[accounts]]
            group = "engineers"
            account = "ec2-user""#,
        );
        let who = |name: &str, groups: Value| json!({"preferred_username": name, "groups": groups});
        let find = |name, groups| account(&shared, who(name, groups)).map(|found| found.1);
        assert_eq!(
            find("ana", json!(["engineers", "admins"])).unwrap(),
            "admin"
        );
        assert_eq!(find("ana", json!(["engineers"])).unwrap(), "ec2-user");
        assert_eq!(
            find("bo", json!({"engineers": {}, "admins": {}})).unwrap(),
            "ec2-user"
        );
        assert_eq!(find("bo", json!([])), None);
        assert_eq!(find("ec2-user", json!(["other"])), None);
    }

    #[test]
    fn wrong_settings_are_refused() {
        assert!(settings("").check().is_ok());
        let mut plain = settings("");
        plain.issuer = "http://id.example.com".into();
        assert!(plain.check().is_err());
        assert!(settings("[[accounts]]\naccount = \"x\"").check().is_err());
        assert!(toml::from_str::<Settings>(&format!("{START}typo = 1")).is_err());
    }

    #[test]
    fn answers_are_read() {
        let good = Response::read("code=a%2Bb&state=s&iss=https%3A%2F%2Fid").unwrap();
        assert_eq!(
            (&good.state[..], good.result.unwrap().secret()),
            ("s", &"a+b".to_owned())
        );
        let refused = Response::read("error=access_denied&state=s").unwrap();
        assert_eq!(refused.result.unwrap_err(), "access_denied");
        assert!(Response::read("code=1").is_err() && Response::read("state=1").is_err());
    }
}
