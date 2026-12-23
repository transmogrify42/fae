//! Those who vouch for people or their computers with certificates.

use crate::desktop::certificates::provider;
use rustls::DistinguishedName;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, CertificateRevocationListDer, TrustAnchor, UnixTime};
use std::path::{Path, PathBuf};
use webpki::{
    CertRevocationList, EndEntityCert, ExpirationPolicy, KeyUsage, OwnedCertRevocationList,
    RevocationOptionsBuilder, anchor_from_trusted_cert,
};

/// The files that an administrator has named.
pub struct Authorities<'a> {
    pub file: &'a Path,
    /// Lists of certificates that don't count any more. With any, each certificate has to be
    /// in the area of one that is still current.
    pub revoked: &'a [PathBuf],
}

impl Authorities<'_> {
    /// Whether the files can be used.
    pub fn check_files(&self) -> Result<(), String> {
        self.read()?;
        self.read_revoked().map(|_| ())
    }

    /// What browsers need to know to offer the right certificates.
    pub fn names(&self) -> Result<Vec<DistinguishedName>, String> {
        let authorities = self.read()?;
        let names = authorities.iter().map(|authority| {
            let anchor = anchor_from_trusted_cert(authority);
            let anchor = anchor.map_err(|reason| self.wrong(&reason))?;
            Ok(DistinguishedName::in_sequence(&anchor.subject))
        });
        names.collect()
    }

    /// Whether one of them vouches for this certificate and it still counts. The outer error is
    /// for the administrator.
    pub fn check(
        &self,
        now: UnixTime,
        own: &CertificateDer,
        others: &[CertificateDer],
    ) -> Result<Result<(), webpki::Error>, String> {
        let authorities = self.read()?;
        let anchors = authorities.iter().map(anchor_from_trusted_cert);
        let anchors: Vec<TrustAnchor> = anchors
            .collect::<Result<_, _>>()
            .map_err(|reason| self.wrong(&reason))?;
        let lists = self.read_revoked()?;
        let lists: Vec<_> = lists.iter().collect();
        // Without lists there is nothing to check. With any, the whole chain has to be in one.
        let revocation = RevocationOptionsBuilder::new(&lists).ok();
        let revocation =
            revocation.map(|it| it.with_expiration_policy(ExpirationPolicy::Enforce).build());
        let checked = EndEntityCert::try_from(own).and_then(|own| {
            own.verify_for_usage(
                provider().signature_verification_algorithms.all,
                &anchors,
                others,
                now,
                KeyUsage::client_auth(),
                revocation,
                None,
            )
            .map(|_| ())
        });
        match checked {
            Err(webpki::Error::CrlExpired { .. }) => {
                Err("A list of revoked certificates is too old. Get the current one".into())
            }
            Err(webpki::Error::UnknownRevocationStatus) => {
                Err("No list of revoked certificates covers someone's certificate".into())
            }
            checked => Ok(checked),
        }
    }

    fn read(&self) -> Result<Vec<CertificateDer<'static>>, String> {
        let file = self.file.display();
        let read: Vec<_> = CertificateDer::pem_file_iter(self.file)
            .and_then(Iterator::collect::<Result<_, _>>)
            .map_err(|reason| format!("Can't read {file}: {reason}"))?;
        if read.is_empty() {
            return Err(format!("{file} has no certificate"));
        }
        Ok(read)
    }

    fn wrong(&self, reason: &webpki::Error) -> String {
        let file = self.file.display();
        format!("{file} has a certificate that can't vouch for others: {reason}")
    }

    fn read_revoked(&self) -> Result<Vec<CertRevocationList<'static>>, String> {
        let mut lists = Vec::new();
        for file in self.revoked {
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
