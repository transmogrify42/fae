//! Parity, to recover what was lost without asking for it again. Any of the parts of a block and
//! its parity are enough, as long as there are as many as the block has parts.
//!
//! This is a Cauchy Reed-Solomon code over the field with 256 elements. The page has the same.

/// How many parts a block has at most, and how many different parities there are for it.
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

fn times(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    let sum = usize::from(LOGARITHMS[usize::from(a)]) + usize::from(LOGARITHMS[usize::from(b)]);
    POWERS[sum]
}

fn inverse(a: u8) -> u8 {
    POWERS[255 - usize::from(LOGARITHMS[usize::from(a)])]
}

/// What a part counts in a parity. Parities have the numbers from `MOST`.
fn weight(parity: u8, part: u8) -> u8 {
    inverse(parity ^ part)
}

/// Adds `from` times `factor` to `to`. If one is shorter, the rest of it counts as zeros.
pub fn add(to: &mut [u8], from: &[u8], factor: u8) {
    let mut table = [0; 256];
    for (value, product) in (0..=255).zip(&mut table) {
        *product = times(value, factor);
    }
    for (to, from) in to.iter_mut().zip(from) {
        *to ^= table[usize::from(*from)];
    }
}

/// Adds a part to a parity.
pub fn add_part(sum: &mut [u8], parity: u8, part: u8, data: &[u8]) {
    add(sum, data, weight(parity, part));
}

/// Finds the parts that are missing. `parities` are as many, with the parts that did arrive added
/// to them again, which takes those out. Returns the parts in the order of `missing`.
pub fn recover(missing: &[u8], mut parities: Vec<(u8, Vec<u8>)>) -> Vec<Vec<u8>> {
    let mut rows: Vec<Vec<u8>> = parities
        .iter()
        .map(|(parity, _)| missing.iter().map(|part| weight(*parity, *part)).collect())
        .collect();
    let count = missing.len();
    for i in 0..count {
        // Nothing on the diagonal of such a matrix ever becomes zero.
        let factor = inverse(rows[i][i]);
        let (row, sum) = (rows[i].clone(), parities[i].1.clone());
        for (j, (other, (_, other_sum))) in rows.iter_mut().zip(&mut parities).enumerate() {
            // Adding a row times (f + 1) to itself makes it f times as much.
            let factor = if i == j {
                factor ^ 1
            } else {
                times(other[i], factor)
            };
            add(other, &row, factor);
            add(other_sum, &sum, factor);
        }
    }
    parities.into_iter().map(|(_, part)| part).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_parts_are_enough() {
        let parts: Vec<Vec<u8>> = (0..128_u32)
            .map(|part| (0..50_u32).map(|i| (part * 31 + i * i * 7) as u8).collect())
            .collect();
        for missing in [vec![0], vec![3, 4, 5, 127], (0..128).collect::<Vec<u8>>()] {
            // Not the first parities, as if those were lost too.
            let parities = (0..missing.len() as u8).map(|i| 255 - i);
            let sums = parities.map(|parity| {
                let mut sum = vec![0; 50];
                for (part, data) in (0..).zip(&parts) {
                    add_part(&mut sum, parity, part, data);
                }
                for (part, data) in (0..).zip(&parts) {
                    if !missing.contains(&part) {
                        add_part(&mut sum, parity, part, data);
                    }
                }
                (parity, sum)
            });
            let found = recover(&missing, sums.collect());
            for (part, data) in missing.iter().zip(found) {
                assert_eq!(data, parts[usize::from(*part)]);
            }
        }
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
