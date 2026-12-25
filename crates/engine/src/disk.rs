//! What interfaces ask about files and folders on this disk. Answered off
//! the engine's task, since a disk may be slow.

use std::{fs, io, path::Path};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use image::{ImageFormat, ImageReader};
use protocol::{Answer, DiskReply, DiskRequest, ErrorCode, Failure};

use crate::{Engine, due::Due, folders};

/// The most pixels a side of a picture is asked for with.
const MOST_PIXELS: u32 = 4096;

impl Engine {
    pub(crate) fn disk_request(&self, due: Due, request: DiskRequest) {
        // Only what is listed: no way to read any image on the disk.
        if matches!(&request, DiskRequest::ReadScreenshot { path, .. }
            if !self.screenshots.lists(path))
        {
            return due.fail(ErrorCode::CannotReadFile, "That screenshot is not listed");
        }
        tokio::task::spawn_blocking(move || due.settle(answer(&request).map(Answer::Disk)));
    }
}

fn answer(request: &DiskRequest) -> Result<DiskReply, Failure> {
    Ok(match request {
        DiskRequest::CheckFolder { folder } => {
            let root = folders::project_folder(folder)
                .map_err(|why| Failure::new(ErrorCode::NotAFolder, why))?;
            DiskReply::Folder { root }
        }
        DiskRequest::InspectFile { path } => DiskReply::File { text: is_text(path) },
        DiskRequest::ReadScreenshot { path, width, height } => {
            match scaled(path, *width, *height) {
                Ok(png) => DiskReply::Picture {
                    media_type: "image/png".to_owned(),
                    data: BASE64_STANDARD.encode(png),
                },
                Err(err) => {
                    tracing::debug!(%err, path = %path.display(), "no picture");
                    let why = "Not an image floon can read";
                    return Err(Failure::new(ErrorCode::CannotReadFile, why));
                }
            }
        }
    })
}

/// Whether `path` holds text. Like git, a zero byte near the start says
/// binary.
fn is_text(path: &Path) -> bool {
    use io::Read;
    let mut start = Vec::with_capacity(8000);
    match fs::File::open(path).and_then(|file| file.take(8000).read_to_end(&mut start)) {
        Ok(_) => !start.contains(&0),
        Err(_) => true,
    }
}

/// The image at `path` as PNG, as large as fits in `width` × `height`.
fn scaled(path: &Path, width: u32, height: u32) -> image::ImageResult<Vec<u8>> {
    let image = ImageReader::open(path)?.with_guessed_format()?.decode()?;
    let image = image.thumbnail(width.clamp(1, MOST_PIXELS), height.clamp(1, MOST_PIXELS));
    let mut png = io::Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_files_are_told_from_text() {
        let dir = tempfile::tempdir().unwrap();
        let (text, image, empty) =
            (dir.path().join("a.rs"), dir.path().join("a.png"), dir.path().join("empty"));
        fs::write(&text, "fn main() {}").unwrap();
        fs::write(&image, b"\x89PNG\r\n\x1a\n\0\0").unwrap();
        fs::write(&empty, "").unwrap();
        assert!(is_text(&text));
        assert!(!is_text(&image));
        assert!(is_text(&empty));
        assert!(is_text(&dir.path().join("gone.txt")));
    }

    #[test]
    fn pictures_are_scaled_to_fit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        image::RgbImage::new(400, 100).save(&path).unwrap();
        let png = scaled(&path, 200, 200).unwrap();
        let read = image::load_from_memory(&png).unwrap();
        assert_eq!((read.width(), read.height()), (200, 50));
        fs::write(&path, "no image").unwrap();
        assert!(scaled(&path, 200, 200).is_err());
    }

    #[test]
    fn folders_are_checked_with_the_home_folder_written_out() {
        let home = std::env::home_dir().unwrap();
        let check = |folder: &str| answer(&DiskRequest::CheckFolder { folder: folder.into() });
        assert_eq!(check("~/"), Ok(DiskReply::Folder { root: home }));
        assert!(check("/no/such/folder").is_err());
        assert!(check("").is_err());
    }
}
