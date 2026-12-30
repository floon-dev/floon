//! What the tokens of agents' models cost at their list prices: the prices
//! models.dev lists, in dollars for a million tokens of each kind, kept in
//! a file and fetched again once a week.
//!
//! These are what the providers' APIs charge. An agent used with a
//! subscription costs its fixed price instead: the figures say what the
//! same work would cost by the token.

mod list;
mod table;

pub use list::{Error, LIST, Prices, RENEW_EVERY};
pub use table::{Price, Table};
