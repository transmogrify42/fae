//! Security keys. Commands and errors are those of CTAPHID, without its packets and channels.

use crate::messages_capnp::{key_answer, key_call};
use capnp::Error;

/// One that a person has plugged in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecurityKey {
    /// It stays the same while the key is plugged in.
    pub number: u8,
    /// What it can do, from its answer to INIT.
    pub abilities: u8,
}

/// What an app in the desktop does with a key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyCall<'a> {
    /// It starts with the first command.
    pub session: u32,
    pub action: KeyAction<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KeyAction<'a> {
    /// It gets one answer, before the next.
    Command {
        key: u8,
        /// The one that wants to use it.
        app: &'a str,
        code: u8,
        data: &'a [u8],
    },
    /// The command, if there is one. It still gets its answer.
    Cancel,
    /// Also ends the command. There is no answer.
    End,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyAnswer<'a> {
    pub session: u32,
    /// That of the command, or [`crate::ctaphid::ERROR`].
    pub code: u8,
    pub data: &'a [u8],
}

impl<'a> KeyCall<'a> {
    /// None if this version doesn't know what to do.
    pub(crate) fn read(call: key_call::Reader<'a>) -> Result<Option<Self>, Error> {
        use key_call::Which;
        let action = match call.which() {
            Ok(Which::Command(what)) => KeyAction::Command {
                key: what.get_key(),
                app: what.get_app()?.to_str()?,
                code: what.get_code(),
                data: what.get_data()?,
            },
            Ok(Which::Cancel(())) => KeyAction::Cancel,
            Ok(Which::End(())) => KeyAction::End,
            Err(_) => return Ok(None),
        };
        let session = call.get_session();
        Ok(Some(Self { session, action }))
    }

    pub(crate) fn write(&self, mut to: key_call::Builder) {
        to.set_session(self.session);
        match self.action {
            KeyAction::Command {
                key,
                app,
                code,
                data,
            } => {
                let mut to = to.init_command();
                to.set_key(key);
                to.set_app(app);
                to.set_code(code);
                to.set_data(data);
            }
            KeyAction::Cancel => to.set_cancel(()),
            KeyAction::End => to.set_end(()),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self.action {
            KeyAction::Command { app, data, .. } => app.len() + data.len(),
            KeyAction::Cancel | KeyAction::End => 0,
        }
    }
}

impl<'a> KeyAnswer<'a> {
    pub(crate) fn read(answer: key_answer::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            session: answer.get_session(),
            code: answer.get_code(),
            data: answer.get_data()?,
        })
    }

    pub(crate) fn write(&self, mut to: key_answer::Builder) {
        to.set_session(self.session);
        to.set_code(self.code);
        to.set_data(self.data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ToClient, receive};

    #[tokio::test]
    async fn every_action_arrives() {
        let command = KeyAction::Command {
            key: 2,
            app: "Browser",
            code: crate::ctaphid::CBOR_COMMAND,
            data: &[4],
        };
        for action in [command, KeyAction::Cancel, KeyAction::End] {
            let call = ToClient::KeyCall(KeyCall { session: 7, action });
            let received = receive(&mut &call.to_bytes()[..]).await.unwrap().unwrap();
            assert_eq!(received.to_client().unwrap(), Some(call));
        }
    }
}
