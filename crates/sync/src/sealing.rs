//! What the host can read of a sync: how objects are named, and sealed.
//!
//! A private sync is sealed with the sync key:
//!
//! - **Names** are keyed hashes of the content (BLAKE2b): equal content,
//!   equal name, but the host can't tell whether a file it knows is in
//!   the session.
//! - **Pieces and images** are encrypted with XChaCha20-Poly1305, with a
//!   key and nonce derived from the sync key and their name: equal
//!   content, equal object, so it is stored once. Each is bound to its
//!   kind and name, so the host can't pass one off as another.
//! - **Documents** (the manifest, the version) change with every sync:
//!   encrypted with a random nonce and bound to where they belong, their
//!   ref and version, so the host can't move them elsewhere.

use blake2::{
    Blake2bMac512,
    digest::{KeyInit, Mac},
};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroize;

use crate::{Error, SyncKey};

/// What an object or document is; part of what it is bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A piece of a file.
    Piece,
    /// An image taken out of a file.
    Image,
    /// The list of a sync's files.
    Manifest,
    /// What a version is: whose, from where, how far.
    Version,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Piece => "piece",
            Self::Image => "image",
            Self::Manifest => "manifest",
            Self::Version => "version",
        }
    }
}

/// How a sync is sealed.
#[derive(Clone)]
pub struct Sealing {
    keys: Keys,
}

impl std::fmt::Debug for Sealing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealing::Private")
    }
}

/// The keys of a private sync, derived from the sync key.
#[derive(Clone)]
struct Keys {
    names: [u8; 32],
    seal: [u8; 32],
}

impl Drop for Keys {
    fn drop(&mut self) {
        self.names.zeroize();
        self.seal.zeroize();
    }
}

/// The first byte of every sealed object: how it is sealed.
const SEALED: u8 = 1;
/// The length of a nonce.
const NONCE: usize = 24;

impl Sealing {
    /// A private sync, sealed with `key`.
    #[must_use]
    pub fn private(key: &SyncKey) -> Self {
        let hkdf = Hkdf::<Sha256>::new(None, key.as_bytes());
        let mut keys = Keys { names: [0; 32], seal: [0; 32] };
        hkdf.expand(b"floon sync names", &mut keys.names).expect("32 bytes is a valid length");
        hkdf.expand(b"floon sync seal", &mut keys.seal).expect("32 bytes is a valid length");
        Self { keys }
    }

    /// The name of `content` of `kind`: 64 hex digits.
    pub(crate) fn name(&self, kind: Kind, content: &[u8]) -> String {
        let mut mac = mac(&self.keys.names);
        mac.update(kind.label().as_bytes());
        mac.update(&[0]);
        mac.update(content);
        hex(&mac.finalize().into_bytes()[..32])
    }

    /// The object of `content` of `kind`, named `name`.
    pub(crate) fn seal(&self, kind: Kind, name: &str, content: &[u8]) -> Vec<u8> {
        let (cipher, nonce) = self.object_cipher(name);
        let aad = object_aad(kind, name);
        let sealed = cipher
            .encrypt(&nonce, Payload { msg: content, aad: aad.as_bytes() })
            .expect("encrypting fits in memory");
        [&[SEALED][..], &sealed].concat()
    }

    /// The content of the object `sealed` of `kind`, named `name`.
    pub(crate) fn open(&self, kind: Kind, name: &str, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        let what = || format!("{} {name}", kind.label());
        let sealed = sealed.strip_prefix(&[SEALED]).ok_or_else(|| Error::Sealed(what()))?;
        let (cipher, nonce) = self.object_cipher(name);
        let aad = object_aad(kind, name);
        cipher
            .decrypt(&nonce, Payload { msg: sealed, aad: aad.as_bytes() })
            .map_err(|_| Error::Sealed(what()))
    }

    /// The document `content` of `kind`, to be kept at `place`, e.g. its
    /// ref and version.
    #[must_use]
    pub fn seal_document(&self, kind: Kind, place: &str, content: &[u8]) -> Vec<u8> {
        let mut nonce = [0; NONCE];
        getrandom::fill(&mut nonce).expect("the system's randomness");
        let aad = document_aad(kind, place);
        let cipher = XChaCha20Poly1305::new(&self.keys.seal.into());
        let sealed = cipher
            .encrypt(&XNonce::from(nonce), Payload { msg: content, aad: aad.as_bytes() })
            .expect("encrypting fits in memory");
        [&[SEALED][..], &nonce, &sealed].concat()
    }

    /// The content of the document `sealed` of `kind`, kept at `place`.
    pub fn open_document(&self, kind: Kind, place: &str, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        let what = || kind.label().to_owned();
        let sealed = sealed.strip_prefix(&[SEALED]).ok_or_else(|| Error::Sealed(what()))?;
        if sealed.len() < NONCE {
            return Err(Error::Sealed(what()));
        }
        let (nonce, sealed) = sealed.split_at(NONCE);
        let nonce: [u8; NONCE] = nonce.try_into().expect("split at its length");
        let aad = document_aad(kind, place);
        XChaCha20Poly1305::new(&self.keys.seal.into())
            .decrypt(&XNonce::from(nonce), Payload { msg: sealed, aad: aad.as_bytes() })
            .map_err(|_| Error::Sealed(what()))
    }

    /// The cipher and nonce of the object named `name`.
    fn object_cipher(&self, name: &str) -> (XChaCha20Poly1305, XNonce) {
        let mut mac = mac(&self.keys.seal);
        mac.update(b"object\0");
        mac.update(name.as_bytes());
        let derived = mac.finalize().into_bytes();
        let key: [u8; 32] = derived[..32].try_into().expect("64 bytes");
        let nonce: [u8; NONCE] = derived[32..32 + NONCE].try_into().expect("64 bytes");
        (XChaCha20Poly1305::new(&key.into()), XNonce::from(nonce))
    }
}

fn mac(key: &[u8; 32]) -> Blake2bMac512 {
    Blake2bMac512::new_from_slice(key).expect("32 bytes is a valid key")
}

fn object_aad(kind: Kind, name: &str) -> String {
    format!("floon sync {} {}/{name}", crate::FORMAT, kind.label())
}

fn document_aad(kind: Kind, place: &str) -> String {
    format!("floon sync {} {} at {place}", crate::FORMAT, kind.label())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sealing() -> Sealing {
        Sealing::private(&SyncKey::from_bytes([1; 32]))
    }

    #[test]
    fn equal_content_is_one_object() {
        let sealing = sealing();
        let name = sealing.name(Kind::Piece, b"hello");
        assert_eq!(name.len(), 64);
        assert_eq!(name, sealing.name(Kind::Piece, b"hello"));
        assert_ne!(name, sealing.name(Kind::Image, b"hello"));
        assert_eq!(
            sealing.seal(Kind::Piece, &name, b"hello"),
            sealing.seal(Kind::Piece, &name, b"hello")
        );
    }

    #[test]
    fn names_depend_on_the_key() {
        let other = Sealing::private(&SyncKey::from_bytes([2; 32]));
        assert_ne!(sealing().name(Kind::Piece, b"hello"), other.name(Kind::Piece, b"hello"));
    }

    #[test]
    fn an_object_opens_only_as_itself() {
        let sealing = sealing();
        let name = sealing.name(Kind::Piece, b"hello");
        let sealed = sealing.seal(Kind::Piece, &name, b"hello");
        assert!(!sealed.windows(5).any(|window| window == b"hello"));
        assert_eq!(sealing.open(Kind::Piece, &name, &sealed).unwrap(), b"hello");

        let other = sealing.name(Kind::Piece, b"world");
        assert!(sealing.open(Kind::Piece, &other, &sealed).is_err(), "under another name");
        assert!(sealing.open(Kind::Image, &name, &sealed).is_err(), "as another kind");
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(sealing.open(Kind::Piece, &name, &changed).is_err(), "changed");
        let stranger = Sealing::private(&SyncKey::from_bytes([2; 32]));
        assert!(stranger.open(Kind::Piece, &name, &sealed).is_err(), "another key");
    }

    #[test]
    fn a_document_opens_only_where_it_belongs() {
        let sealing = sealing();
        let sealed = sealing.seal_document(Kind::Manifest, "refs/a v1", b"files");
        assert_ne!(sealed, sealing.seal_document(Kind::Manifest, "refs/a v1", b"files"));
        assert_eq!(sealing.open_document(Kind::Manifest, "refs/a v1", &sealed).unwrap(), b"files");
        assert!(sealing.open_document(Kind::Manifest, "refs/b v1", &sealed).is_err());
        assert!(sealing.open_document(Kind::Version, "refs/a v1", &sealed).is_err());
        assert!(sealing.open_document(Kind::Manifest, "refs/a v1", &sealed[..10]).is_err());
    }
}
