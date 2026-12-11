//! The key a device's browser proves itself with. The browser's proxy on
//! the device listens on its loopback, where any app on the device can
//! reach it: the device makes a new key each time it opens a web app,
//! sends it with each connection it carries to floon, and hands it to its
//! own browser alone. floon serves only requests that carry it, as proxy
//! credentials: the first request without them is answered with `407`,
//! which the browser answers with the key.
//!
//! The app's browser hands the key to whatever asks for credentials, the
//! web app too: floon keeps it from the web app ([`Key::is_in`]), and the
//! web app's own requests for credentials from the browser.

use base64::{Engine, engine::general_purpose::STANDARD};
use hyper::{HeaderMap, header, header::HeaderValue};

/// A device browser's key: 128 bits at least, in URL-safe base64.
#[derive(Clone)]
pub struct Key(String);

impl Key {
    /// The key in `text`, if it is one: 22 to 128 URL-safe base64
    /// characters.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let valid = (22..=128).contains(&text.len())
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
        valid.then(|| Self(text.to_owned()))
    }

    /// Whether `headers` carry this key as `Basic` proxy credentials, under
    /// any user name.
    pub(crate) fn admits(&self, headers: &HeaderMap) -> bool {
        headers.get(header::PROXY_AUTHORIZATION).is_some_and(|value| self.is_in(value))
    }

    /// Whether `credentials`, as a header carries them, are `Basic` ones
    /// with this key.
    pub(crate) fn is_in(&self, credentials: &HeaderValue) -> bool {
        let Some(credentials) = credentials
            .to_str()
            .ok()
            .and_then(|value| value.strip_prefix("Basic "))
            .and_then(|encoded| STANDARD.decode(encoded.trim()).ok())
        else {
            return false;
        };
        let Some(colon) = credentials.iter().position(|&byte| byte == b':') else {
            return false;
        };
        same(&credentials[colon + 1..], self.0.as_bytes())
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(…)")
    }
}

/// Whether `a` and `b` are the same, in a time that does not tell where
/// they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |differ, (x, y)| differ | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use hyper::header::HeaderValue;

    use super::*;

    const KEY: &str = "q7Hx2mVt9LpB4nRk8sWc3e";

    fn with(credentials: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        let value = format!("Basic {}", STANDARD.encode(credentials));
        headers.insert(header::PROXY_AUTHORIZATION, HeaderValue::from_str(&value).unwrap());
        headers
    }

    #[test]
    fn only_a_long_url_safe_text_is_a_key() {
        assert!(Key::new(KEY).is_some());
        assert!(Key::new("short").is_none());
        assert!(Key::new(&"a".repeat(129)).is_none());
        assert!(Key::new("q7Hx2mVt9LpB4nRk8sWc3e+/").is_none());
    }

    #[test]
    fn it_admits_the_key_under_any_name_and_nothing_else() {
        let key = Key::new(KEY).unwrap();
        assert!(key.admits(&with(&format!("floon:{KEY}"))));
        assert!(key.admits(&with(&format!(":{KEY}"))));
        assert!(!key.admits(&with("floon:q7Hx2mVt9LpB4nRk8sWc3f")));
        assert!(!key.admits(&with(KEY)));
        assert!(!key.admits(&HeaderMap::new()));
        assert_eq!(format!("{key:?}"), "Key(…)");
    }
}
