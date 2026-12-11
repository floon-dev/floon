//! The headers floon passes on between the browser and a web app: not
//! those meant for the proxy or for one connection, not the browser's key,
//! and with the `Host` of the origin checked.

use hyper::{
    HeaderMap, StatusCode,
    header::{self, HeaderValue},
};
use model::Origin;

use crate::key::Key;

/// Headers meant for the proxy or for one connection (RFC 9110, section
/// 7.6.1), not passed on; those `Connection` names neither. A WebSocket's
/// `Connection` and `Upgrade` go on.
const HOP_HEADERS: [&str; 9] = [
    "proxy-connection",
    "proxy-authorization",
    "proxy-authenticate",
    "connection",
    "keep-alive",
    "te",
    "trailer",
    "upgrade",
    "transfer-encoding",
];

/// Whether a request asks for a WebSocket: the one upgrade a page asks
/// for, and the one floon carries.
pub(crate) fn is_websocket(headers: &HeaderMap) -> bool {
    headers
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("websocket"))
}

/// A request's headers as the server at `origin` gets them; `None` if its
/// `Host` cannot be written.
pub(crate) fn to_server(headers: &mut HeaderMap, origin: &Origin, key: &Key) -> Option<()> {
    let upgrade = is_websocket(headers).then(|| headers.get(header::UPGRADE).cloned()).flatten();
    strip_hop_headers(headers);
    if let Some(upgrade) = upgrade {
        headers.insert(header::UPGRADE, upgrade);
        headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    }
    // The browser's key, handed to the web app when it asked for
    // credentials, goes no further.
    if headers.get(header::AUTHORIZATION).is_some_and(|value| key.is_in(value)) {
        headers.remove(header::AUTHORIZATION);
    }
    // The origin checked, not another site of the same server.
    headers.insert(header::HOST, HeaderValue::from_str(&origin.host_and_port()).ok()?);
    Some(())
}

/// A response's headers, with `status`, as the browser gets them.
pub(crate) fn to_browser(headers: &mut HeaderMap, status: StatusCode) {
    // The app's browser would answer the web app's request for credentials
    // with the key, again and again: it sees the page that comes with it.
    if status == StatusCode::UNAUTHORIZED {
        headers.remove(header::WWW_AUTHENTICATE);
    }
    // A WebSocket's agreement keeps its `Connection` and `Upgrade`.
    if status != StatusCode::SWITCHING_PROTOCOLS {
        strip_hop_headers(headers);
    }
}

/// Removes the headers meant for one connection, and those its
/// `Connection` names.
fn strip_hop_headers(headers: &mut HeaderMap) {
    let named: Vec<String> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    for name in named.iter().map(String::as_str).chain(HOP_HEADERS) {
        headers.remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "q9Ej8zzxr0yMypZBSKhq52DTGsmX4aDbUxyfrkrazoc";

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        pairs.iter().map(|(name, value)| (*name, HeaderValue::from_static(value))).fold(
            HeaderMap::new(),
            |mut headers, (name, value)| {
                headers.append(name, value);
                headers
            },
        )
    }

    fn to_shop(mut sent: HeaderMap) -> HeaderMap {
        let origin = "shop.localhost:8090".parse().unwrap();
        to_server(&mut sent, &origin, &Key::new(KEY).unwrap()).unwrap();
        sent
    }

    #[test]
    fn the_server_gets_neither_hop_headers_nor_the_key() {
        let key = format!("Basic {}", base64_of(&format!("floon:{KEY}")));
        let mut sent = headers(&[
            ("host", "other.localhost"),
            ("connection", "keep-alive, x-secret"),
            ("x-secret", "1"),
            ("keep-alive", "timeout=5"),
            ("proxy-authorization", "Basic abc"),
            ("accept", "text/html"),
        ]);
        sent.insert(header::AUTHORIZATION, HeaderValue::from_str(&key).unwrap());
        let got = to_shop(sent);
        let names: Vec<&str> = got.keys().map(hyper::header::HeaderName::as_str).collect();
        assert_eq!(names, ["host", "accept"]);
        assert_eq!(got[header::HOST], "shop.localhost:8090");
    }

    #[test]
    fn a_websocket_keeps_its_upgrade_and_others_do_not() {
        let websocket = to_shop(headers(&[("connection", "Upgrade"), ("upgrade", "websocket")]));
        assert_eq!(websocket[header::UPGRADE], "websocket");
        assert_eq!(websocket[header::CONNECTION], "upgrade");
        let h2c = to_shop(headers(&[("connection", "Upgrade"), ("upgrade", "h2c")]));
        assert!(!h2c.contains_key(header::UPGRADE) && !h2c.contains_key(header::CONNECTION));
    }

    #[test]
    fn a_site_never_asks_the_browser_for_its_password() {
        let mut answer = headers(&[("www-authenticate", "Basic"), ("connection", "close")]);
        to_browser(&mut answer, StatusCode::UNAUTHORIZED);
        assert!(answer.is_empty());
        let mut switched = headers(&[("connection", "upgrade"), ("upgrade", "websocket")]);
        to_browser(&mut switched, StatusCode::SWITCHING_PROTOCOLS);
        assert_eq!(switched.len(), 2);
    }

    fn base64_of(text: &str) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(text)
    }
}
