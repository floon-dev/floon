//! The parts of a dialog the user fills in: labels, text fields, choices
//! and check boxes, which look the same wherever one asks for something.

use crossterm::event::{KeyCode, KeyEvent};
use protocol::{PluginSettingKind, PluginValue};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, put, round_ends, text_width, truncate};
use crate::{
    hit::{Hit, HitMap},
    widgets::TextInput,
};

/// A field's label: in the accent while it has the keys.
#[must_use]
pub fn label_style(focused: bool, ctx: &ViewContext<'_>) -> Style {
    if focused {
        Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD)
    } else {
        ctx.theme.secondary
    }
}

/// A field's box: brighter while it has the keys.
fn field_style(focused: bool, ctx: &ViewContext<'_>) -> Style {
    if focused { ctx.theme.field_focus } else { ctx.theme.field }
}

/// Columns the choices take as a [`band`].
#[must_use]
pub fn band_width(names: &[&str]) -> u16 {
    names.iter().map(|name| text_width(name) + 2).sum::<u16>().saturating_add(2)
}

/// Choices, as one band with the chosen one filled: their names, the
/// chosen one's place, and the hit of each.
pub fn band(
    focused: bool,
    (names, chosen, hit_of): (&[&str], Option<usize>, impl Fn(usize) -> Hit),
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let band = field_style(focused, ctx);
    let mut x = row.x + 1;
    for (index, name) in names.iter().enumerate() {
        let hit = hit_of(index);
        let style = if Some(index) == chosen {
            ctx.theme.selected
        } else if ctx.hovered(hit) {
            band.fg(ctx.theme.accent)
        } else {
            band
        };
        let drawn = put(buf, x, row.y, &format!(" {name} "), style, row.right());
        hits.add(drawn, hit);
        x = drawn.right();
    }
    // A column at either end, rounded off: of the type beside it, so a
    // chosen one at an end is rounded too.
    let edge = Rect::new(row.x, row.y, x + 1 - row.x, 1);
    for (at, beside) in [(edge.x, edge.x + 1), (edge.right() - 1, edge.right() - 2)] {
        let style = buf.cell((beside, row.y)).map_or(band, ratatui::buffer::Cell::style);
        if let Some(cell) = buf.cell_mut((at, row.y)) {
            cell.set_style(style);
        }
    }
    round_ends(buf, edge, ctx.theme.surface_color());
}

/// A text field as a filled box, a `secret` as dots, with `hint` while it is
/// empty; returns where the cursor is if it has the keys.
pub fn text_box(
    input: &TextInput,
    (focused, secret): (bool, bool),
    hint: Option<&str>,
    rect: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Option<Position> {
    let style = field_style(focused, ctx);
    buf.set_style(rect, style);
    let text = Rect::new(rect.x + 1, rect.y, rect.width.saturating_sub(2), 1);
    let at = if secret {
        input.masked().render(text, buf, style)
    } else {
        input.render(text, buf, style)
    };
    if let Some(hint) = hint.filter(|_| input.value().is_empty()) {
        put(buf, text.x, text.y, hint, style.patch(ctx.theme.muted), text.right());
    }
    round_ends(buf, rect, ctx.theme.surface_color());
    focused.then_some(at)
}

/// A check box at `x`; returns where it was drawn.
pub fn check(
    on: bool,
    focused: bool,
    (x, y): (u16, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Rect {
    let (mark, style) =
        if on { (" ✓ ", ctx.theme.selected) } else { ("   ", field_style(focused, ctx)) };
    let drawn = put(buf, x, y, mark, style, buf.area.right());
    round_ends(buf, drawn, ctx.theme.surface_color());
    drawn
}

/// Columns of a [`switch`].
const SWITCH: u16 = 5;
/// Columns of its knob: about as wide as it is high.
const KNOB: u16 = 2;

/// A switch at `x`, its knob to the right and filled while it is on; returns
/// where it was drawn. Of backgrounds alone: a round character for the knob is
/// wider than its cell in some fonts, and then cut off.
pub fn switch(
    on: bool,
    focused: bool,
    (x, y): (u16, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Rect {
    let theme = ctx.theme;
    let area = Rect::new(x, y, SWITCH, 1).intersection(buf.area);
    let (track, knob, from) = if on {
        (theme.accent, theme.knob_on, SWITCH - KNOB)
    } else {
        let focus = theme.field_focus.bg.filter(|_| focused);
        (focus.unwrap_or(theme.switch_off), theme.knob_off, 0)
    };
    for (column, position) in (0..).zip(area.positions()) {
        let color = if (from..from + KNOB).contains(&column) { knob } else { track };
        buf[position].reset();
        buf[position].set_bg(color);
    }
    area
}

/// A switch that ends at `end`, its state in words before it; returns where
/// it was drawn.
pub fn switch_ending(
    on: bool,
    focused: bool,
    (end, y): (u16, u16),
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Rect {
    let word = if on { "On" } else { "Off" };
    let x = end.saturating_sub(SWITCH);
    let from = x.saturating_sub(text_width(word) + 1);
    put(buf, from, y, word, label_style(focused, ctx), x);
    switch(on, focused, (x, y), buf, ctx);
    Rect::new(from, y, end.saturating_sub(from), 1)
}

/// A heading over the rows that follow, ruled to the right: with a check
/// box, `(on, focused)`, where it turns them on and off.
pub fn section(
    line: Rect,
    checked: Option<(bool, bool)>,
    text: &str,
    detail: &str,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let right = line.right();
    let mut x = line.x;
    let mut style = ctx.theme.heading;
    if let Some((on, focused)) = checked {
        x = check(on, focused, (x, line.y), buf, ctx).right() + 1;
        if focused {
            style = label_style(true, ctx);
        }
    }
    x = put(buf, x, line.y, text, style, right).right() + 1;
    if !detail.is_empty() {
        x = put(buf, x, line.y, detail, ctx.theme.muted, right).right() + 1;
    }
    let rule = "─".repeat(usize::from(right.saturating_sub(x)));
    put(buf, x, line.y, &rule, ctx.theme.border, right);
}

/// Something to fill in: what a plugin asks for in a question, or lets the
/// user set.
#[derive(Debug, Clone)]
pub struct Field {
    pub title: String,
    kind: PluginSettingKind,
    /// What there is to choose from, for a choice.
    options: Vec<String>,
    filled: Filled,
}

/// What was filled into a field.
#[derive(Debug, Clone)]
enum Filled {
    Text(TextInput),
    Switch(bool),
    /// By its place among the options.
    Choice(Option<usize>),
}

/// Where a field is drawn, and what clicks on it do.
pub struct FieldAt<F> {
    pub row: Rect,
    /// Where what is filled in starts, after the title.
    pub from: u16,
    pub focused: bool,
    pub hit: Hit,
    /// The hit of each option of a choice.
    pub option: F,
}

impl Field {
    /// One that starts out with `value`.
    #[must_use]
    pub fn new(
        title: &str,
        kind: PluginSettingKind,
        options: &[String],
        value: Option<&PluginValue>,
    ) -> Self {
        let filled = match (kind, value) {
            (PluginSettingKind::Switch, value) => {
                Filled::Switch(matches!(value, Some(PluginValue::Switch(true))))
            }
            (PluginSettingKind::Choice, Some(PluginValue::Text(text))) => {
                Filled::Choice(options.iter().position(|option| option == text))
            }
            (PluginSettingKind::Choice, _) => Filled::Choice(None),
            (_, Some(PluginValue::Text(text))) => Filled::Text(TextInput::new(text)),
            (_, Some(PluginValue::Number(number))) => {
                Filled::Text(TextInput::new(&number.to_string()))
            }
            _ => Filled::Text(TextInput::default()),
        };
        Self { title: title.to_owned(), kind, options: options.to_vec(), filled }
    }

    /// Whether it is typed into.
    #[must_use]
    pub fn is_text(&self) -> bool {
        matches!(self.filled, Filled::Text(_))
    }

    fn is_switch(&self) -> bool {
        matches!(self.filled, Filled::Switch(_))
    }

    /// What is filled in, `None` where nothing is; what is wrong with it.
    pub fn value(&self) -> Result<Option<PluginValue>, String> {
        Ok(match &self.filled {
            Filled::Switch(on) => Some(PluginValue::Switch(*on)),
            Filled::Choice(chosen) => {
                let chosen = chosen.and_then(|at| self.options.get(at));
                chosen.map(|option| PluginValue::Text(option.clone()))
            }
            Filled::Text(input) if input.value().is_empty() => None,
            Filled::Text(input) if self.kind == PluginSettingKind::Number => {
                let number = input.value().trim().parse();
                let number = number.map_err(|_| format!("{} is a whole number", self.title))?;
                Some(PluginValue::Number(number))
            }
            Filled::Text(input) => Some(PluginValue::Text(input.value().to_owned())),
        })
    }

    /// A key while it has them; whether that changed what is filled in.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        match (key.code, &mut self.filled) {
            (_, Filled::Text(input)) => {
                let before = input.value().to_owned();
                input.handle_key(key);
                before != input.value()
            }
            (KeyCode::Left, _) => self.step(-1),
            (KeyCode::Right | KeyCode::Char(' '), _) => self.step(1),
            _ => false,
        }
    }

    /// The next choice, `by` steps on; whether there is another.
    fn step(&mut self, by: isize) -> bool {
        let options = self.options.len().cast_signed();
        match &mut self.filled {
            Filled::Switch(on) => *on = !*on,
            Filled::Choice(chosen) if options > 0 => {
                let from = chosen.map_or(if by > 0 { -1 } else { 0 }, usize::cast_signed);
                let next = Some((from + by).rem_euclid(options).cast_unsigned());
                return std::mem::replace(chosen, next) != next;
            }
            _ => return false,
        }
        true
    }

    /// A click on it; whether that changed what is filled in.
    pub fn click(&mut self) -> bool {
        self.step(1)
    }

    /// A click on one of its options; whether that is another.
    pub fn choose(&mut self, option: usize) -> bool {
        let Filled::Choice(chosen) = &mut self.filled else { return false };
        chosen.replace(option) != Some(option)
    }

    /// Adds pasted text; whether it takes any.
    pub fn paste(&mut self, text: &str) -> bool {
        let Filled::Text(input) = &mut self.filled else { return false };
        input.insert(text.trim_end_matches(['\n', '\r']));
        true
    }

    /// Draws it, a text field with `hint` while it is empty; returns where
    /// the cursor is if it is typed into.
    pub fn render(
        &self,
        at: &FieldAt<impl Fn(usize) -> Hit>,
        hint: Option<&str>,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) -> Option<Position> {
        let (row, right, focused) = (at.row, at.row.right(), at.focused);
        hits.add(row, at.hit);
        let style = label_style(focused, ctx);
        let room = at.from.saturating_sub(row.x + 1);
        if let Filled::Switch(on) = self.filled {
            // A title too long to stand before it, e.g. a sentence, goes on
            // after it.
            let before = text_width(&self.title) <= room;
            let x = if before { at.from } else { row.x };
            let x = switch(on, focused, (x, row.y), buf, ctx).right() + 1;
            if before {
                put(buf, row.x, row.y, &self.title, style, at.from);
                put(buf, x, row.y, if on { "On" } else { "Off" }, ctx.theme.muted, right);
            } else {
                put(buf, x, row.y, &self.title, style, right);
            }
            return None;
        }
        let title = truncate(&self.title, usize::from(room));
        put(buf, row.x, row.y, &title, style, at.from);
        let rest = Rect::new(at.from, row.y, right.saturating_sub(at.from), 1);
        match &self.filled {
            Filled::Text(input) => {
                let secret = self.kind == PluginSettingKind::Secret;
                return text_box(input, (focused, secret), hint, rest, buf, ctx);
            }
            Filled::Choice(chosen) => {
                let names: Vec<&str> = self.options.iter().map(String::as_str).collect();
                if band_width(&names) <= rest.width {
                    band(focused, (&names, *chosen, &at.option), rest, buf, ctx, hits);
                } else {
                    // No room for all: the chosen one, and the next with a
                    // click or the arrows.
                    let shown = chosen.and_then(|at| names.get(at)).map_or("Choose", |name| name);
                    let only = format!("‹ {shown} ›");
                    let chosen = chosen.map(|_| 0);
                    band(focused, (&[&only], chosen, |_| at.hit), rest, buf, ctx, hits);
                }
            }
            Filled::Switch(_) => {}
        }
        None
    }
}

/// Where what is filled into `fields` starts, in a form from `x`: after the
/// widest title, up to `most` columns.
#[must_use]
pub fn fields_from<'a>(fields: impl Iterator<Item = &'a Field>, x: u16, most: u16) -> u16 {
    let titles = fields.map(|field| (text_width(&field.title), field.is_switch()));
    let widest = titles.filter(|(width, switch)| !switch || *width <= most).map(|(width, _)| width);
    x + widest.max().unwrap_or(0).min(most) + 2
}
