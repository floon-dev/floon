//! Makes what a plugin wants to show fit to be shown: no control characters,
//! which could move a terminal's cursor, and no more than an interface can
//! do with. Too long a text is cut; of too many things, the plugin hears.

use std::collections::BTreeSet;

use protocol::{
    PluginAction, PluginBlock, PluginChoice, PluginContent, PluginKey, PluginMark, PluginMarkAt,
    PluginQuestion, PluginSettingKind,
};

use crate::settings;

const MOST_BLOCKS: usize = 200;
/// Rows of all lists and tables of a view together.
const MOST_ROWS: usize = 2000;
const MOST_COLUMNS: usize = 20;
const MOST_ACTIONS: usize = 20;
const MOST_MARKS: usize = 500;
const MOST_FIELDS: usize = 12;
const MOST_FIGURES: usize = 12;
/// Choices beside each other, and what each is between.
const MOST_CHOICES: usize = 8;
const MOST_OPTIONS: usize = 50;
const MOST_SERIES: usize = 6;
/// Points of a chart.
const MOST_POINTS: usize = 400;
/// Characters of a line, and of a paragraph.
const LINE: usize = 300;
const TEXT: usize = 10_000;
const MARK: usize = 40;
/// Levels of a tree of rows: deeper ones stand where the last does.
const LEVELS: u8 = 6;
/// Characters of what was printed below a row.
const OUTPUT: usize = 2000;
/// Characters of a text the user writes: that is never cut.
const WRITTEN: usize = 200_000;
/// What can be done with keys of their own, at the bottom of a view.
const MOST_KEYS: usize = 4;

/// `text` in one line of at most `most` characters.
fn line(text: &mut String, most: usize) {
    if text.contains(char::is_control) || text.len() > most {
        *text = text
            .chars()
            .map(|c| if c.is_whitespace() { ' ' } else { c })
            .filter(|c| !c.is_control())
            .take(most)
            .collect();
    }
}

/// `text` as paragraphs.
fn text(text: &mut String) {
    lines(text, TEXT);
}

/// `text` in lines, of at most `most` characters together.
fn lines(text: &mut String, most: usize) {
    if text.contains(|c: char| c.is_control() && c != '\n') || text.len() > most {
        *text = text
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .filter(|c| !c.is_control() || *c == '\n')
            .take(most)
            .collect();
    }
}

fn at_most(what: &str, count: usize, most: usize) -> Result<(), String> {
    if count > most {
        return Err(format!("At most {most} {what}, not {count}"));
    }
    Ok(())
}

fn actions(actions: &mut [PluginAction]) -> Result<(), String> {
    at_most("actions of one thing", actions.len(), MOST_ACTIONS)?;
    for action in actions {
        line(&mut action.title, LINE);
    }
    Ok(())
}

/// What the user is told in a line.
pub(crate) fn message(mut said: String) -> String {
    line(&mut said, LINE);
    said.trim().to_owned()
}

/// `text` without control characters but for new lines and tabs, and all of
/// it: one that is too long is refused.
fn written(text: &mut String) -> Result<(), String> {
    if text.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t')) {
        text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    }
    if text.len() > WRITTEN && text.chars().count() > WRITTEN {
        return Err(format!("A text has room for {WRITTEN} characters"));
    }
    Ok(())
}

/// What the user typed into a field of a plugin's, or wrote.
pub(crate) fn typed(mut said: String) -> Result<String, String> {
    written(&mut said)?;
    Ok(said)
}

/// The texts given to a command that takes from `least` to `most`.
pub(crate) fn texts(
    texts: Vec<String>,
    (least, most): (usize, usize),
) -> Result<Vec<String>, String> {
    if !(least..=most).contains(&texts.len()) {
        let takes = match (least, most) {
            (_, 0) => "no text".to_owned(),
            (1, 1) => "one text".to_owned(),
            (least, most) if least == most => format!("{least} texts"),
            (least, most) => format!("{least} to {most} texts"),
        };
        return Err(format!("The command takes {takes}, not {}", texts.len()));
    }
    texts.into_iter().map(typed).collect()
}

fn fit_keys(keys: &mut [PluginKey]) -> Result<(), String> {
    at_most("keys", keys.len(), MOST_KEYS)?;
    for key in keys {
        line(&mut key.title, LINE);
        at_most("choices of a key", key.choices.len(), MOST_OPTIONS)?;
        for choice in &mut key.choices {
            line(&mut choice.title, LINE);
            choice.detail.iter_mut().for_each(|detail| line(detail, LINE));
        }
    }
    Ok(())
}

fn fit_choices(choices: &mut [PluginChoice]) -> Result<(), String> {
    at_most("choices", choices.len(), MOST_CHOICES)?;
    for choice in choices {
        line(&mut choice.title, LINE);
        at_most("options of a choice", choice.options.len(), MOST_OPTIONS)?;
        for option in &mut choice.options {
            line(&mut option.title, LINE);
        }
        choice.chosen = choice.chosen.filter(|chosen| *chosen < choice.options.len());
    }
    Ok(())
}

/// A text the user writes and keys come after all else, so that they have a
/// place of their own.
fn in_order(blocks: &[PluginBlock]) -> Result<(), String> {
    let place = |block: &PluginBlock| match block {
        PluginBlock::Editor(_) => 1,
        PluginBlock::Keys { .. } => 2,
        _ => 0,
    };
    let places: Vec<u8> = blocks.iter().map(place).collect();
    if places.windows(2).all(|two| two[0] < two[1] || two == [0, 0]) {
        return Ok(());
    }
    Err("A view ends with its `editor`, if it has one, and then its `keys`: one of each".to_owned())
}

pub(crate) fn content(mut content: PluginContent) -> Result<PluginContent, String> {
    let blocks = match &mut content {
        PluginContent::Failed(why) => {
            text(why);
            return Ok(content);
        }
        PluginContent::Blocks(blocks) => blocks,
    };
    at_most("blocks", blocks.len(), MOST_BLOCKS)?;
    in_order(blocks)?;
    let mut all_rows = 0;
    let mut fields = 0;
    for block in blocks {
        match block {
            PluginBlock::Heading { text, detail, level, .. } => {
                *level = (*level).min(LEVELS);
                line(text, LINE);
                if let Some(detail) = detail {
                    line(detail, LINE);
                }
            }
            PluginBlock::Text { text: said, .. } => text(said),
            PluginBlock::List { rows, empty, .. } => {
                all_rows += rows.len();
                at_most("rows", all_rows, MOST_ROWS)?;
                empty.iter_mut().for_each(text);
                for row in rows {
                    line(&mut row.title, LINE);
                    row.detail.iter_mut().for_each(|detail| line(detail, LINE));
                    row.amount.iter_mut().for_each(|amount| line(&mut amount.text, MARK));
                    row.level = row.level.min(LEVELS);
                    row.text.iter_mut().for_each(text);
                    row.output.iter_mut().for_each(|output| lines(output, OUTPUT));
                    actions(&mut row.actions)?;
                }
            }
            PluginBlock::Table { columns, rows } => {
                all_rows += rows.len();
                at_most("rows", all_rows, MOST_ROWS)?;
                at_most("columns", columns.len(), MOST_COLUMNS)?;
                for column in columns.iter_mut() {
                    line(&mut column.title, LINE);
                }
                for row in rows {
                    row.cells.resize(columns.len(), String::new());
                    row.cells.iter_mut().for_each(|cell| line(cell, LINE));
                    actions(&mut row.actions)?;
                }
            }
            PluginBlock::Progress { title, done } => {
                if let Some(title) = title {
                    line(title, LINE);
                }
                *done = done.map(|done| if done.is_nan() { 0.0 } else { done.clamp(0.0, 1.0) });
            }
            PluginBlock::Buttons { buttons } => actions(buttons)?,
            PluginBlock::Editor(editor) => {
                written(&mut editor.text)?;
                editor.hint.iter_mut().for_each(|hint| line(hint, LINE));
            }
            PluginBlock::Keys { keys } => fit_keys(keys)?,
            PluginBlock::Filters { search, choices } => {
                if let Some(search) = search {
                    fields += 1;
                    at_most("fields to search in", fields, 1)?;
                    line(&mut search.text, LINE);
                    search.hint.iter_mut().for_each(|hint| line(hint, LINE));
                    search.found.iter_mut().for_each(|found| line(found, MARK));
                }
                fit_choices(choices)?;
            }
            PluginBlock::Figures { figures } => {
                at_most("figures", figures.len(), MOST_FIGURES)?;
                for figure in figures {
                    line(&mut figure.title, LINE);
                    line(&mut figure.value, LINE);
                    figure.detail.iter_mut().for_each(|detail| line(detail, LINE));
                }
            }
            PluginBlock::Chart { series, points, .. } => {
                at_most("series", series.len(), MOST_SERIES)?;
                at_most("points", points.len(), MOST_POINTS)?;
                for name in series.iter_mut() {
                    line(name, LINE);
                }
                for point in points {
                    line(&mut point.title, LINE);
                    point.detail.iter_mut().for_each(|detail| line(detail, LINE));
                    point.hint.iter_mut().for_each(|hint| line(hint, LINE));
                    point.values.resize(series.len(), 0.0);
                    for value in &mut point.values {
                        *value = if value.is_finite() { value.max(0.0) } else { 0.0 };
                    }
                }
            }
        }
    }
    Ok(content)
}

pub(crate) fn marks(mut marks: Vec<PluginMark>) -> Result<Vec<PluginMark>, String> {
    at_most("marks", marks.len(), MOST_MARKS)?;
    for mark in &mut marks {
        line(&mut mark.text, MARK);
        if let Some(PluginMarkAt::Commit(commit)) = &mut mark.at {
            commit.make_ascii_lowercase();
            let hash = matches!(commit.len(), 40 | 64)
                && commit.bytes().all(|byte| byte.is_ascii_hexdigit());
            if !hash {
                return Err(format!("A commit is marked by its full hash, not {commit:?}"));
            }
        }
    }
    marks.retain(|mark| !mark.text.trim().is_empty());
    Ok(marks)
}

pub(crate) fn question(mut asked: PluginQuestion) -> Result<PluginQuestion, String> {
    at_most("fields", asked.fields.len(), MOST_FIELDS)?;
    line(&mut asked.title, LINE);
    asked.text.iter_mut().for_each(text);
    asked.confirm.iter_mut().for_each(|confirm| line(confirm, MARK));
    let mut seen = BTreeSet::new();
    for field in &mut asked.fields {
        line(&mut field.title, LINE);
        field.options.iter_mut().for_each(|option| line(option, LINE));
        if !seen.insert(field.id.clone()) {
            return Err(format!("The field {} is there twice", field.id));
        }
        if (field.kind == PluginSettingKind::Choice) == field.options.is_empty() {
            return Err(format!("{}: `options` are for a choice, which needs some", field.id));
        }
        if let Some(value) = &field.value {
            settings::fits(field.kind, &field.options, value)
                .map_err(|why| format!("{}: its value: {why}", field.id))?;
        }
    }
    Ok(asked)
}

#[cfg(test)]
mod tests {
    use protocol::{PluginCells, PluginColumn, PluginField, PluginPoint, PluginRow, PluginValue};

    use super::*;

    #[test]
    fn what_is_shown_moves_no_cursor_and_ends_somewhere() {
        let row = PluginRow { title: "a\x1b[2J\nb".into(), ..PluginRow::default() };
        let long = PluginRow { title: "ä".repeat(1000), ..PluginRow::default() };
        let column = PluginColumn { title: "One".into(), number: false };
        let blocks = vec![
            PluginBlock::Text { text: "one\r\ntwo\x07".into(), tone: protocol::PluginTone::Plain },
            PluginBlock::List { rows: vec![row, long], empty: None, follow: None },
            PluginBlock::Table {
                columns: vec![column.clone(), column],
                rows: vec![PluginCells { cells: vec!["1".into()], ..PluginCells::default() }],
            },
            PluginBlock::Progress { title: None, done: Some(f32::NAN) },
            PluginBlock::Chart {
                series: vec!["Agents".into(), "You".into()],
                points: vec![
                    PluginPoint { values: vec![f64::NAN], ..PluginPoint::default() },
                    PluginPoint { values: vec![-1.0, 2.0, 3.0], ..PluginPoint::default() },
                ],
                over_time: true,
            },
        ];
        let Ok(PluginContent::Blocks(blocks)) = content(PluginContent::Blocks(blocks)) else {
            panic!("refused")
        };
        let PluginBlock::Text { text, .. } = &blocks[0] else { panic!() };
        assert_eq!(text, "one\ntwo");
        let PluginBlock::List { rows, .. } = &blocks[1] else { panic!() };
        assert_eq!(rows[0].title, "a[2J b");
        assert_eq!(rows[1].title.chars().count(), LINE);
        let PluginBlock::Table { rows, .. } = &blocks[2] else { panic!() };
        assert_eq!(rows[0].cells, ["1", ""]);
        assert!(matches!(blocks[3], PluginBlock::Progress { done: Some(done), .. } if done == 0.0));

        let PluginBlock::Chart { points, .. } = &blocks[4] else { panic!() };
        assert_eq!(points[0].values, [0.0, 0.0]);
        assert_eq!(points[1].values, [0.0, 2.0]);

        let many = vec![PluginRow::default(); MOST_ROWS / 2 + 1];
        let list = || PluginBlock::List { rows: many.clone(), empty: None, follow: None };
        assert!(content(PluginContent::Blocks(vec![list()])).is_ok());
        assert_eq!(
            content(PluginContent::Blocks(vec![list(), list()])),
            Err("At most 2000 rows, not 2002".to_owned())
        );
    }

    #[test]
    fn a_text_the_user_writes_is_kept_as_it_is_or_refused() {
        let editor = |text: &str| {
            let editor = protocol::PluginEditor { text: text.into(), ..Default::default() };
            PluginBlock::Editor(editor)
        };
        let of = |blocks| content(PluginContent::Blocks(blocks));
        let long = "ä\n\t".repeat(TEXT);
        assert!(long.chars().count() > TEXT && long.chars().count() <= WRITTEN);
        assert_eq!(of(vec![editor(&long)]), Ok(PluginContent::Blocks(vec![editor(&long)])));
        assert_eq!(of(vec![editor("a\x1b[2J")]), of(vec![editor("a[2J")]));
        assert!(of(vec![editor(&"a".repeat(WRITTEN + 1))]).is_err());
        assert!(typed("a".repeat(WRITTEN + 1)).is_err());
        // It has the room that is left, above the keys.
        let keys = || PluginBlock::Keys { keys: Vec::new() };
        assert!(of(vec![editor(""), keys()]).is_ok());
        for wrong in [vec![keys(), editor("")], vec![editor(""), editor("")], vec![keys(), keys()]]
        {
            assert!(of(wrong).is_err());
        }
    }

    #[test]
    fn a_command_gets_as_many_texts_as_it_takes() {
        let given = |count: usize| vec!["a".to_owned(); count];
        assert_eq!(texts(given(2), (1, 2)), Ok(given(2)));
        let refused = |count, takes| texts(given(count), takes).unwrap_err();
        assert_eq!(refused(1, (0, 0)), "The command takes no text, not 1");
        assert_eq!(refused(0, (1, 1)), "The command takes one text, not 0");
        assert_eq!(refused(3, (1, 2)), "The command takes 1 to 2 texts, not 3");
    }

    #[test]
    fn a_question_makes_sense() {
        let field = |id: &str, kind, options: &[&str], value| PluginField {
            id: id.into(),
            title: id.into(),
            kind,
            options: options.iter().map(ToString::to_string).collect(),
            value,
        };
        let ask = |fields| question(PluginQuestion { fields, ..PluginQuestion::default() });
        let name = || field("name", PluginSettingKind::Text, &[], None);
        assert!(ask(vec![name()]).is_ok());
        assert!(ask(vec![name(), name()]).is_err(), "twice");
        assert!(ask(vec![field("lane", PluginSettingKind::Choice, &[], None)]).is_err());
        let other = Some(PluginValue::Text("c".into()));
        assert!(ask(vec![field("lane", PluginSettingKind::Choice, &["a", "b"], other)]).is_err());
    }
}
