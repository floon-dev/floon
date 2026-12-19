//! Sharing a pane with people: who is in it, and who of them writes.
//!
//! A share belongs to its pane, so closing the pane ends it. Every guest
//! sees the pane; one of them at most writes to it, besides its owner.

use serde::{Deserialize, Serialize};

use crate::{Error, Pane, PaneId, PersonId, Preview, Project, ProjectId, Result, Tab, Workspace};

/// Characters a person's name keeps at most.
pub const NAME_CHARS: usize = 40;

/// Someone a session was shared with, as they named themselves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Person {
    pub id: PersonId,
    pub name: String,
}

/// The people in a pane besides its owner.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Share {
    /// In the order they joined.
    pub guests: Vec<PersonId>,
    /// The guest who may write, if one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer: Option<PersonId>,
    /// Whether the guests may open the project's web app, through the
    /// owner's floon.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub web_app: bool,
}

impl Share {
    #[must_use]
    pub fn has(&self, person: PersonId) -> bool {
        self.guests.contains(&person)
    }

    #[must_use]
    pub fn writes(&self, person: PersonId) -> bool {
        self.writer == Some(person)
    }
}

impl Project {
    /// The web app the guests of `share`, one of this project's sessions,
    /// may open: while the owner shares it with them and it is on.
    #[must_use]
    pub fn web_app_shared(&self, share: &Share) -> Option<&Preview> {
        self.preview.as_ref().filter(|preview| share.web_app && preview.enabled)
    }
}

impl Pane {
    /// Whether `person` is in this pane.
    #[must_use]
    pub fn shared_with(&self, person: PersonId) -> bool {
        self.share.as_ref().is_some_and(|share| share.has(person))
    }

    /// Whether `person` may write to this pane.
    #[must_use]
    pub fn written_by(&self, person: PersonId) -> bool {
        self.share.as_ref().is_some_and(|share| share.writes(person))
    }
}

impl Workspace {
    #[must_use]
    pub fn person(&self, id: PersonId) -> Option<&Person> {
        self.people.iter().find(|person| person.id == id)
    }

    /// Adds a person named `name`, cut to [`NAME_CHARS`]; returns their id.
    pub fn add_person(&mut self, name: &str) -> PersonId {
        let name: String = name.trim().chars().take(NAME_CHARS).collect();
        let name = if name.is_empty() { "Guest".to_owned() } else { name };
        let id = PersonId::new();
        self.people.push(Person { id, name });
        id
    }

    /// The panes shared with `person`, with their project and tab.
    pub fn shared_with(&self, person: PersonId) -> impl Iterator<Item = (&Project, &Tab, &Pane)> {
        self.projects
            .iter()
            .flat_map(|project| project.tabs.iter().map(move |tab| (project, tab)))
            .flat_map(|(project, tab)| tab.panes().iter().map(move |pane| (project, tab, pane)))
            .filter(move |(_, _, pane)| pane.shared_with(person))
    }

    /// Whether `person` is in `pane`.
    #[must_use]
    pub fn sees(&self, person: PersonId, pane: PaneId) -> bool {
        self.find_pane(pane).is_some_and(|(_, _, pane)| pane.shared_with(person))
    }

    /// Whether `person` may write to `pane`.
    #[must_use]
    pub fn writes(&self, person: PersonId, pane: PaneId) -> bool {
        self.find_pane(pane).is_some_and(|(_, _, pane)| pane.written_by(person))
    }

    /// Lets `person` into `pane`, reading.
    pub fn add_guest(&mut self, pane: PaneId, person: PersonId) -> Result<()> {
        self.person(person).ok_or(Error::PersonNotFound(person))?;
        let share = self.pane_mut(pane)?.share.get_or_insert_with(Share::default);
        if !share.has(person) {
            share.guests.push(person);
        }
        Ok(())
    }

    /// Takes `person` out of `pane`; the last one out ends the share.
    pub fn remove_guest(&mut self, pane: PaneId, person: PersonId) -> Result<()> {
        let slot = &mut self.pane_mut(pane)?.share;
        let share = slot.as_mut().filter(|share| share.has(person));
        let share = share.ok_or(Error::NotAGuest(person))?;
        share.guests.retain(|guest| *guest != person);
        if share.writer == Some(person) {
            share.writer = None;
        }
        if share.guests.is_empty() {
            *slot = None;
        }
        Ok(())
    }

    /// Lets the guests of `pane` open its project's web app, or not.
    pub fn share_web_app(&mut self, pane: PaneId, shared: bool) -> Result<()> {
        if let Some(share) = &mut self.pane_mut(pane)?.share {
            share.web_app = shared;
        }
        Ok(())
    }

    /// Whether `person` may open `project`'s web app: one of its sessions
    /// is shared with them with it ([`Project::web_app_shared`]).
    #[must_use]
    pub fn opens_web_app(&self, person: PersonId, project: ProjectId) -> bool {
        self.shared_with(person).any(|(found, _, pane)| {
            found.id == project
                && pane.share.as_ref().and_then(|s| found.web_app_shared(s)).is_some()
        })
    }

    /// Forgets the people in no session any more: who joins again is
    /// named again.
    pub fn forget_people(&mut self) {
        let guests: Vec<PersonId> = self
            .panes()
            .filter_map(|pane| pane.share.as_ref())
            .flat_map(|share| share.guests.iter().copied())
            .collect();
        self.people.retain(|person| guests.contains(&person.id));
    }

    /// Takes everyone out of `pane`.
    pub fn stop_sharing(&mut self, pane: PaneId) -> Result<()> {
        self.pane_mut(pane)?.share = None;
        Ok(())
    }

    /// Lets `person`, a guest of `pane`, write to it, instead of whoever
    /// did.
    pub fn give_writing(&mut self, pane: PaneId, person: PersonId) -> Result<()> {
        let share = self.pane_mut(pane)?.share.as_mut().filter(|share| share.has(person));
        share.ok_or(Error::NotAGuest(person))?.writer = Some(person);
        Ok(())
    }

    /// Lets no guest write to `pane`; `only` takes it from that guest
    /// alone, as they give it back.
    pub fn take_writing(&mut self, pane: PaneId, only: Option<PersonId>) -> Result<()> {
        if let Some(share) = &mut self.pane_mut(pane)?.share
            && only.is_none_or(|person| share.writer == Some(person))
        {
            share.writer = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> (Workspace, PaneId) {
        let mut workspace = Workspace::default();
        let project = workspace.add_project(Some("app".into()), "/tmp/app".into());
        let pane = workspace.project(project).unwrap().tabs[0].panes()[0].id;
        (workspace, pane)
    }

    #[test]
    fn a_guest_sees_only_the_pane_shared_with_them() {
        let (mut workspace, pane) = workspace();
        let other = workspace.split_pane(pane, crate::Axis::Vertical).unwrap();
        let ana = workspace.add_person("  Ana  ");
        assert_eq!(workspace.person(ana).unwrap().name, "Ana");
        workspace.add_guest(pane, ana).unwrap();
        assert!(workspace.sees(ana, pane));
        assert!(!workspace.sees(ana, other));
        assert!(!workspace.writes(ana, pane));
        assert_eq!(workspace.shared_with(ana).count(), 1);
        let stranger = PersonId::new();
        assert_eq!(workspace.add_guest(pane, stranger), Err(Error::PersonNotFound(stranger)));
    }

    #[test]
    fn one_guest_writes_at_a_time() {
        let (mut workspace, pane) = workspace();
        let ana = workspace.add_person("Ana");
        let ben = workspace.add_person("Ben");
        workspace.add_guest(pane, ana).unwrap();
        workspace.add_guest(pane, ben).unwrap();
        workspace.give_writing(pane, ana).unwrap();
        workspace.give_writing(pane, ben).unwrap();
        assert!(!workspace.writes(ana, pane));
        assert!(workspace.writes(ben, pane));
        // Ana gives back what she no longer has: Ben keeps it.
        workspace.take_writing(pane, Some(ana)).unwrap();
        assert!(workspace.writes(ben, pane));
        workspace.take_writing(pane, Some(ben)).unwrap();
        assert!(!workspace.writes(ben, pane));
        let stranger = workspace.add_person("Eve");
        assert_eq!(workspace.give_writing(pane, stranger), Err(Error::NotAGuest(stranger)));
    }

    #[test]
    fn the_last_guest_out_or_closing_the_pane_ends_the_share() {
        let (mut workspace, pane) = workspace();
        let ana = workspace.add_person("Ana");
        workspace.add_guest(pane, ana).unwrap();
        workspace.give_writing(pane, ana).unwrap();
        workspace.remove_guest(pane, ana).unwrap();
        assert!(workspace.find_pane(pane).unwrap().2.share.is_none());
        assert_eq!(workspace.remove_guest(pane, ana), Err(Error::NotAGuest(ana)));

        workspace.add_guest(pane, ana).unwrap();
        let tab = workspace.find_pane(pane).unwrap().1.id;
        workspace.remove_tab(tab).unwrap();
        assert!(!workspace.sees(ana, pane));
    }

    #[test]
    fn people_in_no_session_are_forgotten() {
        let (mut workspace, pane) = workspace();
        let other = workspace.split_pane(pane, crate::Axis::Vertical).unwrap();
        let ana = workspace.add_person("Ana");
        let ben = workspace.add_person("Ben");
        workspace.add_guest(pane, ana).unwrap();
        workspace.add_guest(other, ana).unwrap();
        workspace.add_guest(pane, ben).unwrap();
        workspace.remove_guest(pane, ana).unwrap();
        workspace.stop_sharing(pane).unwrap();
        workspace.forget_people();
        // Ana is still in the other session; Ben in none.
        assert!(workspace.person(ana).is_some());
        assert!(workspace.person(ben).is_none());
    }

    #[test]
    fn guests_open_a_web_app_shared_with_them_while_it_is_on() {
        let (mut workspace, pane) = workspace();
        let project = workspace.projects[0].id;
        let preview =
            Preview { address: "shop.localhost".parse().unwrap(), also: Vec::new(), enabled: true };
        workspace.set_project_preview(project, Some(preview)).unwrap();
        let ana = workspace.add_person("Ana");
        workspace.add_guest(pane, ana).unwrap();
        assert!(!workspace.opens_web_app(ana, project));
        workspace.share_web_app(pane, true).unwrap();
        assert!(workspace.opens_web_app(ana, project));
        let mut off = workspace.projects[0].preview.clone().unwrap();
        off.enabled = false;
        workspace.set_project_preview(project, Some(off)).unwrap();
        assert!(!workspace.opens_web_app(ana, project));
    }
}
