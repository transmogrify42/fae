//! Channels between a program in the desktop and one on a person's own computer.

use crate::files::{MOST, Pace};
use crate::messages_capnp::channel;
use capnp::Error;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::Notify;
use tokio::sync::mpsc::{Receiver, unbounded_channel};

/// The most in one message.
const PIECE: usize = 16 << 10;

/// What each message counts beside its data. So there are never many small ones on the way.
const EXTRA: usize = 1024;

/// The most that can be on the way in one direction. The last piece may go beyond the pace.
const MOST_ON_THE_WAY: usize = MOST as usize + PIECE + EXTRA;

/// The most messages that can be on the way in one direction: data, and what was taken of the rest.
pub const MOST_WAITING: usize = 2 * MOST as usize / EXTRA + 16;

/// What happens on a channel. Its fields are explained in the schema.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel<T> {
    pub number: u32,
    pub what: ChannelEvent<T>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChannelEvent<T> {
    Open(T),
    Close,
    Data(Vec<u8>),
    Taken(u32),
    Gone,
}

impl ChannelEvent<&str> {
    pub fn into_owned(self) -> ChannelEvent<String> {
        match self {
            Self::Open(name) => ChannelEvent::Open(name.to_owned()),
            Self::Close => ChannelEvent::Close,
            Self::Data(data) => ChannelEvent::Data(data),
            Self::Taken(much) => ChannelEvent::Taken(much),
            Self::Gone => ChannelEvent::Gone,
        }
    }
}

impl<'a> Channel<&'a str> {
    /// None if this version doesn't know what happens.
    pub(crate) fn read(channel: channel::Reader<'a>) -> Result<Option<Self>, Error> {
        use channel::Which;
        let what = match channel.which() {
            Ok(Which::Open(name)) => ChannelEvent::Open(name?.to_str()?),
            Ok(Which::Close(())) => ChannelEvent::Close,
            Ok(Which::Data(data)) => ChannelEvent::Data(data?.into()),
            Ok(Which::Taken(much)) => ChannelEvent::Taken(much),
            Ok(Which::Gone(())) => ChannelEvent::Gone,
            Err(_) => return Ok(None),
        };
        let number = channel.get_number();
        Ok(Some(Self { number, what }))
    }

    pub(crate) fn write(&self, mut to: channel::Builder) {
        to.set_number(self.number);
        match &self.what {
            ChannelEvent::Open(name) => to.set_open(name),
            ChannelEvent::Close => to.set_close(()),
            ChannelEvent::Data(data) => to.set_data(data),
            ChannelEvent::Taken(much) => to.set_taken(*much),
            ChannelEvent::Gone => to.set_gone(()),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        match &self.what {
            ChannelEvent::Open(name) => name.len(),
            ChannelEvent::Data(data) => data.len(),
            ChannelEvent::Close | ChannelEvent::Taken(_) | ChannelEvent::Gone => 0,
        }
    }
}

/// When one side of a channel is over.
#[derive(Clone, Copy, PartialEq)]
pub enum Until {
    /// The other side has closed it.
    TheyClose,
    /// Its own program sends no more.
    WeClose,
}

/// Connects a program with the channel until that is over: `from` is what it says, and `to` is what
/// it hears. If `heard` ends, so does this.
pub async fn carry(
    mut from: impl AsyncRead + Unpin,
    to: impl AsyncWrite + Unpin,
    mut heard: Receiver<ChannelEvent<String>>,
    send: impl Fn(ChannelEvent<&str>),
    until: Until,
) {
    // The rest of the connection matters more, as with files.
    let pace = Mutex::new(Pace::default());
    let has_arrived = Notify::new();
    let pace = || pace.lock().unwrap_or_else(PoisonError::into_inner);
    let (pace, has_arrived) = (&pace, &has_arrived);
    let speaking = async {
        let mut piece = vec![0; PIECE];
        while let Ok(length @ 1..) = from.read(&mut piece).await {
            while !pace().has_room() {
                has_arrived.notified().await;
            }
            pace().sent(length + EXTRA, Instant::now());
            send(ChannelEvent::Data(piece[..length].to_vec()));
        }
        send(ChannelEvent::Close);
        if until == Until::TheyClose {
            std::future::pending::<()>().await;
        }
    };
    // How much has come that the program hasn't taken yet.
    let untaken = &AtomicUsize::new(0);
    // Apart, because the program may not listen before someone has taken what it says.
    let (to_write, mut writes) = unbounded_channel::<Option<Vec<u8>>>();
    let hearing = async move {
        let mut taken = 0;
        while let Some(event) = heard.recv().await {
            let data = match event {
                ChannelEvent::Data(data) => {
                    let much = data.len() + EXTRA;
                    // Someone who doesn't keep to the pace could fill the memory.
                    if untaken.fetch_add(much, Ordering::Relaxed) + much > MOST_ON_THE_WAY {
                        return;
                    }
                    Some(data)
                }
                ChannelEvent::Close => None,
                ChannelEvent::Taken(much) => {
                    taken += u64::from(much);
                    pace().arrived(taken, Instant::now());
                    has_arrived.notify_one();
                    continue;
                }
                ChannelEvent::Gone => break,
                ChannelEvent::Open(_) => continue,
            };
            let _ = to_write.send(data);
        }
        // What is left is still written, and that decides about the end.
        drop(to_write);
        std::future::pending::<()>().await;
    };
    let writing = async {
        // None once the program wants nothing more.
        let mut to = Some(to);
        while let Some(data) = writes.recv().await {
            let Some(data) = data else {
                if until == Until::TheyClose {
                    return;
                }
                if let Some(mut to) = to.take() {
                    let _ = to.shutdown().await;
                }
                continue;
            };
            if let Some(open) = &mut to {
                let written = async {
                    open.write_all(&data).await?;
                    open.flush().await
                };
                if written.await.is_err() {
                    if until == Until::TheyClose {
                        return;
                    }
                    to = None;
                }
            }
            let much = data.len() + EXTRA;
            untaken.fetch_sub(much, Ordering::Relaxed);
            send(ChannelEvent::Taken(much as u32));
        }
    };
    tokio::select! {
        () = writing => {}
        () = speaking => {}
        () = hearing => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;
    use tokio::sync::mpsc::{channel, error::TrySendError};

    #[tokio::test]
    async fn nobody_can_fill_the_memory() {
        let (tell, heard) = channel(MOST_WAITING);
        let piece = || ChannelEvent::Data(vec![0; PIECE]);
        let sending = async move {
            let mut count = 0;
            while tell.send(piece()).await.is_ok() {
                count += 1;
            }
            count
        };
        // This program never reads.
        let (_program, to) = duplex(1000);
        let carrying = carry(tokio::io::empty(), to, heard, |_| {}, Until::TheyClose);
        let ending = tokio::time::timeout(std::time::Duration::from_secs(1), carrying);
        let (count, ended) = tokio::join!(sending, ending);
        ended.expect("it ends when that is too much");
        assert!(count * PIECE < MOST_ON_THE_WAY + MOST_WAITING * PIECE);
    }

    #[tokio::test]
    async fn a_program_can_answer_after_the_end_of_the_question() {
        let (to_here, here) = channel(MOST_WAITING);
        let (to_there, there) = channel(MOST_WAITING);
        let send_there = move |event: ChannelEvent<&str>| {
            let sent = to_there.try_send(event.into_owned());
            assert!(!matches!(sent, Err(TrySendError::Full(_))));
        };
        let send_here = move |event: ChannelEvent<&str>| {
            let _ = to_here.try_send(event.into_owned());
        };
        let question = vec![7; 10_000_000];
        let mut answer = Vec::new();
        // The partner answers with how much it got, after the end of the question.
        let (partner, partner_ends) = duplex(1000);
        let (mut asked, mut answers) = tokio::io::split(partner);
        let (from_partner, to_partner) = tokio::io::split(partner_ends);
        let answering = async move {
            let mut all = Vec::new();
            asked.read_to_end(&mut all).await.unwrap();
            answers
                .write_all(all.len().to_string().as_bytes())
                .await
                .unwrap();
            answers.shutdown().await.unwrap();
        };
        let ((), (), ()) = tokio::join!(
            carry(
                &question[..],
                &mut answer,
                here,
                send_there,
                Until::TheyClose
            ),
            carry(from_partner, to_partner, there, send_here, Until::WeClose),
            answering,
        );
        assert_eq!(answer, b"10000000");
    }
}
