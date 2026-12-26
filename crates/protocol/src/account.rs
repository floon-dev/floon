//! What plugins do as the user on the web: floon makes the request with the
//! sign-in git has for the host, which the plugin never sees.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What a plugin does with the user's sign-ins. Of plugins only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum AccountRequest {
    /// Makes a request to one of the hosts the plugin's manifest names
    /// under `accounts`, or to its `api.`, signed in as git is there. Where
    /// git has no sign-in, it is made without one. The user is asked before
    /// any but a `GET` or `HEAD`, however long that takes.
    #[serde(rename = "account.fetch")]
    Fetch(AccountFetch),
}

/// A request to make.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AccountFetch {
    /// Where, e.g. `https://api.github.com/user/repos`.
    pub url: String,
    /// `GET` where it is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// What to say along, but for who asks: that is for floon.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// What it does, for the user who is asked, e.g.
    /// `Run the failed jobs of CI again`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl AccountFetch {
    /// What is done there, e.g. `GET`.
    #[must_use]
    pub fn method(&self) -> String {
        self.method.as_deref().unwrap_or("GET").to_ascii_uppercase()
    }

    /// Whether it changes nothing there.
    #[must_use]
    pub fn only_reads(&self) -> bool {
        matches!(self.method().as_str(), "GET" | "HEAD")
    }
}

/// What came back, also where the host says that it failed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Fetched {
    /// E.g. 200, or 404 where there is no such thing or it is hidden.
    pub status: u16,
    /// By their names in lower case.
    pub headers: BTreeMap<String, String>,
    /// As text; empty without one.
    pub body: String,
    /// Whether git had a sign-in for the host.
    pub signed_in: bool,
}
