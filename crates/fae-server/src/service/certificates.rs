//! Signing in with a personal certificate, from a file or a smart card.
//!
//! The part of the service that the network can reach only checks that someone has the key of
//! their certificate. The part that signs people in decides what the certificate is worth.

use super::accounts::{self, Identity, Rule};
use super::authorities::Authorities;
use crate::desktop::certificates::provider;
use crate::desktop::network::OfPeople;
use crate::identity::people::distinguished;
use crate::identity::{ADMINISTRATOR, Proven, Way};
use rustls::client::danger::HandshakeSignatureValid;
use rustls::crypto::{CryptoProvider, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use x509_parser::asn1_rs::{Class, Explicit, FromDer, TaggedParser, Utf8String};
use x509_parser::certificate::X509Certificate;
use x509_parser::extensions::GeneralName;
use x509_parser::x509::AttributeTypeAndValue;

pub const FILE: &str = "certificates.toml";

/// Where Microsoft's directories put the name that someone signs in with.
const PRINCIPAL: &str = "1.3.6.1.4.1.311.20.2.3";

/// What the administrator has decided.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Settings {
    /// Those who vouch for people.
    authorities: PathBuf,
    /// Lists of certificates that don't count any more. With any, each certificate has to be
    /// in the area of one that is still current.
    #[serde(default)]
    revoked: Vec<PathBuf>,
    #[serde(default)]
    person: Name,
    domain: Option<String>,
    /// Whether people can also use the password of their account.
    #[serde(default = "accounts::yes")]
    pub passwords: bool,
    #[serde(default)]
    accounts: Vec<Rule>,
}

/// Which part of a certificate says who someone is.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
enum Name {
    #[default]
    #[serde(rename = "common-name")]
    Common,
    #[serde(rename = "email")]
    Email,
    #[serde(rename = "principal-name")]
    Principal,
}

impl Settings {
    /// None if the administrator doesn't want people to use certificates.
    pub fn load() -> Result<Option<Self>, String> {
        Self::load_from(Path::new(ADMINISTRATOR))
    }

    /// The same from the folder with someone's own settings.
    pub fn load_from(folder: &Path) -> Result<Option<Self>, String> {
        accounts::load(&folder.join(FILE), |settings: &Self| {
            accounts::check(&settings.accounts)
        })
    }

    /// What the file has to have for this authority, if its certificate can be used.
    pub fn written(authority: &Path) -> Result<String, String> {
        let revoked = &[];
        let authorities = Authorities {
            file: authority,
            revoked,
        };
        authorities.names()?;
        let mut settings = toml::Table::new();
        let file = authority.display().to_string();
        settings.insert("authorities".into(), file.into());
        Ok(settings.to_string())
    }

    pub fn authorities(&self) -> Authorities<'_> {
        Authorities {
            file: &self.authorities,
            revoked: &self.revoked,
        }
    }

    /// Says who has this certificate, if it is good. The outer error is for the administrator,
    /// and the inner one for the person.
    pub fn identify(&self, chain: &[CertificateDer]) -> Result<Result<Identity, String>, String> {
        self.identify_at(UnixTime::now(), chain)
    }

    /// Whether one of the authorities vouches for this certificate.
    fn check_chain(
        &self,
        now: UnixTime,
        chain: &[CertificateDer],
    ) -> Result<Result<(), String>, String> {
        let Some((own, others)) = chain.split_first() else {
            return Ok(Err(
                "No certificate arrived. Put in your smart card, or choose your certificate, \
                 and try again."
                    .into(),
            ));
        };
        match self.authorities().check(now, own, others)? {
            Ok(()) => {}
            Err(reason) => {
                log!("Someone's certificate is refused: {reason}");
                let reason = match reason {
                    webpki::Error::CertExpired { .. } => "Your certificate has expired",
                    webpki::Error::CertRevoked => "Your certificate has been revoked",
                    _ => "Your certificate wasn't accepted",
                };
                return Ok(Err(format!("{reason}. Ask your administrator for one.")));
            }
        }
        Ok(Ok(()))
    }

    /// Says who has this certificate, by its whole name.
    pub fn prove(&self, chain: &[CertificateDer]) -> Result<Result<Proven, String>, String> {
        if let Err(reason) = self.check_chain(UnixTime::now(), chain)? {
            return Ok(Err(reason));
        }
        let Ok((_, about)) = X509Certificate::from_der(&chain[0]) else {
            return Err("Someone's certificate can't be read".into());
        };
        let name = distinguished(&about.subject().to_string());
        if name.is_empty() || name.chars().any(char::is_control) {
            return Ok(Err("Your certificate doesn't say who you are".into()));
        }
        let groups = about.subject().iter_organizational_unit();
        Ok(Ok(Proven {
            way: Way::Pki,
            name,
            groups: groups.filter_map(text).collect(),
            picture: None,
        }))
    }

    fn identify_at(
        &self,
        now: UnixTime,
        chain: &[CertificateDer],
    ) -> Result<Result<Identity, String>, String> {
        if let Err(reason) = self.check_chain(now, chain)? {
            return Ok(Err(reason));
        }
        let own = &chain[0];
        let Ok((_, about)) = X509Certificate::from_der(own) else {
            return Err("Someone's certificate can't be read".into());
        };
        let Some(person) = self.person.find(&about) else {
            return Err(
                "Someone's certificate doesn't have the name that `person` asks for".into(),
            );
        };
        let groups = about.subject().iter_organizational_unit();
        let groups = groups.filter_map(text).collect();
        Ok(accounts::find(
            &self.accounts,
            self.domain.as_deref(),
            &person,
            groups,
        ))
    }
}

impl Name {
    fn find(self, certificate: &X509Certificate) -> Option<String> {
        let found = match self {
            Self::Common => certificate.subject().iter_common_name().find_map(text),
            Self::Email | Self::Principal => {
                let names = certificate.subject_alternative_name().ok()??;
                names
                    .value
                    .general_names
                    .iter()
                    .find_map(|name| match (self, name) {
                        (Self::Email, GeneralName::RFC822Name(address)) => {
                            Some((*address).to_owned())
                        }
                        (Self::Principal, GeneralName::OtherName(kind, value))
                            if kind.to_id_string() == PRINCIPAL =>
                        {
                            principal(value)
                        }
                        _ => None,
                    })
            }
        };
        found.filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
    }
}

fn principal(value: &[u8]) -> Option<String> {
    let parsed =
        TaggedParser::<Explicit, Utf8String>::parse_ber(Class::ContextSpecific, 0.into(), value);
    let (_, name) = parsed.ok()?;
    Some(name.inner.string())
}

fn text(value: &AttributeTypeAndValue) -> Option<String> {
    value.as_str().ok().map(Into::into)
}

/// Asks everyone who connects for a certificate from one of these. They don't need to have one.
pub fn verifier(names: Vec<DistinguishedName>) -> OfPeople {
    Arc::new(HasKey {
        names,
        only_with: None,
        provider: provider(),
    })
}

/// The same for one person's Fae, as long as PKI is set up there. That can change at any time.
pub fn own_verifier(folder: &Path) -> OfPeople {
    let names = Settings::load_from(folder)
        .and_then(|settings| settings.map_or(Ok(Vec::new()), |it| it.authorities().names()));
    Arc::new(HasKey {
        names: names.unwrap_or_else(|reason| {
            log!("{reason}");
            Vec::new()
        }),
        only_with: Some(folder.join(FILE)),
        provider: provider(),
    })
}

/// Only checks that someone has the key of their certificate. That way they can also be told
/// what is wrong with it.
#[derive(Debug)]
struct HasKey {
    /// Browsers only offer certificates from these.
    names: Vec<DistinguishedName>,
    /// The settings without which it asks for nothing.
    only_with: Option<PathBuf>,
    provider: CryptoProvider,
}

impl ClientCertVerifier for HasKey {
    fn offer_client_auth(&self) -> bool {
        self.only_with.as_ref().is_none_or(|file| file.exists())
    }

    fn client_auth_mandatory(&self) -> bool {
        false
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &self.names
    }

    fn verify_client_cert(
        &self,
        _: &CertificateDer,
        _: &[CertificateDer],
        _: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("Fae only uses TLS 1.3".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let known = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signature, known)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        let known = &self.provider.signature_verification_algorithms;
        known.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{
        BasicConstraints, CertificateParams, CertificateRevocationListParams, CertifiedIssuer,
        DnType, ExtendedKeyUsagePurpose, IsCa, KeyIdMethod, KeyPair, KeyUsagePurpose,
        RevokedCertParams, SanType, SerialNumber,
    };
    use std::slice::from_ref;
    use std::time::{Duration, SystemTime};

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    type Authority = CertifiedIssuer<'static, KeyPair>;

    fn authority(name: &str) -> Authority {
        let mut about = CertificateParams::default();
        about.distinguished_name.push(DnType::CommonName, name);
        about.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        about.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        CertifiedIssuer::self_signed(about, KeyPair::generate().unwrap()).unwrap()
    }

    fn zoe(
        by: &Authority,
        serial: u64,
        purpose: ExtendedKeyUsagePurpose,
    ) -> CertificateDer<'static> {
        let mut about = CertificateParams::default();
        let name = &mut about.distinguished_name;
        name.push(DnType::CommonName, "zoe");
        name.push(DnType::OrganizationalUnitName, "engineers");
        let principal = PRINCIPAL.split('.').map(|part| part.parse().unwrap());
        about.subject_alt_names = vec![
            SanType::Rfc822Name("zoe@mail.example.com".try_into().unwrap()),
            SanType::OtherName((principal.collect(), "zoe@example.com".into())),
        ];
        about.serial_number = Some(SerialNumber::from(serial));
        about.extended_key_usages = vec![purpose];
        about.not_before = (SystemTime::now() - DAY).into();
        about.not_after = (SystemTime::now() + 9 * DAY).into();
        let made = about.signed_by(&KeyPair::generate().unwrap(), by).unwrap();
        made.der().clone()
    }

    #[test]
    fn only_good_certificates_count() {
        use ExtendedKeyUsagePurpose::{ClientAuth, ServerAuth};
        let folder = std::env::temp_dir().join(format!("fae-of-people-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let ours = authority("Ours");
        std::fs::write(folder.join("ours.pem"), ours.pem()).unwrap();
        let list = |revoked: u64| {
            let list = CertificateRevocationListParams {
                this_update: (SystemTime::now() - DAY).into(),
                next_update: (SystemTime::now() + 2 * DAY).into(),
                crl_number: 1_u64.into(),
                issuing_distribution_point: None,
                revoked_certs: vec![RevokedCertParams {
                    serial_number: revoked.into(),
                    revocation_time: SystemTime::now().into(),
                    reason_code: None,
                    invalidity_date: None,
                }],
                key_identifier_method: KeyIdMethod::Sha256,
            };
            list.signed_by(&ours).unwrap()
        };
        let mut settings: Settings = toml::from_str("authorities = \"\"").unwrap();
        settings.authorities = folder.join("ours.pem");
        assert_eq!(settings.authorities().names().unwrap().len(), 1);
        let later = |days: u64| {
            let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            UnixTime::since_unix_epoch(since.unwrap() + days as u32 * DAY)
        };
        let good = zoe(&ours, 7, ClientAuth);
        let person = |settings: &Settings, certificate: &CertificateDer<'static>| {
            let found = settings
                .identify_at(later(0), from_ref(certificate))
                .ok()?
                .ok()?;
            assert_eq!(found.groups, ["engineers"]);
            Some(found.person)
        };
        assert_eq!(person(&settings, &good).unwrap(), "zoe");
        settings.person = Name::Email;
        assert_eq!(person(&settings, &good).unwrap(), "zoe@mail.example.com");
        settings.person = Name::Principal;
        settings.domain = Some("example.com".into());
        assert_eq!(person(&settings, &good).unwrap(), "zoe");

        let expired = settings.identify_at(later(10), from_ref(&good)).unwrap();
        assert!(expired.unwrap_err().contains("expired"));
        // Someone else can give their authority the same name.
        let copied = zoe(&authority("Ours"), 7, ClientAuth);
        for wrong in [
            &zoe(&authority("Theirs"), 7, ClientAuth),
            &copied,
            &zoe(&ours, 7, ServerAuth),
        ] {
            assert_eq!(person(&settings, wrong), None);
        }
        assert!(settings.identify_at(later(0), &[]).unwrap().is_err());

        settings.revoked = vec![folder.join("revoked.pem"), folder.join("revoked.der")];
        std::fs::write(&settings.revoked[0], list(5).pem().unwrap()).unwrap();
        std::fs::write(&settings.revoked[1], list(6).der()).unwrap();
        assert_eq!(person(&settings, &good).unwrap(), "zoe");
        assert!(settings.identify_at(later(3), from_ref(&good)).is_err());
        std::fs::write(&settings.revoked[0], list(7).pem().unwrap()).unwrap();
        let revoked = settings.identify_at(later(0), from_ref(&good)).unwrap();
        assert!(revoked.unwrap_err().contains("revoked"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
