//! Downloading, verifying and installing a release.

use std::{fmt::Write as _, io::Read};

use sha2::{Digest, Sha256};

use crate::{Error, Release, Result, agent, managed, repository_slug, target};

/// Archives larger than this are rejected.
const MAX_ARCHIVE_BYTES: u64 = 200 * 1024 * 1024;

/// How far an installation got, for a progress display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// `done` bytes of the archive are in, of `total` if the server said.
    Downloading { done: u64, total: Option<u64> },
    /// The archive is complete, `bytes` long; its checksum is checked next.
    Downloaded { bytes: u64 },
    /// The checksum matched; the executable is replaced next.
    Verified,
}

/// Replaces the running executable with `release`.
///
/// The new executable takes effect on the next start; the running process
/// keeps working. Nothing is changed unless the download is complete and its
/// checksum matches.
pub fn install(release: &Release) -> Result<()> {
    install_with(release, &mut |_| {})
}

/// [`install`], telling `progress` how far it got.
pub fn install_with(release: &Release, progress: &mut dyn FnMut(Step)) -> Result<()> {
    managed().map_err(Error::NotManaged)?;
    let target = target().ok_or(Error::UnsupportedPlatform)?;
    let archive_name = crate::archive_name(target);
    let base =
        format!("https://github.com/{}/releases/download/{}", repository_slug(), release.tag);

    let archive = download(&format!("{base}/{archive_name}"), progress)?;
    progress(Step::Downloaded { bytes: archive.len() as u64 });
    let checksum =
        String::from_utf8(download(&format!("{base}/{archive_name}.sha256"), &mut |_| {})?)
            .map_err(|_| Error::Response("checksum file is not text".into()))?;
    verify(&archive, &checksum)?;
    progress(Step::Verified);

    let mut exe = crate::executable()?;
    if exe.symlink_metadata()?.file_type().is_symlink() {
        exe = std::fs::canonicalize(&exe)?;
    }
    let dir = exe.parent().ok_or_else(|| Error::Response("executable has no folder".into()))?;
    // Unpack next to the executable so the final rename stays on one file system.
    let mut unpacked = tempfile::NamedTempFile::new_in(dir)?;
    extract(&archive, unpacked.as_file_mut())?;
    replace(unpacked, &exe)?;
    tracing::info!(version = %release.version, "update installed");
    Ok(())
}

/// Puts `new` where `exe` is. The rename is atomic: the old file stays
/// whole until the new one takes its place, and a running process keeps
/// the old one open.
#[cfg(unix)]
fn replace(new: tempfile::NamedTempFile, exe: &std::path::Path) -> Result<()> {
    new.persist(exe).map_err(|err| err.error)?;
    Ok(())
}

#[cfg(not(unix))]
fn replace(new: tempfile::NamedTempFile, _: &std::path::Path) -> Result<()> {
    self_replace::self_replace(new.path())?;
    Ok(())
}

fn download(url: &str, progress: &mut dyn FnMut(Step)) -> Result<Vec<u8>> {
    let mut response = agent().get(url).call()?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok()?.parse::<u64>().ok());
    let mut reader = response.body_mut().with_config().limit(MAX_ARCHIVE_BYTES).reader();
    let mut bytes = Vec::with_capacity(usize::try_from(total.unwrap_or(0)).unwrap_or(0));
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
        progress(Step::Downloading { done: bytes.len() as u64, total });
    }
    Ok(bytes)
}

/// Checks `data` against a `sha256sum`-style line (`<hex>  <name>`).
fn verify(data: &[u8], checksum_file: &str) -> Result<()> {
    let expected = checksum_file.split_whitespace().next().ok_or(Error::Checksum)?;
    let actual = Sha256::digest(data).iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    if actual.eq_ignore_ascii_case(expected) { Ok(()) } else { Err(Error::Checksum) }
}

/// Copies the executable out of the archive and makes it executable.
fn extract(archive: &[u8], out: &mut std::fs::File) -> Result<()> {
    let mut entries = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    for entry in entries.entries()? {
        let mut entry = entry?;
        let is_exe = entry.path()?.file_name().is_some_and(|name| name == meta::APP_NAME);
        if is_exe && entry.header().entry_type().is_file() {
            std::io::copy(&mut entry.by_ref().take(MAX_ARCHIVE_BYTES), out)?;
            out.sync_all()?;
            set_executable(out)?;
            return Ok(());
        }
    }
    Err(Error::Response(format!("archive does not contain {}", meta::APP_NAME)))
}

#[cfg(unix)]
fn set_executable(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn set_executable(_: &std::fs::File) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_verified() {
        let hash = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(verify(b"hello", &format!("{hash}  file.tar.gz\n")).is_ok());
        assert!(matches!(verify(b"hellO", hash), Err(Error::Checksum)));
        assert!(matches!(verify(b"hello", ""), Err(Error::Checksum)));
    }

    #[test]
    fn the_executable_is_extracted() {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, meta::APP_NAME, &b"\x7fELF"[..]).unwrap();
        let archive = builder.into_inner().unwrap().finish().unwrap();

        let mut out = tempfile::tempfile().unwrap();
        extract(&archive, &mut out).unwrap();
        let mut content = Vec::new();
        std::io::Seek::rewind(&mut out).unwrap();
        out.read_to_end(&mut content).unwrap();
        assert_eq!(content, b"\x7fELF");
    }
}
