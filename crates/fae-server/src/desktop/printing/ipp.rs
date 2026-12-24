//! Reads and writes what apps and printers say to each other, the Internet Printing Protocol
//! (RFC 8010), as far as Fae needs it.

/// Where a list of attributes begins, and the end of all.
pub const JOB: u8 = 2;
const END: u8 = 3;
pub const PRINTER: u8 = 4;
const OPERATION: u8 = 1;
const FIRST_VALUE: u8 = 0x10;

pub const INTEGER: u8 = 0x21;
pub const BOOLEAN: u8 = 0x22;
pub const ENUM: u8 = 0x23;
pub const RANGE: u8 = 0x33;
pub const TEXT: u8 = 0x41;
pub const NAME: u8 = 0x42;
pub const KEYWORD: u8 = 0x44;
pub const URI: u8 = 0x45;
const CHARSET: u8 = 0x47;
const LANGUAGE: u8 = 0x48;
pub const FORMAT: u8 = 0x49;

/// What an app asks for.
#[derive(Debug, Default, PartialEq)]
pub struct Request {
    version: [u8; 2],
    pub operation: u16,
    id: [u8; 4],
    /// Names and first values. The rest doesn't matter here.
    attributes: Vec<(String, Vec<u8>)>,
}

/// The first bytes of something.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    /// Something that has its length before it.
    fn field(&mut self) -> Option<&'a [u8]> {
        let length = u16::from_be_bytes(self.array()?);
        self.take(length.into())
    }
}

impl Request {
    /// Reads one from the start of `bytes`, and returns where it ends. What someone wants to print
    /// follows there. None if it isn't all there yet.
    pub fn read(bytes: &[u8]) -> Option<(Self, usize)> {
        let mut reader = Reader(bytes);
        let mut request = Self {
            version: reader.array()?,
            operation: u16::from_be_bytes(reader.array()?),
            id: reader.array()?,
            attributes: Vec::new(),
        };
        loop {
            match reader.array()? {
                [END] => return Some((request, bytes.len() - reader.0.len())),
                [tag] if tag < FIRST_VALUE => {}
                [_] => {
                    let name = String::from_utf8_lossy(reader.field()?).into_owned();
                    let value = reader.field()?.to_owned();
                    // Without a name, it is another value for the one before.
                    if !name.is_empty() {
                        request.attributes.push((name, value));
                    }
                }
            }
        }
    }

    pub fn text(&self, name: &str) -> Option<String> {
        self.value(name)
            .map(|value| String::from_utf8_lossy(value).into_owned())
    }

    pub fn number(&self, name: &str) -> Option<i32> {
        Some(i32::from_be_bytes(self.value(name)?.try_into().ok()?))
    }

    fn value(&self, name: &str) -> Option<&[u8]> {
        let mut attributes = self.attributes.iter();
        let (_, value) = attributes.find(|(one, _)| one == name)?;
        Some(value)
    }
}

/// An answer, or some of its attributes.
pub struct Answer(Vec<u8>);

impl Answer {
    pub fn to(request: &Request, status: u16) -> Self {
        let mut answer = Self(Vec::new());
        answer.0.extend(request.version);
        answer.0.extend(status.to_be_bytes());
        answer.0.extend(request.id);
        answer
            .group(OPERATION)
            .add(CHARSET, "attributes-charset", "utf-8")
            .add(LANGUAGE, "attributes-natural-language", "en")
    }

    /// Takes one from another server, to add to it. None if that server didn't do what it was asked.
    pub fn from(mut bytes: Vec<u8>) -> Option<Self> {
        let status = Reader(bytes.get(2..)?).array()?;
        let is_good = u16::from_be_bytes(status) < 0x100;
        (is_good && bytes.pop() == Some(END)).then_some(Self(bytes))
    }

    pub fn group(mut self, tag: u8) -> Self {
        self.0.push(tag);
        self
    }

    pub fn add(self, tag: u8, name: &str, value: impl AsRef<[u8]>) -> Self {
        self.add_all(tag, name, [value])
    }

    pub fn number(self, tag: u8, name: &str, value: i32) -> Self {
        self.add(tag, name, value.to_be_bytes())
    }

    pub fn yes(self, name: &str, value: bool) -> Self {
        self.add(BOOLEAN, name, [u8::from(value)])
    }

    pub fn add_all(
        mut self,
        tag: u8,
        name: &str,
        values: impl IntoIterator<Item = impl AsRef<[u8]>>,
    ) -> Self {
        let mut name = name.as_bytes();
        for value in values {
            self.0.push(tag);
            for field in [name, value.as_ref()] {
                let length = field.len() as u16;
                self.0.extend(length.to_be_bytes());
                self.0.extend(field);
            }
            name = &[];
        }
        self
    }

    pub fn end(mut self) -> Vec<u8> {
        self.0.push(END);
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_read_once_it_is_whole() {
        // An answer has the same form.
        let bytes = Answer::to(&Request::default(), 2)
            .add_all(URI, "printer-uri", ["ipp://localhost/printers/a", "b"])
            .number(INTEGER, "job-id", 7)
            .yes("last-document", true)
            .end();
        for length in 0..bytes.len() {
            assert_eq!(Request::read(&bytes[..length]), None);
        }
        let (request, end) = Request::read(&[&bytes[..], b"%PDF"].concat()).unwrap();
        assert_eq!((request.operation, end), (2, bytes.len()));
        assert_eq!(
            request.text("printer-uri").unwrap(),
            "ipp://localhost/printers/a"
        );
        assert_eq!(request.number("job-id"), Some(7));
        assert_eq!(request.text("job-name"), None);
    }

    #[test]
    fn answers_of_other_servers_can_get_longer() {
        let request = Request::default();
        assert!(Answer::from(Answer::to(&request, 0x406).end()).is_none());
        let longer = Answer::from(Answer::to(&request, 0).end()).unwrap();
        let longer = longer.group(PRINTER).add(NAME, "printer-name", "a").end();
        let (read, _) = Request::read(&longer).unwrap();
        assert_eq!(read.text("printer-name").unwrap(), "a");
    }
}
