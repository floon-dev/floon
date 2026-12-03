//! An entry in the desktop's application launcher that opens the app in a
//! terminal window, so it can be started without opening a terminal first.
//! On Linux it carries the app icon, shows in the app grid and, if asked,
//! is pinned to the GNOME dock (Ubuntu's dock is GNOME's).

use std::path::{Path, PathBuf};

use directories::BaseDirs;
use miette::{IntoDiagnostic, WrapErr, miette};

/// Creates the launcher entry, pinned to the dock with `pin`; returns
/// where it was created.
pub fn install(pin: bool) -> miette::Result<PathBuf> {
    let exe = std::env::current_exe().into_diagnostic()?;
    let path = location()?;
    write(&path, &exe).wrap_err_with(|| format!("could not create {}", path.display()))?;
    if pin {
        dock::pin()?;
    }
    Ok(path)
}

/// Removes the launcher entry, its icon and its place in the dock;
/// returns where it was, if it existed.
pub fn remove() -> miette::Result<Option<PathBuf>> {
    dock::unpin();
    remove_icon();
    remove_at(&location()?)
}

/// Replaces the entry the product made under its former name with one of
/// its own, in the same place in the dock; returns whether there was one.
pub fn take_over_legacy() -> miette::Result<bool> {
    let old = location_of(meta::LEGACY_APP_NAME)?;
    if !old.exists() {
        return Ok(false);
    }
    install(false)?;
    let pinned = dock::replace(&desktop_id(meta::LEGACY_APP_NAME), &desktop_id(meta::APP_NAME));
    remove_at(&old)?;
    if pinned {
        tracing::info!("replaced the old entry in the dock");
    }
    Ok(true)
}

fn remove_at(path: &Path) -> miette::Result<Option<PathBuf>> {
    let result =
        if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    match result {
        Ok(()) => Ok(Some(path.to_path_buf())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).into_diagnostic(),
    }
}

fn base_dirs() -> miette::Result<BaseDirs> {
    BaseDirs::new().ok_or_else(|| miette!("could not determine the home directory"))
}

fn location() -> miette::Result<PathBuf> {
    location_of(meta::APP_NAME)
}

/// The desktop's name for the entry, as docks list it.
fn desktop_id(name: &str) -> String {
    format!("{name}.desktop")
}

/// A `.desktop` file, the freedesktop standard used by GNOME, KDE and others.
/// `Terminal=true` makes the desktop open it in the default terminal.
#[cfg(not(target_os = "macos"))]
fn location_of(name: &str) -> miette::Result<PathBuf> {
    Ok(base_dirs()?.data_dir().join("applications").join(desktop_id(name)))
}

/// The app icon, where icon themes look for an app's own icons.
#[cfg(not(target_os = "macos"))]
fn icon_location() -> miette::Result<PathBuf> {
    Ok(base_dirs()?
        .data_dir()
        .join("icons/hicolor/scalable/apps")
        .join(format!("{}.svg", meta::APP_NAME)))
}

#[cfg(not(target_os = "macos"))]
fn write(path: &Path, exe: &Path) -> miette::Result<()> {
    let icon = icon_location()?;
    store::write_atomic(&icon, meta::ICON_SVG).into_diagnostic()?;
    store::write_atomic(path, entry(exe, &icon).as_bytes()).into_diagnostic()?;
    // Best effort: desktops also notice a new entry on their own.
    let _ = std::process::Command::new("update-desktop-database")
        .arg(path.parent().unwrap_or(path))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    Ok(())
}

/// The entry's text. The icon is a full path, which every desktop finds
/// without an icon theme cache.
#[cfg(not(target_os = "macos"))]
fn entry(exe: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment={comment}\n\
         Exec=\"{exe}\"\n\
         Icon={icon}\n\
         Terminal=true\n\
         Categories=Development;\n\
         Keywords=terminal;agents;claude;codex;\n",
        name = meta::APP_DISPLAY_NAME,
        comment = meta::TAGLINE,
        exe = exe.display(),
        icon = icon.display(),
    )
}

#[cfg(not(target_os = "macos"))]
fn remove_icon() {
    if let Ok(icon) = icon_location() {
        let _ = std::fs::remove_file(icon);
    }
}

/// A minimal app bundle in `~/Applications` that opens Terminal.app.
#[cfg(target_os = "macos")]
fn location_of(name: &str) -> miette::Result<PathBuf> {
    Ok(base_dirs()?.home_dir().join("Applications").join(format!("{name}.app")))
}

#[cfg(target_os = "macos")]
fn remove_icon() {}

#[cfg(target_os = "macos")]
fn write(path: &Path, exe: &Path) -> miette::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let contents = path.join("Contents");
    let macos = contents.join("MacOS");
    std::fs::create_dir_all(&macos).into_diagnostic()?;
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>dev.{app}.launcher</string>
  <key>CFBundleExecutable</key><string>launch</string>
  <key>CFBundlePackageType</key><string>APPL</string>
</dict>
</plist>
"#,
        name = meta::APP_DISPLAY_NAME,
        app = meta::APP_NAME,
    );
    std::fs::write(contents.join("Info.plist"), plist).into_diagnostic()?;
    let script = format!(
        "#!/bin/sh\nexec osascript -e 'tell application \"Terminal\"' -e 'activate' \
         -e 'do script \"exec \\\"{exe}\\\"\"' -e 'end tell'\n",
        exe = exe.display(),
    );
    let launch = macos.join("launch");
    std::fs::write(&launch, script).into_diagnostic()?;
    std::fs::set_permissions(&launch, std::fs::Permissions::from_mode(0o755)).into_diagnostic()
}

/// The GNOME dock's pinned apps: the `favorite-apps` setting, a list of
/// desktop ids such as `['firefox.desktop', 'floon.desktop']`.
mod dock {
    use std::process::{Command, Stdio};

    use miette::miette;

    const SCHEMA: &str = "org.gnome.shell";
    const KEY: &str = "favorite-apps";

    fn read() -> Option<Vec<String>> {
        let output = Command::new("gsettings")
            .args(["get", SCHEMA, KEY])
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        parse(&String::from_utf8_lossy(&output.stdout))
    }

    fn store(ids: &[String]) -> bool {
        Command::new("gsettings")
            .args(["set", SCHEMA, KEY, &format(ids)])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// Pins the app, at the end of the dock.
    pub(super) fn pin() -> miette::Result<()> {
        let id = super::desktop_id(meta::APP_NAME);
        let mut ids = read().ok_or_else(|| miette!("this desktop has no GNOME dock to pin to"))?;
        if ids.contains(&id) {
            return Ok(());
        }
        ids.push(id);
        if store(&ids) { Ok(()) } else { Err(miette!("could not pin to the dock")) }
    }

    /// Unpins the app, if it is pinned.
    pub(super) fn unpin() {
        let id = super::desktop_id(meta::APP_NAME);
        if let Some(mut ids) = read()
            && ids.contains(&id)
        {
            ids.retain(|pinned| *pinned != id);
            store(&ids);
        }
    }

    /// Puts `new` where `old` is pinned; returns whether `old` was.
    pub(super) fn replace(old: &str, new: &str) -> bool {
        let Some(mut ids) = read() else { return false };
        let Some(at) = ids.iter().position(|id| id == old) else { return false };
        new.clone_into(&mut ids[at]);
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(id.clone()));
        store(&ids)
    }

    /// The ids of a list as gsettings prints it: `['a.desktop', 'b.desktop']`,
    /// or `@as []` when empty.
    pub(super) fn parse(text: &str) -> Option<Vec<String>> {
        let text = text.trim();
        let text = text.strip_prefix("@as").unwrap_or(text).trim();
        let inner = text.strip_prefix('[')?.strip_suffix(']')?;
        Some(
            inner
                .split(',')
                .map(|id| id.trim().trim_matches(|c| c == '\'' || c == '"').to_owned())
                .filter(|id| !id.is_empty())
                .collect(),
        )
    }

    pub(super) fn format(ids: &[String]) -> String {
        let quoted: Vec<String> = ids.iter().map(|id| format!("'{id}'")).collect();
        format!("[{}]", quoted.join(", "))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn pinned_apps_are_read_and_written_as_gsettings_lists() {
            assert_eq!(
                parse("['firefox.desktop', 'org.gnome.Nautilus.desktop']\n").unwrap(),
                ["firefox.desktop", "org.gnome.Nautilus.desktop"]
            );
            assert_eq!(parse("@as []").unwrap(), Vec::<String>::new());
            assert!(parse("No such schema").is_none());
            let ids = vec!["a.desktop".to_owned(), "floon.desktop".to_owned()];
            assert_eq!(format(&ids), "['a.desktop', 'floon.desktop']");
            assert_eq!(parse(&format(&ids)).unwrap(), ids);
        }
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn the_entry_opens_the_app_in_a_terminal_with_its_icon() {
        let entry = entry(Path::new("/home/u/.local/bin/floon"), Path::new("/home/u/floon.svg"));
        assert!(entry.contains("Exec=\"/home/u/.local/bin/floon\"\n"));
        assert!(entry.contains("Icon=/home/u/floon.svg\n"));
        assert!(entry.contains("Terminal=true\n"));
    }
}
