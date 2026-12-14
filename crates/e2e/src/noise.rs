//! The encryption between floon and a device, end to end through the
//! relay: [Noise](https://noiseprotocol.org), with the keys both already
//! know. The device starts, as it knows floon's key from the pairing code:
//!
//! - to pair, `Noise_IKpsk1_25519_ChaChaPoly_BLAKE2s`, with the code's
//!   secret as the pre-shared key in the device's first message: floon
//!   reads it only from a device that saw the code, before it asks the
//!   user anything, and the relay cannot sit in between;
//! - afterwards, `Noise_IK_25519_ChaChaPoly_BLAKE2s`, which floon accepts
//!   from its paired devices only.
//!
//! Each side makes new keys for every session, so that a key stolen later
//! opens no session of before. Every frame's body starts with a byte that
//! says what it is ([`Kind`]); messages longer than one Noise message
//! travel in parts.

use relay::wire::Key;
use snow::{HandshakeState, TransportState};
use zeroize::Zeroizing;

/// Binds both sides' handshakes to this protocol.
const PROLOGUE: &[u8] = b"floon remote v1";

const CONNECT: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
const PAIR: &str = "Noise_IKpsk1_25519_ChaChaPoly_BLAKE2s";

/// The longest Noise message.
const MAX_MESSAGE: usize = 65_535;

/// Of a Noise message: the authentication tag.
const TAG: usize = 16;

/// Of a part: what follows the byte that says whether more parts follow.
const PART: usize = MAX_MESSAGE - TAG - 1;

/// The longest message, in all its parts, so that a device cannot make
/// floon hold more.
pub const MAX_PLAIN: usize = 16 * 1024 * 1024;

/// What a frame's body is, its first byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// A paired device's first handshake message.
    Connect = 1,
    /// The first handshake message of a device that pairs.
    Pair = 2,
    /// floon's answer to either, which ends the handshake.
    Accept = 3,
    /// An encrypted part of a message.
    Data = 4,
}

impl Kind {
    /// The kind of a frame's body, and the rest of it.
    #[must_use]
    pub fn split(body: &[u8]) -> Option<(Self, &[u8])> {
        let (&kind, rest) = body.split_first()?;
        let kind = match kind {
            1 => Self::Connect,
            2 => Self::Pair,
            3 => Self::Accept,
            4 => Self::Data,
            _ => return None,
        };
        Some((kind, rest))
    }
}

/// Why a handshake or a message failed.
#[derive(Debug)]
pub struct Error(String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<snow::Error> for Error {
    fn from(err: snow::Error) -> Self {
        Self(err.to_string())
    }
}

/// A handshake floon answers, its first message read.
pub struct Handshake {
    state: HandshakeState,
    device: Key,
    payload: Vec<u8>,
}

impl std::fmt::Debug for Handshake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handshake").field("device", &self.device).finish_non_exhaustive()
    }
}

impl Handshake {
    /// Reads a device's first message, with floon's secret key; `psk` is
    /// the pairing's secret, to pair.
    pub fn read(secret: &[u8; 32], psk: Option<&[u8; 32]>, message: &[u8]) -> Result<Self, Error> {
        let builder = snow::Builder::new(if psk.is_some() { PAIR } else { CONNECT }.parse()?)
            .local_private_key(secret)?
            .prologue(PROLOGUE)?;
        let builder = match psk {
            Some(psk) => builder.psk(1, psk)?,
            None => builder,
        };
        let mut state = builder.build_responder()?;
        let mut payload = vec![0; MAX_MESSAGE];
        let len = state.read_message(message, &mut payload)?;
        payload.truncate(len);
        let device = state
            .get_remote_static()
            .and_then(|key| key.try_into().ok())
            .map(Key)
            .ok_or_else(|| Error("no device key".into()))?;
        Ok(Self { state, device, payload })
    }

    /// The device's key, which the handshake proves.
    #[must_use]
    pub fn device(&self) -> Key {
        self.device
    }

    /// What the device said in its first message.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Answers with `payload`, which ends the handshake: the answer to send
    /// (a frame's body, its kind included), the channel, and the code both
    /// sides show to compare.
    pub fn answer(mut self, payload: &[u8]) -> Result<(Vec<u8>, Channel, String), Error> {
        let mut message = vec![0; MAX_MESSAGE + 1];
        message[0] = Kind::Accept as u8;
        let len = self.state.write_message(payload, &mut message[1..])?;
        message.truncate(len + 1);
        let code = code(self.state.get_handshake_hash());
        let channel = Channel { transport: self.state.into_transport_mode()?, parts: Vec::new() };
        Ok((message, channel, code))
    }
}

/// A handshake a device starts, with floon's key it knows.
pub struct Initiator {
    state: HandshakeState,
}

impl std::fmt::Debug for Initiator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Initiator").finish_non_exhaustive()
    }
}

impl Initiator {
    /// Starts it with the device's secret key, saying `payload`; `psk` is
    /// an invite's secret, to pair or join. Returns the first message, a
    /// frame's body, its kind included.
    pub fn start(
        secret: &[u8; 32],
        floon: &Key,
        psk: Option<&[u8; 32]>,
        payload: &[u8],
    ) -> Result<(Self, Vec<u8>), Error> {
        let builder = snow::Builder::new(if psk.is_some() { PAIR } else { CONNECT }.parse()?)
            .local_private_key(secret)?
            .remote_public_key(&floon.0)?
            .prologue(PROLOGUE)?;
        let builder = match psk {
            Some(psk) => builder.psk(1, psk)?,
            None => builder,
        };
        let mut state = builder.build_initiator()?;
        let mut message = vec![0; MAX_MESSAGE + 1];
        message[0] = if psk.is_some() { Kind::Pair } else { Kind::Connect } as u8;
        let len = state.write_message(payload, &mut message[1..])?;
        message.truncate(len + 1);
        Ok((Self { state }, message))
    }

    /// Reads floon's answer (a frame's body after its kind), which ends
    /// the handshake: what floon said, the channel, and the code both
    /// sides show to compare.
    pub fn finish(mut self, answer: &[u8]) -> Result<(Vec<u8>, Channel, String), Error> {
        let mut payload = vec![0; MAX_MESSAGE];
        let len = self.state.read_message(answer, &mut payload)?;
        payload.truncate(len);
        let code = code(self.state.get_handshake_hash());
        let channel = Channel { transport: self.state.into_transport_mode()?, parts: Vec::new() };
        Ok((payload, channel, code))
    }
}

/// Six digits both sides work out from the handshake, to compare: they
/// match only when both did the handshake with each other.
fn code(hash: &[u8]) -> String {
    let number = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]) % 1_000_000;
    format!("{:03} {:03}", number / 1000, number % 1000)
}

/// An open channel: seals messages into frames, opens frames into
/// messages.
pub struct Channel {
    transport: TransportState,
    /// The parts of a message read so far.
    parts: Vec<u8>,
}

impl std::fmt::Debug for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Channel").finish_non_exhaustive()
    }
}

impl Channel {
    /// The frames' bodies that carry `message`.
    pub fn seal(&mut self, message: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        // An empty message is one empty part.
        let parts: Vec<&[u8]> =
            if message.is_empty() { vec![&[]] } else { message.chunks(PART).collect() };
        let mut frames = Vec::with_capacity(parts.len());
        let mut plain = Zeroizing::new(Vec::with_capacity(PART + 1));
        for (index, part) in parts.iter().enumerate() {
            plain.clear();
            plain.push(u8::from(index + 1 < parts.len()));
            plain.extend_from_slice(part);
            let mut frame = vec![0; 1 + plain.len() + TAG];
            frame[0] = Kind::Data as u8;
            let len = self.transport.write_message(&plain, &mut frame[1..])?;
            frame.truncate(len + 1);
            frames.push(frame);
        }
        Ok(frames)
    }

    /// Opens the part a frame's body (after its kind) carries: the whole
    /// message once its last part came.
    pub fn open(&mut self, part: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        let mut plain = Zeroizing::new(vec![0; part.len()]);
        let len = self.transport.read_message(part, &mut plain)?;
        let (&more, data) = plain[..len].split_first().ok_or_else(|| Error("empty part".into()))?;
        if self.parts.len() + data.len() > MAX_PLAIN {
            return Err(Error("message too long".into()));
        }
        self.parts.extend_from_slice(data);
        Ok((more == 0).then(|| std::mem::take(&mut self.parts)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret() -> [u8; 32] {
        relay::wire::random()
    }

    fn key(secret: &[u8; 32]) -> Key {
        Key::of(&x25519_dalek::StaticSecret::from(*secret))
    }

    #[test]
    fn a_paired_device_connects_and_both_talk() {
        let (floon, phone) = (secret(), secret());
        let (device, first) = Initiator::start(&phone, &key(&floon), None, b"hello").unwrap();
        assert_eq!(Kind::split(&first).unwrap().0, Kind::Connect);
        let handshake = Handshake::read(&floon, None, &first[1..]).unwrap();
        assert_eq!(handshake.device(), key(&phone));
        assert_eq!(handshake.payload(), b"hello");
        let (answer, mut floon_side, floon_code) = handshake.answer(b"welcome").unwrap();
        assert_eq!(Kind::split(&answer).unwrap().0, Kind::Accept);
        let (payload, mut phone_side, phone_code) = device.finish(&answer[1..]).unwrap();
        assert_eq!(payload, b"welcome");
        assert_eq!(floon_code, phone_code);
        assert_eq!(floon_code.len(), 7);

        // A long message travels in parts; an empty one in one.
        let long = vec![7u8; 200_000];
        let frames = floon_side.seal(&long).unwrap();
        assert_eq!(frames.len(), 4);
        let opened: Vec<_> =
            frames.iter().filter_map(|f| phone_side.open(&f[1..]).unwrap()).collect();
        assert_eq!(opened, [long]);
        let frames = phone_side.seal(b"").unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(floon_side.open(&frames[0][1..]).unwrap(), Some(Vec::new()));
    }

    #[test]
    fn pairing_needs_the_secret_and_the_right_floon() {
        let (floon, phone, psk) = (secret(), secret(), secret());
        let (_, first) = Initiator::start(&phone, &key(&floon), Some(&psk), b"").unwrap();
        let (kind, first) = Kind::split(&first).unwrap();
        assert_eq!(kind, Kind::Pair);
        assert!(Handshake::read(&floon, Some(&secret()), first).is_err());
        assert!(Handshake::read(&floon, None, first).is_err());
        assert!(Handshake::read(&secret(), Some(&psk), first).is_err());
        assert!(Handshake::read(&floon, Some(&psk), first).is_ok());
    }

    #[test]
    fn the_apps_first_message_is_read() {
        // Made by the app's handshake (src/link/noise.test.ts) with fixed
        // keys and randomness: its device key [7; 32], floon's [9; 32], the
        // pairing's secret [1; 32], its ephemeral key [4; 32].
        const FIRST: &str = "AqwBsiCehjVPuFMje13g9PqxPH_L9DOmHAGTaWF_7PELpujFZR10Ik241FhoZdRy19aacXW13LHI_c052SCHCJaRNOpBt5Edup0ucNAcaF5AXcFK5ZJ_DwIXgRSB0UFMApat";
        use base64::Engine as _;
        let first = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(FIRST).unwrap();
        let (kind, message) = Kind::split(&first).unwrap();
        assert_eq!(kind, Kind::Pair);
        let handshake = Handshake::read(&[9; 32], Some(&[1; 32]), message).unwrap();
        assert_eq!(handshake.device(), key(&[7; 32]));
        assert_eq!(handshake.payload(), b"hi");
    }

    #[test]
    fn tampered_frames_are_refused() {
        let (floon, phone) = (secret(), secret());
        let (device, first) = Initiator::start(&phone, &key(&floon), None, b"").unwrap();
        let (answer, mut floon_side, _) =
            Handshake::read(&floon, None, &first[1..]).unwrap().answer(b"").unwrap();
        let (_, mut phone_side, _) = device.finish(&answer[1..]).unwrap();
        let mut frame = floon_side.seal(b"hi").unwrap().remove(0);
        frame[3] ^= 1;
        assert!(phone_side.open(&frame[1..]).is_err());
    }
}
