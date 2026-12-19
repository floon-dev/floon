//! What the engine tells this interface of sharing: the invites open, who
//! asks to join or to write, and who is online; and what the dialogs and
//! pane headers read of it.

use std::sync::Arc;

use model::{PaneId, PersonId, Workspace};
use protocol::{Ask, AskKind, Invite, Presence};

/// The engine's last word on sharing.
#[derive(Debug, Clone, Default)]
pub struct Sharing {
    pub invites: Arc<Vec<Invite>>,
    pub asks: Arc<Vec<Ask>>,
    pub presence: Arc<Presence>,
}

/// A guest of a session, as shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    pub person: PersonId,
    pub name: String,
    pub writes: bool,
    pub online: bool,
}

impl Sharing {
    /// The open invite to `pane`.
    #[must_use]
    pub fn invite(&self, pane: PaneId) -> Option<&Invite> {
        self.invites.iter().find(|invite| invite.pane == pane)
    }

    /// What waits for the owner in `pane`, the first asked first.
    pub fn asks(&self, pane: PaneId) -> impl Iterator<Item = &Ask> {
        self.asks.iter().filter(move |ask| ask.pane == pane)
    }

    /// The web app of `pane`'s project, while the pane is shared and the
    /// web app is on: its address, and whether it is shared too.
    #[must_use]
    pub fn web_app(workspace: &Workspace, pane: PaneId) -> Option<(String, bool)> {
        let (project, _, found) = workspace.find_pane(pane)?;
        let share = found.share.as_ref()?;
        let preview = project.preview.as_ref().filter(|preview| preview.enabled)?;
        Some((preview.address.to_string(), share.web_app))
    }

    /// The guests of `pane`, in the order they joined.
    #[must_use]
    pub fn guests(&self, workspace: &Workspace, pane: PaneId) -> Vec<Guest> {
        let Some((_, _, found)) = workspace.find_pane(pane) else { return Vec::new() };
        let Some(share) = &found.share else { return Vec::new() };
        share
            .guests
            .iter()
            .map(|&person| Guest {
                person,
                name: workspace.person(person).map_or_else(|| "Guest".into(), |p| p.name.clone()),
                writes: share.writes(person),
                online: self.presence.online.contains(&person),
            })
            .collect()
    }
}

/// Who asks, in a few words: `Ana`.
#[must_use]
pub fn asker(ask: &Ask, workspace: &Workspace) -> String {
    match &ask.kind {
        AskKind::Join { name, .. } => name.clone(),
        AskKind::Write { person } => {
            workspace.person(*person).map_or_else(|| "A guest".into(), |p| p.name.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guests_are_read_with_their_names_writing_and_presence() {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Some("app".into()), "/tmp/app".into());
        let pane = workspace.project(project).unwrap().tabs[0].panes()[0].id;
        let ana = workspace.add_person("Ana");
        let ben = workspace.add_person("Ben");
        workspace.add_guest(pane, ana).unwrap();
        workspace.add_guest(pane, ben).unwrap();
        workspace.give_writing(pane, ben).unwrap();
        let sharing =
            Sharing { presence: Arc::new(Presence { online: vec![ana] }), ..Sharing::default() };
        let guests = sharing.guests(&workspace, pane);
        let shown: Vec<_> = guests.iter().map(|g| (g.name.as_str(), g.writes, g.online)).collect();
        assert_eq!(shown, [("Ana", false, true), ("Ben", true, false)]);
    }
}
