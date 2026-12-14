//! A terminal screen as it travels to a client in another process: the
//! rows that changed since the last one sent, each as runs of text in one
//! style, rather than every cell on its own. A full screen of a shell is a
//! few kilobytes; a typed key changes a row or two.

use screen::{Attrs, Cell, CellWidth, Color, Cursor, GridSize, Screen, ScreenInfo};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// What changed on a screen, or all of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScreenUpdate {
    pub cols: u16,
    pub rows: u16,
    /// Whether `lines` holds every row, as for the first screen of a pane
    /// or a new size; else only the rows that changed, the others staying
    /// as they were.
    pub full: bool,
    pub lines: Vec<Line>,
    pub cursor: Option<Cursor>,
    pub info: ScreenInfo,
}

/// A row of the screen, from its left edge. Columns after the last run are
/// blank in the default colors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Line {
    pub y: u16,
    pub runs: Vec<Run>,
}

/// Neighbouring cells of one style. `text` takes `width` columns, from
/// column `x`; a wide character takes two of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Run {
    pub x: u16,
    pub width: u16,
    pub text: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub fg: Color,
    #[serde(default, skip_serializing_if = "is_default")]
    pub bg: Color,
    #[serde(default, skip_serializing_if = "Attrs::is_empty")]
    pub attrs: Attrs,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes a reference")]
fn is_default(color: &Color) -> bool {
    *color == Color::Default
}

impl ScreenUpdate {
    /// What changed from `previous`, the screen the client has, to `next`;
    /// all of `next` without one, or when the size changed. `None` when
    /// nothing changed.
    #[must_use]
    pub fn between(previous: Option<&Screen>, next: &Screen) -> Option<Self> {
        let size = next.size();
        let previous = previous.filter(|previous| {
            let old = previous.size();
            (old.cols, old.rows) == (size.cols, size.rows)
        });
        let lines: Vec<Line> = (0..size.rows)
            .filter_map(|y| {
                let row = next.row(y)?;
                let same =
                    previous.and_then(|previous| previous.row(y)).is_some_and(|old| old == row);
                (!same).then(|| Line { y, runs: runs(row) })
            })
            .collect();
        let unchanged = previous.is_some_and(|previous| {
            lines.is_empty() && previous.cursor() == next.cursor() && previous.info() == next.info()
        });
        (!unchanged).then(|| Self {
            cols: size.cols,
            rows: size.rows,
            full: previous.is_none(),
            lines,
            cursor: next.cursor(),
            info: next.info().clone(),
        })
    }
}

impl ScreenUpdate {
    /// The screen it makes of `previous`, the one the client has: the
    /// rows sent in place of theirs. A row not sent stays; with `full`, or
    /// another size, there is none to keep.
    #[must_use]
    pub fn apply(&self, previous: Option<&Screen>) -> Screen {
        let size = GridSize::new(self.cols, self.rows).clamped();
        let (cols, rows) = (usize::from(size.cols), usize::from(size.rows));
        let mut cells: Vec<Cell> = match previous {
            Some(previous)
                if !self.full
                    && (previous.size().cols, previous.size().rows) == (size.cols, size.rows) =>
            {
                previous.rows().flatten().cloned().collect()
            }
            _ => vec![Cell::default(); cols * rows],
        };
        for line in &self.lines {
            let y = usize::from(line.y);
            if y >= rows {
                continue;
            }
            let row = &mut cells[y * cols..(y + 1) * cols];
            row.fill(Cell::default());
            for run in &line.runs {
                let mut x = usize::from(run.x);
                for symbol in run.text.graphemes(true) {
                    let wide = symbol.width() > 1;
                    if x + usize::from(wide) >= cols {
                        break;
                    }
                    let width = if wide { CellWidth::Wide } else { CellWidth::Narrow };
                    let symbol = if symbol == " " { "" } else { symbol };
                    row[x] = Cell {
                        symbol: symbol.into(),
                        width,
                        fg: run.fg,
                        bg: run.bg,
                        attrs: run.attrs,
                    };
                    if wide {
                        row[x + 1] = Cell {
                            width: CellWidth::Spacer,
                            fg: run.fg,
                            bg: run.bg,
                            attrs: run.attrs,
                            ..Cell::default()
                        };
                    }
                    x += 1 + usize::from(wide);
                }
            }
        }
        let cursor = self.cursor.filter(|cursor| cursor.x < size.cols && cursor.y < size.rows);
        Screen::new(size, cells, cursor, self.info.clone())
    }
}

/// The runs of a row: cells of one style joined, the blank default cells
/// at its end left out.
fn runs(row: &[Cell]) -> Vec<Run> {
    let end = row.iter().rposition(|cell| !is_blank(cell)).map_or(0, |last| last + 1);
    let mut runs: Vec<Run> = Vec::new();
    for (x, cell) in row[..end].iter().enumerate() {
        if cell.width == CellWidth::Spacer {
            // The second half of a wide character, which its run counts.
            if let Some(run) = runs.last_mut() {
                run.width += 1;
            }
            continue;
        }
        let symbol = if cell.symbol.is_empty() { " " } else { cell.symbol.as_str() };
        match runs.last_mut() {
            Some(run) if (run.fg, run.bg, run.attrs) == (cell.fg, cell.bg, cell.attrs) => {
                run.text.push_str(symbol);
                run.width += 1;
            }
            _ => runs.push(Run {
                x: u16::try_from(x).unwrap_or(u16::MAX),
                width: 1,
                text: symbol.to_owned(),
                fg: cell.fg,
                bg: cell.bg,
                attrs: cell.attrs,
            }),
        }
    }
    runs
}

/// A cell that shows nothing: no text, in the default colors.
fn is_blank(cell: &Cell) -> bool {
    // The second half of a wide character belongs to it.
    cell.width != CellWidth::Spacer
        && (cell.symbol.is_empty() || cell.symbol == " ")
        && cell.bg == Color::Default
        && !cell.attrs.intersects(Attrs::INVERSE | Attrs::UNDERLINE | Attrs::STRIKETHROUGH)
}

#[cfg(test)]
mod tests {
    use screen::{GridSize, ScreenInfo};

    use super::*;

    fn screen(lines: &[&str], cols: u16) -> Screen {
        let size = GridSize::new(cols, u16::try_from(lines.len()).unwrap());
        let mut cells = Vec::new();
        for line in lines {
            let mut row: Vec<Cell> = line
                .chars()
                .map(|c| Cell { symbol: c.to_string().into(), ..Cell::default() })
                .collect();
            row.resize(usize::from(cols), Cell::default());
            cells.extend(row);
        }
        Screen::new(size, cells, None, ScreenInfo::default())
    }

    fn text(line: &Line) -> String {
        line.runs.iter().map(|run| run.text.as_str()).collect()
    }

    #[test]
    fn a_first_screen_is_sent_whole_in_runs() {
        let next = screen(&["$ ls", "", "a  b"], 20);
        let update = ScreenUpdate::between(None, &next).unwrap();
        assert!(update.full);
        let texts: Vec<String> = update.lines.iter().map(text).collect();
        // Blank ends are left out; a row of one style is one run.
        assert_eq!(texts, ["$ ls", "", "a  b"]);
        assert_eq!(update.lines[0].runs.len(), 1);
    }

    #[test]
    fn only_rows_that_changed_are_sent() {
        let before = screen(&["$ ls", "a", "$ "], 20);
        let after = screen(&["$ ls", "a", "$ g"], 20);
        let update = ScreenUpdate::between(Some(&before), &after).unwrap();
        assert!(!update.full);
        assert_eq!(update.lines.len(), 1);
        assert_eq!((update.lines[0].y, text(&update.lines[0])), (2, "$ g".to_owned()));
        assert_eq!(ScreenUpdate::between(Some(&after), &after), None);
        // Another size sends all again.
        let wider = screen(&["$ ls", "a", "$ g"], 30);
        assert!(ScreenUpdate::between(Some(&after), &wider).unwrap().full);
    }

    #[test]
    fn styles_split_runs_and_wide_characters_take_two_columns() {
        let mut next = screen(&["ab", ""], 10);
        let bold = Cell { symbol: "c".into(), attrs: Attrs::BOLD, ..Cell::default() };
        let wide = Cell { symbol: "界".into(), width: CellWidth::Wide, ..Cell::default() };
        let spacer = Cell { width: CellWidth::Spacer, ..Cell::default() };
        let mut cells: Vec<Cell> = next.rows().flatten().cloned().collect();
        cells[2] = bold;
        cells[3] = wide;
        cells[4] = spacer;
        next = Screen::new(next.size(), cells, None, ScreenInfo::default());
        let update = ScreenUpdate::between(None, &next).unwrap();
        let runs = &update.lines[0].runs;
        assert_eq!(runs.len(), 3);
        assert_eq!((runs[1].x, runs[1].text.as_str()), (2, "c"));
        assert_eq!((runs[2].x, runs[2].width, runs[2].text.as_str()), (3, 2, "界"));
    }

    #[test]
    fn a_client_makes_the_same_screen_of_the_updates() {
        let mut first = screen(&["$ ls", "", "a  b"], 12);
        let bold = Cell { symbol: "c".into(), attrs: Attrs::BOLD, ..Cell::default() };
        let wide = Cell { symbol: "界".into(), width: CellWidth::Wide, ..Cell::default() };
        let spacer = Cell { width: CellWidth::Spacer, ..Cell::default() };
        let mut cells: Vec<Cell> = first.rows().flatten().cloned().collect();
        cells[12 + 1] = bold;
        cells[12 + 2] = wide;
        cells[12 + 3] = spacer;
        first = Screen::new(first.size(), cells, None, ScreenInfo::default());
        let client = ScreenUpdate::between(None, &first).unwrap().apply(None);
        assert_eq!(texts(&client), texts(&first));
        assert_eq!(client.row(1).unwrap()[1].attrs, Attrs::BOLD);
        assert_eq!(client.row(1).unwrap()[2].width, CellWidth::Wide);
        assert_eq!(client.row(1).unwrap()[3].width, CellWidth::Spacer);

        // A row that changed, the others kept.
        let mut cells: Vec<Cell> = first.rows().flatten().cloned().collect();
        cells[24 + 6] = Cell { symbol: "c".into(), ..Cell::default() };
        let next = Screen::new(first.size(), cells, None, ScreenInfo::default());
        let update = ScreenUpdate::between(Some(&first), &next).unwrap();
        assert_eq!(update.lines.len(), 1);
        let client = update.apply(Some(&client));
        assert_eq!(texts(&client)[2], "a  b  c");
        assert_eq!(client.row(1).unwrap()[2].symbol, "界");
    }

    fn texts(screen: &Screen) -> Vec<String> {
        screen
            .rows()
            .map(|row| {
                let text: String = row
                    .iter()
                    .filter(|cell| cell.width != CellWidth::Spacer)
                    .map(|cell| if cell.symbol.is_empty() { " " } else { cell.symbol.as_str() })
                    .collect();
                text.trim_end().to_owned()
            })
            .collect()
    }

    #[test]
    fn a_screen_is_much_smaller_than_its_cells() {
        let lines: Vec<String> = (0..40).map(|n| format!("line {n}: some output here")).collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let next = screen(&lines, 120);
        let cells = serde_json::to_string(&next).unwrap().len();
        let update = serde_json::to_string(&ScreenUpdate::between(None, &next).unwrap()).unwrap();
        assert!(update.len() * 20 < cells, "{} bytes, cells {cells}", update.len());
    }
}
