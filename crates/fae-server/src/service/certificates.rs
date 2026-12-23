//! Signing in with a personal certificate, from a file or a smart card.
//!
//! The part of the service that the network can reach only checks that someone has the key of
//! their certificate. The part that signs people in decides what the certificate is worth.

use super::accounts::{self, Identity, Rule};
use crate::desktop::certificates::provider;
use crate::desktop::network::OfPeople;
use rustls::client::danger::HandshakeSignatureValid;
use rustls::crypto::{CryptoProvider, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, CertificateRevocationListDer, TrustAnchor, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use webpki::{
    CertRevocationList, EndEntityCert, ExpirationPolicy, KeyUsage, OwnedCertRevocationList,
    RevocationOptionsBuilder, anchor_from_trusted_cert,
};
use x509_parser::asn1_rs::{Class, Explicit, FromDer, TaggedParser, Utf8String};
use x509_parser::certificate::X509Certificate;
use x509_parser::extensions::GeneralName;
use x509_parser::x509::AttributeTypeAndValue;

const FILE: &str = "/etc/fae/certificates.toml";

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
        accounts::load(Path::new(FILE), |settings: &Self| {
            accounts::check(&settings.accounts)
        })
    }

    /// Whether the files that these name can be used. Lists can be long, so this isn't part of
    /// loading.
    pub fn check_files(&self) -> Result<(), String> {
        self.authorities()?;
        self.revoked().map(|_| ())
    }

    /// Asks everyone who connects for a certificate. They don't need to have one.
    pub fn verifier(&self) -> Result<OfPeople, String> {
        let authorities = self.authorities()?;
        let names = authorities.iter().map(|authority| {
            let anchor = anchor_from_trusted_cert(authority);
            let anchor = anchor.map_err(|reason| self.wrong_authority(&reason))?;
            Ok(DistinguishedName::in_sequence(&anchor.subject))
        });
        Ok(Arc::new(HasKey {
            names: names.collect::<Result<_, String>>()?,
            provider: provider(),
        }))
    }

    /// Says who has this certificate, if it is good. The outer error is for the administrator,
    /// and the inner one for the person.
    pub fn identify(&self, chain: &[Vec<u8>]) -> Result<Result<Identity, String>, String> {
        self.identify_at(UnixTime::now(), chain)
    }

    fn identify_at(
        &self,
        now: UnixTime,
        chain: &[Vec<u8>],
    ) -> Result<Result<Identity, String>, String> {
        let authorities = self.authorities()?;
        let anchors = authorities.iter().map(anchor_from_trusted_cert);
        let anchors: Vec<TrustAnchor> = anchors
            .collect::<Result<_, _>>()
            .map_err(|reason| self.wrong_authority(&reason))?;
        let lists = self.revoked()?;
        let lists: Vec<_> = lists.iter().collect();
        let Some((own, others)) = chain.split_first() else {
            return Ok(Err(
                "No certificate arrived. Put in your smart card, or choose your certificate, \
                 and try again."
                    .into(),
            ));
        };
        let own = CertificateDer::from(own.as_slice());
        let others: Vec<_> = others
            .iter()
            .map(|one| CertificateDer::from(one.as_slice()))
            .collect();
        // Without lists there is nothing to check. With any, the whole chain has to be in one.
        let revocation = RevocationOptionsBuilder::new(&lists).ok();
        let revocation =
            revocation.map(|it| it.with_expiration_policy(ExpirationPolicy::Enforce).build());
        let checked = EndEntityCert::try_from(&own).and_then(|own| {
            own.verify_for_usage(
                provider().signature_verification_algorithms.all,
                &anchors,
                &others,
                now,
                KeyUsage::client_auth(),
                revocation,
                None,
            )
            .map(|_| ())
        });
        match checked {
            Ok(()) => {}
            Err(webpki::Error::CrlExpired { .. }) => {
                return Err(
                    "A list of revoked certificates is too old. Get the current one".into(),
                );
            }
            Err(webpki::Error::UnknownRevocationStatus) => {
                return Err("No list of revoked certificates covers someone's certificate".into());
            }
            Err(reason) => {
                log!("Someone's certificate is refused: {reason}");
                let reason = match reason {
                    webpki::Error::CertExpired { .. } => "Your certificate has expired",
                    webpki::Error::CertRevoked => "Your certificate has been revoked",
                    _ => "Your certificate isn't valid here",
                };
                return Ok(Err(format!("{reason}. Ask your administrator for one.")));
            }
        }
        let Ok((_, about)) = X509Certificate::from_der(&own) else {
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

    fn authorities(&self) -> Result<Vec<CertificateDer<'static>>, String> {
        let file = self.authorities.display();
        let read: Vec<_> = CertificateDer::pem_file_iter(&self.authorities)
            .and_then(Iterator::collect::<Result<_, _>>)
            .map_err(|reason| format!("Can't read {file}: {reason}"))?;
        if read.is_empty() {
            return Err(format!("{file} has no certificate"));
        }
        Ok(read)
    }

    fn wrong_authority(&self, reason: &webpki::Error) -> String {
        let file = self.authorities.display();
        format!("{file} has a certificate that can't vouch for people: {reason}")
    }

    fn revoked(&self) -> Result<Vec<CertRevocationList<'static>>, String> {
        let mut lists = Vec::new();
        for file in &self.revoked {
            let problem = |reason: &dyn ToString| {
                format!("Can't read {}: {}", file.display(), reason.to_string())
            };
            let bytes = std::fs::read(file).map_err(|reason| problem(&reason))?;
            // Authorities publish both forms.
            let read: Vec<_> = if bytes.starts_with(b"-----") {
                CertificateRevocationListDer::pem_slice_iter(&bytes)
                    .collect::<Result<_, _>>()
                    .map_err(|reason| problem(&reason))?
            } else {
                vec![bytes.into()]
            };
            if read.is_empty() {
                return Err(problem(&"it has no list"));
            }
            for list in read {
                let list = OwnedCertRevocationList::from_der(&list);
                lists.push(list.map_err(|reason| problem(&reason))?.into());
            }
        }
        Ok(lists)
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

/// Only checks that someone has the key of their certificate. That way they can also be told
/// what is wrong with it.
#[derive(Debug)]
struct HasKey {
    /// Browsers only offer certificates from these.
    names: Vec<DistinguishedName>,
    provider: CryptoProvider,
}

impl ClientCertVerifier for HasKey {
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

    fn zoe(by: &Authority, serial: u64, purpose: ExtendedKeyUsagePurpose) -> Vec<u8> {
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
        made.der().to_vec()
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
        settings.verifier().unwrap();
        let later = |days: u64| {
            let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            UnixTime::since_unix_epoch(since.unwrap() + days as u32 * DAY)
        };
        let good = zoe(&ours, 7, ClientAuth);
        let person = |settings: &Settings, certificate: &Vec<u8>| {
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
