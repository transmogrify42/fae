//! Parity, to recover what was lost without asking for it again. A parity covers some parts in a row.
//! Any parities that cover the same parts can replace as many of them.
//!
//! This is a Cauchy Reed-Solomon code over the field with 256 elements. The parts that parities cover
//! can also overlap. Then it isn't certain that they are enough, but nearly. The page has the same.

use std::collections::BTreeMap;

/// How many parts a parity covers at most, and how many different parities there are for them.
pub const MOST: usize = 128;

/// The powers of 2 modulo x^8 + x^4 + x^3 + x^2 + 1, twice, so that sums of logarithms fit.
const POWERS: [u8; 510] = {
    let mut powers = [0; 510];
    let mut value = 1_u16;
    let mut i = 0;
    while i < 510 {
        powers[i] = value as u8;
        value <<= 1;
        if value > 255 {
            value ^= 0x11d;
        }
        i += 1;
    }
    powers
};

const LOGARITHMS: [u8; 256] = {
    let mut logarithms = [0; 256];
    let mut i = 0;
    while i < 255 {
        logarithms[POWERS[i] as usize] = i as u8;
        i += 1;
    }
    logarithms
};

/// Everything times everything, because looking it up is the fastest.
static PRODUCTS: [[u8; 256]; 256] = {
    let mut products = [[0; 256]; 256];
    let mut a = 1;
    while a < 256 {
        let mut b = 1;
        while b < 256 {
            products[a][b] = POWERS[LOGARITHMS[a] as usize + LOGARITHMS[b] as usize];
            b += 1;
        }
        a += 1;
    }
    products
};

fn times(a: u8, b: u8) -> u8 {
    PRODUCTS[usize::from(a)][usize::from(b)]
}

fn inverse(a: u8) -> u8 {
    POWERS[255 - usize::from(LOGARITHMS[usize::from(a)])]
}

/// What the part with this number counts in the parity with this index.
pub fn weight(parity: u8, part: u32) -> u8 {
    let (parity, part) = (usize::from(parity) % MOST, part as usize % MOST);
    inverse(((MOST + parity) ^ part) as u8)
}

/// Adds `from` times `factor` to `to`. If one is shorter, the rest of it counts as zeros.
pub fn add(to: &mut Vec<u8>, from: &[u8], factor: u8) {
    if to.len() < from.len() {
        to.resize(from.len(), 0);
    }
    let products = &PRODUCTS[usize::from(factor)];
    for (to, from) in to.iter_mut().zip(from) {
        *to ^= products[usize::from(*from)];
    }
}

/// Finds missing parts with parities.
#[derive(Default)]
pub struct Solver {
    /// In each one, the first missing part counts once, and in no other one at all.
    sums: Vec<Sum>,
}

/// What some missing parts add up to.
#[derive(Default)]
pub struct Sum {
    /// How much each of them counts. None is zero.
    pub parts: BTreeMap<u32, u8>,
    pub data: Vec<u8>,
}

impl Sum {
    fn add(&mut self, other: &Sum, factor: u8) {
        for (part, weight) in &other.parts {
            let own = self.parts.entry(*part).or_default();
            *own ^= times(*weight, factor);
        }
        self.parts.retain(|_, weight| *weight != 0);
        add(&mut self.data, &other.data, factor);
    }
}

impl Solver {
    /// Takes what a parity says about the missing parts.
    pub fn learn(&mut self, mut new: Sum) {
        for sum in &self.sums {
            let (first, _) = sum.parts.first_key_value().expect("there are some");
            if let Some(weight) = new.parts.get(first).copied() {
                new.add(sum, weight);
            }
        }
        let Some((&first, &weight)) = new.parts.first_key_value() else {
            return;
        };
        // Adding it times (f + 1) to itself makes it f times as much.
        let same = Sum {
            parts: new.parts.clone(),
            data: new.data.clone(),
        };
        new.add(&same, inverse(weight) ^ 1);
        for sum in &mut self.sums {
            if let Some(weight) = sum.parts.get(&first).copied() {
                sum.add(&new, weight);
            }
        }
        self.sums.push(new);
    }

    /// Returns a part that is known now, if there is one.
    pub fn found(&mut self) -> Option<(u32, Vec<u8>)> {
        let place = self.sums.iter().position(|sum| sum.parts.len() == 1)?;
        let sum = self.sums.swap_remove(place);
        let (part, _) = sum.parts.into_iter().next()?;
        Some((part, sum.data))
    }

    /// Takes a part that was missing and has come after all.
    pub fn know(&mut self, part: u32, data: &[u8]) {
        let has = |sum: &mut Sum| sum.parts.contains_key(&part);
        for mut sum in self.sums.extract_if(.., has).collect::<Vec<_>>() {
            let weight = sum.parts.remove(&part).expect("it has it");
            add(&mut sum.data, data, weight);
            self.learn(sum);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parts with the numbers from 100, and what the parities say about the missing ones.
    fn solve(missing: &[u32], parities: &[(u8, std::ops::Range<u32>)]) -> Vec<u32> {
        let part = |part: u32| -> Vec<u8> {
            let length = 40 + part % 10;
            (0..length).map(|i| (part * 31 + i * i * 7) as u8).collect()
        };
        let mut solver = Solver::default();
        let mut found = Vec::new();
        for (index, covered) in parities {
            let mut sum = Sum::default();
            for number in covered.clone() {
                let weight = weight(*index, number);
                add(&mut sum.data, &part(number), weight);
                if found.contains(&number) || !missing.contains(&number) {
                    add(&mut sum.data, &part(number), weight);
                } else {
                    sum.parts.insert(number, weight);
                }
            }
            solver.learn(sum);
            while let Some((number, mut data)) = solver.found() {
                data.truncate(part(number).len());
                assert_eq!(data, part(number));
                found.push(number);
            }
        }
        found.sort();
        found
    }

    #[test]
    fn as_many_parities_as_missing_parts_are_enough() {
        for missing in [vec![100], vec![103, 104, 105, 227], (100..228).collect()] {
            let parities = (0..missing.len() as u8).map(|i| (127 - i, 100..228));
            let parities: Vec<_> = parities.collect();
            assert_eq!(solve(&missing, &parities), missing);
            assert!(solve(&missing, &parities[1..]).is_empty());
        }
    }

    #[test]
    fn parities_that_overlap_help_each_other() {
        let missing = [105, 106, 107, 115];
        let parities = [(0, 100..110), (1, 100..120), (2, 104..125), (3, 110..130)];
        assert_eq!(solve(&missing, &parities), missing);
        assert_eq!(solve(&missing, &parities[..3]), Vec::<u32>::new());
        assert_eq!(solve(&missing, &parities[3..]), [115]);
    }

    #[test]
    fn it_multiplies_like_everyone_else() {
        assert_eq!(times(0x53, 0x8c), times(0x8c, 0x53));
        assert_eq!(times(2, 128), 0x1d);
        for value in 1..=255 {
            assert_eq!(times(value, inverse(value)), 1);
        }
    }
}
