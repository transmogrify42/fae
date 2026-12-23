//! Keeps people who haven't proved that they may connect from getting in the way of those
//! who can.

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How many can be connecting at the same time. This keeps them from using up memory.
const PLACES: usize = 64;

/// How many of those can come from the same place, so that one computer can't take them all.
const PLACES_EACH: usize = 8;

/// Where someone connects from. Whoever has one IPv6 address usually has all those with the
/// same first half too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Origin(IpAddr);

impl From<IpAddr> for Origin {
    fn from(address: IpAddr) -> Self {
        Self(match address.to_canonical() {
            IpAddr::V6(address) => {
                let half = u128::MAX << 64;
                Ipv6Addr::from_bits(address.to_bits() & half).into()
            }
            address @ IpAddr::V4(_) => address,
        })
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(to)
    }
}

/// The places of those who are connecting.
#[derive(Clone, Default)]
pub struct Places(Arc<Mutex<HashMap<Origin, usize>>>);

/// Is given back when dropped.
pub struct Place {
    places: Places,
    origin: Origin,
}

impl Places {
    /// None if there are too many already.
    pub fn take(&self, origin: Origin) -> Option<Place> {
        let mut taken = self.list();
        let from_there = taken.get(&origin).copied().unwrap_or(0);
        if taken.values().sum::<usize>() >= PLACES || from_there >= PLACES_EACH {
            return None;
        }
        taken.insert(origin, from_there + 1);
        Some(Place {
            places: self.clone(),
            origin,
        })
    }

    /// If so, it is worth checking that people really are where they say.
    pub fn are_scarce(&self) -> bool {
        self.list().values().sum::<usize>() >= PLACES / 4
    }

    fn list(&self) -> MutexGuard<'_, HashMap<Origin, usize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut taken = self.places.list();
        match taken.get_mut(&self.origin) {
            Some(count) if *count > 1 => *count -= 1,
            _ => {
                taken.remove(&self.origin);
            }
        }
    }
}

/// How many wrong passwords are still allowed.
pub struct Guesses {
    everyone: Allowance,
    each: HashMap<Origin, Allowance>,
}

impl Default for Guesses {
    fn default() -> Self {
        Self {
            everyone: Allowance::new(EVERYONE),
            each: HashMap::new(),
        }
    }
}

/// A few at once, and then one each time that the pause has passed.
type Limit = (f64, Duration);

/// Enough for someone who isn't sure which password it was.
const EACH: Limit = (10.0, Duration::from_secs(30));

/// Someone with many addresses can't guess more often than this. It is higher, so that one
/// computer that keeps guessing doesn't keep the others out.
const EVERYONE: Limit = (50.0, Duration::from_secs(10));

impl Guesses {
    /// Returns whether another one is allowed, which it then counts as wrong.
    pub fn take(&mut self, origin: Origin) -> bool {
        self.each.retain(|_, allowance| !allowance.is_full(EACH));
        let new = || Allowance::new(EACH);
        let each = self.each.entry(origin).or_insert_with(new);
        each.has_one(EACH) && self.everyone.has_one(EVERYONE) && {
            each.left -= 1.0;
            self.everyone.left -= 1.0;
            true
        }
    }

    /// The last one was right.
    pub fn give_back(&mut self, origin: Origin) {
        self.everyone.left += 1.0;
        if let Some(each) = self.each.get_mut(&origin) {
            each.left += 1.0;
        }
    }
}

struct Allowance {
    left: f64,
    counted: Instant,
}

impl Allowance {
    fn new((most, _): Limit) -> Self {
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

    fn has_one(&mut self, limit: Limit) -> bool {
        self.count(limit) >= 1.0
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
        let places = Places::default();
        let mut one: Vec<_> = (0..20)
            .filter_map(|number| places.take(origin(&format!("2001:db8::{number}"))))
            .collect();
        assert_eq!(one.len(), PLACES_EACH);
        let many: Vec<_> = (0..200)
            .filter_map(|number| places.take(origin(&format!("10.0.0.{number}"))))
            .collect();
        assert_eq!(one.len() + many.len(), PLACES);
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
    }
}
