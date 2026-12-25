//! The answer a request is due: exactly one, whoever gives it. A request's
//! [`Due`] is used up by answering; one lost on the way, with a job that
//! ran into a bug, answers that.

use protocol::{Answer, ErrorCode, Event, Failure, RequestId};

use crate::{ClientId, clients::Outbox};

/// An answer to give.
#[derive(Debug)]
pub(crate) struct Due {
    client: ClientId,
    /// None where the client wants no answer.
    request: Option<RequestId>,
    outbox: Outbox,
}

impl Due {
    pub(crate) fn new(client: ClientId, request: Option<RequestId>, outbox: Outbox) -> Self {
        Self { client, request, outbox }
    }

    /// The client that asked.
    pub(crate) fn client(&self) -> ClientId {
        self.client
    }

    pub(crate) fn answer(mut self, answer: impl Into<Answer>) {
        self.give(answer.into());
    }

    /// Says why it could not be done.
    pub(crate) fn fail(self, code: ErrorCode, message: impl Into<String>) {
        self.answer(Failure::new(code, message));
    }

    /// Answers with what came of it.
    pub(crate) fn settle(self, outcome: Result<Answer, Failure>) {
        self.answer(outcome.unwrap_or_else(Answer::Failed));
    }

    fn give(&mut self, answer: Answer) {
        match (self.request.take(), &answer) {
            (Some(request), _) => self.outbox.to(self.client, Event::Answer { request, answer }),
            (None, Answer::Failed(failure)) => {
                tracing::debug!(client = ?self.client, ?failure, "not done");
            }
            (None, _) => {}
        }
    }
}

impl Drop for Due {
    fn drop(&mut self) {
        if self.request.is_some() {
            self.give(Answer::failed(ErrorCode::Internal, "floon ran into a bug"));
        }
    }
}
