//! Pictures drawn with text, for terminals that show no images: each cell
//! is a sextant, a character of 2 × 3 blocks, with the two colors that
//! fit its six pixels best. Three times the detail of half blocks, and
//! drawn by the terminals themselves (VTE, kitty, Ghostty, `WezTerm`)
//! rather than taken from the font.

use image::{DynamicImage, RgbImage, imageops::FilterType};
use ratatui::{buffer::Buffer, layout::Rect, style::Color};

/// A picture in cells: each a character, the color of its blocks and the
/// color around them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sextants {
    pub width: u16,
    pub height: u16,
    cells: Vec<(char, Color, Color)>,
}

impl Sextants {
    /// `image` as large as fits in `columns` × `rows` cells of `cell`
    /// pixels, keeping its shape.
    #[must_use]
    pub fn new(image: &DynamicImage, columns: u16, rows: u16, cell: (u16, u16)) -> Self {
        let (cell_w, cell_h) = (f64::from(cell.0.max(1)), f64::from(cell.1.max(1)));
        let (box_w, box_h) = (f64::from(columns) * cell_w, f64::from(rows) * cell_h);
        let (image_w, image_h) =
            (f64::from(image.width().max(1)), f64::from(image.height().max(1)));
        let scale = (box_w / image_w).min(box_h / image_h);
        // In blocks, which are half a cell wide and a third of one tall;
        // whole cells, so every block has a pixel.
        let to_cells = |pixels: f64, cell: f64, per_cell: f64, most: u16| {
            let blocks = (pixels * scale / (cell / per_cell)).round();
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
            let cells = (blocks / per_cell).ceil().clamp(1.0, f64::from(most)) as u16;
            cells
        };
        let width = to_cells(image_w, cell_w, 2.0, columns);
        let height = to_cells(image_h, cell_h, 3.0, rows);
        let pixels = image
            .resize_exact(u32::from(width) * 2, u32::from(height) * 3, FilterType::CatmullRom)
            .to_rgb8();
        let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
        for row in 0..u32::from(height) {
            for column in 0..u32::from(width) {
                cells.push(cell_at(&pixels, column * 2, row * 3));
            }
        }
        Self { width, height, cells }
    }

    /// Draws the picture from the top left of `area`, cut to it.
    pub fn render(&self, area: Rect, buf: &mut Buffer) {
        for (index, (symbol, fg, bg)) in self.cells.iter().enumerate() {
            let index = u16::try_from(index).unwrap_or(u16::MAX);
            let (x, y) = (index % self.width.max(1), index / self.width.max(1));
            if x >= area.width || y >= area.height {
                continue;
            }
            if let Some(cell) = buf.cell_mut((area.x + x, area.y + y)) {
                cell.set_char(*symbol).set_fg(*fg).set_bg(*bg);
            }
        }
    }
}

type Rgb = [u8; 3];

/// The cell whose blocks start at pixel (`x`, `y`): its six pixels split
/// into the two groups of the most different colors, each drawn in its
/// average.
fn cell_at(pixels: &RgbImage, x: u32, y: u32) -> (char, Color, Color) {
    // Left to right, top to bottom: the order of a sextant's bits.
    const OFFSETS: [(u32, u32); 6] = [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)];
    let block: [Rgb; 6] = OFFSETS.map(|(dx, dy)| pixels.get_pixel(x + dx, y + dy).0);
    // The two most different pixels seed the groups; one round of
    // averaging settles them.
    let mut seeds = (block[0], block[0]);
    let mut widest = 0;
    for a in 0..6 {
        for b in a + 1..6 {
            let distance = distance(block[a], block[b]);
            if distance > widest {
                widest = distance;
                seeds = (block[a], block[b]);
            }
        }
    }
    let mut bits = split(&block, seeds);
    let (fore, back) = averages(&block, bits);
    bits = split(&block, (fore, back));
    let (fore, back) = averages(&block, bits);
    (symbol(bits), color(fore), color(back))
}

fn distance(a: Rgb, b: Rgb) -> u32 {
    a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(b)).pow(2)).sum()
}

/// Which pixels are nearer to the first color than to the second, as the
/// bits of a sextant.
fn split(block: &[Rgb; 6], (fore, back): (Rgb, Rgb)) -> u8 {
    block
        .iter()
        .enumerate()
        .filter(|(_, pixel)| distance(**pixel, fore) < distance(**pixel, back))
        .fold(0, |bits, (i, _)| bits | 1 << i)
}

/// The average colors of the pixels set in `bits` and of the others; one
/// group's stands in for the other where it is empty.
fn averages(block: &[Rgb; 6], bits: u8) -> (Rgb, Rgb) {
    let average = |set: bool| {
        let chosen: Vec<&Rgb> = block
            .iter()
            .enumerate()
            .filter(|(i, _)| (bits >> i & 1 == 1) == set)
            .map(|(_, p)| p)
            .collect();
        let count = u32::try_from(chosen.len()).ok().filter(|count| *count > 0)?;
        Some(std::array::from_fn(|channel| {
            let sum: u32 = chosen.iter().map(|pixel| u32::from(pixel[channel])).sum();
            u8::try_from(sum / count).unwrap_or(u8::MAX)
        }))
    };
    match (average(true), average(false)) {
        (Some(fore), Some(back)) => (fore, back),
        (Some(only), None) | (None, Some(only)) => (only, only),
        (None, None) => ([0; 3], [0; 3]),
    }
}

/// The character with the blocks `bits` set. Sextants leave out the four
/// patterns other characters have: none, the left or right half, and all.
fn symbol(bits: u8) -> char {
    match bits {
        0 => ' ',
        0b01_0101 => '▌',
        0b10_1010 => '▐',
        0b11_1111 => '█',
        _ => {
            let skipped = u32::from(bits > 0b01_0101) + u32::from(bits > 0b10_1010);
            char::from_u32(0x1FB00 + u32::from(bits) - 1 - skipped).unwrap_or('█')
        }
    }
}

fn color([r, g, b]: Rgb) -> Color {
    Color::Rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_map_to_their_sextants() {
        assert_eq!(symbol(0b00_0001), '\u{1FB00}', "top left");
        assert_eq!(symbol(0b01_0100), '\u{1FB13}', "the last before the left half");
        assert_eq!(symbol(0b01_0110), '\u{1FB14}', "the first after it");
        assert_eq!(symbol(0b11_1110), '\u{1FB3B}', "the last one");
        assert_eq!(symbol(0b01_0101), '▌');
        assert_eq!(symbol(0b10_1010), '▐');
        assert_eq!(symbol(0), ' ');
        assert_eq!(symbol(0b11_1111), '█');
    }

    #[test]
    fn a_cell_takes_the_two_colors_of_its_pixels() {
        // The top row white, the rest black.
        let mut pixels = RgbImage::new(2, 3);
        for (x, y, pixel) in pixels.enumerate_pixels_mut() {
            *pixel = image::Rgb(if y == 0 { [255; 3] } else { [0; 3] });
            let _ = x;
        }
        let (symbol, fore, back) = cell_at(&pixels, 0, 0);
        let light = Color::Rgb(255, 255, 255);
        let dark = Color::Rgb(0, 0, 0);
        // Either color may come first; the blocks follow it.
        assert!(
            (symbol == '\u{1FB02}' && fore == light && back == dark)
                || (symbol == '\u{1FB39}' && fore == dark && back == light),
            "{symbol:?} {fore:?} {back:?}"
        );
    }

    #[test]
    fn pictures_keep_their_shape_in_the_cells_given() {
        let wide = DynamicImage::new_rgb8(1600, 900);
        // Cells twice as tall as wide: 24 columns hold 16:9 in 7 rows.
        let picture = Sextants::new(&wide, 24, 7, (10, 20));
        assert_eq!((picture.width, picture.height), (24, 7));
        let tall = DynamicImage::new_rgb8(900, 1600);
        let picture = Sextants::new(&tall, 24, 7, (10, 20));
        assert_eq!(picture.height, 7);
        assert!(picture.width < 24 / 2, "{}", picture.width);
    }
}
