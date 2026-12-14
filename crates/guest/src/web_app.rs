//! A web app shared with the user, on an address of this computer: each
//! connection a browser opens there becomes a stream of the tunnel to the
//! owner's floon ([`crate::tunnel`]), which passes its requests on to the
//! web app on the owner's computer, as it does for the owner's phone.
//!
//! Requests go as a proxy's, with the web app's address and a key the
//! owner's floon checks; what names the address on this side (`Host`,
//! `Origin`, `Referer`) names the web app's on the way there, and back
//! again in redirects and what pages may reach. Cookies are kept for this
//! address.
//!
//! The further servers its pages load from by their whole address, e.g.
//! `http://localhost:5173`, are served on the same port here, so that the
//! address works as it is; one whose port is in use here is not.
//!
//! Only requests to the addresses served are passed on: a page of another
//! site whose name leads to this computer (DNS rebinding) is refused.
//! Once the web app is no longer shared, everything that serves it ends,
//! open connections and WebSocket connections too.

use std::{convert::Infallible, sync::Arc};

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::BoxBody};
use hyper::{
    Request, Response, StatusCode, Uri,
    body::Incoming,
    client::conn::http1 as client,
    header::{self, HeaderMap, HeaderValue},
    http::uri::Authority,
    server::conn::http1 as server,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use model::ProjectId;
use protocol::SharedWebApp;
use relay::wire::Key;
use tokio::{
    io::DuplexStream,
    net::TcpListener,
    sync::{Mutex, mpsc, oneshot, watch},
};

type Body = BoxBody<Bytes, hyper::Error>;

/// The names of this computer a browser here reaches an address served at,
/// besides the name the address has.
const THIS_COMPUTER: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

/// The port of an address on http that names none.
const HTTP_PORT: u16 = 80;

/// A stream asked of the service, to the web app of `project` on `floon`;
/// none while the floon is away.
pub(crate) struct OpenStream {
    pub floon: Key,
    pub project: ProjectId,
    pub key: Arc<str>,
    pub reply: oneshot::Sender<DuplexStream>,
}

/// A web app served here, while it is shared: dropped, everything that
/// serves it ends.
pub(crate) struct Served {
    /// Where the browser opens it, e.g. `http://127.0.0.1:41234/admin`.
    pub address: String,
    /// The ports of the further servers its pages load from that are not
    /// served here: they are in use here.
    pub busy: Vec<u16>,
    /// Dropped, the tasks that serve the web app see it is not served any
    /// more.
    _alive: watch::Sender<()>,
}

/// What every connection to one web app shares.
struct WebApp {
    floon: Key,
    project: ProjectId,
    /// The key the browser's requests prove themselves with, made anew
    /// each time floon starts.
    key: Arc<str>,
    open: mpsc::UnboundedSender<OpenStream>,
    /// Each origin served here with the web app's it stands for: the
    /// address's first, e.g. `http://127.0.0.1:41234` for
    /// `http://shop.localhost`.
    names: Vec<Names>,
    /// Changes once the web app is not served any more.
    served: watch::Receiver<()>,
}

impl WebApp {
    /// Runs `task` while the web app is served.
    fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        let mut served = self.served.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = task => {}
                // Its sender is never used but dropped.
                _ = served.changed() => {}
            }
        });
    }
}

/// An origin served here, and the web app's it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Names {
    local: String,
    remote: String,
}

/// What one connection is to: the web app, at one of its origins.
struct Context {
    web_app: Arc<WebApp>,
    /// Which of the web app's names.
    at: usize,
}

impl Context {
    fn names(&self) -> &Names {
        &self.web_app.names[self.at]
    }

    /// Whether `host`, a request's `Host`, names the address served: its
    /// port, at its name or one of this computer's. A page of another site
    /// whose name was made to lead here names its own.
    fn serves(&self, host: Option<&HeaderValue>) -> bool {
        let Some(host) = host.and_then(|host| host.to_str().ok()?.parse::<Authority>().ok()) else {
            return false;
        };
        let Some(local) =
            self.names().local.parse::<Uri>().ok().and_then(|uri| uri.into_parts().authority)
        else {
            return false;
        };
        let name = host.host().to_ascii_lowercase();
        host.port_u16().unwrap_or(HTTP_PORT) == local.port_u16().unwrap_or(HTTP_PORT)
            && (name == local.host().to_ascii_lowercase() || THIS_COMPUTER.contains(&name.as_str()))
    }
}

/// Serves `web_app` of `floon` on a free port of this computer, and the
/// further servers its pages load from on theirs.
pub(crate) fn serve(
    floon: Key,
    web_app: &SharedWebApp,
    open: mpsc::UnboundedSender<OpenStream>,
) -> std::io::Result<Served> {
    let uri: Uri = web_app.address.parse().map_err(std::io::Error::other)?;
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
        return Err(std::io::Error::other("not an address"));
    };
    if scheme != "http" {
        return Err(std::io::Error::other("only web apps on http open here"));
    }
    let main = bind(&[("127.0.0.1", 0)])?;
    let local = format!("http://{}", main[0].local_addr()?);
    let path = uri.path_and_query().map_or("/", |path| path.as_str());
    let address = format!("{local}{path}");
    let mut names = vec![Names { local, remote: format!("{scheme}://{authority}") }];
    let mut listeners = vec![main];
    let mut busy = Vec::new();
    for origin in &web_app.also {
        let Some(port) = same_port_here(origin) else {
            tracing::debug!(origin, "a further server of a web app that does not open here");
            continue;
        };
        match bind(&[("127.0.0.1", port), ("::1", port)]) {
            Ok(bound) => {
                names.push(Names { local: origin.clone(), remote: origin.clone() });
                listeners.push(bound);
            }
            Err(err) => {
                tracing::debug!(%err, origin, "a further server's port is in use here");
                busy.push(port);
            }
        }
    }
    let (alive, served) = watch::channel(());
    let shared = Arc::new(WebApp {
        floon,
        project: web_app.project,
        key: new_key().into(),
        open,
        names,
        served,
    });
    for (at, bound) in listeners.into_iter().enumerate() {
        for listener in bound {
            let context = Arc::new(Context { web_app: Arc::clone(&shared), at });
            shared.spawn(async move {
                while let Ok((socket, _)) = listener.accept().await {
                    let serving = connection(TokioIo::new(socket), Arc::clone(&context));
                    context.web_app.spawn(serving);
                }
            });
        }
    }
    Ok(Served { address, busy, _alive: alive })
}

/// The port of `origin` on this computer, where a browser here reaches it
/// as it is: on http, at a name of this computer.
fn same_port_here(origin: &str) -> Option<u16> {
    let uri: Uri = origin.parse().ok()?;
    let host = uri.host()?.to_ascii_lowercase();
    let here = host == "localhost"
        || host.ends_with(".localhost")
        || host == "127.0.0.1"
        || host == "[::1]";
    (uri.scheme_str() == Some("http") && here).then(|| uri.port_u16().unwrap_or(80))
}

/// Listeners at `addresses`: the first must be had, the others are had
/// where they can be (a computer without IPv6 has no `::1`).
fn bind(addresses: &[(&str, u16)]) -> std::io::Result<Vec<TcpListener>> {
    let mut listeners = Vec::new();
    for (at, &(host, port)) in addresses.iter().enumerate() {
        let bound = std::net::TcpListener::bind((host, port)).and_then(|listener| {
            listener.set_nonblocking(true)?;
            TcpListener::from_std(listener)
        });
        match bound {
            Ok(listener) => listeners.push(listener),
            Err(err) if at == 0 => return Err(err),
            Err(_) => {}
        }
    }
    Ok(listeners)
}

/// A key of 128 bits, as [`preview::Key`] takes it.
fn new_key() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("the system's randomness");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Serves one connection of the browser, over one stream of the tunnel,
/// opened at its first request and again if it ended.
async fn connection(socket: TokioIo<tokio::net::TcpStream>, context: Arc<Context>) {
    let upstream = Arc::new(Mutex::new(None::<client::SendRequest<Incoming>>));
    let service = service_fn(move |request| {
        let (context, upstream) = (Arc::clone(&context), Arc::clone(&upstream));
        async move { Ok::<_, Infallible>(handle(request, &context, &upstream).await) }
    });
    let served = server::Builder::new()
        .preserve_header_case(true)
        .serve_connection(socket, service)
        .with_upgrades()
        .await;
    if let Err(err) = served {
        tracing::debug!(%err, "a web app's connection ended");
    }
}

async fn handle(
    mut request: Request<Incoming>,
    context: &Context,
    upstream: &Mutex<Option<client::SendRequest<Incoming>>>,
) -> Response<Body> {
    if !context.serves(request.headers().get(header::HOST)) {
        return page(StatusCode::MISDIRECTED_REQUEST, "This address is not served here.");
    }
    let path = request.uri().path_and_query().map_or("/", |path| path.as_str());
    let Ok(uri) = format!("{}{path}", context.names().remote).parse::<Uri>() else {
        return page(StatusCode::BAD_REQUEST, "This address is not understood.");
    };
    *request.uri_mut() = uri;
    to_remote(request.headers_mut(), context);
    let upgrade = request.headers().contains_key(header::UPGRADE);
    let browser_side = upgrade.then(|| hyper::upgrade::on(&mut request));

    let mut sender = upstream.lock().await;
    let ready = match sender.as_mut() {
        Some(open) => open.ready().await.is_ok(),
        None => false,
    };
    if !ready {
        *sender = match open(context).await {
            Some(opened) => Some(opened),
            None => return page(StatusCode::BAD_GATEWAY, "The owner's floon is offline."),
        };
    }
    let Some(open) = sender.as_mut() else {
        return page(StatusCode::BAD_GATEWAY, "The owner's floon is offline.");
    };
    let mut response = match open.send_request(request).await {
        Ok(response) => response,
        Err(err) => {
            *sender = None;
            tracing::debug!(%err, "a web app's request failed");
            return page(StatusCode::BAD_GATEWAY, "The web app did not answer.");
        }
    };
    // A WebSocket: once both sides agreed, they speak directly, over this
    // stream, which serves no other request.
    if response.status() == StatusCode::SWITCHING_PROTOCOLS
        && let Some(browser_side) = browser_side
    {
        *sender = None;
        let remote_side = hyper::upgrade::on(&mut response);
        context.web_app.spawn(async move {
            let (Ok(browser), Ok(remote)) = tokio::join!(browser_side, remote_side) else {
                return;
            };
            let (mut browser, mut remote) = (TokioIo::new(browser), TokioIo::new(remote));
            let _ = tokio::io::copy_bidirectional(&mut browser, &mut remote).await;
        });
    }
    drop(sender);
    let (mut parts, body) = response.into_parts();
    to_local(&mut parts.headers, context);
    Response::from_parts(parts, body.boxed())
}

/// A stream of the tunnel, spoken HTTP on.
async fn open(context: &Context) -> Option<client::SendRequest<Incoming>> {
    let (reply, stream) = oneshot::channel();
    let web_app = &context.web_app;
    let asked = OpenStream {
        floon: web_app.floon,
        project: web_app.project,
        key: Arc::clone(&web_app.key),
        reply,
    };
    web_app.open.send(asked).ok()?;
    let stream = stream.await.ok()?;
    let (sender, connection) = client::Builder::new()
        .preserve_header_case(true)
        .handshake(TokioIo::new(stream))
        .await
        .ok()?;
    web_app.spawn(async move {
        if let Err(err) = connection.with_upgrades().await {
            tracing::debug!(%err, "a web app's stream ended");
        }
    });
    Some(sender)
}

/// What names this side names the web app, and the key goes with it.
fn to_remote(headers: &mut HeaderMap, context: &Context) {
    let remote = &context.names().remote;
    if let Ok(host) = HeaderValue::from_str(remote.split("://").nth(1).unwrap_or_default()) {
        headers.insert(header::HOST, host);
    }
    for name in [header::ORIGIN, header::REFERER] {
        for names in &context.web_app.names {
            if replace_start(headers, &name, &names.local, &names.remote) {
                break;
            }
        }
    }
    let credentials =
        format!("Basic {}", STANDARD.encode(format!("floon:{}", context.web_app.key)));
    if let Ok(credentials) = HeaderValue::from_str(&credentials) {
        headers.insert(header::PROXY_AUTHORIZATION, credentials);
    }
}

/// What names the web app names this side; cookies are this side's.
fn to_local(headers: &mut HeaderMap, context: &Context) {
    for name in [header::LOCATION, header::ACCESS_CONTROL_ALLOW_ORIGIN] {
        for names in &context.web_app.names {
            if replace_start(headers, &name, &names.remote, &names.local) {
                break;
            }
        }
    }
    let cookies: Vec<HeaderValue> = headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| HeaderValue::from_str(&without_domain(cookie.to_str().ok()?)).ok())
        .collect();
    headers.remove(header::SET_COOKIE);
    for cookie in cookies {
        headers.append(header::SET_COOKIE, cookie);
    }
}

/// `name`'s value with `from` at its start replaced by `to`; whether it
/// started so. Only a whole origin is replaced: `from` followed by a path
/// or nothing.
fn replace_start(headers: &mut HeaderMap, name: &header::HeaderName, from: &str, to: &str) -> bool {
    let replaced = headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix(from))
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        .and_then(|rest| HeaderValue::from_str(&format!("{to}{rest}")).ok());
    let Some(replaced) = replaced else { return false };
    headers.insert(name, replaced);
    true
}

/// A cookie without its `Domain`, so that it is kept for this side.
fn without_domain(cookie: &str) -> String {
    cookie
        .split(';')
        .filter(|part| !part.trim_start().to_ascii_lowercase().starts_with("domain="))
        .collect::<Vec<_>>()
        .join(";")
}

/// A page that says what went wrong.
fn page(status: StatusCode, text: &str) -> Response<Body> {
    let html = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
         <title>{text}</title><body style=\"font:16px system-ui;margin:3em\">{text}"
    );
    let mut response =
        Response::new(Full::new(Bytes::from(html)).map_err(|never| match never {}).boxed());
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    response
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// A port free on this computer, as it was a moment ago.
    fn free_port() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
    }

    fn shared(address: &str, also: Vec<String>) -> SharedWebApp {
        SharedWebApp { project: ProjectId::new(), address: address.into(), also }
    }

    #[tokio::test]
    async fn further_servers_are_served_on_their_port_unless_it_is_in_use() {
        let (open, mut opens) = mpsc::unbounded_channel();
        let port = free_port();
        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = taken.local_addr().unwrap().port();
        let also = vec![
            format!("http://localhost:{port}"),
            format!("http://localhost:{busy}"),
            // Not a name of this computer, nor on http: not served here.
            "http://192.0.2.1:8000".into(),
            "https://localhost:8443".into(),
        ];
        let served =
            serve(Key([1; 32]), &shared("http://shop.localhost/admin", also), open).unwrap();
        assert_eq!(served.busy, [busy]);

        // A page of the web app reaches the further server here; it gets
        // the request with the web app's names in it.
        let main = served.address.trim_end_matches("/admin").to_owned();
        let mut browser = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request = format!(
            "GET /src/main.ts HTTP/1.1\r\nhost: localhost:{port}\r\norigin: {main}\r\n\
             referer: {main}/admin\r\n\r\n"
        );
        browser.write_all(request.as_bytes()).await.unwrap();
        let asked = opens.recv().await.unwrap();
        let (mut floon, stream) = tokio::io::duplex(64 * 1024);
        asked.reply.send(stream).ok().unwrap();
        let mut got = vec![0; 4096];
        let read = floon.read(&mut got).await.unwrap();
        let got = String::from_utf8_lossy(&got[..read]).to_lowercase();
        assert!(got.starts_with(&format!("get http://localhost:{port}/src/main.ts ")), "{got}");
        assert!(got.contains(&format!("host: localhost:{port}\r\n")), "{got}");
        assert!(got.contains("origin: http://shop.localhost\r\n"), "{got}");
        assert!(got.contains("referer: http://shop.localhost/admin\r\n"), "{got}");
        assert!(got.contains("proxy-authorization: basic "), "{got}");

        // What it answers may be reached from the pages here.
        let answer = "HTTP/1.1 200 OK\r\naccess-control-allow-origin: http://shop.localhost\r\n\
                      content-length: 2\r\n\r\nok";
        floon.write_all(answer.as_bytes()).await.unwrap();
        let mut back = vec![0; 4096];
        let read = browser.read(&mut back).await.unwrap();
        let back = String::from_utf8_lossy(&back[..read]).to_lowercase();
        assert!(back.contains(&format!("access-control-allow-origin: {main}\r\n")), "{back}");

        // No longer shared, nothing is served.
        drop(served);
        tokio::task::yield_now().await;
        let mut closed = false;
        for _ in 0..50 {
            if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err() {
                closed = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(closed, "the further server's port is let go");
        drop(taken);
    }

    /// The browser's request at `served`'s address with `host`, and the
    /// browser's end of it.
    async fn ask(served: &Served, host: &str) -> tokio::net::TcpStream {
        let address = served.address.trim_start_matches("http://").split('/').next().unwrap();
        let mut browser = tokio::net::TcpStream::connect(address).await.unwrap();
        let request = format!("GET / HTTP/1.1\r\nhost: {host}\r\n\r\n");
        browser.write_all(request.as_bytes()).await.unwrap();
        browser
    }

    #[tokio::test]
    async fn requests_for_another_name_are_not_passed_on() {
        let (open, mut opens) = mpsc::unbounded_channel();
        let served = serve(Key([1; 32]), &shared("http://shop.localhost/", vec![]), open).unwrap();
        let port = served.address.trim_end_matches('/').rsplit(':').next().unwrap().to_owned();
        // A page of another site whose name leads here.
        let mut browser = ask(&served, &format!("rebound.example:{port}")).await;
        let mut back = vec![0; 4096];
        let read = browser.read(&mut back).await.unwrap();
        assert!(back[..read].starts_with(b"HTTP/1.1 421"), "{:?}", String::from_utf8_lossy(&back));
        assert!(opens.try_recv().is_err(), "nothing reaches the owner's floon");
        // The address's own name, and this computer's, are served.
        for host in [format!("127.0.0.1:{port}"), format!("localhost:{port}")] {
            let _browser = ask(&served, &host).await;
            tokio::time::timeout(Duration::from_secs(5), opens.recv()).await.unwrap().unwrap();
        }
    }

    #[tokio::test]
    async fn open_connections_end_once_the_web_app_is_not_shared() {
        let (open, mut opens) = mpsc::unbounded_channel();
        let served = serve(Key([1; 32]), &shared("http://shop.localhost/", vec![]), open).unwrap();
        let host = served.address.trim_start_matches("http://").trim_end_matches('/').to_owned();
        let mut browser = ask(&served, &host).await;
        let asked = opens.recv().await.unwrap();
        let (_floon, stream) = tokio::io::duplex(64 * 1024);
        asked.reply.send(stream).ok().unwrap();
        drop(served);
        let mut back = vec![0; 4096];
        let read = tokio::time::timeout(Duration::from_secs(5), browser.read(&mut back)).await;
        assert!(matches!(read, Ok(Ok(0) | Err(_))), "the connection is closed: {read:?}");
    }

    #[test]
    fn further_servers_open_here_at_names_of_this_computer() {
        for origin in [
            "http://localhost:5173",
            "http://api.localhost:8000",
            "http://127.0.0.1:9000",
            "http://[::1]:5174",
        ] {
            assert!(same_port_here(origin).is_some(), "{origin}");
        }
        assert_eq!(same_port_here("http://[::1]:5174"), Some(5174));
        assert_eq!(same_port_here("http://localhost"), Some(80));
        assert_eq!(same_port_here("https://localhost:5173"), None);
        assert_eq!(same_port_here("http://192.0.2.1:8000"), None);
    }

    #[test]
    fn only_whole_origins_are_named_anew() {
        let mut headers = HeaderMap::new();
        headers.insert(header::LOCATION, HeaderValue::from_static("http://shop.localhost:8080/"));
        assert!(!replace_start(&mut headers, &header::LOCATION, "http://shop.localhost", "x"));
        headers.insert(header::LOCATION, HeaderValue::from_static("http://shop.localhost/a"));
        assert!(replace_start(
            &mut headers,
            &header::LOCATION,
            "http://shop.localhost",
            "http://x"
        ));
        assert_eq!(headers[header::LOCATION], "http://x/a");
    }
}
