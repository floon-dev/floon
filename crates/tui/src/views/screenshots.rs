//! The screenshots taken since floon started, floating over the bottom
//! right of the terminals: a click pastes one into the active terminal,
//! as dropping its file there would. It shows only when the user opens
//! it, and never takes the keys.

use std::{collections::HashSet, path::PathBuf, sync::Arc, time::UNIX_EPOCH};

use protocol::Screenshot;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};
use ratatui_image::picker::Picker;

use super::{
    ViewContext,
    draw::{floating_card, put},
    text::{ago, text_width},
};
use crate::{
    hit::{Hit, HitMap, ShellButton},
    thumbnails::{self, Thumbnail, Thumbnails},
};

/// The cells of a picture: a screenshot's shape in half blocks, which are
/// two pixels to a cell.
const PICTURE_WIDTH: u16 = 24;
const PICTURE_HEIGHT: u16 = 7;
/// Columns between two screenshots.
const GAP: u16 = 2;
/// Columns between the frame and the screenshots.
const PAD_X: u16 = 2;
/// What shows while there is none.
const EMPTY: &str = "Screenshots you take show here; a click pastes one.";

/// The screenshots, whether they show, and which were pasted.
#[derive(Debug)]
pub struct Shelf {
    pub list: Arc<Vec<Screenshot>>,
    shown: bool,
    /// Taken while it was hidden: counted in the status bar until it shows.
    unseen: usize,
    /// The first screenshot shown, when not all fit.
    first: usize,
    /// Pasted at least once: marked, so the user sees which are in.
    pasted: HashSet<PathBuf>,
    pub thumbnails: Thumbnails,
}

impl Shelf {
    #[must_use]
    pub fn new(picker: Picker) -> Self {
        Self {
            list: Arc::default(),
            shown: false,
            unseen: 0,
            first: 0,
            pasted: HashSet::new(),
            thumbnails: Thumbnails::new(picker, PICTURE_WIDTH, PICTURE_HEIGHT),
        }
    }

    #[must_use]
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// How many were taken since it last showed.
    #[must_use]
    pub fn unseen(&self) -> usize {
        self.unseen
    }

    /// Shows or hides it, as the user asked.
    pub fn toggle(&mut self) {
        self.shown = !self.shown;
        if self.shown {
            self.unseen = 0;
        }
    }

    /// Takes the list the engine sent; a new screenshot comes first.
    /// Returns those whose pictures are to be made.
    pub fn update(&mut self, list: Arc<Vec<Screenshot>>) -> Vec<PathBuf> {
        let new = list.iter().filter(|shot| !self.list.contains(shot)).count();
        self.list = list;
        self.pasted.retain(|path| self.list.iter().any(|shot| &shot.path == path));
        let pictures = self.thumbnails.keep(self.list.iter().map(|shot| shot.path.as_path()));
        if new > 0 {
            self.first = 0;
        }
        if !self.shown {
            self.unseen += new;
        }
        self.unseen = self.unseen.min(self.list.len());
        pictures
    }

    /// The screenshots shown in `within`: from which, and how many.
    #[must_use]
    fn window(&self, within: Rect) -> (usize, usize) {
        let count = self.list.len().min(Self::fitting(room(within).width));
        (self.first.min(self.list.len() - count), count)
    }

    /// Moves through the screenshots by `delta`, when not all fit in
    /// `within`: forward to older ones.
    pub fn scroll(&mut self, delta: isize, within: Rect) {
        let (first, count) = self.window(within);
        let last = self.list.len() - count;
        self.first = first.saturating_add_signed(delta).min(last);
    }

    #[must_use]
    pub fn get(&self, index: usize) -> Option<&Screenshot> {
        self.list.get(index)
    }

    pub fn mark_pasted(&mut self, path: PathBuf) {
        self.pasted.insert(path);
    }

    /// How many screenshots fit in `width` columns.
    fn fitting(width: u16) -> usize {
        let room = width.saturating_sub(2 * PAD_X) + GAP;
        usize::from(room / (PICTURE_WIDTH + GAP))
    }

    /// Where the shelf shows in `within`, at its bottom right, a column
    /// off the frame around it; `None` while hidden or without room.
    #[must_use]
    pub fn area(&self, within: Rect) -> Option<Rect> {
        if !self.shown {
            return None;
        }
        let (_, count) = self.window(within);
        let within = room(within);
        let width = if count == 0 {
            text_width(EMPTY).saturating_add(2 * PAD_X)
        } else {
            let count = u16::try_from(count).unwrap_or(u16::MAX);
            count * PICTURE_WIDTH + (count - 1) * GAP + 2 * PAD_X
        };
        // The frame, a row of space, the pictures and their captions.
        let height = if count == 0 { 3 } else { PICTURE_HEIGHT + 4 };
        if width > within.width || height > within.height {
            return None;
        }
        Some(Rect::new(within.right() - width, within.bottom() - height, width, height))
    }
}

/// Where the shelf may go in `within`: a column off the frame around it.
fn room(within: Rect) -> Rect {
    Rect { width: within.width.saturating_sub(1), ..within }
}

/// Draws the shelf in `within`; returns where.
pub fn render(
    shelf: &Shelf,
    within: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Rect> {
    let area = shelf.area(within)?;
    let (first, count) = shelf.window(within);
    let total = shelf.list.len();
    // With more than fit, which are shown, e.g. "1–5 of 8".
    let title = if count < total {
        format!("Screenshots · {}–{} of {total}", first + 1, first + count)
    } else {
        "Screenshots".to_owned()
    };
    let title_style = Style::new().add_modifier(Modifier::BOLD);
    floating_card(
        buf,
        area,
        (&title, area.x + PAD_X, title_style),
        ctx.theme.float_border,
        ctx.theme.surface,
    );
    hits.add(area, Hit::Overlay);
    let close = Rect::new(area.right().saturating_sub(PAD_X + 2), area.y, 3, 1);
    let hovered = ctx.hovered(Hit::Shell(ShellButton::Screenshots));
    let style = if hovered { Style::new().fg(ctx.theme.danger) } else { ctx.theme.muted };
    put(buf, close.x, close.y, &format!(" {} ", ctx.theme.icons.close), style, close.right());
    hits.add(close, Hit::Shell(ShellButton::Screenshots));
    // Clear, before the arrows when they show, else before close.
    if total > 0 {
        let label = " Clear ";
        let end = if count < total { close.x.saturating_sub(6) } else { close.x };
        let clear =
            Rect::new(end.saturating_sub(text_width(label) + 1), area.y, text_width(label), 1);
        let style = if ctx.hovered(Hit::ClearScreenshots) {
            Style::new().fg(ctx.theme.danger)
        } else {
            ctx.theme.muted
        };
        put(buf, clear.x, clear.y, label, style, clear.right());
        hits.add(clear, Hit::ClearScreenshots);
    }
    if count < total {
        // Back to newer ones and on to older ones, before the close button;
        // dim where there are none.
        let icons = ctx.theme.icons;
        let arrows = [
            (icons.scroll_back, false, first > 0),
            (icons.scroll_forward, true, first + count < total),
        ];
        let mut x = close.x.saturating_sub(6);
        for (icon, forward, enabled) in arrows {
            let hit = Hit::ScrollScreenshots(forward);
            let style = match (enabled, ctx.hovered(hit)) {
                (false, _) => ctx.theme.muted.add_modifier(Modifier::DIM),
                (true, true) => Style::new().fg(ctx.theme.accent),
                (true, false) => Style::new(),
            };
            put(buf, x, area.y, &format!(" {icon} "), style, x + 3);
            if enabled {
                hits.add(Rect::new(x, area.y, 3, 1), hit);
            }
            x += 3;
        }
    }

    let inner_right = area.right() - PAD_X;
    if shelf.list.is_empty() {
        put(buf, area.x + PAD_X, area.y + 1, EMPTY, ctx.theme.muted, inner_right);
        return Some(area);
    }
    let shown = shelf.list.iter().enumerate().skip(first).take(count);
    let mut x = area.x + PAD_X;
    for (index, shot) in shown {
        let place = Rect::new(x, area.y + 1, PICTURE_WIDTH, PICTURE_HEIGHT + 2);
        draw_screenshot(shelf, shot, place, Hit::Screenshot(index), buf, ctx);
        hits.add(place, Hit::Screenshot(index));
        x += PICTURE_WIDTH + GAP;
    }
    Some(area)
}

/// A screenshot in `place`: its picture, and below it how long ago it was
/// taken, ticked once pasted.
fn draw_screenshot(
    shelf: &Shelf,
    shot: &Screenshot,
    place: Rect,
    hit: Hit,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let hovered = ctx.hovered(hit);
    let picture = Rect { y: place.y + 1, height: PICTURE_HEIGHT, ..place };
    let centered = |text: &str, style: Style, buf: &mut Buffer| {
        let x = picture.x + picture.width.saturating_sub(text_width(text)) / 2;
        put(buf, x, picture.y + picture.height / 2, text, style, picture.right());
    };
    match shelf.thumbnails.get(&shot.path) {
        Some(Thumbnail::Ready(protocol)) => thumbnails::render(protocol, picture, buf),
        Some(Thumbnail::Failed) => centered("No preview", ctx.theme.muted, buf),
        Some(Thumbnail::Loading) | None => centered("…", ctx.theme.muted, buf),
    }
    let taken = shot.taken.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let when = ago(ctx.now, taken);
    let pasted = shelf.pasted.contains(&shot.path);
    let (caption, style) = match (hovered, pasted) {
        (true, _) => ("Click to paste".to_owned(), Style::new().fg(ctx.theme.accent)),
        (false, true) => (format!("✓ Pasted · {when}"), Style::new().fg(ctx.theme.accent)),
        (false, false) => (when, ctx.theme.muted),
    };
    let caption_y = picture.bottom();
    let x = place.x + place.width.saturating_sub(text_width(&caption)) / 2;
    put(buf, x, caption_y, &caption, style, place.right());
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    fn shot(name: &str) -> Screenshot {
        Screenshot { path: PathBuf::from(format!("/p/{name}.png")), taken: SystemTime::now() }
    }

    fn shelf() -> Shelf {
        Shelf::new(Picker::halfblocks())
    }

    #[tokio::test]
    async fn a_new_screenshot_does_not_open_the_shelf() {
        let mut shelf = shelf();
        shelf.update(Arc::new(vec![shot("a")]));
        assert!(!shelf.shown());
        assert_eq!(shelf.unseen(), 1);
        shelf.toggle();
        shelf.update(Arc::new(vec![shot("b"), shelf.list[0].clone()]));
        assert!(shelf.shown());
        shelf.toggle();
        assert!(!shelf.shown());
    }

    #[tokio::test]
    async fn screenshots_taken_while_hidden_are_counted_until_it_shows() {
        let mut shelf = shelf();
        let (a, b, c) = (shot("a"), shot("b"), shot("c"));
        shelf.update(Arc::new(vec![a.clone()]));
        shelf.update(Arc::new(vec![b.clone(), a.clone()]));
        assert_eq!(shelf.unseen(), 2);
        // One taken off the list leaves fewer to count.
        shelf.update(Arc::new(vec![b.clone()]));
        assert_eq!(shelf.unseen(), 1);
        shelf.toggle();
        assert_eq!(shelf.unseen(), 0);
        // Taken while it shows: seen.
        shelf.update(Arc::new(vec![c.clone(), b.clone()]));
        shelf.toggle();
        assert_eq!(shelf.unseen(), 0);
        shelf.update(Arc::new(Vec::new()));
        assert_eq!(shelf.unseen(), 0);
    }

    #[tokio::test]
    async fn pasted_marks_go_with_their_screenshot() {
        let mut shelf = shelf();
        let (a, b) = (shot("a"), shot("b"));
        shelf.update(Arc::new(vec![a.clone(), b.clone()]));
        shelf.mark_pasted(a.path.clone());
        shelf.mark_pasted(b.path.clone());
        shelf.update(Arc::new(vec![b.clone()]));
        assert_eq!(shelf.pasted, HashSet::from([b.path]));
    }

    #[test]
    fn the_shelf_sits_at_the_bottom_right_and_takes_what_fits() {
        let mut shelf = shelf();
        let within = Rect::new(10, 5, 100, 40);
        assert_eq!(shelf.area(within), None, "hidden");
        shelf.shown = true;
        let empty = shelf.area(within).unwrap();
        assert_eq!((empty.right(), empty.bottom(), empty.height), (109, 45, 3));
        shelf.list = Arc::new((0..9).map(|i| shot(&i.to_string())).collect());
        let full = shelf.area(within).unwrap();
        // Three pictures of 24 with two gaps of 2, and the padding.
        assert_eq!(Shelf::fitting(99), 3);
        assert_eq!(full.width, 3 * 24 + 2 * 2 + 4);
        assert_eq!((full.right(), full.bottom()), (109, 45));
        assert_eq!(shelf.area(Rect::new(0, 0, 20, 40)), None, "no room");
    }

    #[tokio::test]
    async fn more_than_fit_scroll_and_a_new_one_goes_back_to_the_start() {
        let mut shelf = shelf();
        let within = Rect::new(0, 0, 100, 40);
        let list: Vec<_> = (0..8).map(|i| shot(&i.to_string())).collect();
        shelf.update(Arc::new(list.clone()));
        assert_eq!(shelf.window(within), (0, 3));
        shelf.scroll(-1, within);
        assert_eq!(shelf.window(within), (0, 3), "nothing newer");
        shelf.scroll(2, within);
        assert_eq!(shelf.window(within), (2, 3));
        shelf.scroll(10, within);
        assert_eq!(shelf.window(within), (5, 3), "stops at the oldest");
        // Fewer screenshots, or more room, show the last ones still.
        shelf.update(Arc::new(list[..6].to_vec()));
        assert_eq!(shelf.window(within), (3, 3));
        assert_eq!(shelf.window(Rect::new(0, 0, 200, 40)), (0, 6));
        // A new one shows from the start again.
        let mut newer = vec![shot("new")];
        newer.extend(list[..6].iter().cloned());
        shelf.update(Arc::new(newer));
        assert_eq!(shelf.window(within), (0, 3));
    }
}
