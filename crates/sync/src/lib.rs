//! Session sync's format: how a session's files are kept in a sync
//! commit, and put together again (see `docs/design/sync.md`, *The format*).
//!
//! [`pack`] turns a session's files into a tree of objects:
//!
//! ```text
//! manifest    the files, each as its pieces and the images taken out of it
//! p/<name>    a piece of a file, about 1 MB, cut at a line end, compressed
//! i/<name>    an image found in the files as base64, as its bytes
//! ```
//!
//! [`unpack`] restores the files from them, byte for byte. Objects are
//! named by their content, so an unchanged piece or image is the same
//! object in every sync and every version, and is stored once.
//!
//! [`Sealing`] decides what the host can read. *Private* versions are
//! sealed with the sync key: names are keyed hashes, objects are
//! encrypted. Team versions will add a sealing of their own.
//!
//! The crate does no IO: the caller stores and loads objects. It knows
//! nothing of git or of agents.

mod chunk;
mod error;
mod identity;
mod images;
mod key;
mod manifest;
mod pack;
mod sealing;
mod version;

pub use self::{
    error::Error,
    identity::{Identity, is_id, new_id},
    key::SyncKey,
    pack::{File, Object, Packed, pack, unpack},
    sealing::{Kind, Sealing},
    version::{Point, Version},
};

/// The format this crate writes, and the newest it reads.
pub const FORMAT: u32 = 1;
