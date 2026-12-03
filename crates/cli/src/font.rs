//! The icon font: the Octicons that floon's buttons use. Terminals draw
//! all text with their own font and look up symbols it lacks in the other
//! installed fonts, so installing this one is enough; the terminal's font
//! stays as it is. With fontconfig (Linux), a rule ranks it right after the
//! terminal's font, ahead of other fonts with symbols at the same code
//! points.

use std::path::{Path, PathBuf};

use miette::{IntoDiagnostic, WrapErr, miette};

/// Built by `scripts/icon-font.py`; licenses in `assets/fonts/LICENSE`.
const FONT: &[u8] = include_bytes!("../../../assets/fonts/floon-icons.ttf");
const RULE: &[u8] = include_bytes!("../../../assets/fonts/floon-icons.conf");

fn path() -> miette::Result<PathBuf> {
    meta::icon_font_path().ok_or_else(|| miette!("this system has no user font folder"))
}

/// Installs the font, and the fontconfig rule where there is fontconfig;
/// returns where the font went.
pub fn install() -> miette::Result<PathBuf> {
    let path = path()?;
    if write_if_changed(&path, FONT).wrap_err("installing the icon font")? {
        refresh_cache(&path);
    }
    if let Some(rule) = meta::icon_font_config_path() {
        write_if_changed(&rule, RULE).wrap_err("installing the icon font's fontconfig rule")?;
    }
    Ok(path)
}

/// Brings an installed font up to date with the one floon carries, so a
/// newer floon never lacks an icon it uses. Does nothing if the user never
/// installed it.
pub fn refresh() {
    if meta::icon_font_installed()
        && let Err(err) = install()
    {
        tracing::warn!("could not update the icon font: {err}");
    }
}

/// Replaces the font the product installed under its former name with its
/// own; returns whether there was one.
pub fn take_over_legacy() -> miette::Result<bool> {
    let Some(old) = meta::icon_font_path_of(meta::LEGACY_APP_NAME).filter(|path| path.is_file())
    else {
        return Ok(false);
    };
    install()?;
    if let Some(rule) = meta::icon_font_config_path_of(meta::LEGACY_APP_NAME)
        && rule.exists()
    {
        std::fs::remove_file(&rule)
            .into_diagnostic()
            .wrap_err("removing the old fontconfig rule")?;
    }
    std::fs::remove_file(&old).into_diagnostic().wrap_err("removing the old icon font")?;
    refresh_cache(&old);
    Ok(true)
}

/// Removes the font and its rule; returns where the font was, if it was
/// installed.
pub fn remove() -> miette::Result<Option<PathBuf>> {
    if let Some(rule) = meta::icon_font_config_path()
        && rule.exists()
    {
        std::fs::remove_file(&rule).into_diagnostic().wrap_err("removing the fontconfig rule")?;
    }
    let path = path()?;
    if !path.exists() {
        return Ok(None);
    }
    std::fs::remove_file(&path).into_diagnostic().wrap_err("removing the icon font")?;
    refresh_cache(&path);
    Ok(Some(path))
}

/// Writes `contents` to `path` unless it already holds them; returns
/// whether it wrote. Written atomically, by renaming a new file over it:
/// readers never see half a font, and the folder's time changes, which is
/// how fontconfig notices a changed font.
fn write_if_changed(path: &Path, contents: &[u8]) -> miette::Result<bool> {
    if std::fs::read(path).is_ok_and(|current| current == contents) {
        return Ok(false);
    }
    store::write_atomic(path, contents).into_diagnostic()?;
    Ok(true)
}

/// Tells fontconfig (Linux) about the change right away; it would also
/// notice on its own after a while. macOS picks up the folder by itself.
fn refresh_cache(path: &Path) {
    if cfg!(target_os = "macos") {
        return;
    }
    if let Some(dir) = path.parent() {
        // Best effort: without fc-cache the font is still found later.
        // Forced: a font replaced within a second can keep the folder's
        // time, and fontconfig would keep its old list of characters.
        let _ = std::process::Command::new("fc-cache")
            .arg("-f")
            .arg(dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}
