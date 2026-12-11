//! A project's web app, as devices open it: where it runs on this
//! computer, the further servers its pages load from (a Vite dev server, a
//! WebSocket server), and whether devices may open it at all. Everything
//! else on the computer stays out of reach.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The web app of a project, for devices to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Preview {
    /// Where the browser opens it, e.g. `http://shop.localhost` or
    /// `http://localhost:3000/admin`.
    #[schemars(with = "String")]
    pub address: Address,
    /// Further servers its pages load from, e.g. `http://localhost:5173`
    /// for Vite, `http://localhost:8080` for a WebSocket server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<String>")]
    pub also: Vec<Origin>,
    /// Whether devices may open it; turned off, the addresses are kept.
    pub enabled: bool,
}

impl Preview {
    /// Every origin its pages may reach: the address's first.
    pub fn origins(&self) -> impl Iterator<Item = &Origin> {
        std::iter::once(&self.address.origin).chain(&self.also)
    }

    /// The allowed origin at `host` and `port`, whichever its scheme.
    #[must_use]
    pub fn at(&self, host: &str, port: u16) -> Option<&Origin> {
        let host = normal_host(host);
        self.origins().find(|origin| origin.host == host && origin.port == port)
    }
}

/// Where a web server answers: plain or secure, its host and its port.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Origin {
    secure: bool,
    /// In lower case; an IPv6 address without its brackets.
    host: String,
    port: u16,
}

impl Origin {
    /// Reads `host[:port]`, as a request or a `CONNECT` names it.
    pub fn from_authority(authority: &str, secure: bool) -> Result<Self, AddressError> {
        let (host, port) = split_authority(authority)?;
        let port = port.unwrap_or(if secure { 443 } else { 80 });
        Ok(Self { secure, host, port })
    }

    /// Whether it speaks TLS: `https` or `wss`.
    #[must_use]
    pub fn secure(&self) -> bool {
        self.secure
    }

    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// `host:port`, the port always named, an IPv6 address in brackets.
    #[must_use]
    pub fn authority(&self) -> String {
        format!("{}:{}", bracketed(&self.host), self.port)
    }

    /// The host, and the port unless it is the scheme's own: as a `Host`
    /// header names it.
    #[must_use]
    pub fn host_and_port(&self) -> String {
        if self.port == self.default_port() { bracketed(&self.host) } else { self.authority() }
    }

    fn default_port(&self) -> u16 {
        if self.secure { 443 } else { 80 }
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        write!(f, "{scheme}://{}", bracketed(&self.host))?;
        if self.port != self.default_port() {
            write!(f, ":{}", self.port)?;
        }
        Ok(())
    }
}

impl std::str::FromStr for Origin {
    type Err = AddressError;

    /// Reads an origin as the user writes it: `localhost:5173`,
    /// `http://shop.localhost`, `wss://shop.test`; a path is left out.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(text.parse::<Address>()?.origin)
    }
}

impl TryFrom<String> for Origin {
    type Error = AddressError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Origin> for String {
    fn from(origin: Origin) -> Self {
        origin.to_string()
    }
}

/// An origin and a path on it: where a browser opens a web app.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Address {
    pub origin: Origin,
    /// Starts with `/`; the query too, if one was given.
    path: String,
}

impl Address {
    /// The path, with its query; `/` at least.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.origin)?;
        if self.path != "/" {
            f.write_str(&self.path)?;
        }
        Ok(())
    }
}

impl std::str::FromStr for Address {
    type Err = AddressError;

    /// Reads an address as the user writes it: without a scheme it is
    /// `http`; `ws` counts as `http` and `wss` as `https`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if text.is_empty() {
            return Err(AddressError::Empty);
        }
        let (secure, rest) = match text.split_once("://") {
            Some((scheme, rest)) => match scheme.to_ascii_lowercase().as_str() {
                "http" | "ws" => (false, rest),
                "https" | "wss" => (true, rest),
                _ => return Err(AddressError::Scheme(scheme.to_owned())),
            },
            None => (false, text),
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, path) = rest.split_at(end);
        let origin = Origin::from_authority(authority, secure)?;
        // What follows `#` stays in the browser.
        let path = path.split('#').next().unwrap_or_default();
        let path = if path.starts_with('/') { path.to_owned() } else { format!("/{path}") };
        Ok(Self { origin, path })
    }
}

impl TryFrom<String> for Address {
    type Error = AddressError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Address> for String {
    fn from(address: Address) -> Self {
        address.to_string()
    }
}

/// Why an address cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    #[error("Enter an address")]
    Empty,
    #[error("{0}:// is not a web address: use http or https")]
    Scheme(String),
    #[error("{0} is not a host name")]
    Host(String),
    #[error("{0} is not a port")]
    Port(String),
}

/// The host and the port, if one is named, of `host[:port]`.
fn split_authority(authority: &str) -> Result<(String, Option<u16>), AddressError> {
    if authority.contains('@') {
        return Err(AddressError::Host(authority.to_owned()));
    }
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) =
            rest.split_once(']').ok_or_else(|| AddressError::Host(authority.to_owned()))?;
        if host.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(AddressError::Host(authority.to_owned()));
        }
        match after {
            "" => (host, None),
            _ => (host, Some(after.strip_prefix(':').unwrap_or(after))),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let host = normal_host(host);
    let name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
    let valid = !host.is_empty()
        && (host.contains(':') || (host.chars().all(name) && !host.starts_with(['.', '-'])));
    if !valid {
        return Err(AddressError::Host(host));
    }
    let port = match port {
        None => None,
        Some(port) => match port.parse::<u16>() {
            Ok(port) if port > 0 => Some(port),
            _ => return Err(AddressError::Port(port.to_owned())),
        },
    };
    Ok((host, port))
}

/// A host as compared: in lower case, without a final dot.
fn normal_host(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
}

fn bracketed(host: &str) -> String {
    if host.contains(':') { format!("[{host}]") } else { host.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(text: &str) -> Origin {
        text.parse().unwrap()
    }

    #[test]
    fn addresses_are_read_as_people_write_them() {
        let shop: Address = "Shop.Localhost".parse().unwrap();
        assert_eq!(shop.to_string(), "http://shop.localhost");
        assert_eq!(shop.path(), "/");
        let admin: Address = "http://localhost:3000/admin?tab=1#top".parse().unwrap();
        assert_eq!(admin.to_string(), "http://localhost:3000/admin?tab=1");
        assert_eq!(admin.origin.authority(), "localhost:3000");
        assert_eq!(origin("wss://shop.test").to_string(), "https://shop.test");
        assert_eq!(origin("ws://localhost:8080/app").to_string(), "http://localhost:8080");
        assert_eq!(origin("http://[::1]:5173").authority(), "[::1]:5173");
        assert_eq!(origin("https://shop.test:443").port(), 443);
        assert_eq!(origin("127.0.0.1:8000").host(), "127.0.0.1");
    }

    #[test]
    fn what_is_no_address_is_refused() {
        for text in ["", "ftp://x", "user@host", "http://", "a b", "host:0", "host:99999", "[x]"] {
            assert!(text.parse::<Address>().is_err(), "{text}");
        }
    }

    #[test]
    fn origins_are_found_by_host_and_port() {
        let preview = Preview {
            address: "shop.localhost".parse().unwrap(),
            also: vec![origin("localhost:5173")],
            enabled: true,
        };
        assert!(preview.at("SHOP.localhost.", 80).is_some());
        assert!(preview.at("shop.localhost", 443).is_none());
        assert!(preview.at("localhost", 5173).is_some());
        assert!(preview.at("localhost", 80).is_none());
    }

    #[test]
    fn previews_are_kept_as_text() {
        let preview = Preview {
            address: "http://shop.localhost/admin".parse().unwrap(),
            also: vec![origin("localhost:5173")],
            enabled: false,
        };
        let json = serde_json::to_value(&preview).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "address": "http://shop.localhost/admin",
                "also": ["http://localhost:5173"],
                "enabled": false,
            })
        );
        assert_eq!(serde_json::from_value::<Preview>(json).unwrap(), preview);
        assert!(serde_json::from_value::<Origin>(serde_json::json!("ftp://x")).is_err());
    }
}
