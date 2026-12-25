//! Small pictures of image files, which the service reads and scales; made
//! on blocking threads so that none holds up a frame, and drawn the best way the terminal
//! knows: kitty graphics, sixel or iTerm2 images, else [`Sextants`].

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};
use ratatui_image::{
    FilterType, Image, Resize,
    picker::{Picker, ProtocolType},
    protocol::Protocol,
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::sextants::Sextants;

/// A picture made, or `None` if the file is no image this can read.
type Made = (PathBuf, Option<Picture>);

/// A picture ready to draw.
#[derive(Clone)]
pub enum Picture {
    /// An image the terminal shows.
    Image(Protocol),
    /// Text, where it shows none.
    Text(Sextants),
}

/// How to draw images, asked of the terminal before the user interface
/// takes its input: the answers would arrive as keys afterwards. Text
/// where it shows no images (e.g. VTE terminals, which leave sixel off),
/// inside tmux, which passes images on unreliably, and over SSH, where
/// every frame crosses the network.
#[must_use]
pub fn query_picker() -> Picker {
    if std::env::var_os("TMUX").is_some() || crate::desktop::over_ssh() {
        return Picker::halfblocks();
    }
    Picker::from_query_stdio()
        .inspect_err(|err| tracing::debug!(%err, "images drawn with half blocks"))
        .unwrap_or_else(|_| Picker::halfblocks())
}

/// What is known of a file's picture.
#[derive(Clone)]
pub enum Thumbnail {
    Loading,
    Ready(Picture),
    /// Not an image this can read.
    Failed,
}

impl std::fmt::Debug for Thumbnail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Loading => "Loading",
            Self::Ready(_) => "Ready",
            Self::Failed => "Failed",
        })
    }
}

/// The pictures of some files, all of one size.
pub struct Thumbnails {
    picker: Picker,
    /// The cells a picture fits in.
    size: (u16, u16),
    made: HashMap<PathBuf, Thumbnail>,
    done_tx: UnboundedSender<Made>,
    done: UnboundedReceiver<Made>,
}

impl std::fmt::Debug for Thumbnails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Thumbnails")
            .field("protocol", &self.picker.protocol_type())
            .field("made", &self.made)
            .finish_non_exhaustive()
    }
}

impl Thumbnails {
    /// Pictures fitting in `width` × `height` cells.
    #[must_use]
    pub fn new(picker: Picker, width: u16, height: u16) -> Self {
        let (done_tx, done) = mpsc::unbounded_channel();
        Self { picker, size: (width, height), made: HashMap::new(), done_tx, done }
    }

    #[must_use]
    pub fn get(&self, path: &Path) -> Option<&Thumbnail> {
        self.made.get(path)
    }

    /// The pixels a picture fits in, twice as fine as the cells show, for
    /// a clean last step.
    #[must_use]
    pub fn pixels(&self) -> (u32, u32) {
        let (font, (width, height)) = (self.picker.font_size(), self.size);
        (
            u32::from(width) * u32::from(font.width) * 2,
            u32::from(height) * u32::from(font.height) * 2,
        )
    }

    /// Keeps the pictures of `paths` only; returns those not there yet,
    /// which wait for [`Self::make`] or [`Self::failed`].
    pub fn keep<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) -> Vec<PathBuf> {
        let paths: Vec<&Path> = paths.into_iter().collect();
        self.made.retain(|path, _| paths.contains(&path.as_path()));
        let new: Vec<PathBuf> = paths
            .into_iter()
            .filter(|path| !self.made.contains_key(*path))
            .map(Path::to_owned)
            .collect();
        self.made.extend(new.iter().map(|path| (path.clone(), Thumbnail::Loading)));
        new
    }

    /// Makes the picture of `path` from its image, in base64.
    pub fn make(&self, path: PathBuf, image: String) {
        let picker = self.picker.clone();
        let (width, height) = self.size;
        let done = self.done_tx.clone();
        tokio::task::spawn_blocking(move || {
            let made = make(&picker, &image, width, height)
                .inspect_err(|err| tracing::debug!(%err, path = %path.display(), "no thumbnail"))
                .ok();
            let _ = done.send((path, made));
        });
    }

    /// Notes that `path` has no picture. Returns whether it is still
    /// wanted.
    pub fn failed(&mut self, path: &Path) -> bool {
        self.finished((path.to_owned(), None))
    }

    /// The next picture made, for the event loop to wait on.
    pub async fn next(&mut self) -> Option<Made> {
        self.done.recv().await
    }

    /// Keeps a picture made, if its file is still wanted. Returns whether
    /// it was.
    pub fn finished(&mut self, (path, made): Made) -> bool {
        let Some(slot) = self.made.get_mut(&path) else { return false };
        *slot = made.map_or(Thumbnail::Failed, Thumbnail::Ready);
        true
    }
}

/// Makes the picture of `image`, in base64, as large as fits in `width` ×
/// `height` cells.
fn make(
    picker: &Picker,
    image: &str,
    width: u16,
    height: u16,
) -> Result<Picture, Box<dyn std::error::Error>> {
    let image = image::load_from_memory(&BASE64_STANDARD.decode(image)?)?;
    let font = picker.font_size();
    if picker.protocol_type() == ProtocolType::Halfblocks {
        let cell = (font.width, font.height);
        return Ok(Picture::Text(Sextants::new(&image, width, height, cell)));
    }
    let size = ratatui::layout::Size::new(width, height);
    let protocol = picker.new_protocol(image, size, Resize::Fit(Some(FilterType::Triangle)))?;
    Ok(Picture::Image(protocol))
}

/// Draws a picture centred in `area`.
pub fn render(picture: &Picture, area: Rect, buf: &mut Buffer) {
    let (width, height) = match picture {
        Picture::Image(protocol) => (protocol.size().width, protocol.size().height),
        Picture::Text(text) => (text.width, text.height),
    };
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    let at = Rect::new(x, y, width.min(area.width), height.min(area.height));
    match picture {
        Picture::Image(protocol) => Image::new(protocol).render(at, buf),
        Picture::Text(text) => text.render(at, buf),
    }
}
