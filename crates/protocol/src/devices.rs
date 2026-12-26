//! The user's own devices: the phones and computers paired with floon,
//! and pairing another. What an interface asks, and all it shows of them.

use serde::{Deserialize, Serialize};

/// Names a paired device: its public key, as text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(transparent)]
pub struct DeviceId(pub String);

/// What the user does about their devices. What came of it shows in
/// [`Devices`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum DeviceRequest {
    /// Opens an invite to pair a device, in place of an earlier one.
    #[serde(rename = "device.pair")]
    Pair,
    /// Closes the invite, and denies a device that waits.
    #[serde(rename = "device.stop_pairing")]
    StopPairing,
    /// Allows the device that asks, or not.
    #[serde(rename = "device.answer")]
    Answer { allow: bool },
    /// Removes a paired device: it can no longer reach floon.
    #[serde(rename = "device.remove")]
    Remove { device: DeviceId },
    /// Disconnects a paired device and keeps it out, or lets it in again;
    /// either way it stays paired.
    #[serde(rename = "device.pause")]
    Pause { device: DeviceId, paused: bool },
}

/// The user's devices, and how floon reaches them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Devices {
    /// Whether this floon serves devices: of several windows on a
    /// computer, only the first does. Without, the rest is empty.
    pub served: bool,
    /// The relay's address, e.g. `wss://relay.floon.dev`.
    pub address: String,
    pub relay: RelayState,
    /// The open invite to pair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite: Option<PairingInvite>,
    /// A device that paired and waits for the user's decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<PairingAsk>,
    pub devices: Vec<PairedDevice>,
    /// What went wrong, for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// The connection to the relay.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum RelayState {
    /// Not needed: nothing paired, nothing to pair.
    #[default]
    Off,
    Connecting,
    Connected,
}

/// An invite to pair a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PairingInvite {
    /// What the phone scans as a QR code, or the other computer is given.
    pub link: String,
    /// When it expires, in seconds since 1970.
    pub until: u64,
}

/// A device that asks to work with floon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PairingAsk {
    pub name: String,
    pub platform: String,
    /// Shown on both screens: allow only if they match.
    pub code: String,
    /// A floon on another computer, which is given the sync key too.
    pub syncs: bool,
}

/// A paired device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PairedDevice {
    pub id: DeviceId,
    pub name: String,
    pub platform: String,
    pub connected: bool,
    /// When it was last connected, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<u64>,
    /// Disconnected by the user, until let in again.
    pub paused: bool,
}

impl PairedDevice {
    /// Whether it is a computer, a floon: else a phone with the app.
    #[must_use]
    pub fn is_computer(&self) -> bool {
        self.platform == "floon"
    }
}

/// How the user is at an interface's window. While they use one that has
/// the focus, they see there what agents ask, and no phone is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WindowUse {
    /// They used it just now: said once a second at most.
    Used,
    /// It got the focus.
    Focused,
    /// It lost the focus.
    Left,
}

#[test]
fn requests_travel_as_json_inside_a_command() {
    let device = DeviceId("a-key".into());
    for request in [
        DeviceRequest::Pair,
        DeviceRequest::StopPairing,
        DeviceRequest::Answer { allow: true },
        DeviceRequest::Remove { device: device.clone() },
        DeviceRequest::Pause { device, paused: true },
    ] {
        let command = crate::Command::Device(request);
        let json = serde_json::to_string(&command).unwrap();
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), command, "{json}");
    }
}
