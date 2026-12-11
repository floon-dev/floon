//! The name a TLS client asks a server for (SNI), read from its first
//! message, the `ClientHello`, before floon passes the connection on: so that
//! a connection to an allowed origin cannot reach another site of the same
//! server.

use tokio::io::{AsyncRead, AsyncReadExt};

/// The most a `ClientHello` takes, with post-quantum key shares and more.
const MOST: usize = 64 * 1024;

/// What the client said first: the bytes read, to pass on, and the name it
/// asks for, if it is a `ClientHello` that names one.
pub(crate) struct Hello {
    pub(crate) read: Vec<u8>,
    pub(crate) name: Option<String>,
}

/// Reads the client's `ClientHello` from `io`; `None` if it sent something
/// else, or broke off.
pub(crate) async fn read<IO: AsyncRead + Unpin>(io: &mut IO) -> Option<Hello> {
    let mut read = Vec::new();
    // The handshake's bytes, gathered from its records.
    let mut handshake = Vec::new();
    loop {
        let record = read_exactly(io, &mut read, 5).await?;
        // A handshake record, of TLS 1.0 to 1.3 as a `ClientHello` says.
        let [22, 3, _, high, low] = record[..] else { return None };
        let length = usize::from(u16::from_be_bytes([high, low]));
        handshake.extend_from_slice(&read_exactly(io, &mut read, length).await?);
        if let [1, a, b, c, ..] = handshake[..] {
            let length = usize::from_be_bytes([0, 0, 0, 0, 0, a, b, c]);
            if handshake.len() >= 4 + length {
                let name = name_in(&handshake[4..4 + length]);
                return Some(Hello { read, name });
            }
        } else if !handshake.is_empty() {
            return None;
        }
        if read.len() > MOST {
            return None;
        }
    }
}

/// Reads `count` more bytes, keeping them in `read`.
async fn read_exactly<IO: AsyncRead + Unpin>(
    io: &mut IO,
    read: &mut Vec<u8>,
    count: usize,
) -> Option<Vec<u8>> {
    let mut bytes = vec![0; count];
    io.read_exact(&mut bytes).await.ok()?;
    read.extend_from_slice(&bytes);
    Some(bytes)
}

/// The host name a `ClientHello`'s body names (RFC 6066, section 3).
fn name_in(hello: &[u8]) -> Option<String> {
    let mut at = Reader(hello);
    at.skip(2 + 32)?; // version, random
    let session = at.u8()?;
    at.skip(usize::from(session))?;
    let suites = at.u16()?;
    at.skip(usize::from(suites))?;
    let compressions = at.u8()?;
    at.skip(usize::from(compressions))?;
    let mut extensions = Reader(at.prefixed()?);
    while !extensions.0.is_empty() {
        let kind = extensions.u16()?;
        let mut data = Reader(extensions.prefixed()?);
        if kind != 0 {
            continue;
        }
        let mut names = Reader(data.prefixed()?);
        while !names.0.is_empty() {
            let kind = names.u8()?;
            let name = names.prefixed()?;
            if kind == 0 {
                let name = std::str::from_utf8(name).ok()?;
                return Some(name.trim_end_matches('.').to_ascii_lowercase());
            }
        }
    }
    None
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn skip(&mut self, count: usize) -> Option<()> {
        self.take(count).map(|_| ())
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    /// Bytes after their length, in two bytes.
    fn prefixed(&mut self) -> Option<&'a [u8]> {
        let length = self.u16()?;
        self.take(usize::from(length))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A `ClientHello`'s record that names `name`, if any, split into records
    /// of at most `split` bytes.
    pub(crate) fn client_hello(name: Option<&str>, split: usize) -> Vec<u8> {
        let mut extensions = Vec::new();
        // Another extension first: supported groups.
        extensions.extend_from_slice(&[0, 10, 0, 4, 0, 2, 0, 29]);
        if let Some(name) = name {
            let name = name.as_bytes();
            let list = 1 + 2 + name.len();
            extensions.extend_from_slice(&[0, 0]);
            extensions.extend_from_slice(&u16::try_from(2 + list).unwrap().to_be_bytes());
            extensions.extend_from_slice(&u16::try_from(list).unwrap().to_be_bytes());
            extensions.push(0);
            extensions.extend_from_slice(&u16::try_from(name.len()).unwrap().to_be_bytes());
            extensions.extend_from_slice(name);
        }
        let mut body = vec![3, 3];
        body.extend_from_slice(&[7; 32]);
        body.extend_from_slice(&[0, 0, 2, 0x13, 0x01, 1, 0]);
        body.extend_from_slice(&u16::try_from(extensions.len()).unwrap().to_be_bytes());
        body.extend_from_slice(&extensions);
        let mut handshake = vec![1, 0];
        handshake.extend_from_slice(&u16::try_from(body.len()).unwrap().to_be_bytes());
        handshake.extend_from_slice(&body);
        let mut records = Vec::new();
        for part in handshake.chunks(split) {
            records.extend_from_slice(&[22, 3, 1]);
            records.extend_from_slice(&u16::try_from(part.len()).unwrap().to_be_bytes());
            records.extend_from_slice(part);
        }
        records
    }

    async fn name_of(bytes: Vec<u8>) -> Option<Option<String>> {
        let mut io = &bytes[..];
        let hello = read(&mut io).await?;
        assert_eq!(hello.read, bytes);
        Some(hello.name)
    }

    #[tokio::test]
    async fn the_name_asked_for_is_read() {
        let named = name_of(client_hello(Some("Shop.Test."), 4096)).await;
        assert_eq!(named, Some(Some("shop.test".into())));
        assert_eq!(name_of(client_hello(None, 4096)).await, Some(None));
        // A `ClientHello` in several records.
        let split = name_of(client_hello(Some("shop.test"), 20)).await;
        assert_eq!(split, Some(Some("shop.test".into())));
        assert_eq!(name_of(b"GET / HTTP/1.1\r\n\r\n".to_vec()).await, None);
        let mut cut = client_hello(Some("shop.test"), 4096);
        cut.truncate(30);
        assert_eq!(name_of(cut).await, None);
    }
}
