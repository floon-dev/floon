//! Adding a database to a project, or changing one saved: its type, where
//! it is and how to sign in; tested before saving, if wanted.
//!
//! ```text
//! ╭─ Add a database ─────────────────────────────────────────╮
//! │  Type        ▐ MySQL  MariaDB  PostgreSQL  SQLite ▌      │
//! │  Name        ▐ shop                                  ▌   │
//! │  Server ──────────────────────────────────────────────   │
//! │  Host        ▐ 127.0.0.1                 ▌ Port ▐ 3306 ▌ │
//! │  …                                                       │
//! │  Password    ▐ ••••••                                ▌   │
//! │  [✓] SSH tunnel ──────────────────────────────────────   │
//! │  Host        ▐ example.com               ▌ Port ▐ 22   ▌ │
//! │  …           (only while it is on)                       │
//! │  ✓ Connected · MariaDB 11.4.2 · 8 ms                     │
//! │  Test                                     Cancel   Save  │
//! ╰──────────────────────────────────────────────────────────╯
//! ```
//!
//! Rows are a blank row apart where the screen has room for it.

use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use model::ProjectId;
use protocol::{ConnectionSettings, DatabaseKind, SshAuth, SshSettings};
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Position, Rect},
    style::{Modifier, Style},
};

use super::{ViewContext, buttons_ending, centered, dialog::wrap, floating_card, put, round_ends};
use crate::{
    hit::{ConnectionField, ConnectionHit, Hit, HitMap},
    widgets::TextInput,
};

/// Columns of the labels before the fields.
const LABEL: u16 = 13;

const WIDTH: u16 = 68;

/// Columns of the port's field.
const PORT: u16 = 9;

/// Rows of the line under the fields, for a test's result or what went
/// wrong.
const STATUS: u16 = 2;

/// A row of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// A field, and the one [`ConnectionDialog::beside`] it.
    Field(ConnectionField),
    /// The heading of where the database server is.
    Server,
    /// The heading of the SSH tunnel, which turns it on and off.
    Ssh,
}

/// What the dialog asks of the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionOutcome {
    None,
    Cancel,
    /// Connect with these settings, to see that they work; the answer is
    /// told apart by `attempt`.
    Test {
        settings: ConnectionSettings,
        attempt: u64,
    },
    Save(ConnectionSettings),
    Remove(String),
    /// Trust the SSH server's key, as the test showed it.
    Trust {
        host: String,
        port: u16,
        key: String,
    },
}

/// Where the dialog stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    Editing,
    /// Connecting with the settings as they were at this attempt.
    Testing(u64),
    /// Connected with the settings as they are.
    Connected {
        server: String,
        millis: u64,
    },
    Saving,
    Failed(String),
    /// The SSH server's key is not known: shown, to trust.
    UnknownHost {
        host: String,
        port: u16,
        key: String,
        fingerprint: String,
    },
    Trusting,
}

/// What a test of the settings found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tested {
    Connected { server: String, millis: u64 },
    UnknownHost { host: String, port: u16, key: String, fingerprint: String },
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct ConnectionDialog {
    pub project: ProjectId,
    /// The saved connection changed; none for a new one.
    id: Option<String>,
    kind: DatabaseKind,
    name: TextInput,
    host: TextInput,
    port: TextInput,
    database: TextInput,
    file: TextInput,
    user: TextInput,
    password: TextInput,
    /// Through an SSH server.
    ssh: bool,
    ssh_host: TextInput,
    ssh_port: TextInput,
    ssh_user: TextInput,
    auth: SshAuth,
    key_file: TextInput,
    ssh_secret: TextInput,
    /// How the saved one signs in to its SSH server: its secret is kept
    /// unless typed again, while that stays.
    saved_auth: Option<SshAuth>,
    focus: ConnectionField,
    status: Status,
    attempts: u64,
}

impl ConnectionDialog {
    /// A new database for `project`.
    #[must_use]
    pub fn new(project: ProjectId) -> Self {
        Self {
            project,
            id: None,
            kind: DatabaseKind::MySql,
            name: TextInput::default(),
            host: TextInput::new("127.0.0.1"),
            port: TextInput::default(),
            database: TextInput::default(),
            file: TextInput::default(),
            user: TextInput::new("root"),
            password: TextInput::default(),
            ssh: false,
            ssh_host: TextInput::default(),
            ssh_port: TextInput::default(),
            ssh_user: TextInput::default(),
            auth: SshAuth::Key,
            key_file: TextInput::default(),
            ssh_secret: TextInput::default(),
            saved_auth: None,
            focus: ConnectionField::Type,
            status: Status::Editing,
            attempts: 0,
        }
    }

    /// The settings of a saved database, to change; its password stays
    /// as it is unless typed again.
    #[must_use]
    pub fn edit(project: ProjectId, settings: ConnectionSettings) -> Self {
        let kind = settings.kind.unwrap_or(DatabaseKind::MySql);
        let ssh = settings.ssh.map(|ssh| *ssh).unwrap_or_default();
        let port = |port: Option<u16>| port.map(|port| port.to_string()).unwrap_or_default();
        let (database, file) = if kind.is_file() {
            (TextInput::default(), TextInput::new(&settings.database))
        } else {
            (TextInput::new(&settings.database), TextInput::default())
        };
        Self {
            id: settings.id,
            kind,
            name: TextInput::new(&settings.name),
            host: TextInput::new(&settings.host),
            port: TextInput::new(&port(settings.port)),
            database,
            file,
            user: TextInput::new(&settings.user),
            ssh: !ssh.host.is_empty(),
            ssh_host: TextInput::new(&ssh.host),
            ssh_port: TextInput::new(&port(ssh.port)),
            ssh_user: TextInput::new(&ssh.user),
            auth: ssh.auth,
            key_file: TextInput::new(&ssh.key_file),
            saved_auth: (!ssh.host.is_empty()).then_some(ssh.auth),
            focus: ConnectionField::Name,
            ..Self::new(project)
        }
    }

    /// Whether it waits for the engine, so its spinner needs frames.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(self.status, Status::Testing(_) | Status::Saving | Status::Trusting)
    }

    /// The answer to test `attempt`. Dropped if the settings changed
    /// since.
    pub fn tested(&mut self, attempt: u64, tested: Tested) {
        if self.status != Status::Testing(attempt) {
            return;
        }
        self.status = match tested {
            Tested::Connected { server, millis } => Status::Connected { server, millis },
            Tested::UnknownHost { host, port, key, fingerprint } => {
                Status::UnknownHost { host, port, key, fingerprint }
            }
            Tested::Failed(message) => Status::Failed(message),
        };
    }

    /// The SSH server's key is trusted now: tested again.
    pub fn trusted(&mut self) -> ConnectionOutcome {
        if self.status == Status::Trusting { self.test() } else { ConnectionOutcome::None }
    }

    /// Saving failed: why.
    pub fn failed(&mut self, message: String) {
        self.status = Status::Failed(message);
    }

    /// The rows shown, top to bottom.
    fn rows(&self) -> Vec<Row> {
        use ConnectionField::{
            Database, File, Host, KeyFile, Name, Password, SshAuth as Auth, SshHost, SshSecret,
            SshUser, Type, User,
        };
        if self.kind.is_file() {
            return vec![Row::Field(Type), Row::Field(Name), Row::Field(File)];
        }
        let mut rows = vec![Row::Field(Type), Row::Field(Name), Row::Server];
        rows.extend([Host, Database, User, Password].map(Row::Field));
        rows.push(Row::Ssh);
        if self.ssh {
            rows.extend([SshHost, SshUser, Auth].map(Row::Field));
            match self.auth {
                SshAuth::Key => rows.extend([KeyFile, SshSecret].map(Row::Field)),
                SshAuth::Password => rows.push(Row::Field(SshSecret)),
            }
        }
        rows
    }

    /// The fields, in the order Tab goes through them.
    fn fields(&self) -> Vec<ConnectionField> {
        self.rows()
            .into_iter()
            .flat_map(|row| match row {
                Row::Field(field) => [Some(field), Self::beside(field)],
                Row::Ssh => [Some(ConnectionField::Via), None],
                Row::Server => [None, None],
            })
            .flatten()
            .collect()
    }

    /// The field drawn beside `field`, in its row.
    fn beside(field: ConnectionField) -> Option<ConnectionField> {
        match field {
            ConnectionField::Host => Some(ConnectionField::Port),
            ConnectionField::SshHost => Some(ConnectionField::SshPort),
            _ => None,
        }
    }

    /// A field's label: the secret's says which it is.
    fn label(&self, field: ConnectionField) -> &'static str {
        match field {
            ConnectionField::SshSecret if self.auth == SshAuth::Key => "Passphrase",
            field => field.label(),
        }
    }

    fn input(&self, field: ConnectionField) -> Option<&TextInput> {
        Some(match field {
            ConnectionField::Type | ConnectionField::Via | ConnectionField::SshAuth => return None,
            ConnectionField::Name => &self.name,
            ConnectionField::Host => &self.host,
            ConnectionField::Port => &self.port,
            ConnectionField::Database => &self.database,
            ConnectionField::File => &self.file,
            ConnectionField::User => &self.user,
            ConnectionField::Password => &self.password,
            ConnectionField::SshHost => &self.ssh_host,
            ConnectionField::SshPort => &self.ssh_port,
            ConnectionField::SshUser => &self.ssh_user,
            ConnectionField::KeyFile => &self.key_file,
            ConnectionField::SshSecret => &self.ssh_secret,
        })
    }

    fn input_mut(&mut self, field: ConnectionField) -> Option<&mut TextInput> {
        Some(match field {
            ConnectionField::Type | ConnectionField::Via | ConnectionField::SshAuth => return None,
            ConnectionField::Name => &mut self.name,
            ConnectionField::Host => &mut self.host,
            ConnectionField::Port => &mut self.port,
            ConnectionField::Database => &mut self.database,
            ConnectionField::File => &mut self.file,
            ConnectionField::User => &mut self.user,
            ConnectionField::Password => &mut self.password,
            ConnectionField::SshHost => &mut self.ssh_host,
            ConnectionField::SshPort => &mut self.ssh_port,
            ConnectionField::SshUser => &mut self.ssh_user,
            ConnectionField::KeyFile => &mut self.key_file,
            ConnectionField::SshSecret => &mut self.ssh_secret,
        })
    }

    /// Edits the focused field with `edit`; a test's result no longer
    /// holds once a value changes.
    fn edit_focused(&mut self, edit: impl FnOnce(&mut TextInput)) {
        let focus = self.focus;
        let Some(input) = self.input_mut(focus) else { return };
        let before = input.value().to_owned();
        edit(input);
        if input.value() != before {
            self.status = Status::Editing;
        }
    }

    fn step(&mut self, by: isize) {
        let fields = self.fields();
        let at = fields.iter().position(|field| *field == self.focus).unwrap_or(0);
        let next = at.saturating_add_signed(by).min(fields.len() - 1);
        self.focus = fields[next];
    }

    fn choose(&mut self, kind: DatabaseKind) {
        if kind != self.kind {
            self.kind = kind;
            self.status = Status::Editing;
        }
    }

    fn choose_via(&mut self, ssh: bool) {
        if ssh != self.ssh {
            self.ssh = ssh;
            self.status = Status::Editing;
        }
    }

    fn choose_auth(&mut self, auth: SshAuth) {
        if auth != self.auth {
            self.auth = auth;
            self.status = Status::Editing;
        }
    }

    /// The next choice of the focused band, `by` steps on.
    fn choose_next(&mut self, by: isize) {
        let next = |at: usize, len: usize| {
            (at.cast_signed() + by).rem_euclid(len.cast_signed()).cast_unsigned()
        };
        match self.focus {
            ConnectionField::Type => {
                let all = DatabaseKind::ALL;
                let at = all.iter().position(|kind| *kind == self.kind).unwrap_or(0);
                self.choose(all[next(at, all.len())]);
            }
            ConnectionField::Via => self.choose_via(!self.ssh),
            ConnectionField::SshAuth => {
                let all = SshAuth::ALL;
                let at = all.iter().position(|auth| *auth == self.auth).unwrap_or(0);
                self.choose_auth(all[next(at, all.len())]);
            }
            _ => {}
        }
    }

    /// The settings typed, checked.
    fn settings(&self) -> Result<ConnectionSettings, String> {
        let port = |input: &TextInput| match input.value().trim() {
            "" => Ok(None),
            port => port.parse().map(Some).map_err(|_| "The port is a number up to 65535."),
        };
        let password = self.password.value();
        let ssh = if self.ssh && !self.kind.is_file() {
            let secret = self.ssh_secret.value();
            // Kept unless typed again, or another way to sign in chosen.
            let kept = self.saved_auth == Some(self.auth) && secret.is_empty();
            Some(Box::new(SshSettings {
                host: self.ssh_host.value().trim().to_owned(),
                port: port(&self.ssh_port)?,
                user: self.ssh_user.value().trim().to_owned(),
                auth: self.auth,
                key_file: self.key_file.value().trim().to_owned(),
                secret: (!kept).then(|| secret.to_owned()),
            }))
        } else {
            None
        };
        Ok(ConnectionSettings {
            id: self.id.clone(),
            name: self.name.value().trim().to_owned(),
            kind: Some(self.kind),
            host: self.host.value().trim().to_owned(),
            port: port(&self.port)?,
            database: if self.kind.is_file() { &self.file } else { &self.database }
                .value()
                .trim()
                .to_owned(),
            user: self.user.value().trim().to_owned(),
            // Kept unless typed again, when changing a saved one.
            password: (self.id.is_none() || !password.is_empty()).then(|| password.to_owned()),
            ssh,
        })
    }

    /// Trusts the SSH server's key the test showed.
    fn trust(&mut self) -> ConnectionOutcome {
        let Status::UnknownHost { host, port, key, .. } = &self.status else {
            return ConnectionOutcome::None;
        };
        let outcome =
            ConnectionOutcome::Trust { host: host.clone(), port: *port, key: key.clone() };
        self.status = Status::Trusting;
        outcome
    }

    fn test(&mut self) -> ConnectionOutcome {
        match self.settings() {
            Ok(settings) => {
                self.attempts += 1;
                self.status = Status::Testing(self.attempts);
                ConnectionOutcome::Test { settings, attempt: self.attempts }
            }
            Err(error) => {
                self.status = Status::Failed(error);
                ConnectionOutcome::None
            }
        }
    }

    fn save(&mut self) -> ConnectionOutcome {
        match self.settings() {
            Ok(settings) => {
                self.status = Status::Saving;
                ConnectionOutcome::Save(settings)
            }
            Err(error) => {
                self.status = Status::Failed(error);
                ConnectionOutcome::None
            }
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> ConnectionOutcome {
        if matches!(self.status, Status::Saving | Status::Trusting) {
            return ConnectionOutcome::None;
        }
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => return ConnectionOutcome::Cancel,
            KeyCode::Enter => return self.save(),
            KeyCode::Char('t') if control => {
                return if matches!(self.status, Status::UnknownHost { .. }) {
                    self.trust()
                } else {
                    self.test()
                };
            }
            KeyCode::Tab => self.step(if shift { -1 } else { 1 }),
            KeyCode::BackTab | KeyCode::Up => self.step(-1),
            KeyCode::Down => self.step(1),
            KeyCode::Char(' ') if self.focus == ConnectionField::Via => self.choose_via(!self.ssh),
            KeyCode::Left | KeyCode::Right
                if matches!(
                    self.focus,
                    ConnectionField::Type | ConnectionField::Via | ConnectionField::SshAuth
                ) =>
            {
                self.choose_next(if key.code == KeyCode::Left { -1 } else { 1 });
            }
            _ => self.edit_focused(|input| {
                input.handle_key(key);
            }),
        }
        ConnectionOutcome::None
    }

    pub fn paste(&mut self, text: &str) {
        if !matches!(self.status, Status::Saving | Status::Trusting) {
            self.edit_focused(|input| input.insert(text.trim()));
        }
    }

    pub fn click(&mut self, hit: Hit) -> ConnectionOutcome {
        if matches!(self.status, Status::Saving | Status::Trusting) {
            return ConnectionOutcome::None;
        }
        match hit {
            Hit::Connection(ConnectionHit::Field(field)) => self.focus = field,
            Hit::Connection(ConnectionHit::Type(index)) => {
                self.focus = ConnectionField::Type;
                self.choose(DatabaseKind::ALL[index.min(DatabaseKind::ALL.len() - 1)]);
            }
            Hit::Connection(ConnectionHit::Via(ssh)) => {
                self.focus = ConnectionField::Via;
                self.choose_via(ssh);
            }
            Hit::Connection(ConnectionHit::Auth(index)) => {
                self.focus = ConnectionField::SshAuth;
                self.choose_auth(SshAuth::ALL[index.min(SshAuth::ALL.len() - 1)]);
            }
            Hit::Connection(ConnectionHit::Test) => return self.test(),
            Hit::Connection(ConnectionHit::Trust) => return self.trust(),
            Hit::Connection(ConnectionHit::Save) => return self.save(),
            Hit::Connection(ConnectionHit::Cancel) | Hit::Backdrop => {
                return ConnectionOutcome::Cancel;
            }
            Hit::Connection(ConnectionHit::Remove) => {
                if let Some(id) = &self.id {
                    return ConnectionOutcome::Remove(id.clone());
                }
            }
            _ => {}
        }
        ConnectionOutcome::None
    }

    /// The name it gets when none is typed, as the engine gives it: the
    /// database's, else the host's, or the file's.
    fn default_name(&self) -> String {
        let name = if self.kind.is_file() {
            let file = Path::new(self.file.value().trim());
            file.file_name().and_then(|name| name.to_str()).unwrap_or_default()
        } else {
            [&self.database, &self.host]
                .into_iter()
                .map(|input| input.value().trim())
                .find(|value| !value.is_empty())
                .unwrap_or_default()
        };
        if name.is_empty() { "Optional".into() } else { name.to_owned() }
    }

    /// Rows from one row to the next: a blank row apart where they fit.
    fn spacing(&self, screen: Rect) -> u16 {
        if self.height(2) <= screen.height { 2 } else { 1 }
    }

    /// Rows of the card: a blank row, the rows, the status, a blank row,
    /// the buttons, and the border.
    fn height(&self, spacing: u16) -> u16 {
        let rows = u16::try_from(self.rows().len()).unwrap_or(0);
        1 + spacing * rows + STATUS + 2 + 2
    }

    #[must_use]
    pub fn area(&self, screen: Rect) -> Rect {
        centered(screen, WIDTH, self.height(self.spacing(screen)))
    }
}

pub fn render(
    dialog: &ConnectionDialog,
    screen: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) -> Option<Position> {
    hits.add(screen, Hit::Backdrop);
    let area = dialog.area(screen);
    let inner = area.inner(Margin::new(3, 1));
    let title = if dialog.id.is_some() { "Change database" } else { "Add a database" };
    let title_style = Style::new().add_modifier(Modifier::BOLD);
    floating_card(
        buf,
        area,
        (title, inner.x, title_style),
        ctx.theme.float_border,
        ctx.theme.surface,
    );
    hits.add(area, Hit::Overlay);
    let field_x = inner.x + LABEL;
    let right = inner.right();
    let spacing = dialog.spacing(screen);
    let mut cursor = None;
    let mut y = inner.y + 1;
    for row in dialog.rows() {
        let line = Rect::new(inner.x, y, inner.width, 1);
        y += spacing;
        let field = match row {
            Row::Server => {
                let seen = if dialog.ssh { "seen from the SSH host" } else { "" };
                heading(line, None, "Server", seen, buf, ctx);
                continue;
            }
            Row::Ssh => {
                let check = Some((dialog.ssh, dialog.focus == ConnectionField::Via));
                heading(line, check, "SSH tunnel", "", buf, ctx);
                hits.add(line, Hit::Connection(ConnectionHit::Via(!dialog.ssh)));
                continue;
            }
            Row::Field(field) => field,
        };
        hits.add(line, Hit::Connection(ConnectionHit::Field(field)));
        let label = dialog.label(field);
        put(buf, line.x, line.y, label, label_style(dialog, field, ctx), field_x);
        let rest = Rect::new(field_x, line.y, right - field_x, 1);
        match (field, ConnectionDialog::beside(field)) {
            (ConnectionField::Type, _) => {
                let names: Vec<&str> = DatabaseKind::ALL.iter().map(|kind| kind.name()).collect();
                let at = DatabaseKind::ALL.iter().position(|kind| *kind == dialog.kind);
                let hit = |index| Hit::Connection(ConnectionHit::Type(index));
                band(dialog, field, (&names, at.unwrap_or(0), hit), rest, buf, ctx, hits);
            }
            (ConnectionField::SshAuth, _) => {
                let names: Vec<&str> = SshAuth::ALL.iter().map(|auth| auth.name()).collect();
                let at = SshAuth::ALL.iter().position(|auth| *auth == dialog.auth);
                let hit = |index| Hit::Connection(ConnectionHit::Auth(index));
                band(dialog, field, (&names, at.unwrap_or(0), hit), rest, buf, ctx, hits);
            }
            (field, Some(port)) => {
                let port_x = right - PORT;
                let label_x = port_x - 5;
                let host = Rect::new(field_x, line.y, label_x.saturating_sub(field_x + 1), 1);
                cursor = text_box(dialog, field, host, buf, ctx).or(cursor);
                let hit = Hit::Connection(ConnectionHit::Field(port));
                hits.add(Rect::new(label_x, line.y, right - label_x, 1), hit);
                put(buf, label_x, line.y, port.label(), label_style(dialog, port, ctx), port_x);
                let port_box = Rect::new(port_x, line.y, PORT, 1);
                cursor = text_box(dialog, port, port_box, buf, ctx).or(cursor);
            }
            (field, None) => cursor = text_box(dialog, field, rest, buf, ctx).or(cursor),
        }
    }
    status(dialog, Rect::new(inner.x, y, inner.width, STATUS), buf, ctx);
    buttons(dialog, inner, buf, ctx, hits);
    cursor
}

/// A heading over the rows that follow, ruled to the right: with a check
/// box, `(on, focused)`, where it turns them on and off.
fn heading(
    line: Rect,
    check: Option<(bool, bool)>,
    text: &str,
    detail: &str,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) {
    let right = line.right();
    let mut x = line.x;
    let mut style = ctx.theme.heading;
    if let Some((on, focused)) = check {
        let (mark, mark_style) = if on {
            (" ✓ ", ctx.theme.selected)
        } else {
            ("   ", if focused { ctx.theme.field_focus } else { ctx.theme.field })
        };
        let drawn = put(buf, x, line.y, mark, mark_style, right);
        round_ends(buf, drawn, ctx.theme.surface_color());
        x = drawn.right() + 1;
        if focused {
            style = Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD);
        }
    }
    x = put(buf, x, line.y, text, style, right).right() + 1;
    if !detail.is_empty() {
        x = put(buf, x, line.y, detail, ctx.theme.muted, right).right() + 1;
    }
    let rule = "─".repeat(usize::from(right.saturating_sub(x)));
    put(buf, x, line.y, &rule, ctx.theme.border, right);
}

/// A field's label: in the accent while it has the keys.
fn label_style(dialog: &ConnectionDialog, field: ConnectionField, ctx: &ViewContext<'_>) -> Style {
    if dialog.focus == field {
        Style::new().fg(ctx.theme.accent).add_modifier(Modifier::BOLD)
    } else {
        ctx.theme.secondary
    }
}

/// Choices, as one band with the chosen one filled: their names, the
/// chosen one's place, and the hit of each.
fn band(
    dialog: &ConnectionDialog,
    field: ConnectionField,
    (names, chosen, hit_of): (&[&str], usize, impl Fn(usize) -> Hit),
    row: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let focused = dialog.focus == field;
    let band = if focused { ctx.theme.field_focus } else { ctx.theme.field };
    let mut x = row.x + 1;
    for (index, name) in names.iter().enumerate() {
        let hit = hit_of(index);
        let style = if index == chosen {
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

/// A text field as a filled box, the password as dots; returns where the
/// cursor is if it has the keys.
fn text_box(
    dialog: &ConnectionDialog,
    field: ConnectionField,
    rect: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
) -> Option<Position> {
    let focused = dialog.focus == field;
    let style = if focused { ctx.theme.field_focus } else { ctx.theme.field };
    buf.set_style(rect, style);
    let text = Rect::new(rect.x + 1, rect.y, rect.width.saturating_sub(2), 1);
    let input = dialog.input(field)?;
    let at = if matches!(field, ConnectionField::Password | ConnectionField::SshSecret) {
        input.masked().render(text, buf, style)
    } else {
        input.render(text, buf, style)
    };
    if input.value().is_empty() {
        let hint = match field {
            ConnectionField::Name => Some(dialog.default_name()),
            ConnectionField::Port => dialog.kind.default_port().map(|port| port.to_string()),
            ConnectionField::File => Some("database/database.sqlite".into()),
            ConnectionField::Password if dialog.id.is_some() => Some("Unchanged".into()),
            ConnectionField::SshPort => Some("22".into()),
            ConnectionField::SshUser => local_user(),
            ConnectionField::KeyFile => Some("Your key in ~/.ssh".into()),
            ConnectionField::SshSecret if dialog.saved_auth == Some(dialog.auth) => {
                Some("Unchanged".into())
            }
            ConnectionField::SshSecret => (dialog.auth == SshAuth::Key).then(|| "Optional".into()),
            _ => None,
        };
        if let Some(hint) = hint {
            put(buf, text.x, text.y, &hint, style.patch(ctx.theme.muted), text.right());
        }
    }
    round_ends(buf, rect, ctx.theme.surface_color());
    focused.then_some(at)
}

/// The line under the fields: where a file is looked for, how the test
/// went, or what went wrong.
fn status(dialog: &ConnectionDialog, area: Rect, buf: &mut Buffer, ctx: &ViewContext<'_>) {
    if let Status::UnknownHost { host, port, fingerprint, .. } = &dialog.status {
        let at = if *port == 22 { host.clone() } else { format!("{host}:{port}") };
        let first = format!("? New SSH server {at}. Trust its key?");
        put(buf, area.x, area.y, &first, Style::new().fg(ctx.theme.attention), area.right());
        put(buf, area.x + 2, area.y + 1, fingerprint, ctx.theme.secondary, area.right());
        return;
    }
    let (text, style) = match &dialog.status {
        Status::Editing | Status::Saving if dialog.kind.is_file() => {
            ("In the project's folder, or a full path.".to_owned(), ctx.theme.muted)
        }
        Status::Editing | Status::Saving | Status::UnknownHost { .. } => return,
        Status::Testing(_) => (format!("{} Connecting…", ctx.spinner), ctx.theme.muted),
        Status::Trusting => (format!("{} Trusting…", ctx.spinner), ctx.theme.muted),
        Status::Connected { server, millis } => {
            (format!("✓ Connected · {server} · {millis} ms"), Style::new().fg(ctx.theme.busy))
        }
        Status::Failed(message) => (format!("✗ {message}"), Style::new().fg(ctx.theme.danger)),
    };
    let lines = wrap(&text, usize::from(area.width));
    for (y, line) in (area.y..area.bottom()).zip(&lines) {
        put(buf, area.x, y, line, style, area.right());
    }
}

/// This computer's user, who signs in to an SSH server unless told
/// otherwise.
fn local_user() -> Option<String> {
    std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).ok()
}

/// Remove and Test at the left, Cancel and Save at the right.
fn buttons(
    dialog: &ConnectionDialog,
    inner: Rect,
    buf: &mut Buffer,
    ctx: &ViewContext<'_>,
    hits: &mut HitMap,
) {
    let row = inner.bottom().saturating_sub(1);
    let save = if dialog.status == Status::Saving { "Saving…" } else { "Save" };
    let right = [
        (Hit::Connection(ConnectionHit::Cancel), "Cancel", false),
        (Hit::Connection(ConnectionHit::Save), save, true),
    ];
    buttons_ending(&right, (inner.right(), row), 2, buf, ctx, hits);
    let mut x = inner.x;
    if dialog.id.is_some() {
        // In red: it forgets the database.
        let hit = Hit::Connection(ConnectionHit::Remove);
        let style = if ctx.hovered(hit) {
            ctx.theme.filled_hover(ctx.theme.danger)
        } else {
            ctx.theme.tint(ctx.theme.danger)
        };
        let drawn = put(buf, x, row, " Remove ", style, inner.right());
        hits.add(drawn, hit);
        x = drawn.right() + 2;
    }
    // Trust, in its stead, while a test waits for the key to be trusted.
    if matches!(dialog.status, Status::UnknownHost { .. }) {
        let hit = Hit::Connection(ConnectionHit::Trust);
        let style = if ctx.hovered(hit) {
            ctx.theme.filled_hover(ctx.theme.attention)
        } else {
            ctx.theme.tint(ctx.theme.attention)
        };
        hits.add(put(buf, x, row, " Trust ", style, inner.right()), hit);
        return;
    }
    let hit = Hit::Connection(ConnectionHit::Test);
    let style = if ctx.hovered(hit) { ctx.theme.hover } else { ctx.theme.button };
    hits.add(put(buf, x, row, " Test ", style, inner.right()), hit);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(dialog: &mut ConnectionDialog, text: &str) {
        for c in text.chars() {
            dialog.key(KeyEvent::from(KeyCode::Char(c)));
        }
    }

    fn control(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn connected() -> Tested {
        Tested::Connected { server: "MySQL 8.4.0".into(), millis: 3 }
    }

    fn press(dialog: &mut ConnectionDialog, code: KeyCode) -> ConnectionOutcome {
        dialog.key(KeyEvent::from(code))
    }

    /// Focuses `field` with Tab, or Shift+Tab if it is before.
    fn to(dialog: &mut ConnectionDialog, field: ConnectionField) {
        let fields = dialog.fields();
        let at = |f| fields.iter().position(|field| *field == f).expect("shown");
        let key = if at(field) < at(dialog.focus) { KeyCode::BackTab } else { KeyCode::Tab };
        while dialog.focus != field {
            press(dialog, key);
        }
    }

    #[test]
    fn through_ssh_with_a_key_and_its_server_trusted() {
        let mut dialog = ConnectionDialog::new(ProjectId::new());
        to(&mut dialog, ConnectionField::Via);
        press(&mut dialog, KeyCode::Right);
        to(&mut dialog, ConnectionField::SshHost);
        typed(&mut dialog, "example.com");
        assert_eq!(dialog.label(ConnectionField::SshSecret), "Passphrase");
        to(&mut dialog, ConnectionField::KeyFile);
        typed(&mut dialog, "~/.ssh/deploy");
        let ConnectionOutcome::Test { settings, attempt } = dialog.key(control('t')) else {
            panic!("not tested");
        };
        let ssh = settings.ssh.unwrap();
        assert_eq!((ssh.host.as_str(), ssh.auth), ("example.com", SshAuth::Key));
        assert_eq!((ssh.key_file.as_str(), ssh.secret.as_deref()), ("~/.ssh/deploy", Some("")));

        let unknown = Tested::UnknownHost {
            host: "example.com".into(),
            port: 22,
            key: "ssh-ed25519 AAAA".into(),
            fingerprint: "ED25519 SHA256:x".into(),
        };
        dialog.tested(attempt, unknown);
        let ConnectionOutcome::Trust { host, key, .. } = dialog.key(control('t')) else {
            panic!("not trusted");
        };
        assert_eq!((host.as_str(), key.as_str()), ("example.com", "ssh-ed25519 AAAA"));
        assert!(dialog.is_busy());
        assert!(matches!(dialog.trusted(), ConnectionOutcome::Test { .. }));
    }

    #[test]
    fn a_saved_ssh_secret_stays_while_signing_in_the_same_way() {
        let settings = ConnectionSettings {
            id: Some("saved-1".into()),
            kind: Some(DatabaseKind::Postgres),
            host: "127.0.0.1".into(),
            ssh: Some(Box::new(SshSettings {
                host: "db.example.com".into(),
                auth: SshAuth::Password,
                ..SshSettings::default()
            })),
            ..ConnectionSettings::default()
        };
        let mut dialog = ConnectionDialog::edit(ProjectId::new(), settings);
        assert!(dialog.fields().contains(&ConnectionField::SshSecret));
        let ConnectionOutcome::Save(saved) = press(&mut dialog, KeyCode::Enter) else { panic!() };
        assert_eq!(saved.ssh.unwrap().secret, None, "kept");
        dialog.status = Status::Editing;
        to(&mut dialog, ConnectionField::SshAuth);
        press(&mut dialog, KeyCode::Left);
        let ConnectionOutcome::Save(saved) = press(&mut dialog, KeyCode::Enter) else { panic!() };
        assert_eq!(saved.ssh.unwrap().secret.as_deref(), Some(""), "another way, its own");
        // Directly again: no SSH.
        dialog.status = Status::Editing;
        to(&mut dialog, ConnectionField::Via);
        press(&mut dialog, KeyCode::Left);
        let ConnectionOutcome::Save(saved) = press(&mut dialog, KeyCode::Enter) else { panic!() };
        assert_eq!(saved.ssh, None);
    }

    #[test]
    fn rows_close_up_on_a_short_screen() {
        let mut dialog = ConnectionDialog::new(ProjectId::new());
        dialog.ssh = true;
        dialog.auth = SshAuth::Key;
        let tall = Rect::new(0, 0, 120, 50);
        let short = Rect::new(0, 0, 120, 30);
        assert_eq!(dialog.spacing(tall), 2);
        assert_eq!(dialog.spacing(short), 1);
        assert!(dialog.area(short).height <= 30);
    }

    #[test]
    fn a_new_database_is_saved_as_typed() {
        let mut dialog = ConnectionDialog::new(ProjectId::new());
        dialog.key(KeyEvent::from(KeyCode::Right));
        dialog.key(KeyEvent::from(KeyCode::Right));
        assert_eq!(dialog.kind, DatabaseKind::Postgres);
        dialog.key(KeyEvent::from(KeyCode::Tab));
        typed(&mut dialog, "Live");
        dialog.key(KeyEvent::from(KeyCode::Tab));
        dialog.key(KeyEvent::from(KeyCode::Tab));
        typed(&mut dialog, "x");
        assert!(matches!(dialog.key(KeyEvent::from(KeyCode::Enter)), ConnectionOutcome::None));
        assert!(matches!(dialog.status, Status::Failed(_)));
        dialog.key(KeyEvent::from(KeyCode::Backspace));
        typed(&mut dialog, "5433");
        let ConnectionOutcome::Save(settings) = dialog.key(KeyEvent::from(KeyCode::Enter)) else {
            panic!("not saved");
        };
        assert_eq!(settings.name, "Live");
        assert_eq!(settings.port, Some(5433));
        assert_eq!(settings.password.as_deref(), Some(""));
    }

    #[test]
    fn a_test_holds_only_for_the_settings_tested() {
        let mut dialog = ConnectionDialog::new(ProjectId::new());
        let ConnectionOutcome::Test { attempt, .. } = dialog.key(control('t')) else {
            panic!("not tested");
        };
        assert!(dialog.is_busy());
        dialog.tested(attempt, connected());
        assert!(matches!(dialog.status, Status::Connected { .. }));

        // Changed while testing: the answer is for other settings.
        let ConnectionOutcome::Test { attempt, .. } = dialog.key(control('t')) else {
            panic!("not tested");
        };
        dialog.key(KeyEvent::from(KeyCode::Right));
        dialog.tested(attempt, connected());
        assert_eq!(dialog.status, Status::Editing);
    }

    #[test]
    fn a_saved_password_stays_unless_typed() {
        let settings = ConnectionSettings {
            id: Some("saved-1".into()),
            kind: Some(DatabaseKind::Sqlite),
            database: "db.sqlite".into(),
            ..ConnectionSettings::default()
        };
        let mut dialog = ConnectionDialog::edit(ProjectId::new(), settings);
        assert_eq!(dialog.fields().len(), 3);
        assert_eq!(dialog.default_name(), "db.sqlite");
        let ConnectionOutcome::Save(saved) = dialog.key(KeyEvent::from(KeyCode::Enter)) else {
            panic!("not saved");
        };
        assert_eq!(saved.password, None);
        assert_eq!(
            dialog.click(Hit::Connection(ConnectionHit::Remove)),
            ConnectionOutcome::None,
            "busy saving"
        );
    }
}
