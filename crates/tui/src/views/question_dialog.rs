//! A question of a plugin's: a yes or no, or something to fill in. The
//! frame names the plugin, so that it is plain who asks.
//!
//! ```text
//! ╭─ Task board ─────────────────────────────╮
//! │  New task                                │
//! │                                          │
//! │  Title      ▐ Write the guide         ▌  │
//! │  Priority   ▐ low  normal  high ▌        │
//! │  [✓] Give it to an agent                 │
//! │                                          │
//! │                          Cancel    Add   │
//! ╰──────────────────────────────────────────╯
//! ```

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use protocol::{PluginAsks, PluginField, PluginId, PluginSettingKind, PluginValue};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};

use super::{
    ViewContext, buttons_ending, centered, floating_card,
    form::{band, band_width, check, label_style, text_box},
    put, text_width, wrap,
};
use crate::{
    hit::{Hit, HitMap, QuestionHit},
    widgets::TextInput,
};

const WIDTH: u16 = 64;
/// Columns between the frame and the content.
const PAD: u16 = 3;
/// Widest the labels before the fields get.
const MAX_LABEL: u16 = 20;
/// Most lines of what the question says of itself.
const MAX_TEXT: usize = 12;

/// What was filled into a field.
#[derive(Debug, Clone)]
enum Filled {
    Text(TextInput),
    Switch(bool),
    /// By its place among the options.
    Choice(Option<usize>),
}

/// What the user did with the question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionOutcome {
    None,
    /// They cancelled, or filled this in.
    Answer(Option<BTreeMap<String, PluginValue>>),
}

#[derive(Debug, Clone)]
pub struct QuestionDialog {
    asks: PluginAsks,
    filled: Vec<Filled>,
    /// The field that has the keys.
    focus: usize,
    /// What is wrong with what was filled in.
    error: Option<String>,
}

impl QuestionDialog {
    #[must_use]
    pub fn new(asks: PluginAsks) -> Self {
        let filled = asks.asked.fields.iter().map(filled).collect();
        Self { asks, filled, focus: 0, error: None }
    }

    /// The question's number.
    #[must_use]
    pub fn question(&self) -> u64 {
        self.asks.question
    }

    fn fields(&self) -> impl Iterator<Item = (&PluginField, &Filled)> {
        self.asks.asked.fields.iter().zip(&self.filled)
    }

    /// Yes, with what is filled in; one left empty is left out.
    fn confirm(&mut self) -> QuestionOutcome {
        let mut values = BTreeMap::new();
        let mut wrong = None;
        for (index, (field, filled)) in self.fields().enumerate() {
            let value = match filled {
                Filled::Switch(on) => PluginValue::Switch(*on),
                Filled::Choice(None) => continue,
                Filled::Choice(Some(at)) => PluginValue::Text(field.options[*at].clone()),
                Filled::Text(input) if input.value().is_empty() => continue,
                Filled::Text(input) if field.kind == PluginSettingKind::Number => {
                    let Ok(number) = input.value().trim().parse() else {
                        wrong = Some((index, format!("{} is a whole number", field.title)));
                        break;
                    };
                    PluginValue::Number(number)
                }
                Filled::Text(input) => PluginValue::Text(input.value().to_owned()),
            };
            values.insert(field.id.clone(), value);
        }
        if let Some((index, error)) = wrong {
            self.focus = index;
            self.error = Some(error);
            return QuestionOutcome::None;
        }
        QuestionOutcome::Answer(Some(values))
    }

    /// The next choice of the field that has the keys, `by` steps on.
    fn choose_next(&mut self, by: isize) {
        let options = self.asks.asked.fields.get(self.focus).map_or(0, |field| field.options.len());
        match self.filled.get_mut(self.focus) {
            Some(Filled::Switch(on)) => *on = !*on,
            Some(Filled::Choice(chosen)) if options > 0 => {
                let from = chosen.map_or(if by > 0 { -1 } else { 0 }, usize::cast_signed);
                *chosen = Some((from + by).rem_euclid(options.cast_signed()).cast_unsigned());
            }
            _ => {}
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> QuestionOutcome {
        let last = self.filled.len().saturating_sub(1);
        let text = matches!(self.filled.get(self.focus), Some(Filled::Text(_)));
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Esc => return QuestionOutcome::Answer(None),
            KeyCode::Enter => return self.confirm(),
            KeyCode::Tab if !shift => {
                self.focus = if self.focus >= last { 0 } else { self.focus + 1 };
            }
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = self.focus.checked_sub(1).unwrap_or(last);
            }
            KeyCode::Down => self.focus = (self.focus + 1).min(last),
            KeyCode::Up => self.focus = self.focus.saturating_sub(1),
            KeyCode::Left if !text => self.choose_next(-1),
            KeyCode::Right | KeyCode::Char(' ') if !text => self.choose_next(1),
            _ => {
                if let Some(Filled::Text(input)) = self.filled.get_mut(self.focus)
                    && input.handle_key(key)
                {
                    self.error = None;
                }
            }
        }
        QuestionOutcome::None
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(Filled::Text(input)) = self.filled.get_mut(self.focus) {
            input.insert(text.trim_end_matches(['\n', '\r']));
            self.error = None;
        }
    }

    pub fn click(&mut self, hit: QuestionHit) -> QuestionOutcome {
        match hit {
            QuestionHit::Cancel => return QuestionOutcome::Answer(None),
            QuestionHit::Confirm => return self.confirm(),
            QuestionHit::Field(index) => {
                self.focus = index;
                if !matches!(self.filled.get(index), Some(Filled::Text(_))) {
                    self.choose_next(1);
                }
            }
            QuestionHit::Choice(index, option) => {
                self.focus = index;
                if let Some(Filled::Choice(chosen)) = self.filled.get_mut(index) {
                    *chosen = Some(option);
                }
            }
        }
        QuestionOutcome::None
    }

    /// What it asks, and what it says of that, as lines.
    fn text(&self) -> Vec<(String, bool)> {
        let room = usize::from(WIDTH - 2 * PAD);
        let title = wrap(&self.asks.asked.title, room).into_iter().map(|line| (line, true));
        let text = self.asks.asked.text.iter().flat_map(|text| wrap(text, room)).take(MAX_TEXT);
        title.chain(text.map(|line| (line, false))).collect()
    }

    /// Rows of the card: the frame, a blank row, the text, the fields after
    /// another one, what is wrong or a blank row, and the buttons.
    fn height(&self) -> u16 {
        let rows = self.text().len() + self.filled.len() + usize::from(!self.filled.is_empty());
        u16::try_from(rows).unwrap_or(u16::MAX).saturating_add(5)
    }

    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        centered(screen, WIDTH, self.height())
    }

    /// Whether `plugin` asks it.
    #[must_use]
    pub fn is_of(&self, plugin: &PluginId) -> bool {
        self.asks.plugin == *plugin
    }
}

/// How a field starts out: as the plugin filled it in.
fn filled(field: &PluginField) -> Filled {
    match (field.kind, &field.value) {
        (PluginSettingKind::Switch, value) => {
            Filled::Switch(matches!(value, Some(PluginValue::Switch(true))))
        }
        (PluginSettingKind::Choice, value) => Filled::Choice(match value {
            Some(PluginValue::Text(text)) => field.options.iter().position(|one| one == text),
            _ => None,
        }),
        (_, Some(PluginValue::Text(text))) => Filled::Text(TextInput::new(text)),
        (_, Some(PluginValue::Number(number))) => Filled::Text(TextInput::new(&number.to_string())),
        _ => Filled::Text(TextInput::default()),
    }
}

/// Draws the question; returns where the cursor is, in a text field.
pub fn render(
    dialog: &QuestionDialog,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    hits.add(screen, Hit::Backdrop);
    let area = dialog.area(screen);
    let inner = area.inner(Margin::new(PAD, 1));
    let plugin = ctx.plugins.plugins.iter().find(|plugin| dialog.is_of(&plugin.id));
    let name = plugin.map_or(dialog.asks.plugin.0.as_str(), |plugin| plugin.about.name.as_str());
    let title = (name, inner.x, ctx.theme.secondary);
    floating_card(buf, area, title, ctx.theme.float_border, ctx.theme.surface);
    hits.add(area, Hit::Overlay);
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let (right, bottom) = (inner.right(), inner.bottom().saturating_sub(2));
    let mut y = inner.y + 1;
    for (line, is_title) in dialog.text() {
        if y >= bottom {
            break;
        }
        put(buf, inner.x, y, &line, if is_title { bold } else { ctx.theme.secondary }, right);
        y += 1;
    }
    let mut cursor = None;
    let labels = dialog.fields().filter(|(_, filled)| !matches!(filled, Filled::Switch(_)));
    let label = labels.map(|(field, _)| text_width(&field.title)).max().unwrap_or(0);
    let field_x = inner.x + label.min(MAX_LABEL) + 2;
    for ((index, (field, filled)), y) in dialog.fields().enumerate().zip(y + 1..bottom) {
        let line = Rect::new(inner.x, y, inner.width, 1);
        let focused = index == dialog.focus;
        let hit = Hit::Question(QuestionHit::Field(index));
        hits.add(line, hit);
        let style = label_style(focused, ctx);
        if let Filled::Switch(on) = filled {
            let x = check(*on, focused, (line.x, y), buf, ctx).right() + 1;
            put(buf, x, y, &field.title, style, right);
            continue;
        }
        put(buf, line.x, y, &field.title, style, field_x - 1);
        let rest = Rect::new(field_x, y, right.saturating_sub(field_x), 1);
        match filled {
            Filled::Text(input) => {
                let secret = field.kind == PluginSettingKind::Secret;
                cursor = text_box(input, (focused, secret), None, rest, buf, ctx).or(cursor);
            }
            Filled::Choice(chosen) => {
                let names: Vec<&str> = field.options.iter().map(String::as_str).collect();
                if band_width(&names) <= rest.width {
                    let hit = |at| Hit::Question(QuestionHit::Choice(index, at));
                    band(focused, (&names, *chosen, hit), rest, buf, ctx, hits);
                } else {
                    // No room for all: the chosen one, and the next with a
                    // click or the arrows.
                    let shown = chosen.and_then(|at| names.get(at)).map_or("Choose", |name| name);
                    let only = format!("‹ {shown} ›");
                    band(focused, (&[&only], chosen.map(|_| 0), |_| hit), rest, buf, ctx, hits);
                }
            }
            Filled::Switch(_) => {}
        }
    }
    if let Some(error) = &dialog.error {
        put(buf, inner.x, bottom, error, Style::new().fg(ctx.theme.danger), right);
    }
    let asked = &dialog.asks.asked;
    let yes =
        asked.confirm.as_deref().unwrap_or(if asked.fields.is_empty() { "Yes" } else { "OK" });
    let no = if asked.fields.is_empty() && asked.confirm.is_none() { "No" } else { "Cancel" };
    let buttons = [
        (Hit::Question(QuestionHit::Cancel), no, false),
        (Hit::Question(QuestionHit::Confirm), yes, true),
    ];
    buttons_ending(&buttons, (right, inner.bottom().saturating_sub(1)), 2, buf, ctx, hits);
    cursor
}

#[cfg(test)]
mod tests {
    use protocol::PluginQuestion;

    use super::*;

    fn field(id: &str, kind: PluginSettingKind, options: &[&str]) -> PluginField {
        PluginField {
            id: id.into(),
            title: id.to_uppercase(),
            kind,
            options: options.iter().map(|&option| option.into()).collect(),
            value: None,
        }
    }

    fn typed(dialog: &mut QuestionDialog, text: &str) {
        for c in text.chars() {
            dialog.key(KeyEvent::from(KeyCode::Char(c)));
        }
    }

    #[test]
    fn what_is_filled_in_is_the_answer() {
        let fields = vec![
            field("title", PluginSettingKind::Text, &[]),
            field("often", PluginSettingKind::Number, &[]),
            field("agent", PluginSettingKind::Switch, &[]),
            field("size", PluginSettingKind::Choice, &["small", "big"]),
            field("note", PluginSettingKind::Text, &[]),
        ];
        let asked = PluginQuestion { title: "New".into(), fields, ..PluginQuestion::default() };
        let asks = PluginAsks { question: 3, plugin: PluginId("board".into()), asked };
        let mut dialog = QuestionDialog::new(asks);
        typed(&mut dialog, "A task");
        dialog.key(KeyCode::Tab.into());
        typed(&mut dialog, "x");
        assert_eq!(dialog.key(KeyCode::Enter.into()), QuestionOutcome::None);
        assert_eq!(dialog.error.as_deref(), Some("OFTEN is a whole number"));
        dialog.key(KeyCode::Backspace.into());
        typed(&mut dialog, "12");
        dialog.key(KeyCode::Tab.into());
        typed(&mut dialog, " ");
        dialog.key(KeyCode::Tab.into());
        dialog.key(KeyCode::Right.into());
        dialog.key(KeyCode::Right.into());
        // What was left empty is left out.
        let values = [
            ("title", PluginValue::Text("A task".into())),
            ("often", PluginValue::Number(12)),
            ("agent", PluginValue::Switch(true)),
            ("size", PluginValue::Text("big".into())),
        ];
        let values = values.map(|(id, value)| (id.to_owned(), value)).into();
        assert_eq!(dialog.key(KeyCode::Enter.into()), QuestionOutcome::Answer(Some(values)));
        assert_eq!(dialog.key(KeyCode::Esc.into()), QuestionOutcome::Answer(None));
    }
}
