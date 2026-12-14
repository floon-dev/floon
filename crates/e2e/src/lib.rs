//! What floon and its devices, or its guests' devices and floons, agree
//! on, end to end through the relay: the links of invites, the Noise
//! handshake and its hellos, and the messages in frames.

pub mod hello;
pub mod link;
mod noise;

pub use noise::{Channel, Error, Handshake, Initiator, Kind, MAX_PLAIN};
