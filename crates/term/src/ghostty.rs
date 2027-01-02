//! [`Emulator`] backed by libghostty-vt, Ghostty's terminal emulation core.

use std::{cell::RefCell, rc::Rc, sync::LazyLock};

use compact_str::CompactString;
use libghostty_vt::{
    RenderState, Terminal, TerminalOptions, focus,
    key::{self, Key, Mods},
    mouse, paste,
    render::{CellIteration, CellIterator, CursorVisualStyle, Dirty, RowIterator},
    screen::{CellContentTag, CellWide},
    style::{PaletteIndex, RgbColor, StyleColor, Underline},
    terminal::{
        ConformanceLevel, DeviceAttributeFeature, DeviceAttributes, DeviceType, Mode,
        PrimaryDeviceAttributes, ScrollViewport, SecondaryDeviceAttributes, SizeReportSize,
        TertiaryDeviceAttributes,
    },
};

use crate::{
    Attrs, Cell, CellWidth, Color, Cursor, CursorShape, Emulator, GridSize, KeyCode, KeyInput,
    Modifiers, MouseAction, MouseButton, MouseInput, Result, Rgb, Screen, ScreenInfo, Scroll,
    ScrollPosition, TerminalColors,
};

/// Lines of history kept per terminal.
const SCROLLBACK_LINES: usize = 10_000;

/// Room made in an output buffer before a key or mouse event is encoded
/// into it, more than any sequence takes. libghostty-vt grows a buffer
/// that already holds bytes by too little when a sequence does not fit,
/// and the event would be lost.
const SEQUENCE_ROOM: usize = 64;

/// Cell size reported to programs when the outer terminal does not tell us.
const FALLBACK_CELL_PX: (u16, u16) = (8, 16);

/// Answer to XTVERSION (`CSI > q`).
static XTVERSION: LazyLock<String> =
    LazyLock::new(|| format!("{} {}", meta::APP_NAME, meta::VERSION));

/// Answer to device attribute queries: a VT220 with ANSI colors.
const DEVICE_ATTRIBUTES: PrimaryDeviceAttributes = PrimaryDeviceAttributes::new(
    ConformanceLevel::VT220,
    &[
        DeviceAttributeFeature::COLUMNS_132,
        DeviceAttributeFeature::SELECTIVE_ERASE,
        DeviceAttributeFeature::ANSI_COLOR,
    ],
);

/// Terminal emulation with libghostty-vt. `!Send`: lives on its session thread.
pub struct GhosttyEmulator {
    terminal: Terminal<'static, 'static>,
    render: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    key_encoder: key::Encoder<'static>,
    key_event: key::Event<'static>,
    mouse_encoder: mouse::Encoder<'static>,
    mouse_event: mouse::Event<'static>,
    /// Mouse buttons currently held, for motion reports.
    buttons_down: u8,
    /// Replies collected by the `on_pty_write` effect during [`Emulator::feed`].
    replies: Rc<RefCell<Vec<u8>>>,
    /// Current size, shared with the size-report effect.
    size: Rc<RefCell<GridSize>>,
    /// The cursor and state of the last snapshot: they change without
    /// marking the screen dirty, e.g. a cursor moving back a word.
    shown: Option<(Option<Cursor>, ScreenInfo)>,
    /// The cells of the last snapshot, row by row: rows that did not change
    /// since are not read again.
    last_cells: Vec<Cell>,
}

impl std::fmt::Debug for GhosttyEmulator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GhosttyEmulator").field("size", &self.size.borrow()).finish_non_exhaustive()
    }
}

impl GhosttyEmulator {
    pub fn new(size: GridSize) -> Result<Self> {
        let size = with_cell_px(size.clamped());
        let mut terminal = Terminal::new(TerminalOptions {
            cols: size.cols,
            rows: size.rows,
            max_scrollback: SCROLLBACK_LINES,
        })?;
        terminal.resize(
            size.cols,
            size.rows,
            u32::from(size.cell_width_px),
            u32::from(size.cell_height_px),
        )?;

        let replies = Rc::new(RefCell::new(Vec::new()));
        let shared_size = Rc::new(RefCell::new(size));
        register_effects(&mut terminal, &replies, &shared_size)?;

        Ok(Self {
            terminal,
            render: RenderState::new()?,
            rows: RowIterator::new()?,
            cells: CellIterator::new()?,
            key_encoder: key::Encoder::new()?,
            key_event: key::Event::new()?,
            mouse_encoder: mouse::Encoder::new()?,
            mouse_event: mouse::Event::new()?,
            buttons_down: 0,
            replies,
            size: shared_size,
            shown: None,
            last_cells: Vec::new(),
        })
    }

    /// Factory for [`crate::TerminalSession::spawn`].
    pub fn factory() -> crate::EmulatorFactory {
        Box::new(|size| Ok(Box::new(Self::new(size)?)))
    }

    fn read_info(&self) -> Result<ScreenInfo> {
        let scrollbar = self.terminal.scrollbar()?;
        Ok(ScreenInfo {
            title: self.terminal.title()?.to_owned(),
            mouse_tracking: self.terminal.is_mouse_tracking()?,
            alternate_screen: self.terminal.active_screen()?
                == libghostty_vt::screen::Screen::Alternate,
            scroll: ScrollPosition {
                total: scrollbar.total,
                offset: scrollbar.offset,
                visible: scrollbar.len,
            },
            prompts: Vec::new(),
            taken_to: None,
            seeking: false,
        })
    }

    fn read_cursor(snapshot: &libghostty_vt::render::Snapshot<'_, '_>) -> Result<Option<Cursor>> {
        if !snapshot.cursor_visible()? {
            return Ok(None);
        }
        let Some(viewport) = snapshot.cursor_viewport()? else {
            return Ok(None);
        };
        let shape = match snapshot.cursor_visual_style()? {
            CursorVisualStyle::Bar => CursorShape::Bar,
            CursorVisualStyle::Underline => CursorShape::Underline,
            _ => CursorShape::Block,
        };
        Ok(Some(Cursor {
            x: viewport.x,
            y: viewport.y,
            shape,
            blinking: snapshot.cursor_blinking()?,
        }))
    }
}

impl Emulator for GhosttyEmulator {
    fn feed(&mut self, output: &[u8], replies: &mut Vec<u8>) {
        self.terminal.vt_write(output);
        replies.append(&mut self.replies.borrow_mut());
    }

    fn resize(&mut self, size: GridSize) -> Result<()> {
        let size = with_cell_px(size.clamped());
        self.terminal.resize(
            size.cols,
            size.rows,
            u32::from(size.cell_width_px),
            u32::from(size.cell_height_px),
        )?;
        *self.size.borrow_mut() = size;
        Ok(())
    }

    fn encode_key(&mut self, input: KeyInput, out: &mut Vec<u8>) -> Result<()> {
        let (key, unshifted) = ghostty_key(input.code);
        let text = match input.code {
            KeyCode::Char(c) if !input.modifiers.contains(Modifiers::CTRL) => Some(c.to_string()),
            _ => None,
        };
        self.key_event
            .set_action(key::Action::Press)
            .set_key(key)
            .set_mods(ghostty_mods(input.modifiers))
            .set_utf8(text)
            .set_unshifted_codepoint(unshifted.unwrap_or('\0'));
        out.reserve(SEQUENCE_ROOM);
        self.key_encoder
            .set_options_from_terminal(&self.terminal)
            // Whether a Mac's Option key is Alt was the outer terminal's to
            // say: what comes here as Alt is Alt.
            .set_macos_option_as_alt(key::OptionAsAlt::True)
            .encode_to_vec(&self.key_event, out)?;
        Ok(())
    }

    fn encode_mouse(&mut self, input: MouseInput, out: &mut Vec<u8>) -> Result<bool> {
        if !self.terminal.is_mouse_tracking()? {
            return Ok(false);
        }
        let size = *self.size.borrow();
        let (action, button) = match input.action {
            MouseAction::Press(b) => {
                self.buttons_down |= button_bit(b);
                (mouse::Action::Press, Some(ghostty_button(b)))
            }
            MouseAction::Release(b) => {
                self.buttons_down &= !button_bit(b);
                (mouse::Action::Release, Some(ghostty_button(b)))
            }
            MouseAction::Drag(b) => (mouse::Action::Motion, Some(ghostty_button(b))),
            MouseAction::Move => (mouse::Action::Motion, None),
            MouseAction::ScrollUp => (mouse::Action::Press, Some(mouse::Button::Four)),
            MouseAction::ScrollDown => (mouse::Action::Press, Some(mouse::Button::Five)),
        };
        let (cell_w, cell_h) = (f32::from(size.cell_width_px), f32::from(size.cell_height_px));
        self.mouse_event
            .set_action(action)
            .set_button(button)
            .set_mods(ghostty_mods(input.modifiers))
            .set_position(mouse::Position {
                x: (f32::from(input.x) + 0.5) * cell_w,
                y: (f32::from(input.y) + 0.5) * cell_h,
            });
        let before = out.len();
        out.reserve(SEQUENCE_ROOM);
        self.mouse_encoder
            .set_options_from_terminal(&self.terminal)
            .set_size(mouse::EncoderSize {
                screen_width: u32::from(size.cols) * u32::from(size.cell_width_px),
                screen_height: u32::from(size.rows) * u32::from(size.cell_height_px),
                cell_width: u32::from(size.cell_width_px),
                cell_height: u32::from(size.cell_height_px),
                padding_top: 0,
                padding_bottom: 0,
                padding_right: 0,
                padding_left: 0,
            })
            .set_any_button_pressed(self.buttons_down != 0)
            .encode_to_vec(&self.mouse_event, out)?;
        Ok(out.len() > before)
    }

    fn encode_paste(&mut self, text: &str, out: &mut Vec<u8>) -> Result<()> {
        // Bracketed paste markers add 12 bytes; the encoder reports the
        // required size should that ever be too small.
        let bracketed = self.terminal.mode(Mode::BRACKETED_PASTE)?;
        let mut capacity = text.len() + 16;
        loop {
            let mut data = text.as_bytes().to_vec();
            let mut buf = vec![0; capacity];
            match paste::encode(&mut data, bracketed, &mut buf) {
                Ok(len) => {
                    out.extend_from_slice(&buf[..len]);
                    return Ok(());
                }
                Err(libghostty_vt::Error::OutOfSpace { required }) if required > capacity => {
                    capacity = required;
                }
                Err(err) => return Err(err.into()),
            }
        }
    }

    fn encode_focus(&mut self, focused: bool, out: &mut Vec<u8>) -> Result<()> {
        if self.terminal.mode(Mode::FOCUS_EVENT)? {
            let event = if focused { focus::Event::Gained } else { focus::Event::Lost };
            let mut buf = [0; 8];
            let len = event.encode(&mut buf)?;
            out.extend_from_slice(&buf[..len]);
        }
        Ok(())
    }

    fn scroll(&mut self, scroll: Scroll) {
        match scroll {
            Scroll::Lines(delta) => self.terminal.scroll_viewport(ScrollViewport::Delta(delta)),
            Scroll::To(row) => {
                self.terminal.scroll_viewport(ScrollViewport::Top);
                let delta = isize::try_from(row).unwrap_or(isize::MAX);
                self.terminal.scroll_viewport(ScrollViewport::Delta(delta));
            }
            Scroll::Bottom => self.terminal.scroll_viewport(ScrollViewport::Bottom),
        }
    }

    fn set_colors(&mut self, colors: Option<&TerminalColors>) -> Result<()> {
        let Some(colors) = colors else {
            self.terminal
                .set_default_fg_color(None)?
                .set_default_bg_color(None)?
                .set_default_cursor_color(None)?
                .set_default_color_palette(None)?;
            return Ok(());
        };
        let mut palette = libghostty_vt::style::Palette::default();
        for (index, color) in (0u8..).zip(colors.ansi) {
            palette.set(PaletteIndex(index), rgb(color));
        }
        self.terminal
            .set_default_fg_color(Some(rgb(colors.foreground)))?
            .set_default_bg_color(Some(rgb(colors.background)))?
            .set_default_cursor_color(colors.cursor.map(rgb))?
            .set_default_color_palette(Some(palette))?;
        Ok(())
    }

    fn snapshot(&mut self) -> Result<Option<Screen>> {
        let info = self.read_info()?;
        let snapshot = self.render.update(&self.terminal)?;
        let cursor = Self::read_cursor(&snapshot)?;
        let unchanged = self.shown.as_ref().is_some_and(|(shown_cursor, shown_info)| {
            *shown_cursor == cursor && *shown_info == info
        });
        if snapshot.dirty()? == Dirty::Clean && unchanged {
            return Ok(None);
        }

        let size =
            GridSize { cols: snapshot.cols()?, rows: snapshot.rows()?, ..*self.size.borrow() };
        let cols = usize::from(size.cols);
        let len = cols * usize::from(size.rows);
        // Only the rows that changed are read again, unless everything did.
        let full = snapshot.dirty()? == Dirty::Full || self.last_cells.len() != len;
        if full {
            self.last_cells.clear();
            self.last_cells.resize(len, Cell::default());
        }
        let mut text = String::new();
        let mut rows = self.rows.update(&snapshot)?;
        let mut y = 0;
        while let Some(row) = rows.next() {
            if full || row.dirty()? {
                let start = y * cols;
                let mut x = 0;
                let mut row_cells = self.cells.update(row)?;
                while let Some(cell) = row_cells.next() {
                    if x < cols
                        && let Some(slot) = self.last_cells.get_mut(start + x)
                    {
                        *slot = read_cell(cell, &mut text)?;
                    }
                    x += 1;
                }
                row.set_dirty(false)?;
            }
            y += 1;
        }

        snapshot.set_dirty(Dirty::Clean)?;
        self.shown = Some((cursor, info.clone()));
        Ok(Some(Screen::new(size, self.last_cells.clone(), cursor, info)))
    }
}

/// Wires the callbacks the terminal uses to answer queries of the program.
fn register_effects(
    terminal: &mut Terminal<'static, 'static>,
    replies: &Rc<RefCell<Vec<u8>>>,
    size: &Rc<RefCell<GridSize>>,
) -> Result<()> {
    let replies = Rc::clone(replies);
    let size = Rc::clone(size);
    terminal
        .on_pty_write(move |_, data| replies.borrow_mut().extend_from_slice(data))?
        .on_xtversion(|_| Some(XTVERSION.as_str()))?
        .on_size(move |_| {
            let size = *size.borrow();
            Some(SizeReportSize {
                rows: size.rows,
                columns: size.cols,
                cell_width: u32::from(size.cell_width_px),
                cell_height: u32::from(size.cell_height_px),
            })
        })?
        .on_device_attributes(|_| {
            Some(DeviceAttributes {
                primary: DEVICE_ATTRIBUTES,
                secondary: SecondaryDeviceAttributes {
                    device_type: DeviceType::VT220,
                    firmware_version: 1,
                    rom_cartridge: 0,
                },
                tertiary: TertiaryDeviceAttributes::default(),
            })
        })?;
    Ok(())
}

fn with_cell_px(size: GridSize) -> GridSize {
    if size.cell_width_px > 0 && size.cell_height_px > 0 {
        size
    } else {
        GridSize { cell_width_px: FALLBACK_CELL_PX.0, cell_height_px: FALLBACK_CELL_PX.1, ..size }
    }
}

fn read_cell(cell: &CellIteration<'_, '_>, text: &mut String) -> Result<Cell> {
    let raw = cell.raw_cell()?;
    let width = match raw.wide()? {
        CellWide::Wide => CellWidth::Wide,
        CellWide::SpacerTail => CellWidth::Spacer,
        CellWide::Narrow | CellWide::SpacerHead => CellWidth::Narrow,
    };

    let symbol = if width != CellWidth::Spacer && cell.graphemes_len()? > 0 {
        text.clear();
        cell.graphemes_utf8(text)?;
        CompactString::from(text.as_str())
    } else {
        CompactString::default()
    };

    let mut result = Cell { symbol, width, ..Cell::default() };
    if cell.has_styling()? {
        let style = cell.style()?;
        result.fg = color(style.fg_color);
        result.bg = color(style.bg_color);
        result.attrs.set(Attrs::BOLD, style.bold);
        result.attrs.set(Attrs::FAINT, style.faint);
        result.attrs.set(Attrs::ITALIC, style.italic);
        result.attrs.set(Attrs::UNDERLINE, style.underline != Underline::None);
        result.attrs.set(Attrs::BLINK, style.blink);
        result.attrs.set(Attrs::INVERSE, style.inverse);
        result.attrs.set(Attrs::INVISIBLE, style.invisible);
        result.attrs.set(Attrs::STRIKETHROUGH, style.strikethrough);
    }
    // Erased cells carry their background color without a style.
    match raw.content_tag()? {
        CellContentTag::BgColorPalette => result.bg = Color::Indexed(raw.bg_color_palette()?.0),
        CellContentTag::BgColorRgb => {
            let c = raw.bg_color_rgb()?;
            result.bg = Color::Rgb(c.r, c.g, c.b);
        }
        CellContentTag::Codepoint | CellContentTag::CodepointGrapheme => {}
    }
    Ok(result)
}

fn color(color: StyleColor) -> Color {
    match color {
        StyleColor::None => Color::Default,
        StyleColor::Palette(index) => Color::Indexed(index.0),
        StyleColor::Rgb(c) => Color::Rgb(c.r, c.g, c.b),
    }
}

fn rgb(color: Rgb) -> RgbColor {
    RgbColor { r: color.r, g: color.g, b: color.b }
}

fn button_bit(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Middle => 2,
        MouseButton::Right => 4,
    }
}

fn ghostty_button(button: MouseButton) -> mouse::Button {
    match button {
        MouseButton::Left => mouse::Button::Left,
        MouseButton::Middle => mouse::Button::Middle,
        MouseButton::Right => mouse::Button::Right,
    }
}

fn ghostty_mods(modifiers: Modifiers) -> Mods {
    let mut mods = Mods::empty();
    mods.set(Mods::SHIFT, modifiers.contains(Modifiers::SHIFT));
    mods.set(Mods::ALT, modifiers.contains(Modifiers::ALT));
    mods.set(Mods::CTRL, modifiers.contains(Modifiers::CTRL));
    mods.set(Mods::SUPER, modifiers.contains(Modifiers::SUPER));
    mods
}

/// Physical key and its unshifted character, as the encoder expects them.
fn ghostty_key(code: KeyCode) -> (Key, Option<char>) {
    match code {
        KeyCode::Char(c) => (char_key(c), Some(c.to_ascii_lowercase())),
        KeyCode::Enter => (Key::Enter, None),
        KeyCode::Tab => (Key::Tab, None),
        KeyCode::Backspace => (Key::Backspace, None),
        KeyCode::Escape => (Key::Escape, None),
        KeyCode::Up => (Key::ArrowUp, None),
        KeyCode::Down => (Key::ArrowDown, None),
        KeyCode::Left => (Key::ArrowLeft, None),
        KeyCode::Right => (Key::ArrowRight, None),
        KeyCode::Home => (Key::Home, None),
        KeyCode::End => (Key::End, None),
        KeyCode::PageUp => (Key::PageUp, None),
        KeyCode::PageDown => (Key::PageDown, None),
        KeyCode::Insert => (Key::Insert, None),
        KeyCode::Delete => (Key::Delete, None),
        KeyCode::F(n) => (function_key(n), None),
    }
}

fn char_key(c: char) -> Key {
    const LETTERS: [Key; 26] = [
        Key::A,
        Key::B,
        Key::C,
        Key::D,
        Key::E,
        Key::F,
        Key::G,
        Key::H,
        Key::I,
        Key::J,
        Key::K,
        Key::L,
        Key::M,
        Key::N,
        Key::O,
        Key::P,
        Key::Q,
        Key::R,
        Key::S,
        Key::T,
        Key::U,
        Key::V,
        Key::W,
        Key::X,
        Key::Y,
        Key::Z,
    ];
    const DIGITS: [Key; 10] = [
        Key::Digit0,
        Key::Digit1,
        Key::Digit2,
        Key::Digit3,
        Key::Digit4,
        Key::Digit5,
        Key::Digit6,
        Key::Digit7,
        Key::Digit8,
        Key::Digit9,
    ];
    match c.to_ascii_lowercase() {
        l @ 'a'..='z' => LETTERS[usize::from(l as u8 - b'a')],
        d @ '0'..='9' => DIGITS[usize::from(d as u8 - b'0')],
        ' ' => Key::Space,
        '`' => Key::Backquote,
        '\\' => Key::Backslash,
        '[' => Key::BracketLeft,
        ']' => Key::BracketRight,
        ',' => Key::Comma,
        '=' => Key::Equal,
        '-' => Key::Minus,
        '.' => Key::Period,
        '\'' => Key::Quote,
        ';' => Key::Semicolon,
        '/' => Key::Slash,
        _ => Key::Unidentified,
    }
}

fn function_key(n: u8) -> Key {
    const KEYS: [Key; 25] = [
        Key::F1,
        Key::F2,
        Key::F3,
        Key::F4,
        Key::F5,
        Key::F6,
        Key::F7,
        Key::F8,
        Key::F9,
        Key::F10,
        Key::F11,
        Key::F12,
        Key::F13,
        Key::F14,
        Key::F15,
        Key::F16,
        Key::F17,
        Key::F18,
        Key::F19,
        Key::F20,
        Key::F21,
        Key::F22,
        Key::F23,
        Key::F24,
        Key::F25,
    ];
    n.checked_sub(1).and_then(|i| KEYS.get(usize::from(i)).copied()).unwrap_or(Key::Unidentified)
}
