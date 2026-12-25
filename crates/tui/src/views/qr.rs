//! QR codes drawn in the terminal, for a phone's camera.

use qrcode::{Color as Module, EcLevel, QrCode};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier},
};

/// Modules of white around the code, which cameras need to find it.
const QUIET: usize = 2;

/// The code's colors: dark on light, as cameras expect, whatever the
/// terminal's theme.
const DARK: Color = Color::Rgb(0, 0, 0);
const LIGHT: Color = Color::Rgb(255, 255, 255);

/// The code of `text`, if it fits in one.
#[must_use]
pub fn code(text: &str) -> Option<QrCode> {
    QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L).ok()
}

/// Columns and rows the code takes: two modules a row, with half blocks.
#[must_use]
pub fn code_size(code: &QrCode) -> (u16, u16) {
    let modules = u16::try_from(code.width() + 2 * QUIET).unwrap_or(u16::MAX);
    (modules, modules.div_ceil(2))
}

/// Draws the code with half blocks: the upper half of each cell one
/// module, the lower half the one below.
pub fn draw_code(buf: &mut Buffer, code: &QrCode, x: u16, y: u16) {
    let width = code.width();
    let modules = code.to_colors();
    let at = |column: usize, row: usize| -> Color {
        let inside = |n: usize| n >= QUIET && n < width + QUIET;
        if inside(column)
            && inside(row)
            && modules[(row - QUIET) * width + column - QUIET] == Module::Dark
        {
            DARK
        } else {
            LIGHT
        }
    };
    let size = width + 2 * QUIET;
    for (cell_row, row) in (0..size).step_by(2).enumerate() {
        for column in 0..size {
            let (Ok(dx), Ok(dy)) = (u16::try_from(column), u16::try_from(cell_row)) else {
                continue;
            };
            if let Some(cell) = buf.cell_mut((x + dx, y + dy)) {
                cell.set_symbol("▀").set_fg(at(column, row)).set_bg(at(column, row + 1));
                cell.modifier = Modifier::empty();
            }
        }
    }
}

/// The code of `text` as lines to print, colored; none if it does not fit
/// in one.
#[must_use]
pub fn for_print(text: &str) -> Option<Vec<String>> {
    let code = code(text)?;
    let (width, height) = code_size(&code);
    let mut buf = Buffer::empty(Rect::new(0, 0, width, height));
    draw_code(&mut buf, &code, 0, 0);
    let gray = |color| if color == DARK { "0;0;0" } else { "255;255;255" };
    let line = |y| {
        let cells = (0..width).map(|x| &buf[(x, y)]);
        let cells = cells.map(|cell| {
            format!("\x1b[38;2;{};48;2;{}m{}", gray(cell.fg), gray(cell.bg), cell.symbol())
        });
        cells.collect::<String>() + "\x1b[0m"
    };
    Some((0..height).map(line).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_drawn_holds_every_module() {
        let code = QrCode::with_error_correction_level(b"https://floon.dev/pair#1.abc", EcLevel::L)
            .unwrap();
        let (width, height) = code_size(&code);
        let mut buf = Buffer::empty(Rect::new(0, 0, width + 2, height + 2));
        draw_code(&mut buf, &code, 1, 1);
        let modules = code.to_colors();
        let size = code.width();
        for row in 0..size {
            let y = row + QUIET;
            for column in 0..size {
                let x = 1 + u16::try_from(column + QUIET).unwrap();
                let cell = &buf[(x, 1 + u16::try_from(y / 2).unwrap())];
                // Even rows are a cell's upper half, its foreground.
                let drawn = if y.is_multiple_of(2) { cell.fg } else { cell.bg };
                let expected =
                    if modules[row * size + column] == Module::Dark { DARK } else { LIGHT };
                assert_eq!(drawn, expected, "module {column}, {row}");
            }
        }
        // The quiet zone around it is light.
        assert_eq!(buf[(1, 1)].fg, LIGHT);
    }
}
