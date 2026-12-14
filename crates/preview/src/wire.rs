//! How a device's browser connections travel in its session, next to the
//! protocol's messages: the tunnel's messages, which floon's side
//! (`remote`) and a guest's floon (`guest`) both speak.
//!
//! A message of the tunnel starts with a zero byte, which no JSON message
//! does, then what it does, the stream's number (4 bytes, big-endian), and
//! what it carries:
//!
//! | Op | From | Carries |
//! |---|---|---|
//! | 1 open | device | the project's id, a space, and the browser's key ([`crate::Key`]): a connection of the browser showing its web app |
//! | 2 data | both | bytes of the stream, at most [`MAX_DATA`] |
//! | 3 credit | both | how many more bytes (4 bytes, big-endian) the sender takes |
//! | 4 end | both | the sender sends no more |
//! | 5 reset | both | the stream ends at once, both ways |
//!
//! Each side may send [`WINDOW`] bytes of a stream at first, and as much
//! more as the other grants with credit, once it handed on what it got.

/// The first byte of a tunnel's message.
pub const MARK: u8 = 0;

/// The most bytes one data message carries: one Noise message holds it.
pub const MAX_DATA: usize = 32 * 1024;

// With its 6 bytes before, a byte that says whether more parts follow, and
// the tag of 16, a data message fits one Noise message.
const _: () = assert!(6 + MAX_DATA + 1 + 16 <= 65_535);

/// What each side may send of a stream before it is granted more.
pub const WINDOW: usize = 256 * 1024;

/// What a tunnel's message does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    Open = 1,
    Data = 2,
    Credit = 3,
    End = 4,
    Reset = 5,
}

impl Op {
    #[must_use]
    pub fn of(byte: u8) -> Option<Self> {
        Some(match byte {
            1 => Self::Open,
            2 => Self::Data,
            3 => Self::Credit,
            4 => Self::End,
            5 => Self::Reset,
            _ => return None,
        })
    }
}

/// A tunnel's message, its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message<'a> {
    pub op: Op,
    pub stream: u32,
    pub payload: &'a [u8],
}

impl<'a> Message<'a> {
    /// Reads a message that starts with [`MARK`].
    #[must_use]
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let [MARK, op, a, b, c, d, payload @ ..] = bytes else { return None };
        Some(Self { op: Op::of(*op)?, stream: u32::from_be_bytes([*a, *b, *c, *d]), payload })
    }

    /// A message, its bytes.
    #[must_use]
    pub fn write(op: Op, stream: u32, payload: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(6 + payload.len());
        bytes.extend_from_slice(&[MARK, op as u8]);
        bytes.extend_from_slice(&stream.to_be_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }
}
