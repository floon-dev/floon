//! Requests about projects' databases: answered beside the engine's loop,
//! each to the client that asked, so that a slow database holds up
//! nothing else. The changes not submitted are the engine's own: see
//! [`table_edits`](crate::table_edits).

use std::sync::Arc;

use protocol::{DatabaseReply, DatabaseRequest, Event};

use crate::{Engine, Route};

impl Engine {
    pub(crate) fn database(&mut self, route: Route, request: DatabaseRequest) {
        match request {
            DatabaseRequest::Hold { project, tab, edit } => {
                self.hold_edit(route, project, tab, edit);
            }
            DatabaseRequest::Submit { project, tab, confirmed, preview } => {
                self.submit_edits(route, project, tab, confirmed, preview);
            }
            request => {
                let outbox = self.clients.outbox().clone();
                self.ask_database(request, move |reply| {
                    outbox.to(route.client, Event::Database { request: route.request, reply });
                });
            }
        }
    }

    /// Asks a database, and passes its answer to `answer`.
    pub(crate) fn ask_database(
        &self,
        request: DatabaseRequest,
        answer: impl FnOnce(DatabaseReply) + Send + 'static,
    ) {
        let Some(project) = self.workspace.project(request.project()) else {
            answer(DatabaseReply::Failed { message: "The project is gone.".to_owned() });
            return;
        };
        let root = crate::folders::expand_home(&project.root);
        let databases = Arc::clone(&self.databases);
        tokio::spawn(async move { answer(databases.answer(&root, request).await) });
    }

    pub(crate) fn answer_database(&self, route: Route, reply: DatabaseReply) {
        self.clients.to(route.client, Event::Database { request: route.request, reply });
    }
}
