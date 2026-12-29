//! What the agents' handlers share to find the user's prompts on their
//! screens. How a prompt looks is each agent's own, in its folder.

use term::{Attrs, Cell, Color, PromptRows, Screen};

/// The cell in `column` of `row`; an empty one outside the screen.
pub(super) fn cell(screen: &Screen, column: usize, row: u16) -> Cell {
    screen.row(row).and_then(|cells| cells.get(column)).cloned().unwrap_or_default()
}

/// Whether nothing shows in a cell.
pub(super) fn is_blank(cell: &Cell) -> bool {
    cell.symbol.trim().is_empty()
}

/// The first row of what an agent keeps below its answers: the row above
/// the field to write in, in which it says how to get back to the end. The
/// field is between two lines across the screen, at its bottom.
pub(super) fn above_field(screen: &Screen) -> u16 {
    let end = screen.size().rows;
    let last = usize::from(screen.size().cols.saturating_sub(1));
    let is_line = |row: &u16| [0, last].iter().all(|at| cell(screen, *at, *row).symbol == "─");
    let mut lines = (0..end).rev().filter(is_line);
    let below = lines.next();
    lines.next().or(below).map_or(end, |line| line.saturating_sub(1))
}

/// Whether a cell has a background of its own, as prompts do.
pub(super) fn is_shaded(cell: &Cell) -> bool {
    cell.bg != Color::Default && !cell.attrs.contains(Attrs::INVERSE)
}

/// The blocks of rows on `screen` that begin where `begins` says so, and
/// go on through each row that `goes_on` with the first one.
pub(super) fn blocks(
    screen: &Screen,
    begins: impl Fn(u16) -> bool,
    goes_on: impl Fn(u16, u16) -> bool,
) -> Vec<PromptRows> {
    let end = screen.size().rows;
    let mut found = Vec::new();
    let mut row = 0;
    while row < end {
        if !begins(row) {
            row += 1;
            continue;
        }
        let after = (row + 1..end).find(|next| !goes_on(row, *next)).unwrap_or(end);
        found.push(PromptRows { row, rows: after - row, cut: false });
        row = after;
    }
    found
}

/// Screens for the tests of the handlers, drawn as a program would.
#[cfg(test)]
pub(super) mod drawn {
    use term::{Emulator, GhosttyEmulator, GridSize, Screen};

    /// The screen of 40 columns and 12 rows after `rows`, with their escape
    /// sequences.
    pub(crate) fn screen(rows: &[&str]) -> Screen {
        let mut emulator = GhosttyEmulator::new(GridSize::new(40, 12)).unwrap();
        emulator.feed(rows.join("\r\n").as_bytes(), &mut Vec::new());
        emulator.snapshot().unwrap().unwrap()
    }

    /// Where the prompts are, as (first row, rows).
    pub(crate) fn found(program: &dyn term::Prompts, screen: &Screen) -> Vec<(u16, u16)> {
        program.find(screen).iter().map(|prompt| (prompt.row, prompt.rows)).collect()
    }
}
