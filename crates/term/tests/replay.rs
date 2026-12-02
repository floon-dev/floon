//! Replays recorded program output through the emulator and compares the
//! resulting screens with reviewed snapshots (see `recordings/README.md`).

use std::{fmt::Write, path::Path};

use term::{Cell, CellWidth, Emulator, GhosttyEmulator, GridSize, Screen};

#[test]
fn recordings_render_as_reviewed() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recordings");
    let mut recordings: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "bin"))
        .collect();
    recordings.sort();
    assert!(!recordings.is_empty(), "no recordings in {}", dir.display());

    for path in recordings {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let (name, size) = stem.rsplit_once('.').expect("NAME.COLSxROWS.bin");
        let (cols, rows) = size.split_once('x').expect("COLSxROWS");
        let size = GridSize::new(cols.parse().unwrap(), rows.parse().unwrap());

        let mut emulator = GhosttyEmulator::new(size).unwrap();
        emulator.feed(&std::fs::read(&path).unwrap(), &mut Vec::new());
        let screen = emulator.snapshot().unwrap().expect("recording changes the screen");
        insta::assert_snapshot!(name, describe(&screen));
    }
}

/// Text of the screen followed by every styled run, one per line.
fn describe(screen: &Screen) -> String {
    let mut out = String::new();
    for row in screen.rows() {
        let text: String =
            row.iter().filter(|c| c.width != CellWidth::Spacer).map(symbol).collect();
        writeln!(out, "|{}", text.trim_end()).unwrap();
    }
    if let Some(cursor) = screen.cursor() {
        writeln!(out, "cursor {},{}", cursor.x, cursor.y).unwrap();
    }
    for (y, row) in screen.rows().enumerate() {
        let mut x = 0;
        while x < row.len() {
            let style = |c: &Cell| (c.fg, c.bg, c.attrs);
            let start = x;
            while x < row.len() && style(&row[x]) == style(&row[start]) {
                x += 1;
            }
            let cell = &row[start];
            if style(cell) != style(&Cell::default()) {
                writeln!(
                    out,
                    "style {y}:{start}..{x} fg={:?} bg={:?} {:?}",
                    cell.fg, cell.bg, cell.attrs
                )
                .unwrap();
            }
        }
    }
    out
}

fn symbol(cell: &Cell) -> &str {
    if cell.symbol.is_empty() { " " } else { &cell.symbol }
}
