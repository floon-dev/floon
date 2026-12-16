//! A project's settings, in one dialog: its name, folder and color,
//! whether the shortcut that hides projects hides it, whether its agent
//! sessions sync, and its web app, which phones open.

use crossterm::event::{KeyCode, KeyEvent};
use model::{AddressError, Origin, Preview, Project, ProjectColor, ProjectId};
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
/// colors, the hiding and sync switches with their notes, the web app's
/// switch and its note, its address and its note, further servers and
/// their two notes, with blank rows between.
pub const ROWS: u16 = 24;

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
    /// Whether its agent sessions sync, unless set on their own.
    pub sync: bool,
    /// Whether phones open the web app; off, its addresses are kept.
    pub web: bool,
    pub address: TextInput,
    /// Further servers, separated by spaces or commas.
    pub also: TextInput,
    pub focus: SettingsField,
    /// The shortcut that hides projects, as shown; empty if there is none.
    hide_key: String,
}

impl ProjectSettings {
    /// The settings of `project`, its folder shown as `folder`.
    #[must_use]
    pub fn new(project: &Project, folder: &str, hide_key: &str) -> Self {
        let preview = project.preview.as_ref();
        let also = preview.map(|preview| {
            preview.also.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ")
        });
        Self {
            project: project.id,
            name: TextInput::new(&project.name),
            folder: TextInput::new(folder),
            color: project.color,
            hideable: project.hideable,
            sync: project.sync.is_on(),
            web: preview.is_some_and(|preview| preview.enabled),
            address: TextInput::new(
                &preview.map(|preview| preview.address.to_string()).unwrap_or_default(),
            ),
            also: TextInput::new(&also.unwrap_or_default()),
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
            (KeyCode::Char(' '), SettingsField::Sync) => self.sync = !self.sync,
            (KeyCode::Char(' '), SettingsField::Web) => self.web = !self.web,
            (_, field) => return self.input_mut(field).is_some_and(|input| input.handle_key(key)),
        }
        true
    }

    /// Handles a click on one of its parts.
    pub fn click(&mut self, hit: Hit) {
        match hit {
            Hit::SettingsField(field) => {
                self.focus = field;
                match field {
                    SettingsField::Hide => self.hideable = !self.hideable,
                    SettingsField::Sync => self.sync = !self.sync,
                    SettingsField::Web => self.web = !self.web,
                    _ => {}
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
        if let Some(input) = self.input_mut(self.focus) {
            input.insert(text);
        }
    }

    /// The text a field holds, if it holds text.
    fn input_mut(&mut self, field: SettingsField) -> Option<&mut TextInput> {
        match field {
            SettingsField::Name => Some(&mut self.name),
            SettingsField::Folder => Some(&mut self.folder),
            SettingsField::Address => Some(&mut self.address),
            SettingsField::Also => Some(&mut self.also),
            SettingsField::Color
            | SettingsField::Hide
            | SettingsField::Sync
            | SettingsField::Web => None,
        }
    }

    /// The web app as set, `None` for none; or what is wrong with it.
    pub fn preview(&self) -> Result<Option<Preview>, String> {
        let address = self.address.value().trim();
        let also: Vec<&str> =
            self.also.value().split([' ', ',']).filter(|text| !text.is_empty()).collect();
        if address.is_empty() {
            return if self.web || !also.is_empty() {
                Err("Enter the web app's address".to_owned())
            } else {
                Ok(None)
            };
        }
        let address = address.parse().map_err(|err: AddressError| err.to_string())?;
        let also = also
            .into_iter()
            .map(|text| text.parse::<Origin>().map_err(|err| err.to_string()))
            .collect::<Result<_, _>>()?;
        Ok(Some(Preview { address, also, enabled: self.web }))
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
        let mut text_field = |y: u16,
                              field: SettingsField,
                              input: &TextInput,
                              text: Style,
                              buf: &mut Buffer,
                              hits: &mut HitMap| {
            self.label(buf, area.x, y, field, ctx);
            let rect = Rect::new(field_x, y, field_width, 1);
            let style = text.add_modifier(Modifier::UNDERLINED);
            buf.set_style(rect, style);
            let at = input.render(rect, buf, style);
            if self.focus == field {
                cursor = Some(at);
            }
            hits.add(Rect::new(area.x, y, area.width, 1), Hit::SettingsField(field));
        };
        text_field(area.y, SettingsField::Name, &self.name, Style::new(), buf, hits);
        text_field(area.y + 2, SettingsField::Folder, &self.folder, Style::new(), buf, hits);
        let moved = "New terminals start here. Open ones stay.";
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
        let what = if self.hide_key.is_empty() {
            "Hide with the shortcut".to_owned()
        } else {
            format!("Hide with {}", self.hide_key)
        };
        self.switch(buf, area, hide, SettingsField::Hide, self.hideable, &what, ctx, hits);
        let quiet = "Hidden, it keeps running but stays quiet.";
        put(buf, field_x, hide + 1, quiet, note, right);

        let sync = area.y + 12;
        let what = "Sync agent sessions";
        self.switch(buf, area, sync, SettingsField::Sync, self.sync, what, ctx, hits);
        let how = "Encrypted, through the project's git remote.";
        put(buf, field_x, sync + 1, how, note, right);

        let web = area.y + 15;
        let open = "Open it on your phones";
        self.switch(buf, area, web, SettingsField::Web, self.web, open, ctx, hits);
        let through = "Guests too, once you share it with them.";
        put(buf, field_x, web + 1, through, note, right);
        // Turned off, its addresses are kept, shown dim.
        let dim = if self.web { Style::new() } else { note };
        text_field(web + 3, SettingsField::Address, &self.address, dim, buf, hits);
        let runs = "Where it runs, e.g. http://localhost:3000";
        put(buf, field_x, web + 4, runs, note, right);
        text_field(web + 6, SettingsField::Also, &self.also, dim, buf, hits);
        let uses = "Other servers its pages load from,";
        put(buf, field_x, web + 7, uses, note, right);
        let several = "e.g. localhost:5173. Separate with spaces.";
        put(buf, field_x, web + 8, several, note, right);
        cursor
    }

    /// A switch, with what it does.
    #[expect(clippy::too_many_arguments, reason = "one row of the dialog, drawn in place")]
    fn switch(
        &self,
        buf: &mut Buffer,
        area: Rect,
        y: u16,
        field: SettingsField,
        on: bool,
        what: &str,
        ctx: &ViewContext<'_>,
        hits: &mut HitMap,
    ) {
        let right = area.right();
        self.label(buf, area.x, y, field, ctx);
        let check = if on { "[✓]" } else { "[ ]" };
        let check_style = if on { Style::new().fg(ctx.theme.accent) } else { ctx.theme.button };
        let drawn = put(buf, area.x + LABEL, y, check, check_style, right);
        let text = put(buf, drawn.right() + 1, y, what, Style::new(), right);
        hits.add(
            Rect::new(area.x, y, text.right().saturating_sub(area.x), 1),
            Hit::SettingsField(field),
        );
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
        press(&mut settings, KeyCode::Down);
        press(&mut settings, KeyCode::Char(' '));
        assert!(settings.sync);
        press(&mut settings, KeyCode::Down);
        press(&mut settings, KeyCode::Char(' '));
        assert!(settings.web);
        press(&mut settings, KeyCode::Down);
        settings.paste("shop.localhost");
        press(&mut settings, KeyCode::Down);
        settings.paste("localhost:5173, ws://localhost:8080");
        let preview = settings.preview().unwrap().unwrap();
        assert_eq!(preview.address.to_string(), "http://shop.localhost");
        assert_eq!(preview.also.len(), 2);
        // Round to the first field again.
        press(&mut settings, KeyCode::Tab);
        assert_eq!(settings.focus, SettingsField::Name);
    }

    #[test]
    fn a_web_app_is_kept_when_turned_off_and_needs_an_address_when_on() {
        let mut settings = settings();
        assert_eq!(settings.preview(), Ok(None));
        settings.web = true;
        assert!(settings.preview().is_err());
        settings.address.insert("ftp://shop");
        assert!(settings.preview().is_err());
        settings.address = TextInput::new("localhost:3000");
        settings.web = false;
        let preview = settings.preview().unwrap().unwrap();
        assert!(!preview.enabled);
        assert_eq!(preview.address.to_string(), "http://localhost:3000");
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
