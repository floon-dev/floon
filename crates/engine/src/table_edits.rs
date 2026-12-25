//! The changes to tables' rows not submitted yet, of each table's tab, for
//! every interface that shows it. An interface makes a change to its own
//! copy at once and asks for the same here: what is held here counts, and
//! is what is submitted.

use std::{collections::HashMap, sync::Arc};

use model::{ProjectId, TabId};
use protocol::{
    DatabaseReply, DatabaseRequest, Event, Right, RowChange,
    edits::{Edits, RowEdit, RowId},
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::{Engine, Route, clients::ClientId};

/// The changes held, by the tab they were made in.
#[derive(Debug)]
pub(crate) struct TableEdits {
    held: HashMap<TabId, Held>,
    submitted: UnboundedSender<Submitted>,
}

#[derive(Debug, Default)]
struct Held {
    edits: Arc<Edits>,
    /// Sent to the database: until it answered they stay as they are, as
    /// what is not sent would be let go with them.
    submitting: bool,
}

/// What the database answered to changes submitted.
#[derive(Debug)]
pub(crate) struct Submitted {
    route: Route,
    tab: TabId,
    /// The row of each change, in the order sent.
    rows: Vec<RowId>,
    preview: bool,
    reply: DatabaseReply,
}

impl TableEdits {
    pub(crate) fn new() -> (Self, UnboundedReceiver<Submitted>) {
        let (submitted, receiver) = mpsc::unbounded_channel();
        (Self { held: HashMap::new(), submitted }, receiver)
    }

    /// Makes `edit` to the changes of `tab`, unless they are being
    /// submitted; returns those held now.
    fn hold(&mut self, tab: TabId, edit: RowEdit) -> Arc<Edits> {
        let held = self.held.entry(tab).or_default();
        if !held.submitting {
            Arc::make_mut(&mut held.edits).apply(edit);
        }
        Arc::clone(&held.edits)
    }

    /// The changes of `tab` to send, and the row of each; they stay as
    /// they are until [`Self::finish`]. Or why there are none to send.
    fn submit(&mut self, tab: TabId) -> Result<(Vec<RowId>, Vec<RowChange>), &'static str> {
        let held = self.held.get_mut(&tab).filter(|held| !held.edits.is_empty());
        let Some(held) = held else { return Err("No changes to submit.") };
        if held.submitting {
            return Err("The changes are already being submitted.");
        }
        held.submitting = true;
        Ok(held.edits.changes().into_iter().unzip())
    }

    /// The database answered: once `made`, the changes of `tab` are let go.
    /// Returns what is held then, if the tab is still open.
    fn finish(&mut self, tab: TabId, made: bool) -> Option<Arc<Edits>> {
        let held = self.held.get_mut(&tab)?;
        held.submitting = false;
        if made {
            Arc::make_mut(&mut held.edits).apply(RowEdit::Clear);
        }
        Some(Arc::clone(&held.edits))
    }

    /// Keeps only the changes of tabs still `open`.
    pub(crate) fn retain(&mut self, open: impl Fn(TabId) -> bool) {
        self.held.retain(|tab, _| open(*tab));
    }
}

impl Engine {
    /// Holds a change to a row of the table `tab` shows, and tells every
    /// interface.
    pub(crate) fn hold_edit(
        &mut self,
        route: Route,
        project: ProjectId,
        tab: TabId,
        edit: RowEdit,
    ) {
        if self.table_of(project, tab).is_none() {
            self.answer_database(route, failed("The table's tab is closed."));
            return;
        }
        let edits = self.table_edits.hold(tab, edit);
        self.answer_database(route, DatabaseReply::Held { edits: Arc::clone(&edits) });
        self.tell_others_of_edits(route.client, tab, &edits);
    }

    /// Makes the changes held for `tab` in the database, or says how.
    pub(crate) fn submit_edits(
        &mut self,
        route: Route,
        project: ProjectId,
        tab: TabId,
        confirmed: bool,
        preview: bool,
    ) {
        let Some((connection, table)) = self.table_of(project, tab) else {
            self.answer_database(route, failed("The table's tab is closed."));
            return;
        };
        let (rows, changes) = match self.table_edits.submit(tab) {
            Ok(sent) => sent,
            Err(why) => {
                self.answer_database(route, failed(why));
                return;
            }
        };
        let request =
            DatabaseRequest::Edit { project, connection, table, changes, confirmed, preview };
        let submitted = self.table_edits.submitted.clone();
        self.ask_database(request, move |reply| {
            let _ = submitted.send(Submitted { route, tab, rows, preview, reply });
        });
    }

    /// The database answered to changes submitted: made, they are no
    /// longer held.
    pub(crate) fn on_edits_submitted(&mut self, submitted: Submitted) {
        let Submitted { route, tab, rows, preview, mut reply } = submitted;
        if let DatabaseReply::EditFailed { change, row, .. } = &mut reply {
            *row = rows.get(*change).cloned();
        }
        let made = !preview && matches!(reply, DatabaseReply::Edited { .. });
        let held = self.table_edits.finish(tab, made);
        self.answer_database(route, reply);
        if let Some(edits) = held.filter(|_| made) {
            self.tell_others_of_edits(route.client, tab, &edits);
        }
    }

    /// Tells `client`, newly connected, of the changes held.
    pub(crate) fn tell_table_edits(&self, client: ClientId) {
        for (&tab, held) in &self.table_edits.held {
            let edits = Arc::clone(&held.edits);
            self.clients.to(client, Event::TableEdits { tab, edits });
        }
    }

    /// The one who made the change was answered.
    fn tell_others_of_edits(&self, client: ClientId, tab: TabId, edits: &Arc<Edits>) {
        for other in self.clients.having(Right::Databases).filter(|other| *other != client) {
            self.clients.to(other, Event::TableEdits { tab, edits: Arc::clone(edits) });
        }
    }

    /// The database and the table that `tab` of `project` shows.
    fn table_of(&self, project: ProjectId, tab: TabId) -> Option<(String, String)> {
        let project = self.workspace.project(project)?;
        let sheet = project.tabs.iter().find(|found| found.id == tab)?.sheet()?;
        Some((sheet.connection.clone(), sheet.table.clone()?))
    }
}

fn failed(message: &str) -> DatabaseReply {
    DatabaseReply::Failed { message: message.to_owned() }
}

#[cfg(test)]
mod tests {
    use protocol::Value;

    use super::*;

    fn set(value: &str) -> RowEdit {
        RowEdit::Set {
            row: RowId::Stored(vec![("id".into(), "1".into())]),
            column: "name".into(),
            value: Value::Text(value.into()),
            was: None,
        }
    }

    #[test]
    fn changes_wait_unchanged_for_the_database_and_go_once_made() {
        let (mut edits, _submitted) = TableEdits::new();
        let tab = TabId::new();
        assert!(edits.submit(tab).is_err(), "nothing held");
        edits.hold(tab, set("A"));
        let (rows, changes) = edits.submit(tab).unwrap();
        assert_eq!((rows.len(), changes.len()), (1, 1));
        // Being submitted: not changed, nor sent twice.
        let before = edits.hold(tab, RowEdit::Add);
        assert_eq!(before.rows(), 1);
        assert!(edits.submit(tab).is_err());
        // Not made, they stay, and can be changed again.
        assert_eq!(edits.finish(tab, false).unwrap().rows(), 1);
        assert_eq!(edits.hold(tab, RowEdit::Add).rows(), 2);
        edits.submit(tab).unwrap();
        assert!(edits.finish(tab, true).unwrap().is_empty());
        // The tab closed meanwhile.
        edits.retain(|_| false);
        assert!(edits.finish(tab, true).is_none());
    }
}
