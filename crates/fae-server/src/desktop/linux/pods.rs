//! The format in which PipeWire's programs agree on what a stream has.

/// The kinds of values.
const ID: u32 = 3;
const INT: u32 = 4;
const LONG: u32 = 5;
const RECTANGLE: u32 = 10;
const FRACTION: u32 = 11;
const OBJECT: u32 = 15;
const CHOICE: u32 = 19;

/// The kinds of choices.
const RANGE: u32 = 1;
const ONE_OF: u32 = 3;
const FLAGS: u32 = 4;

/// The other side has to know this value.
const MANDATORY: u32 = 1 << 3;
/// The other side picks one of the choices later.
const DONT_FIXATE: u32 = 1 << 4;

/// A list of named values. PipeWire reads it at an address that eight divides.
pub struct Object(Vec<u64>);

impl Object {
    pub fn as_ptr(&self) -> *const u8 {
        self.0.as_ptr().cast()
    }
}

/// Values of one kind. The first one is what this prefers.
pub enum Values<'a> {
    Id(u32),
    OneOfIds(&'a [u32]),
    Int(i32),
    /// After what it prefers come the least and the most.
    Ints([i32; 3]),
    /// One that only counts if the other side has the same.
    MandatoryInt(i32),
    /// In which orders the other side may put pixels into the GPU's memory.
    Modifiers(&'a [u64]),
    /// All bits that are allowed.
    IntFlags(i32),
    Rectangle((u32, u32)),
    Rectangles([(u32, u32); 3]),
    Fraction((u32, u32)),
    Fractions([(u32, u32); 3]),
}

pub fn object(kind: u32, id: u32, values: &[(u32, Values)]) -> Object {
    let mut body = vec![kind, id];
    for (key, value) in values {
        let flags = match value {
            Values::MandatoryInt(_) => MANDATORY,
            Values::Modifiers(_) => MANDATORY | DONT_FIXATE,
            _ => 0,
        };
        body.extend([*key, flags]);
        let pairs = |all: &[(u32, u32); 3]| all.map(|(one, other)| [one, other]).concat();
        match value {
            Values::Id(id) => body.extend([4, ID, *id, 0]),
            Values::OneOfIds(ids) => {
                // The one that it prefers comes once more.
                let all = ids.iter().take(1).chain(*ids).copied();
                choice(&mut body, ONE_OF, (4, ID), &all.collect::<Vec<_>>());
            }
            Values::Ints(all) => {
                choice(&mut body, RANGE, (4, INT), &all.map(|int| int as u32));
            }
            Values::Int(int) | Values::MandatoryInt(int) => body.extend([4, INT, *int as u32, 0]),
            Values::Modifiers(all) => {
                let all = all.iter().take(1).chain(*all);
                let halves = all.flat_map(|one| [*one as u32, (*one >> 32) as u32]);
                choice(&mut body, ONE_OF, (8, LONG), &halves.collect::<Vec<_>>());
            }
            Values::IntFlags(int) => choice(&mut body, FLAGS, (4, INT), &[*int as u32]),
            Values::Rectangle((one, other)) => body.extend([8, RECTANGLE, *one, *other]),
            Values::Fraction((one, other)) => body.extend([8, FRACTION, *one, *other]),
            Values::Rectangles(all) => choice(&mut body, RANGE, (8, RECTANGLE), &pairs(all)),
            Values::Fractions(all) => choice(&mut body, RANGE, (8, FRACTION), &pairs(all)),
        }
    }
    let head = [body.len() as u32 * 4, OBJECT];
    let words: Vec<u32> = head.into_iter().chain(body).collect();
    let word = |pair: &[u32; 2]| {
        let [first, second] = pair.map(u32::to_ne_bytes);
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&first);
        bytes[4..].copy_from_slice(&second);
        u64::from_ne_bytes(bytes)
    };
    Object(words.as_chunks().0.iter().map(word).collect())
}

fn choice(body: &mut Vec<u32>, how: u32, (size, kind): (u32, u32), values: &[u32]) {
    body.extend([16 + values.len() as u32 * 4, CHOICE, how, 0, size, kind]);
    body.extend(values);
    if values.len() % 2 == 1 {
        body.push(0);
    }
}

/// Finds a value in an object: its first two numbers, as one or both may be the value.
pub fn find(object: &[u32], key: u32) -> Option<[u32; 2]> {
    let mut rest = object.get(4..)?;
    loop {
        let (head, value) = rest.split_first_chunk::<4>()?;
        let [found, _, size, kind] = *head;
        if found == key {
            // What both have agreed on may still look like a choice.
            let value = if kind == CHOICE {
                value.get(4..)?
            } else {
                value
            };
            return Some([*value.first()?, value.get(1).copied().unwrap_or(0)]);
        }
        rest = value.get(size.div_ceil(8) as usize * 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_found_again() {
        let made = object(
            7,
            8,
            &[
                (1, Values::OneOfIds(&[5, 6])),
                (2, Values::IntFlags(-1)),
                (3, Values::Rectangles([(640, 480), (1, 1), (9, 9)])),
                (5, Values::Fraction((60, 1))),
                (6, Values::Modifiers(&[1 << 56 | 7, 0])),
                (7, Values::MandatoryInt(9)),
            ],
        );
        let split = |word: &u64| {
            let bytes = word.to_ne_bytes();
            [0, 4].map(|at| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap()))
        };
        let words: Vec<u32> = made.0.iter().flat_map(split).collect();
        assert_eq!(words[..4], [words.len() as u32 * 4 - 8, OBJECT, 7, 8]);
        assert_eq!(find(&words, 1).map(|both| both[0]), Some(5));
        assert_eq!(find(&words, 2).map(|both| both[0] as i32), Some(-1));
        assert_eq!(find(&words, 3), Some([640, 480]));
        assert_eq!(find(&words, 5), Some([60, 1]));
        // The lower half comes first.
        assert_eq!(find(&words, 6), Some([7, 1 << 24]));
        assert_eq!(find(&words, 7).map(|both| both[0]), Some(9));
        assert_eq!(find(&words, 4), None);
    }
}
