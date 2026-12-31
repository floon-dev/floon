//! What floon asks of a plugin: requests the other way round. Whoever chose
//! the command hears what came of it, once.

use std::collections::HashMap;

use protocol::{
    Answer, ErrorCode, Failure, PluginCall, PluginRan,
    wire::{Id, ServerMessage},
};
use serde_json::Value;

use crate::Due;

/// The most of a plugin's words that are passed on: it is one line.
const MOST_SAID: usize = 300;

/// The calls a plugin has not answered yet.
#[derive(Debug, Default)]
pub(crate) struct Calls {
    waiting: HashMap<i64, Due>,
    last: i64,
}

impl Calls {
    /// The message that asks for `call`; what comes of it is `due`.
    pub(crate) fn ask(&mut self, call: PluginCall, due: Due) -> ServerMessage {
        self.last += 1;
        self.waiting.insert(self.last, due);
        ServerMessage::Call { id: Id::Number(self.last), call }
    }

    /// Takes a plugin's answer; one to nothing asked counts for nothing.
    pub(crate) fn answered(&mut self, id: &Id, outcome: Result<Value, String>) {
        let Id::Number(id) = id else { return };
        let Some(due) = self.waiting.remove(id) else { return };
        let outcome = outcome.and_then(|result| {
            let ran = match result {
                Value::Null => Ok(PluginRan::default()),
                result => serde_json::from_value::<PluginRan>(result),
            };
            ran.map_err(|err| format!("Its answer cannot be read: {err}"))
        });
        due.settle(match outcome {
            Ok(PluginRan { open: Some(address), .. }) if !is_on_the_web(&address) => {
                let why = "It wants to open what is no address on the web";
                Err(Failure::new(ErrorCode::PluginFailed, why))
            }
            Ok(PluginRan { message, show, open, copy, stale }) => {
                let message = message.map(|said| one_line(&said)).filter(|said| !said.is_empty());
                let copy = copy.map(|text| pasted(&text)).filter(|text| !text.is_empty());
                Ok(Answer::PluginRan(PluginRan { message, show, open, copy, stale }))
            }
            Err(why) => Err(Failure::new(ErrorCode::PluginFailed, one_line(&why))),
        });
    }

    /// The plugin will answer none of them any more.
    pub(crate) fn give_up(&mut self, why: &str) {
        for (_, due) in self.waiting.drain() {
            due.fail(ErrorCode::PluginFailed, why);
        }
    }

    pub(crate) fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

/// `text` as it may be pasted, also into a terminal: only what is read.
fn pasted(text: &str) -> String {
    const MOST: usize = 100_000;
    let read = |c: &char| !c.is_control() || matches!(c, '\n' | '\t');
    text.chars().filter(read).take(MOST).collect()
}

/// Whether `address` is one for a browser: the system would open others in
/// whatever program they are for.
fn is_on_the_web(address: &str) -> bool {
    let on_the_web = address.strip_prefix("https://").or(address.strip_prefix("http://"));
    on_the_web.is_some_and(|rest| !rest.is_empty())
        && !address.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// What a plugin says, fit to be shown anywhere: its first line with text,
/// and no control characters, which could move a terminal's cursor.
fn one_line(said: &str) -> String {
    let line = said.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
    line.trim().chars().filter(|c| !c.is_control()).take(MOST_SAID).collect()
}

#[test]
fn only_addresses_on_the_web_are_opened() {
    assert!(is_on_the_web("https://github.com/ada/shop/actions"));
    for other in ["file:///etc/passwd", "--help", "https://", "ssh://a", "https://a b", ""] {
        assert!(!is_on_the_web(other), "{other}");
    }
}

#[test]
fn what_a_plugin_says_is_one_harmless_line() {
    assert_eq!(one_line("\n  3 failed\x1b[2J\nmore"), "3 failed[2J");
    assert_eq!(one_line(""), "");
    assert_eq!(one_line(&"x".repeat(1000)).len(), MOST_SAID);
}
