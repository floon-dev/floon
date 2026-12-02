//! An entry in the desktop's application launcher that opens the app in a
//! terminal window, so it can be started without opening a terminal first.

use std::path::{Path, PathBuf};

use directories::BaseDirs;
use miette::{IntoDiagnostic, WrapErr, miette};

/// Creates the launcher entry; returns where it was created.
pub fn install() -> miette::Result<PathBuf> {
    let exe = std::env::current_exe().into_diagnostic()?;
    let path = location()?;
    write(&path, &exe).wrap_err_with(|| format!("could not create {}", path.display()))?;
    Ok(path)
}

/// Removes the launcher entry; returns where it was, if it existed.
pub fn remove() -> miette::Result<Option<PathBuf>> {
    let path = location()?;
    let result =
        if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
    match result {
        Ok(()) => Ok(Some(path)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).into_diagnostic(),
    }
}

fn base_dirs() -> miette::Result<BaseDirs> {
    BaseDirs::new().ok_or_else(|| miette!("could not determine the home directory"))
}

/// A `.desktop` file, the freedesktop standard used by GNOME, KDE and others.
/// `Terminal=true` makes the desktop open it in the default terminal.
#[cfg(not(target_os = "macos"))]
fn location() -> miette::Result<PathBuf> {
    Ok(base_dirs()?.data_dir().join("applications").join(format!("{}.desktop", meta::APP_NAME)))
}

#[cfg(not(target_os = "macos"))]
fn write(path: &Path, exe: &Path) -> miette::Result<()> {
    let entry = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment={comment}\n\
         Exec=\"{exe}\"\n\
         Icon=utilities-terminal\n\
         Terminal=true\n\
         Categories=Development;\n",
        name = meta::APP_DISPLAY_NAME,
        comment = meta::TAGLINE,
        exe = exe.display(),
    );
    std::fs::create_dir_all(path.parent().unwrap_or(path)).into_diagnostic()?;
    std::fs::write(path, entry).into_diagnostic()
}

/// A minimal app bundle in `~/Applications` that opens Terminal.app.
#[cfg(target_os = "macos")]
fn location() -> miette::Result<PathBuf> {
    Ok(base_dirs()?.home_dir().join("Applications").join(format!("{}.app", meta::APP_DISPLAY_NAME)))
}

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
