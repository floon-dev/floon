//! floon's side of working from other devices, such as the mobile app:
//! floon's key, pairing with a QR code, the paired devices, and a session
//! for each connected device, encrypted end to end through the relay. In
//! each session the device speaks the protocol of [`protocol::wire`], as a
//! client of the engine with the grant of the device's person (the owner,
//! or a guest of shared sessions), and its browser reaches the projects'
//! web apps through it ([`preview`]).
//!
//! See `docs/remote.md` for the whole design.

mod devices;
mod identity;
mod invite;
mod push;
mod relay_link;
mod service;
mod session;
mod sharing;
mod tunnel;
mod web_apps;

pub use protocol::INVITE_FOR;
pub use relay::wire::Key;
pub use service::{
    Asking, DeviceState, Options, RelayState, RemoteHandle, RemoteState, Shown, start,
};

// The relay keeps the invites floon opens: as long as floon keeps one
// open, and those to join sessions with one to pair a device.
const _: () = assert!(relay::INVITE_FOR.as_secs() >= protocol::INVITE_FOR.as_secs());
const _: () = assert!(protocol::MOST_INVITES < relay::MAX_INVITES);

/// What devices call this computer: its host name.
#[must_use]
pub fn host_name() -> String {
    let uname = rustix::system::uname();
    let name = uname.nodename().to_string_lossy();
    // Without the domain: "laptop", not "laptop.local".
    name.split('.').next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_prompts_files_fit_in_one_message() {
        let total = engine::ATTACHMENT_LIMITS.total.expect("a total") as usize;
        // In Base64 a third more, with a megabyte for the prompt and JSON.
        assert!(total.div_ceil(3) * 4 + 1024 * 1024 <= e2e::MAX_PLAIN);
    }
}
