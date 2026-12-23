//! Checks who signed a part of an XML document.
//!
//! Attacks on this usually make one program check something else than what the next one reads. So
//! whoever calls this gets the very text whose signature is right, and reads nothing else. Only
//! the few forms that providers use are accepted.

use aws_lc_rs::digest::{self, digest};
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED, ECDSA_P384_SHA384_FIXED, RSA_PKCS1_2048_8192_SHA256,
    RSA_PKCS1_2048_8192_SHA384, RSA_PKCS1_2048_8192_SHA512, UnparsedPublicKey,
    VerificationAlgorithm,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ua_cryptography_xml_c14n::roxmltree::Node;
use ua_cryptography_xml_c14n::{Algorithm, canonicalize};

const SIGNATURES: &str = "http://www.w3.org/2000/09/xmldsig#";
const EXCLUSIVE: &str = "http://www.w3.org/2001/10/xml-exc-c14n#";
const ENVELOPED: &str = "http://www.w3.org/2000/09/xmldsig#enveloped-signature";

/// The only child with this name. Anything else than one is wrong.
pub fn only<'a, 'b>(parent: Node<'a, 'b>, space: &str, name: &str) -> Result<Node<'a, 'b>, String> {
    let mut found = all(parent, space, name);
    match (found.next(), found.next()) {
        (Some(only), None) => Ok(only),
        (None, _) => Err(format!("there is no {name}")),
        (Some(_), Some(_)) => Err(format!("there is more than one {name}")),
    }
}

pub fn all<'a, 'b>(
    parent: Node<'a, 'b>,
    space: &str,
    name: &str,
) -> impl Iterator<Item = Node<'a, 'b>> {
    let children = parent.children();
    children.filter(move |child| child.has_tag_name((space, name)))
}

/// The whole text of an element. With anything between its parts, programs disagree about what it
/// says.
pub fn text_of(element: Node) -> Result<String, String> {
    if element.children().any(|child| !child.is_text()) {
        return Err(format!(
            "{} has more than text in it",
            element.tag_name().name()
        ));
    }
    Ok(element
        .children()
        .filter_map(|child| child.text())
        .collect())
}

pub fn decode(text: &str) -> Result<Vec<u8>, String> {
    let text: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let decoded = STANDARD.decode(text);
    decoded.map_err(|reason| format!("something isn't Base64: {reason}"))
}

/// Whether an element says that it is signed.
pub fn has_signature(element: Node) -> bool {
    all(element, SIGNATURES, "Signature").next().is_some()
}

/// Returns the signed text of an element that has its own signature, which one of these keys has to
/// have made.
pub fn check(element: Node, keys: &[Vec<u8>]) -> Result<String, String> {
    let signature = only(element, SIGNATURES, "Signature")?;
    let about = only(signature, SIGNATURES, "SignedInfo")?;
    let method = only(about, SIGNATURES, "CanonicalizationMethod")?;
    if algorithm(method) != EXCLUSIVE {
        return Err(unknown(method));
    }
    let method_prefixes = prefixes(method);
    let signed_about = canonicalize(about, Algorithm::Exclusive, &method_prefixes, None);

    let method = only(about, SIGNATURES, "SignatureMethod")?;
    let known: &dyn VerificationAlgorithm = match algorithm(method) {
        "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256" => &RSA_PKCS1_2048_8192_SHA256,
        "http://www.w3.org/2001/04/xmldsig-more#rsa-sha384" => &RSA_PKCS1_2048_8192_SHA384,
        "http://www.w3.org/2001/04/xmldsig-more#rsa-sha512" => &RSA_PKCS1_2048_8192_SHA512,
        "http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha256" => &ECDSA_P256_SHA256_FIXED,
        "http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha384" => &ECDSA_P384_SHA384_FIXED,
        _ => return Err(unknown(method)),
    };
    let value = decode(&text_of(only(signature, SIGNATURES, "SignatureValue")?)?)?;
    let is_right = |key: &Vec<u8>| {
        let key = UnparsedPublicKey::new(known, key);
        key.verify(&signed_about, &value).is_ok()
    };
    if !keys.iter().any(is_right) {
        return Err("none of the certificates in the metadata has signed it".into());
    }

    let reference = only(about, SIGNATURES, "Reference")?;
    let id = element.attribute("ID").filter(|id| !id.is_empty());
    let id = id.ok_or("what is signed has no ID")?;
    if reference
        .attribute("URI")
        .and_then(|it| it.strip_prefix('#'))
        != Some(id)
    {
        return Err("the signature is for something else".into());
    }
    let transforms = only(reference, SIGNATURES, "Transforms")?;
    let transforms: Vec<_> = all(transforms, SIGNATURES, "Transform").collect();
    let [enveloped, exclusive] = transforms[..] else {
        return Err("the signature doesn't have the two usual transforms".into());
    };
    for (transform, expected) in [(enveloped, ENVELOPED), (exclusive, EXCLUSIVE)] {
        if algorithm(transform) != expected {
            return Err(unknown(transform));
        }
    }
    let prefixes = prefixes(exclusive);
    let signed = canonicalize(element, Algorithm::Exclusive, &prefixes, Some(signature));
    let method = only(reference, SIGNATURES, "DigestMethod")?;
    let known = match algorithm(method) {
        "http://www.w3.org/2001/04/xmlenc#sha256" => &digest::SHA256,
        "http://www.w3.org/2001/04/xmldsig-more#sha384" => &digest::SHA384,
        "http://www.w3.org/2001/04/xmlenc#sha512" => &digest::SHA512,
        _ => return Err(unknown(method)),
    };
    let expected = decode(&text_of(only(reference, SIGNATURES, "DigestValue")?)?)?;
    if digest(known, &signed).as_ref() != expected {
        return Err("it was changed after it was signed".into());
    }
    String::from_utf8(signed).map_err(|reason| reason.to_string())
}

fn algorithm<'a>(method: Node<'a, '_>) -> &'a str {
    method.attribute("Algorithm").unwrap_or_default()
}

/// Namespaces that are part of the text although it doesn't use them.
fn prefixes<'a>(method: Node<'a, '_>) -> Vec<&'a str> {
    let list = only(method, EXCLUSIVE, "InclusiveNamespaces").ok();
    let list = list.and_then(|list| list.attribute("PrefixList"));
    list.unwrap_or_default().split_ascii_whitespace().collect()
}

fn unknown(method: Node) -> String {
    let name = method.tag_name().name();
    format!("Fae doesn't accept the {name} {:?}", algorithm(method))
}
