//! As much HTTP as printing needs.

use std::io::{self, ErrorKind};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// The longest list of headers.
const LONGEST: u64 = 64 << 10;

/// How much is read at once.
const PIECE: usize = 64 << 10;

/// The first line of a request or an answer, and the headers.
#[derive(Debug, Default)]
pub struct Head {
    pub first: String,
    pub headers: Vec<(String, String)>,
}

impl Head {
    /// None if the connection has ended.
    pub async fn read(from: &mut (impl AsyncBufReadExt + Unpin)) -> io::Result<Option<Self>> {
        let mut from = from.take(LONGEST);
        let mut head = Self::default();
        loop {
            let mut line = String::new();
            from.read_line(&mut line).await?;
            if !line.ends_with('\n') {
                return if line.is_empty() && head.first.is_empty() {
                    Ok(None)
                } else {
                    Err(ErrorKind::UnexpectedEof.into())
                };
            }
            let line = line.trim_end();
            if head.first.is_empty() {
                // Some clients send an empty line before the next request.
                line.clone_into(&mut head.first);
            } else if line.is_empty() {
                return Ok(Some(head));
            } else if let Some((name, value)) = line.split_once(':') {
                let name = name.to_ascii_lowercase();
                head.headers.push((name, value.trim().to_owned()));
            }
        }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let mut headers = self.headers.iter();
        let (_, value) = headers.find(|(one, _)| one == name)?;
        Some(value)
    }

    /// The parts of the first line.
    pub fn words(&self) -> (&str, &str) {
        let mut words = self.first.split(' ');
        (
            words.next().unwrap_or_default(),
            words.next().unwrap_or_default(),
        )
    }
}

/// What follows the headers.
pub struct Body<'a, S> {
    pub stream: &'a mut BufReader<S>,
    is_chunked: bool,
    /// Of all of it, or of this chunk. None goes on until the connection ends.
    left: Option<u64>,
}

impl<'a, S: AsyncRead + Unpin> Body<'a, S> {
    pub fn new(head: &Head, stream: &'a mut BufReader<S>) -> io::Result<Self> {
        let is_chunked = head
            .get("transfer-encoding")
            .is_some_and(|how| how.eq_ignore_ascii_case("chunked"));
        let length = head.get("content-length").map(str::parse);
        let length = length.transpose().map_err(io::Error::other)?;
        // Only an answer can go on until the end.
        let is_answer = head.first.starts_with("HTTP/");
        Ok(Self {
            stream,
            is_chunked,
            left: if is_chunked || !is_answer {
                Some(length.filter(|_| !is_chunked).unwrap_or(0))
            } else {
                length
            },
        })
    }

    /// The next piece. None at the end.
    pub async fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        if self.is_chunked && self.left == Some(0) {
            let mut line = String::new();
            (&mut *self.stream)
                .take(LONGEST)
                .read_line(&mut line)
                .await?;
            let size = line.split(';').next().unwrap_or_default().trim();
            let size = u64::from_str_radix(size, 16).map_err(io::Error::other)?;
            self.left = Some(size);
            if size == 0 {
                self.is_chunked = false;
                // There can be more headers, which nobody needs.
                while !line.trim().is_empty() || line.is_empty() {
                    line.clear();
                    if (&mut *self.stream)
                        .take(LONGEST)
                        .read_line(&mut line)
                        .await?
                        == 0
                    {
                        break;
                    }
                }
            }
        }
        let most = self
            .left
            .map_or(PIECE, |left| left.min(PIECE as u64) as usize);
        if most == 0 {
            return Ok(None);
        }
        let mut piece = vec![0; most];
        let count = self.stream.read(&mut piece).await?;
        piece.truncate(count);
        if let Some(left) = &mut self.left {
            if count == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            *left -= count as u64;
            if self.is_chunked && *left == 0 {
                // The line's end after each chunk.
                self.stream.read_exact(&mut [0; 2]).await?;
            }
        }
        Ok((count > 0).then_some(piece))
    }

    /// All that is left, up to so many bytes.
    pub async fn rest(&mut self, most: usize) -> io::Result<Vec<u8>> {
        let mut all = Vec::new();
        while let Some(piece) = self.next().await? {
            all.extend(piece);
            if all.len() > most {
                return Err(io::Error::other("this is too much"));
            }
        }
        Ok(all)
    }
}

pub async fn answer(
    to: &mut (impl AsyncWrite + Unpin),
    status: &str,
    kind: &str,
    body: &[u8],
) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    to.write_all(&[head.as_bytes(), body].concat()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn requests_follow_each_other() {
        let text = b"POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nhello\
            POST /a HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x\r\nde\r\n0\r\n\r\n\
            GET /b HTTP/1.1\r\n\r\n";
        let mut stream = BufReader::new(&text[..]);
        for (path, body) in [("/", "hello"), ("/a", "abcde"), ("/b", "")] {
            let head = Head::read(&mut stream).await.unwrap().unwrap();
            assert_eq!(head.words().1, path);
            let mut read = Body::new(&head, &mut stream).unwrap();
            assert_eq!(read.rest(10).await.unwrap(), body.as_bytes());
        }
        assert!(Head::read(&mut stream).await.unwrap().is_none());
        let mut half = BufReader::new(&b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhe"[..]);
        let head = Head::read(&mut half).await.unwrap().unwrap();
        let mut read = Body::new(&head, &mut half).unwrap();
        assert!(read.rest(10).await.is_err());
    }
}
