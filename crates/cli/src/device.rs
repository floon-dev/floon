//! `floon device`: the phones and computers paired with the running floon.

use std::{
    io::Write,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use clap::Subcommand;
use miette::{IntoDiagnostic, miette};
use protocol::{Command, DeviceId, DeviceRequest, PairedDevice, PairingAsk, RelayState};

use crate::{
    running::{Running, the_one},
    ui, window,
};

/// How long the relay may take to answer.
const RELAY: Duration = Duration::from_secs(15);

#[derive(Debug, Subcommand)]
pub enum Action {
    /// Pair a phone or another computer: shows the code to scan.
    Add,
    /// List the paired devices.
    List {
        /// As JSON, for scripts.
        #[arg(long)]
        json: bool,
    },
    /// Disconnect a device and keep it out, until it is resumed.
    Pause {
        /// Its name or id.
        // Ids may start with a dash.
        #[arg(allow_hyphen_values = true)]
        device: String,
    },
    /// Let a paused device in again.
    Resume {
        /// Its name or id.
        // Ids may start with a dash.
        #[arg(allow_hyphen_values = true)]
        device: String,
    },
    /// Remove a device: it can no longer reach floon.
    Remove {
        /// Its name or id.
        // Ids may start with a dash.
        #[arg(allow_hyphen_values = true)]
        device: String,
    },
}

pub fn run(paths: &meta::Paths, action: Action) -> miette::Result<()> {
    window::runtime()?.block_on(async {
        let mut floon = Running::connect(paths).await?;
        if !floon.devices.served {
            return Err(miette!(
                "Devices cannot connect: see the log in {}",
                paths.log_dir().display()
            ));
        }
        match action {
            Action::Add => add(&mut floon).await,
            Action::List { json } => list(&floon, json),
            Action::Pause { device } => pause(&mut floon, &device, true).await,
            Action::Resume { device } => pause(&mut floon, &device, false).await,
            Action::Remove { device } => remove(&mut floon, &device).await,
        }
    })
}

/// Opens an invite, shows it, and asks about the device that takes it.
async fn add(floon: &mut Running) -> miette::Result<()> {
    let before: Vec<DeviceId> = floon.devices.devices.iter().map(|d| d.id.clone()).collect();
    floon.ask(Command::Device(DeviceRequest::Pair)).await?;
    let paired = tokio::select! {
        paired = pair(floon, &before) => paired,
        _ = tokio::signal::ctrl_c() => Ok(None),
    };
    if let Ok(Some(name)) = &paired {
        ui::step("Paired", name);
        println!();
        return Ok(());
    }
    // Nothing waits for an answer any more; floon has to hear it.
    floon.ask(Command::Device(DeviceRequest::StopPairing)).await?;
    paired?;
    ui::note("Not paired.");
    Ok(())
}

/// The name of the device paired; none if the user did not allow it.
async fn pair(floon: &mut Running, before: &[DeviceId]) -> miette::Result<Option<String>> {
    let ready = floon.until(|devices| {
        devices.problem.is_some()
            || (devices.invite.is_some() && devices.relay == RelayState::Connected)
    });
    let ready = tokio::time::timeout(RELAY, ready).await;
    if let Some(problem) = &floon.devices.problem {
        return Err(miette!("{problem}"));
    }
    ready.map_err(|_| miette!("{} does not answer", floon.devices.address))??;
    let Some(invite) = floon.devices.invite.clone() else { return Err(miette!("No code came")) };
    ui::title("device add");
    // Without colors, as in a log, a camera could not read it.
    if ui::styled() {
        for line in tui::qr_code(&invite.link).unwrap_or_default() {
            println!("  {line}");
        }
        println!();
    }
    println!("  Scan it with the {} app, or open this link there:", meta::APP_DISPLAY_NAME);
    println!("  {}", invite.link);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let minutes = invite.until.saturating_sub(now).div_ceil(60);
    println!();
    println!(
        "  {}It works once, for {minutes} minutes. Ctrl+C stops it.{}",
        ui::dim(),
        ui::reset()
    );
    println!();

    // Taken by a device, or run out.
    floon.until(|devices| devices.asking.is_some() || devices.invite.is_none()).await?;
    // The device asks a moment after it took the invite.
    let asks = floon.until(|devices| devices.asking.is_some());
    let _ = tokio::time::timeout(Duration::from_secs(5), asks).await;
    let Some(asking) = floon.devices.asking.clone() else {
        return Err(miette!(help = "Run it again for a new one.", "The code ran out"));
    };
    let allow = tokio::select! {
        allow = allowed(&asking) => allow?,
        // Answered in floon's window, or the device left.
        left = floon.until(|devices| devices.asking.is_none()) => {
            left?;
            println!();
            return Ok(new_device(floon, before));
        }
    };
    floon.ask(Command::Device(DeviceRequest::Answer { allow })).await?;
    if !allow {
        return Ok(None);
    }
    let paired = floon.until(|devices| devices.devices.iter().any(|d| !before.contains(&d.id)));
    tokio::time::timeout(RELAY, paired).await.map_err(|_| miette!("The device left"))??;
    Ok(new_device(floon, before))
}

fn new_device(floon: &Running, before: &[DeviceId]) -> Option<String> {
    let new = floon.devices.devices.iter().find(|device| !before.contains(&device.id));
    new.map(|device| device.name.clone())
}

/// Asks the user whether to let the device in.
async fn allowed(asking: &PairingAsk) -> miette::Result<bool> {
    println!("  {}{}{} wants to pair", ui::bold(), asking.name, ui::reset());
    println!("  Its code: {}{}{}", ui::bold(), asking.code, ui::reset());
    if asking.syncs {
        println!("  {}It will also get your sync key.{}", ui::dim(), ui::reset());
    }
    print!("  Allow it if it shows the same code [y/N] ");
    std::io::stdout().flush().into_diagnostic()?;
    // On a thread of its own, left behind if the user stops here.
    let (said, answer) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = std::io::stdin().read_line(&mut line);
        let _ = said.send(read.map(|_| line));
    });
    let line = answer.await.into_diagnostic()?.into_diagnostic()?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn list(floon: &Running, json: bool) -> miette::Result<()> {
    let devices = &floon.devices.devices;
    if json {
        return ui::json(devices);
    }
    if devices.is_empty() {
        ui::skip("None", &format!("pair one with `{} device add`", meta::APP_NAME));
    }
    for device in devices {
        let kind = if device.is_computer() { "computer" } else { "phone" };
        let state = match (device.paused, device.connected) {
            (true, _) => "paused",
            (false, true) => "connected",
            (false, false) => "not connected",
        };
        ui::entry(device.connected, &device.name, &format!("{kind}  ·  {state}"));
    }
    Ok(())
}

async fn pause(floon: &mut Running, named: &str, paused: bool) -> miette::Result<()> {
    let device = find(floon, named)?;
    let (id, name) = (device.id.clone(), device.name.clone());
    let request = DeviceRequest::Pause { device: id.clone(), paused };
    change(floon, request, |devices| {
        devices.iter().all(|device| device.id != id || device.paused == paused)
    })
    .await?;
    ui::step(if paused { "Paused" } else { "Resumed" }, &name);
    Ok(())
}

async fn remove(floon: &mut Running, named: &str) -> miette::Result<()> {
    let device = find(floon, named)?;
    let (id, name) = (device.id.clone(), device.name.clone());
    let request = DeviceRequest::Remove { device: id.clone() };
    change(floon, request, |devices| devices.iter().all(|device| device.id != id)).await?;
    ui::step("Removed", &name);
    Ok(())
}

fn find<'a>(floon: &'a Running, named: &str) -> miette::Result<&'a PairedDevice> {
    the_one(&floon.devices.devices, "device", named, |device| {
        vec![device.id.0.clone(), device.name.clone()]
    })
}

/// Asks for a change of the devices and waits until it is `done`.
async fn change(
    floon: &mut Running,
    request: DeviceRequest,
    done: impl Fn(&[PairedDevice]) -> bool,
) -> miette::Result<()> {
    floon.ask(Command::Device(request)).await?;
    let changed = floon.until(|devices| done(&devices.devices));
    if let Ok(changed) = tokio::time::timeout(RELAY, changed).await {
        return changed;
    }
    let problem = floon.devices.problem.clone();
    Err(miette!("{}", problem.unwrap_or_else(|| "It did not work".to_owned())))
}
