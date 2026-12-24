//! Wakes a computer that sleeps, over the network. Its network card listens for a signal with its
//! own address, if the computer is set up for that.

use crate::kept;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::time::timeout;

/// Most computers are awake again before this.
const PATIENCE: Duration = Duration::from_secs(60);

/// How long to wait for an answer.
const ANSWER: Duration = Duration::from_secs(1);

/// By habit, the signal goes there. No program has to listen.
const PORT: u16 = 9;

/// A computer that may be asleep.
pub struct Sleeper {
    computer: String,
    /// The addresses of its network cards, with six bytes each.
    cards: Vec<u8>,
    until: Instant,
    has_answered: bool,
}

impl Sleeper {
    /// Sends the signal at once, because it does nothing to a computer that is awake. None if
    /// this one was never reached before.
    pub fn wake(computer: &str) -> Option<Self> {
        let cards = kept::cards(computer);
        let sleeper = Self {
            computer: computer.into(),
            cards,
            until: Instant::now() + PATIENCE,
            has_answered: false,
        };
        (!sleeper.cards.is_empty()).then(|| {
            sleeper.signal();
            sleeper
        })
    }

    /// Whether to try again. Sends the signal again too, because the first one can get lost.
    pub async fn may_wake(&mut self, port: u16) -> bool {
        if self.until < Instant::now() {
            return false;
        }
        let answer = TcpStream::connect((self.computer.as_str(), port));
        match timeout(ANSWER, answer).await {
            // It has woken up during the last attempt, so the next one works, or none does.
            Ok(Ok(_)) => return !std::mem::replace(&mut self.has_answered, true),
            // It is awake, but the desktop isn't open.
            Ok(Err(reason)) if reason.kind() == ErrorKind::ConnectionRefused => return false,
            _ => {}
        }
        self.signal();
        true
    }

    fn signal(&self) {
        let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
            return;
        };
        let _ = socket.set_broadcast(true);
        for card in self.cards.as_chunks::<6>().0 {
            let signal = signal(card);
            // To everyone nearby, because a computer that sleeps doesn't say where it is.
            let _ = socket.send_to(&signal, (Ipv4Addr::BROADCAST, PORT));
            // Some routers pass it on to a computer farther away.
            let places = (self.computer.as_str(), PORT).to_socket_addrs();
            for place in places.into_iter().flatten().filter(|place| place.is_ipv4()) {
                let _ = socket.send_to(&signal, place);
            }
        }
    }
}

fn signal(card: &[u8; 6]) -> Vec<u8> {
    [[0xff; 6].as_slice(), &card.repeat(16)].concat()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_signal_has_the_address_sixteen_times() {
        let signal = super::signal(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(signal.len(), 102);
        assert_eq!(signal[..8], [255, 255, 255, 255, 255, 255, 1, 2]);
        assert_eq!(signal[96..], [1, 2, 3, 4, 5, 6]);
    }
}
