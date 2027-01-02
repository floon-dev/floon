//! An entry in the desktop's application launcher that opens the app in a
//! terminal window, so it can be started without opening a terminal first.
//! It carries the app icon, shows among the apps and, if asked, is pinned
//! to the dock: GNOME's on Linux (Ubuntu's dock is GNOME's), or the Mac's.

use std::path::{Path, PathBuf};

use directories::BaseDirs;
use miette::{IntoDiagnostic, WrapErr, miette};

#[cfg(not(target_os = "macos"))]
#[path = "launcher/gnome_dock.rs"]
mod dock;
#[cfg(target_os = "macos")]
#[path = "launcher/mac_dock.rs"]
mod dock;

/// Creates the launcher entry, pinned to the dock with `pin`; returns
/// where it was created.
pub fn install(pin: bool) -> miette::Result<PathBuf> {
    let exe = update::executable().into_diagnostic()?;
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
    let pinned = dock::replace(meta::LEGACY_APP_NAME, meta::APP_NAME);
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
#[cfg(not(target_os = "macos"))]
fn desktop_id(name: &str) -> String {
    format!("{name}.desktop")
}

/// A `.desktop` file, the freedesktop standard used by GNOME, KDE and others.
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
    let entry = entry(exe, &icon, terminal::find());
    store::write_atomic(path, entry.as_bytes()).into_diagnostic()?;
    // Best effort: desktops also notice a new entry on their own.
    let _ = std::process::Command::new("update-desktop-database")
        .arg(path.parent().unwrap_or(path))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    Ok(())
}

/// Brings an installed entry and its icon up to date with this version,
/// e.g. a new icon. Only an entry that starts this very executable: a
/// build run from elsewhere leaves the user's entry alone.
#[cfg(not(target_os = "macos"))]
pub fn refresh() {
    let (Ok(path), Ok(exe)) = (location(), update::executable()) else { return };
    let Ok(current) = std::fs::read_to_string(&path) else { return };
    if !current.contains(&format!("\"{}\"", exe.display())) {
        return;
    }
    let up_to_date = icon_location()
        .is_ok_and(|icon| std::fs::read(icon).is_ok_and(|svg| svg == meta::ICON_SVG))
        && icon_location().is_ok_and(|icon| current == entry(&exe, &icon, terminal::find()));
    if !up_to_date && let Err(err) = write(&path, &exe) {
        tracing::warn!("could not update the launcher entry: {err}");
    }
}

/// The entry's text. The icon is a full path, which every desktop finds
/// without an icon theme cache.
///
/// With a terminal that can give its window floon's own class, the entry
/// opens floon in it, and the dock shows the window as floon's, with its
/// icon, rather than as one of the terminal's. Otherwise `Terminal=true`
/// opens it in the desktop's default terminal.
#[cfg(not(target_os = "macos"))]
fn entry(exe: &Path, icon: &Path, terminal: Option<terminal::Terminal>) -> String {
    let exe_arg = format!("\"{}\"", exe.display());
    let (exec, in_terminal, class) = match terminal {
        Some(terminal) => {
            let class = terminal::window_class();
            let mut args = vec![terminal.program().to_owned()];
            args.extend(terminal.args(&class));
            args.push(exe_arg);
            (args.join(" "), false, Some(class))
        }
        None => (exe_arg, true, None),
    };
    let class = class.map(|class| format!("StartupWMClass={class}\n")).unwrap_or_default();
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment={comment}\n\
         Exec={exec}\n\
         Icon={icon}\n\
         Terminal={in_terminal}\n\
         Categories=Development;\n\
         Keywords=terminal;agents;claude;codex;\n\
         Actions=new-window;\n\
         {class}\
         \n\
         [Desktop Action new-window]\n\
         Name=New Window\n\
         Exec={exec}\n",
        name = meta::APP_DISPLAY_NAME,
        comment = meta::TAGLINE,
        icon = icon.display(),
    )
}

/// Terminals that can give a window a class of its own (on Wayland its
/// app id), by which docks tell whose window it is.
#[cfg(not(target_os = "macos"))]
mod terminal {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Terminal {
        Ptyxis,
        Kitty,
        Ghostty,
        WezTerm,
        Alacritty,
        Foot,
    }

    const ALL: [Terminal; 6] = [
        Terminal::Ptyxis,
        Terminal::Kitty,
        Terminal::Ghostty,
        Terminal::WezTerm,
        Terminal::Alacritty,
        Terminal::Foot,
    ];

    /// The class of floon's windows, e.g. `dev.floon.Floon`: a valid
    /// application id, which GTK terminals require.
    pub(super) fn window_class() -> String {
        let mut name = meta::APP_NAME.chars();
        let capital: String =
            name.next().map(|c| c.to_uppercase().chain(name).collect()).unwrap_or_default();
        format!("dev.{}.{capital}", meta::APP_NAME)
    }

    impl Terminal {
        pub(super) fn program(self) -> &'static str {
            match self {
                Self::Ptyxis => "ptyxis",
                Self::Kitty => "kitty",
                Self::Ghostty => "ghostty",
                Self::WezTerm => "wezterm",
                Self::Alacritty => "alacritty",
                Self::Foot => "foot",
            }
        }

        /// The arguments before the command, for a new window of `class`.
        pub(super) fn args(self, class: &str) -> Vec<String> {
            match self {
                // A separate instance, as the running one keeps its id.
                Self::Ptyxis => {
                    vec!["-s".into(), format!("--gapplication-app-id={class}"), "--".into()]
                }
                Self::Kitty => vec!["--class".into(), class.into()],
                Self::Ghostty => vec![
                    format!("--class={class}"),
                    "--gtk-single-instance=false".into(),
                    "-e".into(),
                ],
                Self::WezTerm => vec!["start".into(), "--class".into(), class.into(), "--".into()],
                Self::Alacritty => vec!["--class".into(), class.into(), "-e".into()],
                Self::Foot => vec![format!("--app-id={class}")],
            }
        }

        /// Whether floon runs in this terminal now, by what it tells
        /// the programs in it.
        fn is_current(self) -> bool {
            let set = |name: &str| std::env::var_os(name).is_some();
            let var = |name: &str| std::env::var(name).unwrap_or_default();
            match self {
                Self::Ptyxis => set("PTYXIS_VERSION"),
                Self::Kitty => set("KITTY_WINDOW_ID"),
                Self::Ghostty => var("TERM_PROGRAM") == "ghostty",
                Self::WezTerm => var("TERM_PROGRAM") == "WezTerm",
                Self::Alacritty => set("ALACRITTY_WINDOW_ID"),
                Self::Foot => var("TERM").starts_with("foot"),
            }
        }

        fn installed(self) -> bool {
            let Some(path) = std::env::var_os("PATH") else { return false };
            std::env::split_paths(&path).any(|dir| dir.join(self.program()).is_file())
        }
    }

    /// The terminal to open floon in: the one it runs in, else the first
    /// installed one; `None` where there is none of them.
    pub(super) fn find() -> Option<Terminal> {
        ALL.into_iter()
            .find(|terminal| terminal.is_current() && terminal.installed())
            .or_else(|| ALL.into_iter().find(|terminal| terminal.installed()))
    }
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

/// Brings an installed app bundle up to date with this version. Only one
/// that starts this very executable: a build run from elsewhere leaves the
/// user's entry alone.
#[cfg(target_os = "macos")]
pub fn refresh() {
    let (Ok(path), Ok(exe)) = (location(), update::executable()) else { return };
    let files = bundle(&exe);
    let is_there = |(file, contents): &(&str, Vec<u8>)| {
        std::fs::read(path.join(file)).is_ok_and(|current| current == *contents)
    };
    let starts_this = std::fs::read_to_string(path.join(LAUNCH))
        .is_ok_and(|script| script.contains(&format!("\"{}", exe.display())));
    if starts_this
        && !files.iter().all(is_there)
        && let Err(err) = write(&path, &exe)
    {
        tracing::warn!("could not update the launcher entry: {err}");
    }
}

/// What the app bundle runs.
#[cfg(target_os = "macos")]
const LAUNCH: &str = "Contents/MacOS/launch";

#[cfg(target_os = "macos")]
fn write(path: &Path, exe: &Path) -> miette::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    for (file, contents) in bundle(exe) {
        store::write_atomic(&path.join(file), &contents).into_diagnostic()?;
    }
    let executable = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(path.join(LAUNCH), executable).into_diagnostic()?;
    // The Finder and the Dock look at the bundle again once its time changes.
    let _ = std::process::Command::new("touch").arg(path).status();
    Ok(())
}

/// The files of an app bundle that opens `exe` in Apple's Terminal.
#[cfg(target_os = "macos")]
fn bundle(exe: &Path) -> [(&'static str, Vec<u8>); 3] {
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>dev.{app}.launcher</string>
  <key>CFBundleExecutable</key><string>launch</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>LSArchitecturePriority</key><array><string>arm64</string><string>x86_64</string></array>
</dict>
</plist>
"#,
        name = meta::APP_DISPLAY_NAME,
        app = meta::APP_NAME,
    );
    // Opened as a file, not told what to do by a script: that would ask the
    // user whether floon may control Terminal.
    let script = format!("#!/bin/sh\nexec open -a Terminal \"{}\"\n", exe.display());
    [
        ("Contents/Info.plist", plist.into_bytes()),
        ("Contents/Resources/icon.icns", meta::ICON_ICNS.to_vec()),
        (LAUNCH, script.into_bytes()),
    ]
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn the_entry_opens_the_app_in_a_terminal_with_its_icon() {
        let (exe, icon) = (Path::new("/home/u/.local/bin/floon"), Path::new("/home/u/floon.svg"));
        let entry = entry(exe, icon, None);
        assert!(entry.contains("Exec=\"/home/u/.local/bin/floon\"\n"));
        assert!(entry.contains("Icon=/home/u/floon.svg\n"));
        assert!(entry.contains("Terminal=true\n"));
        assert!(!entry.contains("StartupWMClass"));
    }

    #[test]
    fn in_a_terminal_that_takes_a_class_the_window_is_the_apps_own() {
        let (exe, icon) = (Path::new("/home/u/.local/bin/floon"), Path::new("/home/u/floon.svg"));
        let entry = entry(exe, icon, Some(terminal::Terminal::Ptyxis));
        assert!(entry.contains(
            "Exec=ptyxis -s --gapplication-app-id=dev.floon.Floon -- \"/home/u/.local/bin/floon\"\n"
        ));
        assert!(entry.contains("Terminal=false\n"));
        assert!(entry.contains("StartupWMClass=dev.floon.Floon\n"));
        // Docks offer another window; it starts the same way.
        let (_, action) = entry.split_once("[Desktop Action new-window]\n").unwrap();
        assert!(entry.contains("Actions=new-window;\n"));
        assert!(action.contains("Name=New Window\n"));
        assert!(action.contains("Exec=ptyxis -s --gapplication-app-id=dev.floon.Floon -- "));
    }
}
