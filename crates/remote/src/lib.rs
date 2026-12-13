//! floon's side of working from other devices, such as the mobile app:
//! floon's key, pairing with a QR code, the paired devices, and a session
//! for each connected device, encrypted end to end through the relay. In
//! each session the device speaks the protocol of [`protocol::wire`], as a
//! client of the engine with the role of the device's person, and its
//! browser reaches the projects' web apps through it ([`preview`]).
//!
//! See `docs/remote.md` for the whole design.

mod devices;
mod hello;
mod identity;
mod invite;
mod noise;
mod push;
mod relay_link;
mod service;
mod session;
mod tunnel;
mod web_apps;

pub use relay::{INVITE_FOR, wire::Key};
pub use service::{
    Asking, DeviceState, Options, RelayState, RemoteHandle, RemoteState, Shown, start,
};

/// What devices call this computer: its host name.
#[must_use]
pub fn host_name() -> String {
    let uname = rustix::system::uname();
    let name = uname.nodename().to_string_lossy();
    // Without the domain: "laptop", not "laptop.local".
    name.split('.').next().unwrap_or_default().to_owned()
}
