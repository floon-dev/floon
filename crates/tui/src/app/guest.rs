//! The user as a guest of others' sessions: joining with a link, showing
//! a session shared with them in place of the active tab, typing into it
//! while they write, and what the guest's side tells.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use e2e::link::Purpose;
use model::PaneId;
use protocol::{Command, FloonId, PaneInput, SharedSession, VisitRequest, VisitedFloon, Visits};

use ratatui::layout::Position;

use super::App;
use crate::{
    actions::{Action, MenuEntry},
    hit::{Hit, ShellButton, VisitButton},
    views::{
        dialog::Dialog,
        menu::Menu,
        toast::{Toast, ToastKind},
    },
};

/// How long after a join is let in its session takes the screen when it
/// comes; one shared later only shows in the list.
const LANDING_WITHIN: Duration = Duration::from_secs(10);

/// The user as a guest of others' sessions.
#[derive(Debug, Default)]
pub(super) struct Guesting {
    /// What the guest's side shows: the sessions shared with the user.
    pub state: Arc<Visits>,
    /// The session shared with the user that shows in place of the
    /// active tab.
    pub visiting: Option<Visit>,
    /// Whether the join under way shows.
    pub joining: bool,
    /// Whether pairing with another floon shows.
    pub pairing: bool,
    /// A join just let in, to show its session once it comes.
    landing: Option<Landing>,
    /// Whether the user was told to ask before typing into a session.
    told_to_ask: bool,
}

/// A join let in, whose session is still to come.
#[derive(Debug)]
struct Landing {
    /// The sessions known before it.
    known: Vec<PaneId>,
    since: Instant,
}

/// The session shared with the user that shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Visit {
    pub floon: FloonId,
    pub pane: PaneId,
}

impl App {
    /// The ways to connect, above their button.
    pub(super) fn open_connect(&mut self) {
        let mut devices = MenuEntry::new("Your phone or computer…", Action::Devices);
        let key = &self.options.config.keys.phone;
        devices.shortcut = (!key.is_empty()).then(|| crate::keys::label(key).into());
        let entries = vec![devices, MenuEntry::new("Join someone's session…", Action::Join)];
        let button = self.below(Hit::Shell(ShellButton::Connect), 0);
        let above = u16::try_from(entries.len() + 3).unwrap_or_default();
        let at = Position { y: button.y.saturating_sub(above), ..button };
        self.menu = Some(Menu::new(at, entries));
    }

    /// Asks for the link of a session to join.
    pub(super) fn open_join(&mut self) {
        if !self.guest.state.served {
            let lines = [format!(
                "Joining works in the first {} window. Use that one to join.",
                meta::APP_DISPLAY_NAME
            )];
            self.dialog = Some(Dialog::notice("Join", &lines));
            return;
        }
        self.dialog = Some(Dialog::join_link());
    }

    /// The link typed: on to the name, unless the user gave one before.
    /// Returns what is wrong with it.
    pub(super) fn join_link(&mut self, link: &str) -> Option<String> {
        if Purpose::of(link) != Some(Purpose::Join) {
            return Some("That isn't a link to a shared session.".into());
        }
        match self.guest.state.me.clone() {
            Some(name) => self.join_as(link, &name),
            None => self.dialog = Some(Dialog::join_name(link)),
        }
        None
    }

    /// Asks to join through `link`, going by `name`.
    pub(super) fn join_as(&mut self, link: &str, name: &str) {
        self.ask_visits(VisitRequest::Join { link: link.to_owned(), name: name.to_owned() });
        self.guest.joining = true;
    }

    /// Cancels the join under way, or closes what said why it failed.
    pub(super) fn close_join(&mut self) {
        self.ask_visits(VisitRequest::CancelJoin);
        self.guest.joining = false;
    }

    /// Whether the join under way shows.
    pub(super) fn join_shown(&self) -> bool {
        self.guest.joining && self.guest.state.joining.is_some()
    }

    pub(super) fn ask_visits(&mut self, request: VisitRequest) {
        self.engine.send(Command::Visit(request));
    }

    /// Has the floon of the session that shows carry out `command`.
    fn send_to(&mut self, floon: FloonId, command: Command) {
        self.ask_visits(VisitRequest::Send { floon, command: Box::new(command) });
    }

    /// Takes how it is with others' floons now.
    pub(super) fn on_visits(&mut self, state: Arc<Visits>) {
        let before = std::mem::replace(&mut self.guest.state, state);
        self.on_pairing(&before);
        // What happened, once.
        let seen = before.notices.last().map_or(0, |notice| notice.number);
        let new: Vec<String> = self
            .guest
            .state
            .notices
            .iter()
            .filter(|notice| notice.number > seen)
            .map(|notice| notice.text.clone())
            .collect();
        for text in new {
            self.toasts.push(Toast::new(text, ToastKind::Info));
        }
        // Let in: the session joined shows once it comes, a moment after.
        if self.guest.joining && before.joining.is_some() && self.guest.state.joining.is_none() {
            self.guest.joining = false;
            self.guest.landing = Some(Landing { known: panes(&before), since: Instant::now() });
        }
        self.land();
        // A session that ended shows no more.
        if self.guest.visiting.is_some() && self.visited().is_none() {
            self.guest.visiting = None;
        }
    }

    /// Shows the session of the join let in once it comes. A session
    /// already shared before, joined again, does not come anew: after a
    /// while, the join no longer waits for one.
    fn land(&mut self) {
        let Some(landing) = &self.guest.landing else { return };
        if landing.since.elapsed() > LANDING_WITHIN {
            self.guest.landing = None;
            return;
        }
        let joined = self.guest.state.floons.iter().find_map(|floon| {
            let session =
                floon.sessions.iter().find(|session| !landing.known.contains(&session.pane))?;
            Some(Visit { floon: floon.id.clone(), pane: session.pane })
        });
        if let Some(visit) = joined {
            self.guest.landing = None;
            self.visit(visit);
        }
    }

    /// The session that shows, with its floon.
    pub(super) fn visited(&self) -> Option<(&VisitedFloon, &SharedSession)> {
        let visit = self.guest.visiting.as_ref()?;
        let floon = self.guest.state.floons.iter().find(|floon| floon.id == visit.floon)?;
        let session = floon.sessions.iter().find(|session| session.pane == visit.pane)?;
        Some((floon, session))
    }

    /// Shows a session shared with the user, by its pane.
    pub(super) fn visit_pane(&mut self, pane: PaneId) {
        let floon = self
            .guest
            .state
            .floons
            .iter()
            .find(|floon| floon.sessions.iter().any(|s| s.pane == pane));
        if let Some(floon) = floon.map(|floon| floon.id.clone()) {
            self.visit(Visit { floon, pane });
        }
    }

    fn visit(&mut self, visit: Visit) {
        let before = self.guest.visiting.replace(visit.clone());
        if let Some(before) = before.filter(|before| before.floon != visit.floon) {
            self.watch_visited(before.floon, Vec::new());
        }
        self.watch_visited(visit.floon, vec![visit.pane]);
        self.selection = None;
    }

    /// Back to the user's own tabs.
    pub(super) fn stop_visiting(&mut self) {
        if let Some(visit) = self.guest.visiting.take() {
            self.watch_visited(visit.floon, Vec::new());
        }
    }

    fn watch_visited(&mut self, floon: FloonId, panes: Vec<PaneId>) {
        self.ask_visits(VisitRequest::WatchScreens { floon, panes });
    }

    pub(super) fn on_visit_button(&mut self, button: VisitButton) {
        let Some(Visit { floon, pane }) = self.guest.visiting.clone() else { return };
        let command = match button {
            VisitButton::WebApp => {
                self.open_visited_web_app();
                return;
            }
            VisitButton::AskToWrite => Command::AskToWrite { pane },
            VisitButton::GiveBack => Command::GiveBackWriting { pane },
            VisitButton::Leave => {
                self.stop_visiting();
                Command::Leave { pane }
            }
        };
        self.send_to(floon, command);
    }

    /// Opens the web app of the session that shows in the browser; where
    /// floon cannot, says where it is.
    fn open_visited_web_app(&mut self) {
        let Some(address) =
            self.visited().and_then(|(floon, session)| floon.web_app(session)).map(str::to_owned)
        else {
            return;
        };
        self.open_address(&address);
    }

    /// Input for the session that shows: to its owner's floon while the
    /// user writes there and it is online; otherwise said once how to.
    pub(super) fn send_to_visited(&mut self, input: PaneInput) {
        let Some((floon, session)) = self.visited() else { return };
        let (id, pane) = (floon.id.clone(), session.pane);
        let (writes, online) = (session.writes, floon.online);
        // Its header says it is offline; what is typed meanwhile is not
        // for later.
        if !online {
            return;
        }
        if !writes {
            if !self.guest.told_to_ask {
                self.guest.told_to_ask = true;
                self.toast("Ask to write first", ToastKind::Info);
            }
            return;
        }
        self.send_to(id, Command::Pane { pane, input });
    }
}

/// The panes of every session shared with the user.
fn panes(state: &Visits) -> Vec<PaneId> {
    state
        .floons
        .iter()
        .flat_map(|floon| floon.sessions.iter().map(|session| session.pane))
        .collect()
}
