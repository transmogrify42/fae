//! Signing in with an organization's SAML provider, on its own page.
//!
//! The provider sends the browser to the service with a signed text about the person. That is only
//! worth something as the answer to a question from here, and only once. The browser then gets a
//! code for it, with which the page or Fae's client signs in.

use super::accounts::{self, Identity, Rule};
use super::devices;
use super::signed_xml::{self, all, only, text_of};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::DeflateEncoder;
use openidconnect::url::{Url, form_urlencoded};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};
use ua_cryptography_xml_c14n::DocumentText;
use ua_cryptography_xml_c14n::roxmltree::{Document, Node};
use ua_cryptography_xml_c14n::{escape_attribute, escape_text};
use x509_parser::asn1_rs::FromDer;
use x509_parser::certificate::X509Certificate;

const FILE: &str = "/etc/fae/saml.toml";

const PROTOCOL: &str = "urn:oasis:names:tc:SAML:2.0:protocol";
const ASSERTION: &str = "urn:oasis:names:tc:SAML:2.0:assertion";
const METADATA: &str = "urn:oasis:names:tc:SAML:2.0:metadata";
const SIGNATURES: &str = "http://www.w3.org/2000/09/xmldsig#";
const REDIRECT: &str = "urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect";
const POST: &str = "urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST";
const BEARER: &str = "urn:oasis:names:tc:SAML:2.0:cm:bearer";
const SUCCESS: &str = "urn:oasis:names:tc:SAML:2.0:status:Success";
const TRANSIENT: &str = "urn:oasis:names:tc:SAML:2.0:nameid-format:transient";

/// How far the provider's clock can be from the one here.
const TOLERANCE: Duration = Duration::minutes(2);

/// What the administrator has decided.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Settings {
    /// What people call the provider.
    pub name: String,
    /// Where people reach the service, such as `https://server.example.com`.
    pub address: String,
    /// A file from the provider, with its address and certificates.
    metadata: PathBuf,
    /// What the provider calls this service, if it isn't the address for answers.
    entity: Option<String>,
    /// None for the name that the provider gives to each person.
    person_attribute: Option<String>,
    #[serde(default = "default_groups_attribute")]
    groups_attribute: String,
    domain: Option<String>,
    /// Whether people can also use the password of their account.
    #[serde(default = "accounts::yes")]
    pub passwords: bool,
    #[serde(default)]
    accounts: Vec<Rule>,
}

fn default_groups_attribute() -> String {
    "groups".into()
}

/// A sign-in that someone has started.
#[derive(Serialize, Deserialize)]
pub struct Started {
    question: String,
    pub return_to: String,
}

/// What the browser brings from the provider.
pub struct Form {
    /// Says which sign-in this belongs to.
    pub state: String,
    response: String,
}

impl Form {
    pub fn read(form: &[u8]) -> Result<Self, String> {
        let find = |wanted: &str| {
            let mut parts = form_urlencoded::parse(form);
            let (_, value) = parts.find(|(name, _)| name == wanted)?;
            Some(value.into_owned())
        };
        find("RelayState")
            .zip(find("SAMLResponse"))
            .map(|(state, response)| Self { state, response })
            .ok_or_else(|| "Start at the sign-in page, not at your provider's.".into())
    }
}

/// What the metadata says about the provider.
struct Provider {
    entity: String,
    page: Url,
    /// Of its certificates.
    keys: Vec<Vec<u8>>,
}

impl Settings {
    /// None if the administrator has set up no provider.
    pub fn load() -> Result<Option<Self>, String> {
        accounts::load(Path::new(FILE), Self::check)
    }

    fn check(&self) -> Result<(), String> {
        let address = Url::parse(&self.address).map_err(|reason| format!("address: {reason}"))?;
        if address.scheme() != "https" || address.path() != "/" || address.query().is_some() {
            return Err("address: it has to look like https://server.example.com".into());
        }
        accounts::check(&self.accounts)
    }

    pub fn check_files(&self) -> Result<(), String> {
        self.provider().map(|_| ())
    }

    /// Where the provider sends people.
    fn answers(&self) -> String {
        format!("{}/saml", self.address.trim_end_matches('/'))
    }

    fn entity(&self) -> String {
        self.entity.clone().unwrap_or_else(|| self.answers())
    }

    /// Returns the address of the provider's page for someone, and what has to be kept until they
    /// come back. `state` finds it.
    pub fn start(&self, return_to: &str, state: &str, id: &str) -> Result<(Url, Started), String> {
        let provider = self.provider()?;
        // An ID can't start with a digit.
        let question = format!("_{id}");
        let now = OffsetDateTime::now_utc().replace_nanosecond(0);
        let now = now.ok().and_then(|now| now.format(&Rfc3339).ok());
        let text = format!(
            "<samlp:AuthnRequest xmlns:samlp=\"{PROTOCOL}\" ID=\"{question}\" Version=\"2.0\" \
             IssueInstant=\"{}\" Destination=\"{}\" AssertionConsumerServiceURL=\"{}\" \
             ProtocolBinding=\"{POST}\"><saml:Issuer xmlns:saml=\"{ASSERTION}\">{}</saml:Issuer>\
             </samlp:AuthnRequest>",
            now.ok_or("The clock is wrong")?,
            escape_attribute(provider.page.as_str()),
            escape_attribute(&self.answers()),
            escape_text(&self.entity()),
        );
        let mut small = DeflateEncoder::new(Vec::new(), Compression::default());
        let small = small
            .write_all(text.as_bytes())
            .and_then(|()| small.finish())
            .map_err(|reason| reason.to_string())?;
        let mut page = provider.page;
        page.query_pairs_mut()
            .append_pair("SAMLRequest", &STANDARD.encode(small))
            .append_pair("RelayState", state);
        let started = Started {
            question,
            return_to: return_to.into(),
        };
        Ok((page, started))
    }

    /// Whether someone can come back here. No provider checks this address, and whoever gets the
    /// browser there gets the code.
    pub fn is_safe(&self, return_to: &str) -> bool {
        let Ok(place) = Url::parse(return_to) else {
            return false;
        };
        let is_page = Url::parse(&self.address).is_ok_and(|address| address == place);
        // Fae's own client waits there, on the person's computer.
        let is_client = place.scheme() == "http"
            && place.host_str() == Some("localhost")
            && place.as_str() == format!("http://localhost:{}/", place.port().unwrap_or(80));
        is_page || is_client
    }

    /// Finds out who has come back. The outer error is for the administrator, and the inner one
    /// for the person.
    pub fn finish(
        &self,
        form: &Form,
        started: &Started,
        devices: Option<&devices::Settings>,
    ) -> Result<Result<Identity, String>, String> {
        let wrong = |reason: String| format!("The answer from {} is wrong: {reason}", self.name);
        let response = signed_xml::decode(&form.response).map_err(wrong)?;
        let now = OffsetDateTime::now_utc();
        let claims = self
            .read(&response, &started.question, now)
            .map_err(wrong)?;
        let Ok(claims) = claims else {
            return Ok(Err(format!("{} didn't sign you in.", self.name)));
        };
        let identity = self.identify(&claims).inspect_err(|reason| {
            log!("Someone from {} has no access: {reason}", self.name);
        });
        Ok(identity.map(|identity| Identity {
            is_managed: devices.is_some_and(|devices| devices.is_claimed(&claims)),
            ..identity
        }))
    }

    /// What the provider says about someone, each as a list. The inner error is if it says that
    /// they haven't signed in.
    fn read(
        &self,
        response: &[u8],
        question: &str,
        now: OffsetDateTime,
    ) -> Result<Result<Value, ()>, String> {
        let provider = self.provider()?;
        let text = DocumentText::decode(response).map_err(|reason| reason.to_string())?;
        let document = text.parse().map_err(|reason| reason.to_string())?;
        let response = document.root_element();
        if !response.has_tag_name((PROTOCOL, "Response")) {
            return Err("it is no SAML response".into());
        }
        let status = only(response, PROTOCOL, "Status")?;
        let status = only(status, PROTOCOL, "StatusCode")?;
        if status.attribute("Value") != Some(SUCCESS) {
            let status = status.descendants().filter_map(|it| it.attribute("Value"));
            let status: Vec<_> = status.collect();
            log!("{} didn't sign someone in: {status:?}", self.name);
            return Ok(Err(()));
        }
        if all(response, ASSERTION, "EncryptedAssertion")
            .next()
            .is_some()
        {
            return Err("it is encrypted. Turn that off, because HTTPS protects it".into());
        }
        // From here on, only what is signed counts.
        let assertion = only(response, ASSERTION, "Assertion")?;
        let is_whole = !signed_xml::has_signature(assertion);
        let signed = if is_whole { response } else { assertion };
        let signed = signed_xml::check(signed, &provider.keys)?;
        let document = Document::parse(&signed).map_err(|reason| reason.to_string())?;
        let root = document.root_element();
        let assertion = if is_whole {
            only(root, ASSERTION, "Assertion")?
        } else {
            root
        };
        self.read_assertion(assertion, &provider, question, now)
            .map(Ok)
    }

    fn read_assertion(
        &self,
        assertion: Node,
        provider: &Provider,
        question: &str,
        now: OffsetDateTime,
    ) -> Result<Value, String> {
        if text_of(only(assertion, ASSERTION, "Issuer")?)?.trim() != provider.entity {
            return Err("it is from another provider".into());
        }
        let is_now = |node: Node| -> Result<bool, String> {
            let at = |name: &str| {
                let time = node.attribute(name);
                time.map(|time| OffsetDateTime::parse(time, &Rfc3339))
                    .transpose()
                    .map_err(|reason| format!("{name}: {reason}"))
            };
            let has_started = at("NotBefore")?.is_none_or(|start| start <= now + TOLERANCE);
            Ok(has_started && at("NotOnOrAfter")?.is_none_or(|end| now - TOLERANCE < end))
        };
        let conditions = only(assertion, ASSERTION, "Conditions")?;
        if !is_now(conditions)? {
            return Err("it is too old, or a clock is wrong".into());
        }
        let entity = self.entity();
        let audiences: Vec<_> = all(conditions, ASSERTION, "AudienceRestriction").collect();
        let is_for_us = |restriction: &Node| {
            let mut audiences = all(*restriction, ASSERTION, "Audience");
            audiences.any(|one| text_of(one).is_ok_and(|one| one.trim() == entity))
        };
        if audiences.is_empty() || !audiences.iter().all(is_for_us) {
            return Err(format!("it isn't for {entity}"));
        }

        let subject = only(assertion, ASSERTION, "Subject")?;
        let mut is_answer = false;
        for confirmation in all(subject, ASSERTION, "SubjectConfirmation") {
            if confirmation.attribute("Method") != Some(BEARER) {
                continue;
            }
            let data = only(confirmation, ASSERTION, "SubjectConfirmationData")?;
            is_answer |= data.attribute("InResponseTo") == Some(question)
                && data.attribute("Recipient") == Some(&self.answers())
                && data.has_attribute("NotOnOrAfter")
                && is_now(data)?;
        }
        if !is_answer {
            return Err("it isn't the answer to this sign-in".into());
        }

        let mut claims = Map::new();
        for statement in all(assertion, ASSERTION, "AttributeStatement") {
            for attribute in all(statement, ASSERTION, "Attribute") {
                let name = attribute.attribute("Name").unwrap_or_default();
                let values = all(attribute, ASSERTION, "AttributeValue");
                // Some have more than text, and don't matter here.
                let values = values.filter_map(|value| text_of(value).ok().map(Value::from));
                let known = claims.entry(name).or_insert_with(|| json!([]));
                known.as_array_mut().expect("it is a list").extend(values);
            }
        }
        if self.person_attribute.is_none() {
            let name = only(subject, ASSERTION, "NameID")?;
            if name.attribute("Format") == Some(TRANSIENT) {
                return Err(
                    "it gives people another name each time. Choose another format for NameID, or \
                     a person-attribute"
                        .into(),
                );
            }
            claims.insert(NAME.into(), json!([text_of(name)?]));
        }
        Ok(claims.into())
    }

    fn identify(&self, claims: &Value) -> Result<Identity, String> {
        let wanted = self.person_attribute.as_deref().unwrap_or(NAME);
        let person = match claims[wanted].as_array().map(Vec::as_slice) {
            Some([Value::String(person)]) => person.trim(),
            _ => "",
        };
        if person.is_empty() || person.chars().any(char::is_control) {
            return Err(format!(
                "{} didn't say who you are. Your administrator has to add {wanted} to what it says.",
                self.name
            ));
        }
        let groups = claims[&self.groups_attribute].as_array().into_iter();
        let groups = groups.flatten().filter_map(Value::as_str).map(Into::into);
        accounts::find(
            &self.accounts,
            self.domain.as_deref(),
            person,
            groups.collect(),
        )
    }

    fn provider(&self) -> Result<Provider, String> {
        let file = self.metadata.display();
        let text = std::fs::read(&self.metadata);
        let text = text.map_err(|reason| format!("Can't read {file}: {reason}"))?;
        read_metadata(&text).map_err(|reason| format!("Can't use {file}: {reason}"))
    }
}

/// The name that a provider gives to each person. It counts instead of an attribute that is called
/// the same.
const NAME: &str = "NameID";

fn read_metadata(text: &[u8]) -> Result<Provider, String> {
    let text = DocumentText::decode(text).map_err(|reason| reason.to_string())?;
    let document = text.parse().map_err(|reason| reason.to_string())?;
    let mut found = document
        .descendants()
        .filter(|node| node.has_tag_name((METADATA, "IDPSSODescriptor")));
    let (Some(about), None) = (found.next(), found.next()) else {
        return Err("it has to be about exactly one provider".into());
    };
    let entity = about
        .parent()
        .and_then(|parent| parent.attribute("entityID"));
    let mut pages = all(about, METADATA, "SingleSignOnService");
    let page = pages.find(|page| page.attribute("Binding") == Some(REDIRECT));
    let page = page
        .and_then(|page| page.attribute("Location"))
        .ok_or("it has no address for HTTP-Redirect")?;
    let page = Url::parse(page).map_err(|reason| format!("{page}: {reason}"))?;
    let mut keys = Vec::new();
    for key in all(about, METADATA, "KeyDescriptor") {
        if key.attribute("use").is_some_and(|what| what != "signing") {
            continue;
        }
        let certificates = key
            .descendants()
            .filter(|node| node.has_tag_name((SIGNATURES, "X509Certificate")));
        for certificate in certificates {
            let certificate = signed_xml::decode(&text_of(certificate)?)?;
            let (_, certificate) = X509Certificate::from_der(&certificate)
                .map_err(|reason| format!("a certificate can't be read: {reason}"))?;
            keys.push(certificate.public_key().subject_public_key.data.to_vec());
        }
    }
    if keys.is_empty() {
        return Err("it has no certificate for signatures".into());
    }
    Ok(Provider {
        entity: entity.ok_or("it has no entityID")?.into(),
        page,
        keys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::digest::{SHA256, digest};
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
    use ua_cryptography_xml_c14n::{Algorithm, canonicalize};

    const DS: &str = "xmlns:ds=\"http://www.w3.org/2000/09/xmldsig#\"";
    const HERE: &str = "https://server.example.com/saml";

    /// Signs with a key of its own.
    struct Issuer {
        key: rcgen::KeyPair,
        certificate: rcgen::Certificate,
    }

    impl Issuer {
        fn new() -> Self {
            let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
            let about = rcgen::CertificateParams::default();
            let certificate = about.self_signed(&key).unwrap();
            Self { key, certificate }
        }

        fn metadata(&self) -> String {
            let certificate = STANDARD.encode(self.certificate.der());
            format!(
                "<EntityDescriptor xmlns=\"{METADATA}\" entityID=\"https://id\"><IDPSSODescriptor>\
                 <KeyDescriptor use=\"signing\"><ds:KeyInfo {DS}><ds:X509Data><ds:X509Certificate>\
                 {certificate}</ds:X509Certificate></ds:X509Data></ds:KeyInfo></KeyDescriptor>\
                 <SingleSignOnService Binding=\"{REDIRECT}\" Location=\"https://id/sso?a=1\"/>\
                 </IDPSSODescriptor></EntityDescriptor>"
            )
        }

        /// Puts a signature where the text says `SIGNATURE`, for the element with this ID.
        fn sign(&self, text: &str, id: &str) -> String {
            let whole = text.replacen("SIGNATURE", "", 1);
            let document = Document::parse(&whole).unwrap();
            let mut found = document.descendants();
            let element = found.find(|node| node.attribute("ID") == Some(id));
            let signed = canonicalize(element.unwrap(), Algorithm::Exclusive, &[], None);
            let about = format!(
                "<ds:SignedInfo {DS}><ds:CanonicalizationMethod \
                 Algorithm=\"http://www.w3.org/2001/10/xml-exc-c14n#\"></ds:CanonicalizationMethod>\
                 <ds:SignatureMethod \
                 Algorithm=\"http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha256\"></ds:SignatureMethod>\
                 <ds:Reference URI=\"#{id}\"><ds:Transforms><ds:Transform \
                 Algorithm=\"http://www.w3.org/2000/09/xmldsig#enveloped-signature\"></ds:Transform>\
                 <ds:Transform Algorithm=\"http://www.w3.org/2001/10/xml-exc-c14n#\"></ds:Transform>\
                 </ds:Transforms><ds:DigestMethod \
                 Algorithm=\"http://www.w3.org/2001/04/xmlenc#sha256\"></ds:DigestMethod>\
                 <ds:DigestValue>{}</ds:DigestValue></ds:Reference></ds:SignedInfo>",
                STANDARD.encode(digest(&SHA256, &signed)),
            );
            let key = self.key.serialize_der();
            let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &key).unwrap();
            let value = key.sign(&SystemRandom::new(), about.as_bytes()).unwrap();
            let signature = format!(
                "<ds:Signature {DS}>{about}<ds:SignatureValue>{}</ds:SignatureValue></ds:Signature>",
                STANDARD.encode(value)
            );
            text.replacen("SIGNATURE", &signature, 1)
        }
    }

    fn assertion(id: &str, person: &str) -> String {
        format!(
            "<saml:Assertion xmlns:saml=\"{ASSERTION}\" ID=\"{id}\"><saml:Issuer>https://id</saml:Issuer>\
             SIGNATURE<saml:Subject><saml:NameID>{person}</saml:NameID><saml:SubjectConfirmation \
             Method=\"{BEARER}\"><saml:SubjectConfirmationData InResponseTo=\"_q\" \
             NotOnOrAfter=\"2026-05-01T10:05:00Z\" Recipient=\"{HERE}\"/></saml:SubjectConfirmation>\
             </saml:Subject><saml:Conditions NotBefore=\"2026-05-01T10:00:00.123Z\" \
             NotOnOrAfter=\"2026-05-01T10:05:00Z\"><saml:AudienceRestriction><saml:Audience>{HERE}\
             </saml:Audience></saml:AudienceRestriction></saml:Conditions><saml:AttributeStatement>\
             <saml:Attribute Name=\"groups\"><saml:AttributeValue>staff</saml:AttributeValue>\
             <saml:AttributeValue>a &amp; b</saml:AttributeValue></saml:Attribute>\
             </saml:AttributeStatement></saml:Assertion>"
        )
    }

    fn response(parts: &str) -> String {
        format!(
            "<samlp:Response xmlns:samlp=\"{PROTOCOL}\" ID=\"_r\"><samlp:Status><samlp:StatusCode \
             Value=\"{SUCCESS}\"/></samlp:Status>{parts}</samlp:Response>"
        )
    }

    fn settings(issuer: &Issuer, name: &str) -> Settings {
        let file = format!("fae-saml-{name}-{}.xml", std::process::id());
        let metadata = std::env::temp_dir().join(file);
        std::fs::write(&metadata, issuer.metadata()).unwrap();
        let settings: Settings = toml::from_str(&format!(
            "name = \"Work\"\naddress = \"https://server.example.com\"\nmetadata = {metadata:?}"
        ))
        .unwrap();
        settings.check().unwrap();
        settings
    }

    fn read(settings: &Settings, response: &str) -> Result<(String, Vec<String>), String> {
        read_at(settings, response, "2026-05-01T10:01:00Z", "_q")
    }

    fn read_at(
        settings: &Settings,
        response: &str,
        time: &str,
        question: &str,
    ) -> Result<(String, Vec<String>), String> {
        let now = OffsetDateTime::parse(time, &Rfc3339).unwrap();
        let claims = settings.read(response.as_bytes(), question, now)?.unwrap();
        settings.identify(&claims).map(|it| (it.person, it.groups))
    }

    #[test]
    fn signed_answers_say_who_someone_is() {
        let issuer = Issuer::new();
        let settings = settings(&issuer, "good");
        let zoe = Ok(("zoe".into(), vec!["staff".into(), "a & b".into()]));
        let one = issuer.sign(&response(&assertion("_a", "zoe")), "_a");
        assert_eq!(read(&settings, &one), zoe);
        // The provider can sign the whole answer instead.
        let inner = assertion("_a", "zoe").replacen("SIGNATURE", "", 1);
        let whole = response(&format!("SIGNATURE{inner}"));
        assert_eq!(read(&settings, &issuer.sign(&whole, "_r")), zoe);

        for (time, question) in [
            ("2026-05-01T10:08:00Z", "_q"),
            ("2026-05-01T09:55:00Z", "_q"),
            ("2026-05-01T10:01:00Z", "_other"),
        ] {
            assert!(read_at(&settings, &one, time, question).is_err());
        }
        for (part, other) in [
            (HERE, "https://elsewhere.example.com/saml"),
            ("https://id<", "https://other<"),
            (BEARER, "urn:oasis:names:tc:SAML:2.0:cm:sender-vouches"),
            ("InResponseTo=\"_q\"", ""),
        ] {
            let other = response(&assertion("_a", "zoe").replace(part, other));
            assert!(
                read(&settings, &issuer.sign(&other, "_a")).is_err(),
                "{part}"
            );
        }
        std::fs::remove_file(&settings.metadata).unwrap();
    }

    #[test]
    fn nobody_can_change_an_answer() {
        let issuer = Issuer::new();
        let settings = settings(&issuer, "changed");
        let one = issuer.sign(&response(&assertion("_a", "zoe")), "_a");
        let signed = &one[one.find("<saml:Assertion").unwrap()..one.find("</samlp:Resp").unwrap()];
        let root = assertion("_b", "root").replacen("SIGNATURE", "", 1);
        let signature = &signed[signed.find("<ds:Sig").unwrap()..];
        let signature = &signature[..signature.find("<saml:Subject>").unwrap()];
        let hidden = |place: &str| root.replacen(place, &format!("{place}{signed}"), 1);
        let nobody = assertion("_a", "root");
        for wrong in [
            one.replace("zoe", "root"),
            one.replace("staff", "wheel"),
            // Without a signature, or with someone else's.
            response(&root),
            Issuer::new().sign(&response(&nobody), "_a"),
            // Signed, and something else beside it, around it or in it.
            response(&format!("{signed}{root}")),
            response(&format!("{root}{signed}")),
            response(&hidden("</saml:Issuer>")),
            response(&root.replacen("<saml:Subject>", &format!("{signature}<saml:Subject>"), 1)),
            response(&nobody.replacen("SIGNATURE", signature, 1)),
            // The signature of one part for the whole.
            response(&format!("{signature}{root}")),
            one.replace("#sha256", "#sha1"),
            one.replacen("xml-exc-c14n#", "xml-exc-c14n#WithComments", 1),
            format!("<!DOCTYPE a [<!ENTITY e \"root\">]>{one}"),
            String::new(),
        ] {
            assert!(read(&settings, &wrong).is_err(), "{wrong}");
        }
        // Comments aren't signed, so they can't cut a name short.
        let with_comment = one.replace("zoe", "zo<!-- -->e");
        assert_eq!(read(&settings, &with_comment).unwrap().0, "zoe");
        let odd = response(&assertion("_a", "zoe<?a b?>.example.com"));
        assert!(read(&settings, &issuer.sign(&odd, "_a")).is_err());
        std::fs::remove_file(&settings.metadata).unwrap();
    }

    #[test]
    fn people_only_come_back_to_the_service_or_their_own_computer() {
        let issuer = Issuer::new();
        let settings = settings(&issuer, "back");
        for safe in ["https://server.example.com/", "http://localhost:4321/"] {
            assert!(settings.is_safe(safe), "{safe}");
        }
        for wrong in [
            "",
            "https://server.example.com/other",
            "https://server.example.com:8443/",
            "https://server.example.com.evil.example/",
            "http://localhost.evil.example/",
            "http://a@localhost:4321/",
            "http://localhost:4321/?a=b",
            "https://localhost:4321/",
        ] {
            assert!(!settings.is_safe(wrong), "{wrong}");
        }
        let (page, _) = settings
            .start("https://server.example.com/", "state", "00")
            .unwrap();
        assert!(page.as_str().starts_with("https://id/sso?a=1&SAMLRequest="));
        assert!(page.as_str().ends_with("&RelayState=state"));
        std::fs::remove_file(&settings.metadata).unwrap();
    }
}
