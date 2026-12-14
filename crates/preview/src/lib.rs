//! A project's web app, opened on a device: the user works on it with an
//! agent and sees it on the phone as on the computer, at the same address.
//!
//! The device's browser uses floon as its proxy for the project's hosts,
//! through the device's encrypted session. floon reaches only what the
//! project allows ([`model::Preview`]), only on this computer, and only
//! for a person who may open it ([`Access`]), and only for the browser of
//! the device's app ([`Key`]). Turning a web app off ends its connections
//! at once.

mod access;
mod headers;
mod key;
mod pages;
mod proxy;
mod sni;
mod target;
pub mod wire;

pub use access::{Access, Closed, Gate, Refusal, opens_web_app};
pub use key::Key;
pub use proxy::serve;
