//! Smart cards. Names, codes and numbers are those of PC/SC on Linux.

use crate::messages_capnp::{card_answer, card_call, card_reader};
use capnp::Error;

/// One of a person's readers for smart cards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardReader<'a> {
    pub name: &'a str,
    /// What is so has a low bit. Above 16 bits is the number of changes.
    pub state: u32,
    /// What the card says about itself first, its ATR. Empty without one.
    pub about: &'a [u8],
}

/// Something that an app in the desktop does with a card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardCall<'a> {
    /// The desktop chooses it with [`CardAction::Connect`], and it counts until
    /// [`CardAction::Disconnect`].
    pub card: u32,
    pub action: CardAction<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CardAction<'a> {
    Connect {
        reader: &'a str,
        /// The one that wants to use it.
        app: &'a str,
        sharing: u32,
        protocols: u32,
    },
    Reconnect {
        sharing: u32,
        protocols: u32,
        start: u32,
    },
    /// With what to do with it.
    Disconnect(u32),
    /// Nobody else uses it until `End`.
    Begin,
    /// With what to do with it.
    End(u32),
    Status,
    Transmit {
        protocol: u32,
        data: &'a [u8],
    },
    Control {
        code: u32,
        data: &'a [u8],
    },
    Attribute(u32),
    SetAttribute {
        attribute: u32,
        data: &'a [u8],
    },
}

/// Every call gets one.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CardAnswer<'a> {
    pub card: u32,
    /// Zero if it worked.
    pub result: u32,
    /// For `Connect`, `Reconnect` and `Transmit`.
    pub protocol: u32,
    pub data: &'a [u8],
}

impl<'a> CardReader<'a> {
    pub(crate) fn read(reader: card_reader::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            name: reader.get_name()?.to_str()?,
            state: reader.get_state(),
            about: reader.get_about()?,
        })
    }

    pub(crate) fn write(&self, mut to: card_reader::Builder) {
        to.set_name(self.name);
        to.set_state(self.state);
        to.set_about(self.about);
    }

    pub(crate) fn bytes(&self) -> usize {
        self.name.len() + self.about.len() + 48
    }
}

impl<'a> CardCall<'a> {
    /// None if this version doesn't know what to do.
    pub(crate) fn read(call: card_call::Reader<'a>) -> Result<Option<Self>, Error> {
        use card_call::Which;
        let Ok(which) = call.which() else {
            return Ok(None);
        };
        let action = match which {
            Which::Connect(what) => CardAction::Connect {
                reader: what.get_reader()?.to_str()?,
                app: what.get_app()?.to_str()?,
                sharing: what.get_sharing(),
                protocols: what.get_protocols(),
            },
            Which::Reconnect(what) => CardAction::Reconnect {
                sharing: what.get_sharing(),
                protocols: what.get_protocols(),
                start: what.get_start(),
            },
            Which::Disconnect(end) => CardAction::Disconnect(end),
            Which::Begin(()) => CardAction::Begin,
            Which::End(end) => CardAction::End(end),
            Which::Status(()) => CardAction::Status,
            Which::Transmit(what) => CardAction::Transmit {
                protocol: what.get_protocol(),
                data: what.get_data()?,
            },
            Which::Control(what) => CardAction::Control {
                code: what.get_code(),
                data: what.get_data()?,
            },
            Which::Attribute(attribute) => CardAction::Attribute(attribute),
            Which::SetAttribute(what) => CardAction::SetAttribute {
                attribute: what.get_attribute(),
                data: what.get_data()?,
            },
        };
        let card = call.get_card();
        Ok(Some(Self { card, action }))
    }

    pub(crate) fn write(&self, mut to: card_call::Builder) {
        to.set_card(self.card);
        match self.action {
            CardAction::Connect {
                reader,
                app,
                sharing,
                protocols,
            } => {
                let mut to = to.init_connect();
                to.set_reader(reader);
                to.set_app(app);
                to.set_sharing(sharing);
                to.set_protocols(protocols);
            }
            CardAction::Reconnect {
                sharing,
                protocols,
                start,
            } => {
                let mut to = to.init_reconnect();
                to.set_sharing(sharing);
                to.set_protocols(protocols);
                to.set_start(start);
            }
            CardAction::Disconnect(end) => to.set_disconnect(end),
            CardAction::Begin => to.set_begin(()),
            CardAction::End(end) => to.set_end(end),
            CardAction::Status => to.set_status(()),
            CardAction::Transmit { protocol, data } => {
                let mut to = to.init_transmit();
                to.set_protocol(protocol);
                to.set_data(data);
            }
            CardAction::Control { code, data } => {
                let mut to = to.init_control();
                to.set_code(code);
                to.set_data(data);
            }
            CardAction::Attribute(attribute) => to.set_attribute(attribute),
            CardAction::SetAttribute { attribute, data } => {
                let mut to = to.init_set_attribute();
                to.set_attribute(attribute);
                to.set_data(data);
            }
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match self.action {
            CardAction::Connect { reader, app, .. } => reader.len() + app.len(),
            CardAction::Transmit { data, .. }
            | CardAction::Control { data, .. }
            | CardAction::SetAttribute { data, .. } => data.len(),
            _ => 0,
        }
    }
}

impl<'a> CardAnswer<'a> {
    pub(crate) fn read(answer: card_answer::Reader<'a>) -> Result<Self, Error> {
        Ok(Self {
            card: answer.get_card(),
            result: answer.get_result(),
            protocol: answer.get_protocol(),
            data: answer.get_data()?,
        })
    }

    pub(crate) fn write(&self, mut to: card_answer::Builder) {
        to.set_card(self.card);
        to.set_result(self.result);
        to.set_protocol(self.protocol);
        to.set_data(self.data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ToClient, receive};

    #[tokio::test]
    async fn every_action_arrives() {
        let data = b"\0\xa4\x04";
        let actions = [
            CardAction::Connect {
                reader: "Zoë's reader",
                app: "Browser",
                sharing: 2,
                protocols: 3,
            },
            CardAction::Reconnect {
                sharing: 1,
                protocols: 2,
                start: 3,
            },
            CardAction::Disconnect(1),
            CardAction::Begin,
            CardAction::End(2),
            CardAction::Status,
            CardAction::Transmit { protocol: 1, data },
            CardAction::Control { code: 9, data },
            CardAction::Attribute(5),
            CardAction::SetAttribute { attribute: 5, data },
        ];
        for action in actions {
            let call = ToClient::CardCall(CardCall { card: 7, action });
            let received = receive(&mut &call.to_bytes()[..]).await.unwrap().unwrap();
            assert_eq!(received.to_client().unwrap(), Some(call));
        }
    }
}
