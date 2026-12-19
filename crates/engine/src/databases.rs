//! Requests about projects' databases: answered beside the engine's loop,
//! each to the client that asked, so that a slow database holds up
//! nothing else.

use std::sync::Arc;

use protocol::{DatabaseReply, DatabaseRequest, Event};

use crate::{Engine, Route};

impl Engine {
    pub(crate) fn database(&self, route: Route, request: DatabaseRequest) {
        let outbox = self.clients.outbox().clone();
        let request_id = route.request;
        let answer = move |reply| Event::Database { request: request_id, reply };
        let Some(project) = self.workspace.project(request.project()) else {
            let message = "The project is gone.".to_owned();
            outbox.to(route.client, answer(DatabaseReply::Failed { message }));
            return;
        };
        let root = crate::folders::expand_home(&project.root);
        let databases = Arc::clone(&self.databases);
        tokio::spawn(async move {
            let reply = databases.answer(&root, request).await;
            outbox.to(route.client, answer(reply));
        });
    }
}
