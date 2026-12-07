//! A project's settings, in one dialog: its name, folder and color, and
//! whether the shortcut that hides projects hides it.

use crossterm::event::{KeyCode, KeyEvent};
use model::{Project, ProjectColor, ProjectId};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, put};
use crate::{
    hit::{Hit, HitMap, SettingsField},
    widgets::TextInput,
};

/// Columns of the labels before the fields.
const LABEL: u16 = 9;

/// Swatches per row, and the columns each takes with its gap.
const SWATCHES: usize = 8;
const SWATCH_SLOT: u16 = 4;

/// Rows the settings take: name, folder and its note, the two rows of
/// colors, the switch and its note, with blank rows between.
pub const ROWS: u16 = 11;

/// Columns the settings need.
pub const WIDTH: u16 = 56;

/// What the user changes, until saved.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectSettings {
    pub project: ProjectId,
    pub name: TextInput,
    pub folder: TextInput,
    pub color: ProjectColor,
    pub hideable: bool,
    pub focus: SettingsField,
    /// The shortcut that hides projects, as shown; empty if there is none.
    hide_key: String,
}

impl ProjectSettings {
    /// The settings of `project`, its folder shown as `folder`.
    #[must_use]
    pub fn new(project: &Project, folder: &str, hide_key: &str) -> Self {
        Self {
            project: project.id,
            name: TextInput::new(&project.name),
            folder: TextInput::new(folder),
            color: project.color,
            hideable: project.hideable,
            focus: SettingsField::Name,
            hide_key: hide_key.to_owned(),
        }
    }

    /// Handles a key other than Enter and Esc; returns whether something
    /// changed. Tab and the up and down arrows go from field to field.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        match (key.code, self.focus) {
            (KeyCode::Tab | KeyCode::Down, _) => self.focus = self.focus.next(),
            (KeyCode::BackTab | KeyCode::Up, _) => self.focus = self.focus.previous(),
            (KeyCode::Left, SettingsField::Color) => self.shift_color(-1),
            (KeyCode::Right, SettingsField::Color) => self.shift_color(1),
            (KeyCode::Char(' '), SettingsField::Hide) => self.hideable = !self.hideable,
            (_, SettingsField::Name) => return self.name.handle_key(key),
            (_, SettingsField::Folder) => return self.folder.handle_key(key),
            _ => return false,
        }
        true
    }

    /// Handles a click on one of its parts.
    pub fn click(&mut self, hit: Hit) {
        match hit {
            Hit::SettingsField(field) => {
                self.focus = field;
                if field == SettingsField::Hide {
                    self.hideable = !self.hideable;
                }
            }
            Hit::SettingsColor(index) => {
                self.focus = SettingsField::Color;
                if let Some(color) = ProjectColor::ALL.get(index) {
                    self.color = *color;
                }
            }
            _ => {}
        }
    }

    /// Text pasted goes into the field being edited.
    pub fn paste(&mut self, text: &str) {
        match self.focus {
            SettingsField::Name => self.name.insert(text),
            SettingsField::Folder => self.folder.insert(text),
            SettingsField::Color | SettingsField::Hide => {}
        }
    }

    fn shift_color(&mut self, by: isize) {
        let all = ProjectColor::ALL;
        let at = all.iter().position(|color| *color == self.color).unwrap_or(0);
        self.color = all[at.saturating_add_signed(by).min(all.len() - 1)];
    }

    /// Draws the settings in `area`; returns the cursor of the field
    /// being edited.
    pub fn render(
        &self,
        area: Rect,
        buf: &mut Buffer,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) -> Option<Position> {
        let right = area.right();
        let field_x = area.x + LABEL;
        let field_width = area.width.saturating_sub(LABEL);
        let note = ctx.theme.muted;
        let mut cursor = None;
        let mut text_field = |y: u16, field: SettingsField, input: &TextInput, buf: &mut Buffer| {
            self.label(buf, area.x, y, field, ctx);
            let rect = Rect::new(field_x, y, field_width, 1);
            let style = Style::new().add_modifier(Modifier::UNDERLINED);
            buf.set_style(rect, style);
            let at = input.render(rect, buf, style);
            if self.focus == field {
                cursor = Some(at);
            }
            hits.add(Rect::new(area.x, y, area.width, 1), Hit::SettingsField(field));
        };
        text_field(area.y, SettingsField::Name, &self.name, buf);
        text_field(area.y + 2, SettingsField::Folder, &self.folder, buf);
        let moved = "New terminals start there; open ones stay.";
        put(buf, field_x, area.y + 3, moved, note, right);

        let colors = area.y + 5;
        self.label(buf, area.x, colors, SettingsField::Color, ctx);
        for (index, &color) in ProjectColor::ALL.iter().enumerate() {
            let (row, column) = (index / SWATCHES, index % SWATCHES);
            let x = field_x + u16::try_from(column).unwrap_or(0) * SWATCH_SLOT;
            let y = colors + u16::try_from(row * 2).unwrap_or(0);
            let paint = ctx.theme.project_color(color);
            let chosen = color == self.color;
            let mark = if chosen { " ✓ " } else { "   " };
            let fill = Style::new().bg(paint).fg(ctx.theme.ink()).add_modifier(Modifier::BOLD);
            let drawn = put(buf, x, y, mark, fill, right);
            // The chosen one is underlined while the colors have the focus,
            // where arrows move it.
            if chosen && self.focus == SettingsField::Color {
                put(buf, x, y + 1, "▔▔▔", Style::new().fg(paint), right);
            }
            hits.add(drawn, Hit::SettingsColor(index));
        }

        let hide = area.y + 9;
        self.label(buf, area.x, hide, SettingsField::Hide, ctx);
        let check = if self.hideable { "[✓]" } else { "[ ]" };
        let check_style =
            if self.hideable { Style::new().fg(ctx.theme.accent) } else { ctx.theme.button };
        let drawn = put(buf, field_x, hide, check, check_style, right);
        let what = if self.hide_key.is_empty() {
            "Hide with the shortcut".to_owned()
        } else {
            format!("Hide with {}", self.hide_key)
        };
        let text = put(buf, drawn.right() + 1, hide, &what, Style::new(), right);
        hits.add(
            Rect::new(area.x, hide, text.right().saturating_sub(area.x), 1),
            Hit::SettingsField(SettingsField::Hide),
        );
        let quiet = "Hidden, it keeps running, without notifying.";
        put(buf, field_x, hide + 1, quiet, note, right);
        cursor
    }

    /// A field's label, lit while the field has the focus.
    fn label(&self, buf: &mut Buffer, x: u16, y: u16, field: SettingsField, ctx: &ViewContext<'_>) {
        let style = if self.focus == field {
            Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD)
        } else {
            ctx.theme.secondary
        };
        put(buf, x, y, field.label(), style, x + LABEL);
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;

    use super::*;

    fn settings() -> ProjectSettings {
        let mut workspace = model::Workspace::default();
        let id = workspace.add_project(Some("demo".into()), "/tmp".into());
        ProjectSettings::new(workspace.project(id).unwrap(), "/tmp", "Ctrl+Shift+Down")
    }

    fn press(settings: &mut ProjectSettings, code: KeyCode) {
        settings.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    #[test]
    fn keys_go_from_field_to_field_and_change_each() {
        let mut settings = settings();
        press(&mut settings, KeyCode::Char('s'));
        assert_eq!(settings.name.value(), "demos");
        press(&mut settings, KeyCode::Tab);
        press(&mut settings, KeyCode::Tab);
        assert_eq!(settings.focus, SettingsField::Color);
        let before = settings.color;
        press(&mut settings, KeyCode::Right);
        assert_ne!(settings.color, before);
        press(&mut settings, KeyCode::Down);
        press(&mut settings, KeyCode::Char(' '));
        assert!(settings.hideable);
        // Round to the first field again.
        press(&mut settings, KeyCode::Tab);
        assert_eq!(settings.focus, SettingsField::Name);
    }

    #[test]
    fn a_click_on_the_switch_flips_it() {
        let mut settings = settings();
        settings.click(Hit::SettingsField(SettingsField::Hide));
        assert!(settings.hideable);
        settings.click(Hit::SettingsColor(0));
        assert_eq!(settings.color, ProjectColor::ALL[0]);
        assert_eq!(settings.focus, SettingsField::Color);
    }
}
