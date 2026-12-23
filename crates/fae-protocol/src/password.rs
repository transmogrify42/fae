//! Lets someone in with a password, using OPAQUE (RFC 9807).
//!
//! The password never leaves the native client, not even encrypted. The server keeps something
//! that can only check it. Both sides also mix in the certificate of their connection. So
//! someone in between, who has another certificate, neither gets in nor learns anything
//! that would help to guess the password.

use crate::link::Fingerprint;
use opaque_ke::argon2::Argon2;
use opaque_ke::errors::ProtocolError;
use opaque_ke::{
    CipherSuite, ClientLogin, ClientLoginFinishParameters, ClientRegistration,
    ClientRegistrationFinishParameters, CredentialFinalization, CredentialRequest,
    CredentialResponse, Identifiers, Ristretto255, ServerLogin, ServerLoginParameters,
    ServerRegistration, ServerSetup, TripleDh,
};
use rand_core::OsRng;

struct Suite;

impl CipherSuite for Suite {
    type OprfCs = Ristretto255;
    type KeyExchange = TripleDh<Ristretto255, sha2::Sha512>;
    type Ksf = Argon2<'static>;
}

/// OPAQUE can tell several people apart, but a desktop has one password.
const PERSON: &[u8] = b"desktop";

type Setup = ServerSetup<Suite>;

/// What a server keeps to check a password. Someone who gets it can try out guesses, but
/// each takes a lot of work.
pub struct Record {
    setup: Setup,
    person: ServerRegistration<Suite>,
}

impl Record {
    pub fn new(password: &str) -> Result<Self, ProtocolError> {
        let password = password.as_bytes();
        let setup = Setup::new(&mut OsRng);
        // Usually these messages go over the network. Here both sides are in one place.
        let client = ClientRegistration::<Suite>::start(&mut OsRng, password)?;
        let server = ServerRegistration::<Suite>::start(&setup, client.message, PERSON)?;
        let usual = ClientRegistrationFinishParameters::default();
        let done = client
            .state
            .finish(&mut OsRng, password, server.message, usual)?;
        Ok(Self {
            setup,
            person: ServerRegistration::finish(done.message),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        [&self.setup.serialize()[..], &self.person.serialize()].concat()
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let person = size_of_person();
        let (setup, person) = bytes.split_at_checked(bytes.len().checked_sub(person)?)?;
        Some(Self {
            setup: Setup::deserialize(setup).ok()?,
            person: ServerRegistration::deserialize(person).ok()?,
        })
    }

    /// Checks a password that someone has told the server, which takes a lot of work.
    pub fn accepts(self, password: &str) -> bool {
        // Both sides are here, so there is no certificate between them.
        let nowhere = Fingerprint::default();
        let check = || {
            let (login, first) = Login::start(password).ok()?;
            let (check, answer) = self.answer(&first, &nowhere).ok()?;
            let proof = login.finish(&answer, &nowhere)?;
            check.is_right(&proof, &nowhere).then_some(())
        };
        check().is_some()
    }

    /// Answers a client's first message. Every answer lets the client check one guess.
    pub fn answer(
        self,
        first: &[u8],
        certificate: &Fingerprint,
    ) -> Result<(Check, Vec<u8>), ProtocolError> {
        let started = ServerLogin::start(
            &mut OsRng,
            &self.setup,
            Some(self.person),
            CredentialRequest::deserialize(first)?,
            PERSON,
            server_parameters(certificate),
        )?;
        let answer = started.message.serialize().to_vec();
        Ok((Check(started.state), answer))
    }
}

fn size_of_person() -> usize {
    use opaque_ke::generic_array::typenum::Unsigned;
    opaque_ke::ServerRegistrationLen::<Suite>::USIZE
}

fn server_parameters(certificate: &Fingerprint) -> ServerLoginParameters<'_, '_> {
    ServerLoginParameters {
        context: Some(certificate),
        identifiers: Identifiers::default(),
    }
}

/// A server that waits for the client's proof.
pub struct Check(ServerLogin<Suite>);

impl Check {
    pub fn is_right(self, proof: &[u8], certificate: &Fingerprint) -> bool {
        CredentialFinalization::deserialize(proof)
            .and_then(|proof| self.0.finish(proof, server_parameters(certificate)))
            .is_ok()
    }
}

/// A client that knows a password.
pub struct Login<'a> {
    password: &'a str,
    state: ClientLogin<Suite>,
}

impl<'a> Login<'a> {
    /// Returns the first message too.
    pub fn start(password: &'a str) -> Result<(Self, Vec<u8>), ProtocolError> {
        let started = ClientLogin::start(&mut OsRng, password.as_bytes())?;
        let first = started.message.serialize().to_vec();
        let state = started.state;
        Ok((Self { password, state }, first))
    }

    /// Returns the proof. None if the password is wrong, or if someone is in between.
    pub fn finish(self, answer: &[u8], certificate: &Fingerprint) -> Option<Vec<u8>> {
        let answer = CredentialResponse::deserialize(answer).ok()?;
        let usual = Identifiers::default();
        let parameters = ClientLoginFinishParameters::new(Some(certificate), usual, None);
        let password = self.password.as_bytes();
        let done = self.state.finish(&mut OsRng, password, answer, parameters);
        Some(done.ok()?.message.serialize().to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Fingerprint = [1; 32];
    const IN_BETWEEN: Fingerprint = [2; 32];

    #[test]
    fn a_password_can_be_told() {
        let record = Record::new("right password").unwrap().to_bytes();
        let accepts = |password| Record::from_bytes(&record).unwrap().accepts(password);
        assert!(accepts("right password"));
        assert!(!accepts("wrong password"));
        assert!(!accepts(""));
    }

    fn try_out(password: &str, client_sees: &Fingerprint) -> bool {
        let record = Record::new("right password").unwrap().to_bytes();
        let record = Record::from_bytes(&record).unwrap();
        let (login, first) = Login::start(password).unwrap();
        let (check, answer) = record.answer(&first, &HERE).unwrap();
        let proof = login.finish(&answer, client_sees);
        proof.is_some_and(|proof| check.is_right(&proof, &HERE))
    }

    #[test]
    fn only_the_right_password_over_a_direct_connection_works() {
        assert!(try_out("right password", &HERE));
        assert!(!try_out("wrong password", &HERE));
        assert!(!try_out("right password", &IN_BETWEEN));
    }

    #[test]
    fn made_up_messages_are_refused() {
        assert!(Record::from_bytes(b"short").is_none());
        let record = || Record::new("right password").unwrap();
        assert!(record().answer(&[0; 96], &HERE).is_err());
        let (_, first) = Login::start("wrong password").unwrap();
        for proof in [&[][..], &[0; 64]] {
            let (check, _) = record().answer(&first, &HERE).unwrap();
            assert!(!check.is_right(proof, &HERE));
        }
    }
}
