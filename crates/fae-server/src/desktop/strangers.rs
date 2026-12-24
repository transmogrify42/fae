//! Keeps people who haven't proved that they may connect from getting in the way of those
//! who can.

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, Ipv6Addr, UdpSocket};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How many can be connecting at the same time. This keeps them from using up memory.
#[derive(Clone, Copy)]
pub struct Room {
    pub all: usize,
    /// How many of those can come from the same place, so that one computer can't take them all.
    pub each: usize,
}

/// Where someone connects from. Whoever has one IPv6 address usually has all those with the
/// same first half too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Origin {
    address: IpAddr,
    /// It is this computer.
    pub is_here: bool,
}

impl From<IpAddr> for Origin {
    fn from(address: IpAddr) -> Self {
        let address = address.to_canonical();
        // Only a computer's own addresses can be taken.
        let is_here = address.is_loopback() || UdpSocket::bind((address, 0)).is_ok();
        let address = match address {
            IpAddr::V6(address) => {
                let half = u128::MAX << 64;
                Ipv6Addr::from_bits(address.to_bits() & half).into()
            }
            address @ IpAddr::V4(_) => address,
        };
        Self { address, is_here }
    }
}

impl Origin {
    /// What whoever has this address can probably use too. Homes and companies often get this
    /// many IPv6 addresses, and limits shouldn't depend on which one someone takes.
    fn network(self) -> IpAddr {
        match self.address {
            IpAddr::V6(address) => {
                let network = u128::MAX << 80;
                Ipv6Addr::from_bits(address.to_bits() & network).into()
            }
            address @ IpAddr::V4(_) => address,
        }
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        self.address.fmt(to)
    }
}

/// The places of those who are connecting.
#[derive(Clone)]
pub struct Places {
    room: Room,
    taken: Arc<Mutex<HashMap<IpAddr, usize>>>,
}

/// Is given back when dropped.
pub struct Place {
    places: Places,
    network: IpAddr,
}

impl Places {
    pub fn new(room: Room) -> Self {
        let taken = Arc::default();
        Self { room, taken }
    }

    /// None if there are too many already.
    pub fn take(&self, origin: Origin) -> Option<Place> {
        let network = origin.network();
        let mut taken = self.list();
        let from_there = taken.get(&network).copied().unwrap_or(0);
        if taken.values().sum::<usize>() >= self.room.all || from_there >= self.room.each {
            return None;
        }
        taken.insert(network, from_there + 1);
        Some(Place {
            places: self.clone(),
            network,
        })
    }

    /// If so, it is worth checking that people really are where they say.
    pub fn are_scarce(&self, origin: Origin) -> bool {
        let taken = self.list();
        // Otherwise a stranger could use up someone else's.
        taken.contains_key(&origin.network()) || taken.values().sum::<usize>() >= self.room.all / 4
    }

    fn list(&self) -> MutexGuard<'_, HashMap<IpAddr, usize>> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut taken = self.places.list();
        match taken.get_mut(&self.network) {
            Some(count) if *count > 1 => *count -= 1,
            _ => {
                taken.remove(&self.network);
            }
        }
    }
}

/// How many wrong passwords, or other attempts, are still allowed.
pub struct Guesses {
    /// None if each network only counts for itself.
    everyone: Option<Allowance>,
    limit: Limit,
    each: HashMap<IpAddr, Allowance>,
}

impl Default for Guesses {
    fn default() -> Self {
        Self {
            everyone: Some(Allowance::new(EVERYONE)),
            ..Self::of_each(EACH)
        }
    }
}

/// A few at once, and then one each time that the pause has passed.
pub type Limit = (f64, Duration);

/// Enough for someone who isn't sure which password it was.
pub const EACH: Limit = (10.0, Duration::from_secs(30));

/// Someone with many addresses can't guess more often than this. It is higher, so that one
/// computer that keeps guessing doesn't keep the others out.
const EVERYONE: Limit = (50.0, Duration::from_secs(10));

impl Guesses {
    /// Without a limit for everyone together, because a few strangers could use that up to keep
    /// all others out.
    pub fn of_each(limit: Limit) -> Self {
        Self {
            everyone: None,
            limit,
            each: HashMap::new(),
        }
    }

    /// Returns whether another one is allowed, which it then counts as wrong.
    pub fn take(&mut self, origin: Origin) -> bool {
        let limit = self.limit;
        self.each.retain(|_, allowance| !allowance.is_full(limit));
        let new = || Allowance::new(limit);
        let each = self.each.entry(origin.network()).or_insert_with(new);
        let everyone = self.everyone.as_mut();
        each.has(1.0, limit)
            && everyone.is_none_or(|everyone| everyone.take(1.0, EVERYONE))
            && each.take(1.0, limit)
    }

    /// The last one was right.
    pub fn give_back(&mut self, origin: Origin) {
        if let Some(everyone) = &mut self.everyone {
            everyone.left += 1.0;
        }
        if let Some(each) = self.each.get_mut(&origin.network()) {
            each.left += 1.0;
        }
    }
}

/// Something that is used up and slowly comes back.
pub struct Allowance {
    left: f64,
    counted: Instant,
}

impl Allowance {
    pub fn new((most, _): Limit) -> Self {
        Self {
            left: most,
            counted: Instant::now(),
        }
    }

    fn count(&mut self, (most, pause): Limit) -> f64 {
        let since = self.counted.elapsed().as_secs_f64() / pause.as_secs_f64();
        self.left = (self.left + since).min(most);
        self.counted = Instant::now();
        self.left
    }

    fn has(&mut self, amount: f64, limit: Limit) -> bool {
        self.count(limit) >= amount
    }

    /// Returns whether there is enough left, which is then used.
    pub fn take(&mut self, amount: f64, limit: Limit) -> bool {
        let has_enough = self.has(amount, limit);
        if has_enough {
            self.left -= amount;
        }
        has_enough
    }

    fn is_full(&mut self, limit: Limit) -> bool {
        self.count(limit) >= limit.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(address: &str) -> Origin {
        address.parse::<IpAddr>().unwrap().into()
    }

    #[test]
    fn one_computer_can_not_take_all_places() {
        let places = Places::new(Room { all: 128, each: 8 });
        let mut one: Vec<_> = (0..20)
            .filter_map(|number| places.take(origin(&format!("2001:db8::{number}"))))
            .collect();
        assert_eq!(one.len(), 8);
        let many: Vec<_> = (0..200)
            .filter_map(|number| places.take(origin(&format!("10.0.0.{number}"))))
            .collect();
        assert_eq!(one.len() + many.len(), 128);
        assert!(places.take(origin("192.0.2.1")).is_none());
        one.pop();
        assert!(places.take(origin("192.0.2.1")).is_some());
        drop((one, many));
        assert!(places.list().is_empty());
    }

    #[test]
    fn one_computer_can_not_use_up_the_guesses_of_others() {
        let mut guesses = Guesses::default();
        let bad = origin("::ffff:10.0.0.1");
        assert_eq!((0..100).filter(|_| guesses.take(bad)).count(), 10);
        assert!(!guesses.take(origin("10.0.0.1")));
        assert!(guesses.take(origin("10.0.0.2")));
        let many = (0..200).filter(|number| guesses.take(origin(&format!("10.0.1.{number}"))));
        assert_eq!(many.count(), 39);

        let mut guesses = Guesses::of_each((3.0, Duration::from_secs(60)));
        // They all belong to the same network.
        let one = (0..9).filter(|part| guesses.take(origin(&format!("2001:db8:1:{part}::1"))));
        assert_eq!(one.count(), 3);
        let many = (0..200).filter(|part| guesses.take(origin(&format!("2001:db8:2{part}::1"))));
        assert_eq!(many.count(), 200);
    }
}
