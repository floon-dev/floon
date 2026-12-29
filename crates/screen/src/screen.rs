//! Backend-independent screen snapshot.
//!
//! These types are plain data: renderers, tests and (later) the network
//! protocol use them without knowing which emulator produced them.

use compact_str::CompactString;
use serde::{Deserialize, Serialize};

/// Size of a terminal grid in cells, plus the pixel size of one cell
/// (needed for image protocols and size reports; `0` means unknown).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width_px: u16,
    pub cell_height_px: u16,
}

impl GridSize {
    #[must_use]
    pub const fn new(cols: u16, rows: u16) -> Self {
        Self { cols, rows, cell_width_px: 0, cell_height_px: 0 }
    }

    /// A grid has to contain at least one cell.
    #[must_use]
    pub const fn clamped(self) -> Self {
        Self {
            cols: if self.cols == 0 { 1 } else { self.cols },
            rows: if self.rows == 0 { 1 } else { self.rows },
            ..self
        }
    }
}

/// A cell color. `Default` and `Indexed` stay symbolic so that the renderer
/// can apply the theme of the outer terminal or of the pane.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    #[default]
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

bitflags::bitflags! {
    /// Text attributes of a cell.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Attrs: u16 {
        const BOLD = 1 << 0;
        const FAINT = 1 << 1;
        const ITALIC = 1 << 2;
        const UNDERLINE = 1 << 3;
        const BLINK = 1 << 4;
        const INVERSE = 1 << 5;
        const INVISIBLE = 1 << 6;
        const STRIKETHROUGH = 1 << 7;
    }
}

/// How many columns a cell occupies.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CellWidth {
    #[default]
    Narrow,
    /// First half of a double-width character.
    Wide,
    /// Second half of a double-width character; must not be drawn.
    Spacer,
}

/// One grid cell.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Cell {
    /// Grapheme cluster; empty for a blank cell.
    #[schemars(with = "String")]
    pub symbol: CompactString,
    pub width: CellWidth,
    pub fg: Color,
    pub bg: Color,
    pub attrs: Attrs,
}

/// Cursor shape requested by the running program.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    #[default]
    Block,
    Bar,
    Underline,
}

/// Visible cursor in viewport coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub shape: CursorShape,
    pub blinking: bool,
}

/// State of the running program that matters to the user interface.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScreenInfo {
    /// Window title set by the program (OSC 0/2); empty if none.
    pub title: String,
    /// The program wants mouse events.
    pub mouse_tracking: bool,
    /// The program uses the alternate screen (full-screen applications).
    pub alternate_screen: bool,
    /// Where the viewport is in the scrollback.
    pub scroll: ScrollPosition,
    /// Where the user's prompts show, from the top, while a coding agent
    /// runs in the terminal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompts: Vec<PromptRows>,
    /// The prompt, or the heading in an answer, that the user was taken to
    /// last, until they do something else there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_to: Option<PromptRows>,
    /// The way to a prompt takes long: until it is there, the screen stays as
    /// it was, and `agent.stop_seeking` ends it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seeking: bool,
}

/// The rows a prompt takes on the screen, as far as they show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PromptRows {
    /// Its first one.
    pub row: u16,
    /// How many there are.
    pub rows: u16,
    /// It begins above the screen: only the rest of it shows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

/// Position of the viewport within the scrollback, in rows.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct ScrollPosition {
    /// Rows of history plus the screen.
    pub total: u64,
    /// First visible row.
    pub offset: u64,
    /// Visible rows.
    pub visible: u64,
}

impl ScrollPosition {
    /// There is history to scroll through.
    #[must_use]
    pub fn scrollable(&self) -> bool {
        self.total > self.visible
    }

    /// The viewport shows history instead of the live screen.
    #[must_use]
    pub fn scrolled_back(&self) -> bool {
        self.offset + self.visible < self.total
    }
}

/// Immutable snapshot of the visible terminal viewport.
///
/// Read from elsewhere (another process), it is checked: one cell for each
/// of `cols × rows`, neither of them 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(try_from = "ScreenData")]
pub struct Screen {
    size: GridSize,
    cells: Vec<Cell>,
    cursor: Option<Cursor>,
    info: ScreenInfo,
}

/// A [`Screen`] as read, before it is checked.
#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(rename = "Screen")]
struct ScreenData {
    size: GridSize,
    cells: Vec<Cell>,
    cursor: Option<Cursor>,
    info: ScreenInfo,
}

impl TryFrom<ScreenData> for Screen {
    type Error = String;

    fn try_from(data: ScreenData) -> Result<Self, Self::Error> {
        let GridSize { cols, rows, .. } = data.size;
        let expected = usize::from(cols) * usize::from(rows);
        if cols == 0 || rows == 0 || data.cells.len() != expected {
            return Err(format!("{} cells for a screen of {cols} × {rows}", data.cells.len()));
        }
        Ok(Self { size: data.size, cells: data.cells, cursor: data.cursor, info: data.info })
    }
}

impl Screen {
    /// An empty screen of the given size.
    #[must_use]
    pub fn blank(size: GridSize) -> Self {
        let size = size.clamped();
        let len = usize::from(size.cols) * usize::from(size.rows);
        Self { size, cells: vec![Cell::default(); len], cursor: None, info: ScreenInfo::default() }
    }

    /// Builds a screen from row-major cells.
    ///
    /// # Panics
    /// If `cells` does not contain exactly `cols × rows` entries.
    #[must_use]
    pub fn new(size: GridSize, cells: Vec<Cell>, cursor: Option<Cursor>, info: ScreenInfo) -> Self {
        assert_eq!(cells.len(), usize::from(size.cols) * usize::from(size.rows));
        Self { size, cells, cursor, info }
    }

    #[must_use]
    pub fn size(&self) -> GridSize {
        self.size
    }

    #[must_use]
    pub fn cursor(&self) -> Option<Cursor> {
        self.cursor
    }

    #[must_use]
    pub fn info(&self) -> &ScreenInfo {
        &self.info
    }

    /// The same screen with the user's prompts in these rows.
    #[must_use]
    pub fn with_prompts(mut self, prompts: Vec<PromptRows>) -> Self {
        self.info.prompts = prompts;
        self
    }

    /// The same screen, where the user was taken to these rows.
    #[must_use]
    pub fn with_taken_to(mut self, rows: Option<PromptRows>) -> Self {
        self.info.taken_to = rows;
        self
    }

    /// The same screen, where a prompt is sought that takes long to get to,
    /// or none is.
    #[must_use]
    pub fn with_seeking(mut self, seeking: bool) -> Self {
        self.info.seeking = seeking;
        self
    }

    /// Cells of one row, or `None` outside the grid.
    #[must_use]
    pub fn row(&self, y: u16) -> Option<&[Cell]> {
        if y >= self.size.rows {
            return None;
        }
        let cols = usize::from(self.size.cols);
        let start = usize::from(y) * cols;
        Some(&self.cells[start..start + cols])
    }

    /// Iterates over all rows from top to bottom.
    pub fn rows(&self) -> impl Iterator<Item = &[Cell]> {
        self.cells.chunks_exact(usize::from(self.size.cols))
    }

    /// Text of a rectangular-by-line selection between two cells
    /// (inclusive, in reading order). Trailing blanks of each line are
    /// dropped and lines are joined with `\n`.
    #[must_use]
    pub fn text_between(&self, from: (u16, u16), to: (u16, u16)) -> String {
        let (start, end) = if (from.1, from.0) <= (to.1, to.0) { (from, to) } else { (to, from) };
        let mut lines = Vec::new();
        for y in start.1..=end.1.min(self.size.rows.saturating_sub(1)) {
            let Some(row) = self.row(y) else { break };
            let first = if y == start.1 { usize::from(start.0) } else { 0 };
            let last = if y == end.1 { usize::from(end.0) } else { row.len().saturating_sub(1) };
            let line: String = row
                .iter()
                .enumerate()
                .filter(|(x, cell)| *x >= first && *x <= last && cell.width != CellWidth::Spacer)
                .map(|(_, cell)| if cell.symbol.is_empty() { " " } else { cell.symbol.as_str() })
                .collect();
            lines.push(line.trim_end().to_owned());
        }
        lines.join("\n")
    }
}

/// An RGB color.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parses `#rrggbb`.
    #[must_use]
    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.strip_prefix('#')?;
        if hex.len() != 6 {
            return None;
        }
        let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        Some(Self::new(channel(0)?, channel(2)?, channel(4)?))
    }
}

/// Colors of a terminal theme: default foreground/background, cursor and the
/// 16 ANSI colors. Programs see these when they query the terminal colors.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TerminalColors {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Option<Rgb>,
    pub ansi: [Rgb; 16],
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(lines: &[&str]) -> Screen {
        let cols = lines.iter().map(|l| l.len()).max().unwrap_or(1);
        let size = GridSize::new(u16::try_from(cols).unwrap(), u16::try_from(lines.len()).unwrap());
        let cells = lines
            .iter()
            .flat_map(|line| {
                let mut row: Vec<Cell> = line
                    .chars()
                    .map(|c| Cell { symbol: c.to_string().into(), ..Cell::default() })
                    .collect();
                row.resize(cols, Cell::default());
                row
            })
            .collect();
        Screen::new(size, cells, None, ScreenInfo::default())
    }

    #[test]
    fn text_between_spans_lines_in_reading_order() {
        let s = screen(&["hello  ", "world"]);
        assert_eq!(s.text_between((4, 1), (1, 0)), "ello\nworld");
    }

    #[test]
    fn parses_hex_colors() {
        assert_eq!(Rgb::from_hex("#0a0B0c"), Some(Rgb::new(10, 11, 12)));
        assert_eq!(Rgb::from_hex("0a0b0c"), None);
    }
}
