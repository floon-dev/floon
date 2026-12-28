//! What a database knows of a table, in a dialog: about how many rows it
//! has, counted when asked, and what it takes on disk.

use model::ProjectId;
use protocol::{DatabaseKind, DatabaseRequest, TableDetails};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::{ViewContext, ago, file_size, grouped, put, text_width};
use crate::hit::{Hit, HitMap};

/// Columns its values start at.
const VALUES: u16 = 14;
/// Room for the widest line: a large number, and counting it.
pub const WIDTH: u16 = VALUES + 34;

const COUNT: &str = " Count exactly ";

/// A table, wherever it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableOf {
    pub project: ProjectId,
    pub connection: String,
    pub table: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rows {
    /// Only what the database guesses is known, if it does.
    Guessed,
    Counting,
    Counted(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableInfo {
    of: TableOf,
    kind: DatabaseKind,
    /// None until the database answers.
    details: Option<TableDetails>,
    rows: Rows,
    /// Whether the keys are on counting, and not on the dialog's button.
    pub lit: bool,
}

impl TableInfo {
    #[must_use]
    pub fn new(of: TableOf, kind: DatabaseKind) -> Self {
        Self { of, kind, details: None, rows: Rows::Guessed, lit: false }
    }

    #[must_use]
    pub fn is_of(&self, of: &TableOf) -> bool {
        self.of == *of
    }

    pub fn answered(&mut self, details: TableDetails) {
        self.details = Some(details);
    }

    /// Asks to count the rows, unless they are.
    pub fn count(&mut self) -> Option<(TableOf, DatabaseRequest)> {
        if self.rows != Rows::Guessed {
            return None;
        }
        self.rows = Rows::Counting;
        self.lit = false;
        let of = self.of.clone();
        let request = DatabaseRequest::Count {
            project: of.project,
            connection: of.connection.clone(),
            table: of.table.clone(),
            filter: String::new(),
        };
        Some((of, request))
    }

    pub fn counted(&mut self, rows: u64) {
        self.rows = Rows::Counted(rows);
    }

    /// The database did not answer: what it did not tell stays out, and
    /// the rows can be counted again.
    pub fn failed(&mut self) {
        if self.rows == Rows::Counting {
            self.rows = Rows::Guessed;
        } else {
            self.details.get_or_insert_default();
        }
    }

    /// Goes to counting, or back to the dialog's button.
    pub fn step(&mut self) {
        self.lit = !self.lit && self.rows == Rows::Guessed;
    }

    /// Each line: its name and its value, a blank one between groups. The
    /// lines are the same before the database answers, so that the dialog
    /// keeps its size.
    fn lines(&self, now: u64) -> Vec<Option<(&'static str, String)>> {
        let read = |value: &dyn Fn(&TableDetails) -> Option<String>| match &self.details {
            None => "…".to_owned(),
            Some(details) => value(details).unwrap_or_else(|| "–".to_owned()),
        };
        let rows = match self.rows {
            Rows::Counted(rows) => grouped(rows),
            _ => read(&|details| Some(format!("~{}", grouped(details.rows?)))),
        };
        let all = |details: &TableDetails| Some(details.data? + details.indexes.unwrap_or(0));
        let mut lines = vec![
            Some(("Rows", rows)),
            Some(("Size", read(&|details| all(details).map(file_size)))),
            Some(("  Data", read(&|details| details.data.map(file_size)))),
            Some(("  Indexes", read(&|details| details.indexes.map(file_size)))),
        ];
        // The others don't tell.
        if matches!(self.kind, DatabaseKind::MySql | DatabaseKind::MariaDb) {
            lines.extend([
                None,
                Some(("Engine", read(&|details| details.engine.clone()))),
                Some(("Created", read(&|details| Some(ago(now, details.created?))))),
                Some(("Last change", read(&|details| Some(ago(now, details.changed?))))),
            ]);
        }
        lines
    }

    /// Lines it takes.
    #[must_use]
    pub fn height(&self) -> u16 {
        u16::try_from(self.lines(0).len()).unwrap_or(0)
    }

    pub fn render(&self, area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>, hits: &mut HitMap) {
        let right = area.right();
        for (y, line) in (area.y..area.bottom()).zip(self.lines(ctx.now)) {
            let Some((name, value)) = line else { continue };
            put(buf, area.x, y, name, ctx.theme.muted, right);
            // Of the whole; what it is made of steps back.
            let style = if name.starts_with(' ') {
                ctx.theme.secondary
            } else {
                Style::new().add_modifier(Modifier::BOLD)
            };
            put(buf, area.x + VALUES, y, &value, style, right);
        }
        let hit = Hit::CountTable;
        match self.rows {
            Rows::Counted(_) => {}
            Rows::Counting => {
                let x = right.saturating_sub(text_width("Counting…"));
                put(buf, x, area.y, "Counting…", ctx.theme.muted, right);
            }
            Rows::Guessed => {
                let style = match (self.lit, ctx.hovered(hit)) {
                    (_, true) => ctx.theme.filled_hover(ctx.theme.accent),
                    (true, false) => ctx.theme.selected,
                    (false, false) => ctx.theme.button,
                };
                let x = right.saturating_sub(text_width(COUNT));
                hits.add(put(buf, x, area.y, COUNT, style, right), hit);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(kind: DatabaseKind) -> TableInfo {
        let of =
            TableOf { project: ProjectId::new(), connection: "env".into(), table: "traces".into() };
        TableInfo::new(of, kind)
    }

    fn value(info: &TableInfo, of: &str) -> String {
        let line = info.lines(10_000).into_iter().flatten().find(|(name, _)| name.trim() == of);
        line.expect(of).1
    }

    #[test]
    fn says_what_the_database_knows_and_keeps_its_height() {
        let mut info = info(DatabaseKind::MySql);
        let height = info.height();
        assert_eq!(value(&info, "Size"), "…");
        info.answered(TableDetails {
            rows: Some(6_539_480),
            data: Some(657_457_152),
            indexes: Some(489_750_528),
            engine: Some("InnoDB".into()),
            created: Some(2_800),
            changed: None,
        });
        assert_eq!(info.height(), height);
        assert_eq!(value(&info, "Rows"), "~6,539,480");
        assert_eq!(value(&info, "Size"), "1.1GB");
        assert_eq!(value(&info, "Indexes"), "467.1MB");
        assert_eq!(value(&info, "Created"), "2 h ago");
        assert_eq!(value(&info, "Last change"), "–");
    }

    #[test]
    fn counts_once_and_again_only_after_a_failure() {
        let mut info = info(DatabaseKind::Sqlite);
        info.answered(TableDetails::default());
        assert_eq!(value(&info, "Rows"), "–");
        info.step();
        assert!(info.lit);
        assert!(info.count().is_some());
        assert!(!info.lit && info.count().is_none(), "on its way");
        info.step();
        assert!(!info.lit, "nothing to go to");
        info.failed();
        assert!(info.count().is_some());
        info.counted(1_200);
        assert_eq!(value(&info, "Rows"), "1,200");
        assert!(info.count().is_none());
    }
}
