//! What a plugin's view shows, printed: for those who make one, a coding
//! agent above all, which cannot look at the window.

use std::{sync::Arc, time::Duration};

use miette::miette;
use model::PluginView;
use protocol::{
    Answer, Command, Event, Plugin, PluginAction, PluginBlock, PluginCells, PluginChoice,
    PluginColumn, PluginContent, PluginEditor, PluginKey, PluginPoint, PluginRequest, PluginRow,
    PluginSearch, PluginTone, PluginViewIn,
};
use tokio::time::Instant;

use super::{done, request};
use crate::{
    running::{Answers, Running},
    ui,
};

/// How long a view may take to show something: its plugin may have to start
/// and fetch.
const SHOWS: Duration = Duration::from_secs(30);
/// How long after an action its view may take to show what came of it. One
/// that stays as it is says nothing, and is waited for this long.
const CHANGES: Duration = Duration::from_secs(2);
/// How long it then has to stay as it is.
const SETTLES: Duration = Duration::from_millis(500);
/// Between a row and what is chosen in its menu, in what the user names.
const OF: &str = " > ";
/// Before what is typed into a view's field, in what the user names.
const TYPED: char = '/';
/// What leaves a view's text.
const LEAVE: &str = "Back";
/// Stands for the lines a key is about.
const LINES: &str = "{lines}";

/// Lists the views of `plugin`.
pub fn list(plugin: &Plugin) {
    if plugin.views.is_empty() {
        ui::skip(&plugin.about.name, "has no views");
    }
    for view in &plugin.views {
        ui::entry(plugin.state.is_usable(), &view.id, &view.title);
    }
}

/// What is chosen in a view, in turn, and what is answered when the plugin
/// asks something then.
pub struct Chosen<'a> {
    pub titles: &'a [String],
    pub answers: Answers,
}

/// Opens `view` as a window would, chooses what is `chosen` in it, and
/// prints what it shows then.
pub async fn show(
    floon: &mut Running,
    plugin: &Plugin,
    view: String,
    project: model::ProjectId,
    mut chosen: Chosen<'_>,
    json: bool,
) -> miette::Result<()> {
    let id = &plugin.id;
    let name = meta::APP_NAME;
    if !plugin.views.iter().any(|known| known.id == view) {
        let list = format!("`{name} plugin show {id}` lists them.");
        return Err(miette!(help = list, "{} has no view {view}", plugin.about.name));
    }
    if !plugin.state.is_usable() {
        let state = plugin.state.for_people();
        return Err(miette!(
            help = format!("`{name} plugin log {id}` shows more."),
            "{} does not run: {state}",
            plugin.about.name
        ));
    }
    let at = PluginViewIn {
        view: PluginView { plugin: id.clone(), view },
        project,
        // Not the one in the window: the user goes on there.
        apart: Some(std::process::id().to_string()),
    };
    floon.ask(Command::WatchPlugins { views: vec![at.clone()] }).await?;
    let shows = async {
        while floon.shown.is_none() {
            floon.next().await?;
        }
        Ok::<_, miette::Report>(())
    };
    tokio::time::timeout(SHOWS, shows).await.map_err(|_| {
        miette!(
            help = format!(
                "It has to call `floon.view(\"{}\", …)` as it starts; `{name} plugin log {id}` \
                 shows what went wrong.",
                at.view.view
            ),
            "It showed nothing within {} seconds",
            SHOWS.as_secs()
        )
    })??;
    for title in chosen.titles {
        let content = floon.shown.clone().unwrap_or_else(nothing);
        let (action, text) = find(&content, title)?;
        let (action, text) = (action.to_owned(), text.map(ToOwned::to_owned));
        let act = PluginRequest::Act { at: at.clone(), action, text, before: None };
        let Answer::PluginRan(ran) = floon.ask_plugin(request(act), &mut chosen.answers).await?
        else {
            return Err(miette!("Nothing was done"));
        };
        done(&ran, title);
        // What it shows in the end: it may first say that it is busy.
        let last = Instant::now() + CHANGES;
        let mut end = last;
        while let Ok(event) = tokio::time::timeout_at(end, floon.next()).await {
            if matches!(event?, Event::PluginView { .. }) {
                end = last.min(Instant::now() + SETTLES);
            }
        }
    }
    let content = floon.shown.clone().unwrap_or_else(nothing);
    if json {
        return ui::json(&*content);
    }
    match &*content {
        PluginContent::Failed(why) => Err(miette!("It could not be shown: {why}")),
        PluginContent::Blocks(blocks) => {
            println!("{}", text(blocks));
            Ok(())
        }
    }
}

fn nothing() -> Arc<PluginContent> {
    Arc::new(PluginContent::Blocks(Vec::new()))
}

/// What can be chosen in a view: by its title, one in a row's menu after
/// the row's.
fn choices(content: &PluginContent) -> Vec<(String, &str)> {
    let PluginContent::Blocks(blocks) = content else { return Vec::new() };
    let mut all = Vec::new();
    for block in blocks {
        match block {
            PluginBlock::Buttons { buttons } => {
                all.extend(buttons.iter().map(|one| (one.title.clone(), &*one.action)));
            }
            PluginBlock::Filters { choices, .. } => {
                let options = choices.iter().flat_map(|choice| &choice.options);
                all.extend(options.map(|one| (one.title.clone(), &*one.action)));
            }
            PluginBlock::List { rows, .. } => {
                for PluginRow { title, action, actions, fold, expanded, .. } in rows {
                    of_row(&mut all, title, action.as_deref(), actions);
                    let does = if *expanded == Some(true) { "Close" } else { "Open" };
                    all.extend(fold.as_deref().map(|fold| (format!("{title}{OF}{does}"), fold)));
                }
            }
            PluginBlock::Table { rows, .. } => {
                for PluginCells { cells, action, actions } in rows {
                    let title = cells.first().map_or("", String::as_str);
                    of_row(&mut all, title, action.as_deref(), actions);
                }
            }
            PluginBlock::Heading { text, action, .. } => {
                all.extend(action.as_deref().map(|action| (text.clone(), action)));
            }
            PluginBlock::Editor(PluginEditor { leave, .. }) => {
                all.extend(leave.as_deref().map(|leave| (LEAVE.to_owned(), leave)));
            }
            PluginBlock::Keys { keys } => {
                for key in keys {
                    all.extend(key.action.as_deref().map(|action| (key_title(key), action)));
                    all.extend(key.choices.iter().map(|one| (one.title.clone(), &*one.action)));
                }
            }
            PluginBlock::Text { .. }
            | PluginBlock::Figures { .. }
            | PluginBlock::Chart { .. }
            | PluginBlock::Progress { .. } => {}
        }
    }
    all
}

fn of_row<'a>(
    all: &mut Vec<(String, &'a str)>,
    title: &str,
    action: Option<&'a str>,
    menu: &'a [PluginAction],
) {
    all.extend(action.map(|action| (title.to_owned(), action)));
    all.extend(menu.iter().map(|one| (format!("{title}{OF}{}", one.title), &*one.action)));
}

/// What a view's text says, for `action` if that is about lines of it.
fn lines_for<'a>(content: &'a PluginContent, action: &str) -> Option<&'a str> {
    let PluginContent::Blocks(blocks) = content else { return None };
    let of = |key: &PluginKey| {
        let mut actions = key.choices.iter().map(|one| &one.action).chain(&key.action);
        key.title.contains(LINES) && actions.any(|one| one == action)
    };
    blocks
        .iter()
        .find(|block| matches!(block, PluginBlock::Keys { keys } if keys.iter().any(of)))?;
    blocks.iter().find_map(|block| match block {
        PluginBlock::Editor(editor) => Some(editor.text.as_str()),
        _ => None,
    })
}

/// The plugin's name for what `chosen` names, and what is typed there.
fn find<'a>(
    content: &'a PluginContent,
    chosen: &'a str,
) -> miette::Result<(&'a str, Option<&'a str>)> {
    let all = choices(content);
    if let Some((_, action)) = all.iter().find(|(title, _)| title == chosen) {
        return Ok((action, lines_for(content, action)));
    }
    if let (Some(typed), PluginContent::Blocks(blocks)) = (chosen.strip_prefix(TYPED), content) {
        let field = blocks.iter().find_map(|block| match block {
            PluginBlock::Filters { search, .. } => search.as_ref(),
            _ => None,
        });
        if let Some(search) = field {
            return Ok((&search.action, Some(typed)));
        }
    }
    let there: Vec<_> = all.iter().take(20).map(|(title, _)| format!("\"{title}\"")).collect();
    let there = if there.is_empty() {
        "Nothing can be chosen in it.".to_owned()
    } else {
        format!("There is {}.", there.join(", "))
    };
    Err(miette!(help = there, "It shows no \"{chosen}\" to choose"))
}

/// The blocks as text. What can be chosen is in brackets.
fn text(blocks: &[PluginBlock]) -> String {
    let mut lines = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 && !matches!(blocks[index - 1], PluginBlock::Heading { .. }) {
            lines.push(String::new());
        }
        match block {
            PluginBlock::Heading { text, detail, expanded, status, level, action, .. } => {
                let text = if action.is_some() { format!("[{text}]") } else { text.clone() };
                let detail = detail.as_ref().map(|detail| format!("  {detail}"));
                let marks = "#".repeat(2 + usize::from(*level));
                lines.push(format!(
                    "{marks} {}{}{text}{}",
                    arrow(*expanded),
                    status.map_or("", sign),
                    detail.unwrap_or_default()
                ));
            }
            PluginBlock::Text { text, tone } => lines.push(format!("{}{text}", sign(*tone))),
            PluginBlock::List { rows, empty, .. } => {
                if rows.is_empty() {
                    lines.extend(empty.clone());
                }
                lines.extend(rows.iter().flat_map(row));
            }
            PluginBlock::Table { columns, rows } => lines.extend(table(columns, rows)),
            PluginBlock::Progress { title, done } => {
                let far =
                    done.map_or_else(|| "…".to_owned(), |done| format!("{:.0} %", done * 100.));
                lines
                    .push([title.as_deref().unwrap_or_default(), &far].join(" ").trim().to_owned());
            }
            PluginBlock::Filters { search, choices } => {
                lines.extend(filters(search.as_ref(), choices));
            }
            PluginBlock::Figures { figures } => lines.extend(figures.iter().map(|figure| {
                let detail = figure.detail.as_ref().map(|detail| format!("  {detail}"));
                format!("{}: {}{}", figure.title, figure.value, detail.unwrap_or_default())
            })),
            PluginBlock::Chart { series, points, .. } => lines.extend(chart(series, points)),
            PluginBlock::Buttons { buttons } => {
                lines.push(menu(buttons).trim_start().to_owned());
            }
            PluginBlock::Editor(PluginEditor { text, hint, .. }) => {
                let hint = hint.as_ref().filter(|_| text.is_empty());
                lines.push(hint.unwrap_or(text).clone());
            }
            PluginBlock::Keys { keys } => lines.extend(keys.iter().map(key)),
        }
    }
    lines.join("\n")
}

/// Whether what belongs to something shows, before its name.
fn arrow(expanded: Option<bool>) -> &'static str {
    match expanded {
        Some(true) => "▾ ",
        Some(false) => "▸ ",
        None => "",
    }
}

/// A row, and what was printed below it.
fn row(row: &PluginRow) -> Vec<String> {
    let indent = "  ".repeat(row.level.into());
    let arrow = arrow(row.expanded);
    let title = if row.action.is_some() { format!("[{}]", row.title) } else { row.title.clone() };
    let amount = row.amount.as_ref().map(|amount| amount.text.as_str());
    let beside: Vec<&str> = row.detail.as_deref().into_iter().chain(amount).collect();
    let detail =
        if beside.is_empty() { String::new() } else { format!("  {}", beside.join(" · ")) };
    let sign = row.status.map_or("", sign);
    let line = format!("{indent}- {arrow}{sign}{title}{detail}{}", menu(&row.actions));
    let output = row.text.iter().chain(&row.output).flat_map(|output| output.lines());
    [line].into_iter().chain(output.map(|line| format!("{indent}  | {line}"))).collect()
}

/// What a key does. One about lines that are chosen is about all of them
/// here.
fn key(key: &PluginKey) -> String {
    let title = key_title(key);
    let choices = key.choices.iter().fold(String::new(), |all, one| all + "  [" + &one.title + "]");
    if key.choices.is_empty() { format!("[{title}]") } else { format!("{title}:{choices}") }
}

fn key_title(key: &PluginKey) -> String {
    key.title.replace(LINES, "all of it")
}

fn menu(actions: &[PluginAction]) -> String {
    actions.iter().fold(String::new(), |menu, action| menu + "  [" + &action.title + "]")
}

fn table(columns: &[PluginColumn], rows: &[PluginCells]) -> Vec<String> {
    let width = |at: usize| {
        let cells = rows.iter().filter_map(|row| row.cells.get(at));
        cells.chain([&columns[at].title]).map(|cell| cell.chars().count()).max().unwrap_or(0)
    };
    let widths: Vec<_> = (0..columns.len()).map(width).collect();
    let line = |cells: &mut dyn Iterator<Item = &String>| {
        let cells = cells.zip(columns).zip(&widths).map(|((cell, column), &width)| {
            if column.number { format!("{cell:>width$}") } else { format!("{cell:<width$}") }
        });
        cells.collect::<Vec<_>>().join("  ")
    };
    let head = line(&mut columns.iter().map(|column| &column.title));
    let rule = "-".repeat(head.chars().count());
    let rows = rows.iter().map(|row| {
        let chosen = if row.action.is_some() { "  [choose]" } else { "" };
        format!("{}{chosen}{}", line(&mut row.cells.iter()), menu(&row.actions))
    });
    [head, rule].into_iter().chain(rows).map(|line| line.trim_end().to_owned()).collect()
}

/// The field with what it looks for, and what is chosen of what there is.
fn filters(search: Option<&PluginSearch>, choices: &[PluginChoice]) -> Vec<String> {
    let field = search.map(|PluginSearch { text, hint, found, .. }| {
        let hint = hint.as_deref().unwrap_or("Search");
        let found = found.as_ref().map(|found| format!("  {found}")).unwrap_or_default();
        format!("{hint}: {TYPED}{text}{found}")
    });
    let choices = choices.iter().map(|PluginChoice { title, options, chosen }| {
        let chosen = chosen.and_then(|at| options.get(at)).map_or("–", |one| &one.title);
        format!("{title}: {chosen}{}", menu(options))
    });
    field.into_iter().chain(choices).collect()
}

/// A chart as a table: a line for each point.
fn chart(series: &[String], points: &[PluginPoint]) -> Vec<String> {
    let title = |title: &str, number| PluginColumn { title: title.to_owned(), number };
    let mut columns = vec![title("", false)];
    columns.extend(series.iter().map(|name| title(name, true)));
    columns.push(title("", false));
    // A day without anything says nothing: of a month, most would.
    let counts = |point: &&PluginPoint| point.values.iter().any(|value| *value != 0.0);
    let rows = points.iter().filter(counts).map(|point| {
        let mut cells = vec![point.title.clone()];
        cells.extend(point.values.iter().map(|value| format!("{value:.2}")));
        let texts = [&point.detail, &point.hint].into_iter().flatten();
        cells.push(texts.map(String::as_str).collect::<Vec<_>>().join(" · "));
        PluginCells { cells, ..PluginCells::default() }
    });
    table(&columns, &rows.collect::<Vec<_>>())
}

/// What stands for `tone`, with a space after it.
fn sign(tone: PluginTone) -> &'static str {
    match tone {
        PluginTone::Plain => "",
        PluginTone::Quiet => "– ",
        PluginTone::Good => "✓ ",
        PluginTone::Warning => "! ",
        PluginTone::Bad => "✗ ",
        PluginTone::Busy => "… ",
        PluginTone::New => "* ",
    }
}

#[cfg(test)]
mod tests {
    use protocol::PluginFigure;

    use super::*;

    fn action(title: &str, action: &str) -> PluginAction {
        PluginAction { title: title.into(), action: action.into() }
    }

    #[test]
    fn a_view_reads_as_text_and_what_is_in_it_is_chosen_by_title() {
        let blocks = vec![
            PluginBlock::Heading {
                text: "Checks".into(),
                icon: None,
                detail: None,
                expanded: None,
                status: None,
                level: 0,
                action: None,
            },
            PluginBlock::List {
                rows: vec![
                    PluginRow {
                        title: "lint".into(),
                        detail: Some("failed".into()),
                        status: Some(PluginTone::Bad),
                        action: Some("a1".into()),
                        actions: vec![action("Forget it", "a2")],
                        expanded: Some(true),
                        ..PluginRow::default()
                    },
                    PluginRow {
                        title: "step".into(),
                        level: 1,
                        output: Some("one\ntwo".into()),
                        ..PluginRow::default()
                    },
                ],
                empty: None,
                follow: None,
            },
            PluginBlock::Table {
                columns: vec![
                    PluginColumn { title: "Who".into(), number: false },
                    PluginColumn { title: "Turns".into(), number: true },
                ],
                rows: vec![PluginCells {
                    cells: vec!["Codex".into(), "12".into()],
                    ..PluginCells::default()
                }],
            },
            PluginBlock::Progress { title: Some("Fetching".into()), done: Some(0.5) },
            PluginBlock::Figures {
                figures: vec![PluginFigure {
                    title: "Cost".into(),
                    value: "$4".into(),
                    detail: Some("2 days".into()),
                }],
            },
            PluginBlock::Chart {
                series: vec!["Agents".into()],
                points: vec![
                    PluginPoint {
                        title: "Mon".into(),
                        values: vec![1.5],
                        detail: Some("1 h 30".into()),
                        ..PluginPoint::default()
                    },
                    PluginPoint {
                        title: "Tue".into(),
                        values: vec![0.0],
                        ..PluginPoint::default()
                    },
                ],
                over_time: true,
            },
            PluginBlock::Buttons { buttons: vec![action("Refresh", "a3")] },
        ];
        let shown = "\
## Checks
- ▾ ✗ [lint]  failed  [Forget it]
  - step
    | one
    | two

Who    Turns
------------
Codex     12

Fetching 50 %

Cost: $4  2 days

     Agents
-------------------
Mon    1.50  1 h 30

[Refresh]";
        assert_eq!(text(&blocks), shown);
        let content = PluginContent::Blocks(blocks);
        let chosen = |title| find(&content, title).ok();
        assert_eq!(chosen("lint"), Some(("a1", None)));
        assert_eq!(chosen("lint > Forget it"), Some(("a2", None)));
        assert_eq!(chosen("Refresh"), Some(("a3", None)));
        assert_eq!(chosen("Codex"), None);
    }

    #[test]
    fn a_field_is_typed_into_and_a_choice_made() {
        let content = PluginContent::Blocks(vec![PluginBlock::Filters {
            search: Some(PluginSearch {
                text: "log".into(),
                hint: Some("Search tasks".into()),
                found: Some("2 of 9".into()),
                action: "search".into(),
            }),
            choices: vec![PluginChoice {
                title: "Project".into(),
                options: vec![action("All", "a1"), action("shop", "a2")],
                chosen: Some(1),
            }],
        }]);
        let PluginContent::Blocks(blocks) = &content else { unreachable!() };
        assert_eq!(text(blocks), "Search tasks: /log  2 of 9\nProject: shop  [All]  [shop]");
        assert_eq!(find(&content, "/login").unwrap(), ("search", Some("login")));
        assert_eq!(find(&content, "/").unwrap(), ("search", Some("")));
        assert_eq!(find(&content, "All").unwrap(), ("a1", None));
        assert!(find(&PluginContent::Blocks(Vec::new()), "/login").is_err());
    }
}
