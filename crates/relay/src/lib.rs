//! The relay between floons and their devices: both connect out to it,
//! from anywhere, and it passes on what they say to each other, encrypted
//! end to end, between the keys a floon linked. It sees who talks to whom,
//! never what is said.
//!
//! [`wire`] is what travels through it, shared with floon's side and
//! written down for the app's; [`client`] connects to it; [`serve`] runs
//! it. It sends floons' push notifications to their devices too, sealed
//! by floon: [`Fcm`].

pub mod client;
mod fcm;
mod peers;
mod server;
pub mod wire;

pub use fcm::Fcm;
pub use peers::{INVITE_FOR, MAX_INVITES, MAX_LINKS};
pub use server::{Config, serve};
