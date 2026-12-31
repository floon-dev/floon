//! What plugins show: panels and pages made of blocks, marks, notices and
//! questions. A plugin says what there is to see, never how it looks: that
//! is for each interface to decide.

use std::collections::BTreeMap;

use model::{PaneId, PluginView, ProjectId, TabId, Target};
use serde::{Deserialize, Serialize};

use crate::{PluginId, PluginSettingKind, PluginValue};

/// Something a plugin shows, for a project.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct PluginViewIn {
    #[serde(flatten)]
    pub view: PluginView,
    pub project: ProjectId,
    /// Names one of the client's own, beside the one that all others show:
    /// what is chosen in it changes nothing there. For a look from a script,
    /// say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apart: Option<String>,
}

/// What a plugin asks floon to show. Of plugins only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum UiRequest {
    /// Sets what one of the plugin's views shows, in place of what it
    /// showed. Which show now, `ui.shown` tells; for others it counts for
    /// nothing.
    #[serde(rename = "ui.show")]
    Show {
        /// Its id.
        view: String,
        project: ProjectId,
        /// As `ui.shown` told it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        apart: Option<String>,
        content: PluginContent,
    },
    /// Sets all marks of the plugin's, in place of those it had.
    #[serde(rename = "ui.set_marks")]
    SetMarks { marks: Vec<PluginMark> },
    /// Tells the user something, in one line that goes away by itself.
    #[serde(rename = "ui.notify")]
    Notify {
        message: String,
        #[serde(default)]
        tone: PluginTone,
    },
    /// Asks the user something. Answered once they did, however long that
    /// takes.
    #[serde(rename = "ui.ask")]
    Ask(PluginQuestion),
}

/// What a view shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginContent {
    /// One below the other.
    Blocks(Vec<PluginBlock>),
    /// It has nothing to show, and why, for people.
    Failed(String),
}

/// A part of what a view shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum PluginBlock {
    /// Names what follows, up to the next one.
    Heading {
        text: String,
        /// Before the text, for what a view as a whole is about: it then
        /// stands out as in floon's own tabs, where they begin with the
        /// branch.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<PluginIcon>,
        /// More about it, less visible, e.g. how much there is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        /// Whether what it names shows, in a frame while it does; none for
        /// one that only names it. Without an action it stays as it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expanded: Option<bool>,
        /// How what it names stands, as a dot after its text: for what is
        /// under way or needs the user while that does not show.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<PluginTone>,
        /// How far below others it stands: 1 for one that names a part of
        /// what the heading at 0 before it names.
        #[serde(default, skip_serializing_if = "is_zero")]
        level: u8,
        /// What choosing it does, by the plugin's name for it: shows and
        /// hides what it names.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    /// A paragraph; a new line in it starts one.
    Text {
        text: String,
        #[serde(default)]
        tone: PluginTone,
    },
    /// Rows the user moves through and does something with.
    List {
        rows: Vec<PluginRow>,
        /// Said in place of rows where there are none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        empty: Option<String>,
        /// Its newest row is the last, as in a chat: the view begins at its
        /// end and stays there while rows come, until the user scrolls away.
        /// Names what the rows are of, such as a session: with another name,
        /// the view begins at its end again. Counts for the last list.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        follow: Option<String>,
    },
    /// Rows of cells in columns.
    Table { columns: Vec<PluginColumn>, rows: Vec<PluginCells> },
    /// Narrows down what the view shows: a field to type into, and things
    /// to choose between. One of a view may have a field: that one stays in
    /// view, with what stands above it, where there is room.
    Filters {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        search: Option<PluginSearch>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        choices: Vec<PluginChoice>,
    },
    /// What matters most, in numbers: a few beside each other.
    Figures { figures: Vec<PluginFigure> },
    /// Amounts to compare: a column or a bar each.
    Chart {
        /// What its amounts are of, e.g. `Agents` and `You`: a color each,
        /// and named below it where there are several.
        series: Vec<String>,
        points: Vec<PluginPoint>,
        /// The points follow each other, such as days: columns side by
        /// side, those of the last where not all have room. Else each is
        /// a bar in a line of its own.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        over_time: bool,
    },
    /// How far something is.
    Progress {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// From 0 to 1; without it, no one knows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        done: Option<f32>,
    },
    /// Things to do that belong to no row, such as showing more.
    Buttons { buttons: Vec<PluginAction> },
    /// A text the user writes, such as a note. It has the room that is left,
    /// so a view has one at most, and only `keys` after it.
    Editor(PluginEditor),
    /// What can be done wherever the user is in the view, each with its key.
    /// It stays at the bottom and comes last.
    Keys { keys: Vec<PluginKey> },
}

/// A text of any number of lines the user writes. What they type shows at
/// once; the plugin is told right after, one change at a time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginEditor {
    /// Names the text, such as a note: with another one, the cursor and what
    /// can be undone start anew.
    pub id: String,
    /// What it says. Changed by the plugin while the user types, both changes
    /// stay.
    pub text: String,
    /// What it is for, while empty, e.g. `Write something`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// It is Markdown: titles, links and tasks are shown as such, and a task
    /// is ticked off with a click.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub markdown: bool,
    /// The lines the user has not seen yet, from 0: they stand out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub new: Vec<usize>,
    /// The plugin's name for a change of the text, which it is told with the
    /// new text and with the one `before`.
    pub action: String,
    /// What leaving the text does, by the plugin's name for it, such as going
    /// back to a list: on Esc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leave: Option<String>,
}

/// Something the user can do with a key of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginKey {
    /// `{lines}` in it stands for the lines of the view's text that are
    /// chosen, e.g. `Send {lines} to an agent`: an interface says which
    /// those are, and the plugin is told their text.
    pub title: String,
    /// With Ctrl or Alt, e.g. `alt+enter`. Those of the interface come first.
    pub key: String,
    /// What it does, by the plugin's name for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// What there is to choose from first, in place of an action.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<PluginKeyChoice>,
}

/// One of the things a key lets the user choose from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginKeyChoice {
    pub title: String,
    /// More about it, less visible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Whether a line sets it and those after it apart from those before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub divided: bool,
    /// The plugin's name for it.
    pub action: String,
}

/// A field the user types into, to find something.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginSearch {
    /// What is looked for now. An interface shows what the user types at
    /// once, and this where they are not typing.
    #[serde(default)]
    pub text: String,
    /// What it is for, while empty, e.g. `Search tasks`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// How much was found, e.g. `12 of 75`, or how much there is while
    /// nothing is looked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<String>,
    /// The plugin's name for what typing does, which it is told with the
    /// text. Asked for again only once it is done: then with what the field
    /// says by then.
    pub action: String,
}

/// Several things of which one is chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginChoice {
    /// What is chosen, e.g. `Project`.
    pub title: String,
    pub options: Vec<PluginAction>,
    /// The place of the one that is chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<usize>,
}

/// A number that stands out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginFigure {
    /// What it is, in a word or two.
    pub title: String,
    /// As it reads, e.g. `6 h 40`.
    pub value: String,
    /// More about it, less visible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// A column or a bar of a chart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginPoint {
    /// What it is, e.g. `Mon`: short in a chart over time.
    pub title: String,
    /// How much, for each of the chart's series; they add up.
    pub values: Vec<f64>,
    /// How much, as it reads, e.g. `2 h 50`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// More about it, told where the user points at it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// What choosing it does, by the plugin's name for it. Only with a
    /// pointer: there has to be another way to the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}

/// An icon of an interface's own, drawn as it draws it elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginIcon {
    /// Of a branch in git.
    Branch,
}

/// How something is meant; each interface has its look for it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PluginTone {
    #[default]
    Plain,
    /// Less important than the rest.
    Quiet,
    /// It went well.
    Good,
    /// It needs a look.
    Warning,
    /// It went wrong.
    Bad,
    /// It is under way.
    Busy,
    /// The user has not seen it yet.
    New,
}

/// A row of a list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginRow {
    pub title: String,
    /// How the title is meant: with those that matter less quiet, the others
    /// are found at a glance.
    #[serde(default, skip_serializing_if = "is_plain")]
    pub tone: PluginTone,
    /// More about it, less visible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// How the detail is meant, where it says how the row stands: `busy`
    /// for one that is under way, `new` for one with something the user has
    /// not seen, a dot before it. Less loud than a `status`.
    #[serde(default, skip_serializing_if = "is_plain")]
    pub detail_tone: PluginTone,
    /// How much it is, to compare with the other rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<PluginAmount>,
    /// How it stands, shown as a sign before its title; none for one
    /// without a state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<PluginTone>,
    /// How far below others it stands, for rows that make a tree: 1 for one
    /// that belongs to the row at 0 before it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub level: u8,
    /// Whether the rows that belong to it are there; none for one that has
    /// none. Choosing it is to show or hide them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expanded: Option<bool>,
    /// What showing and hiding them does, by the plugin's name for it, for
    /// a row that does something else when chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fold: Option<String>,
    /// Opens as a card: while it is `expanded`, it stands on a ground of its
    /// own with the rows that belong to it. Rows with a `status` and those
    /// without stand apart in it, and its detail and amount are at the end.
    /// Choosing it again closes it, by its `fold`, and so does going on to
    /// another row with the keys.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub card: bool,
    /// All of what its title is short for, such as a message: a card shows
    /// it in place of the title, the beginning of a long one at first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// What stands below it as it was printed, such as an error. Its first
    /// line stands out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// What choosing the row does, by the plugin's name for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// What else can be done with it: its menu.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<PluginAction>,
}

/// How much something is, at the end of its row.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAmount {
    /// As it reads, e.g. `$1.80`.
    pub text: String,
    /// With the usual ones quiet, those that matter stand out.
    #[serde(default)]
    pub tone: PluginTone,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "as serde calls it")]
fn is_zero(level: &u8) -> bool {
    *level == 0
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "as serde calls it")]
fn is_plain(tone: &PluginTone) -> bool {
    *tone == PluginTone::Plain
}

/// A row of a table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginCells {
    /// One for each column.
    pub cells: Vec<String>,
    /// What choosing the row does, by the plugin's name for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// What else can be done with it: its menu.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<PluginAction>,
}

/// A column of a table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginColumn {
    pub title: String,
    /// Whether its cells are numbers, which line up at their end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub number: bool,
}

/// Something the user can do in a view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAction {
    pub title: String,
    /// The plugin's name for it, which it is told when the user chose it.
    pub action: String,
}

/// What a mark is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginMarkAt {
    Project(ProjectId),
    Tab(TabId),
    Pane(PaneId),
    /// A commit of any repository, by its full hash.
    Commit(String),
    /// One of the plugin's own panels, by its id, in a project: a dot beside
    /// the panel's name, also while another tab is in front of it.
    Panel {
        view: String,
        project: ProjectId,
    },
}

impl From<Target> for PluginMarkAt {
    fn from(target: Target) -> Self {
        match target {
            Target::Project(project) => Self::Project(project),
            Target::Tab(tab) => Self::Tab(tab),
            Target::Pane(pane) => Self::Pane(pane),
        }
    }
}

/// Something said about a project, tab, terminal or commit wherever it is
/// listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginMark {
    /// What it is about; without it, about all, and shown apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<PluginMarkAt>,
    /// A word or two, e.g. `CI failed`. On a commit there may be room for
    /// the sign of its tone only.
    pub text: String,
    #[serde(default)]
    pub tone: PluginTone,
    /// Shows only the sign of its tone, and `text` when pointed at: it
    /// leaves the name of what it is about more room.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sign: bool,
    /// The plugin's panel that says more, by its id: a click on the mark
    /// opens it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
}

/// What a plugin asks the user.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginQuestion {
    /// The question, e.g. `Merge #12?`
    pub title: String,
    /// More about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// What the user fills in; none for a plain yes or no.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<PluginField>,
    /// What yes is called, e.g. `Merge`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
}

/// Something the user fills in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginField {
    /// Names it in the answer.
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub kind: PluginSettingKind,
    /// What there is to choose from, for a choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// What it says before the user changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<PluginValue>,
}

/// What the user answered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAnswered {
    /// Whether they said yes, and did not cancel.
    pub confirmed: bool,
    /// What they filled in, by field; one left empty is left out.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, PluginValue>,
}

/// A question that waits for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PluginAsks {
    /// Names it, for `plugin.answer`.
    pub question: u64,
    /// Who asks.
    pub plugin: PluginId,
    #[serde(flatten)]
    pub asked: PluginQuestion,
}

/// One of a plugin's views that shows now.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct ShownView {
    /// Its id.
    pub view: String,
    pub project: ProjectId,
    /// Names one that somebody looks at on their own: what they choose in it
    /// is for it alone. Only told to plugins that import `floon`; for others
    /// all look at the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apart: Option<String>,
}
