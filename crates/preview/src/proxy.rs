//! The proxy a device's browser speaks to, over one connection of its
//! session. The browser is set to use it for the project's hosts: it sends
//! plain HTTP requests with their whole address, and `CONNECT` for TLS
//! and WebSocket connections (on iOS for everything). floon passes on to this
//! computer only what the project allows, checking every request:
//!
//! - a request names its origin, which must be allowed; its `Host` is set
//!   to that origin, so that it cannot reach another site of the same
//!   server;
//! - a `CONNECT` to an allowed TLS origin carries the bytes as they are,
//!   once the browser asked the server for the origin's host (SNI); to a
//!   plain one, floon reads the HTTP inside and checks each request as
//!   above;
//! - WebSocket connections carry their bytes once the server agreed; other
//!   upgrades are not asked for.
//!
//! A request to the proxy that does not carry the browser's [`Key`] is
//! answered with `407`; one within a `CONNECT` came after the `CONNECT`
//! carried it. Everything else is answered with a page that says why.

use std::{
    convert::Infallible,
    future::Future,
    sync::{Arc, Mutex, PoisonError},
};

use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Full, combinators::BoxBody};
use hyper::{
    Method, Request, Response, StatusCode, Uri,
    body::Incoming,
    client::conn::http1 as client,
    header::{self, HeaderValue},
    server::conn::http1 as server,
    service::service_fn,
    upgrade::Upgraded,
};
use hyper_util::rt::TokioIo;
use model::Origin;
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    task::JoinSet,
};

use crate::{
    access::{Access, Gate, Refusal},
    key::Key,
    pages, sni,
    target::{self, Unreachable},
};

type Body = BoxBody<Bytes, hyper::Error>;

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

/// How long a browser has to say which site it asks for, in a TLS
/// connection.
const HELLO_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

/// Serves one connection of a device's browser until it ends, or until the
/// project's web app changes: turned off, its origins changed, the project
/// removed. Then everything running for it ends at once. Only requests
/// that carry `key` are served.
pub async fn serve<IO>(io: IO, mut gate: Gate, key: Key)
where
    IO: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let access = gate.access();
    let context = Arc::new(Context {
        access: access.clone(),
        gate: gate.clone(),
        key,
        tasks: Tasks::default(),
    });
    let _abort = AbortOnDrop(Arc::clone(&context));
    let run = async {
        http(TokioIo::new(io), Arc::clone(&context), Mode::Proxy).await;
        // Tunnels and upgrades go on after the first request's connection.
        context.tasks.all_ended().await;
    };
    tokio::select! {
        () = run => {}
        () = gate.changed_from(&access) => {
            tracing::debug!("the web app's settings changed: its connection ends");
        }
    }
}

/// What a connection's requests are checked against, and what runs for it.
struct Context {
    access: Access,
    gate: Gate,
    key: Key,
    tasks: Tasks,
}

impl Context {
    fn refuse(&self, refusal: &Refusal) -> Response<Body> {
        if let Refusal::Origin { origin, .. } = refusal {
            self.gate.report(origin);
        }
        full(pages::refused(refusal))
    }
}

/// How requests come.
#[derive(Debug, Clone)]
enum Mode {
    /// To the proxy: each names its whole address.
    Proxy,
    /// Inside a `CONNECT` to this plain origin: each names its host in
    /// `Host`.
    Tunnel(Origin),
}

/// Serves HTTP/1.1 on `io`, request by request.
async fn http<IO>(io: IO, context: Arc<Context>, mode: Mode)
where
    IO: hyper::rt::Read + hyper::rt::Write + Send + Unpin + 'static,
{
    let service = service_fn(move |request| {
        let (context, mode) = (Arc::clone(&context), mode.clone());
        async move { Ok::<_, Infallible>(handle(request, context, mode).await) }
    });
    let served = server::Builder::new()
        .preserve_header_case(true)
        .serve_connection(io, service)
        .with_upgrades()
        .await;
    if let Err(err) = served {
        tracing::debug!(%err, "preview connection ended");
    }
}

async fn handle(request: Request<Incoming>, context: Arc<Context>, mode: Mode) -> Response<Body> {
    if matches!(mode, Mode::Proxy) && !context.key.admits(request.headers()) {
        return full(pages::unproven());
    }
    if request.method() == Method::CONNECT {
        return match mode {
            Mode::Proxy => connect(request, &context),
            Mode::Tunnel(_) => full(pages::bad_request()),
        };
    }
    let Some(origin) = origin_of(&request, &mode) else {
        return full(pages::bad_request());
    };
    match context.access.allows(&origin) {
        Ok(_) => forward(request, origin, &context).await,
        Err(refusal) => context.refuse(&refusal),
    }
}

/// The origin a request is for: its address's, or within a tunnel its
/// `Host`'s.
fn origin_of(request: &Request<Incoming>, mode: &Mode) -> Option<Origin> {
    match mode {
        Mode::Proxy => {
            let uri = request.uri();
            let secure = uri.scheme_str()? == "https";
            Origin::from_authority(uri.authority()?.as_str(), secure).ok()
        }
        Mode::Tunnel(tunnel) => match request.headers().get(header::HOST) {
            Some(host) => Origin::from_authority(host.to_str().ok()?, tunnel.secure()).ok(),
            None => Some(tunnel.clone()),
        },
    }
}

/// Answers a `CONNECT` to an allowed origin, and carries what follows.
fn connect(request: Request<Incoming>, context: &Arc<Context>) -> Response<Body> {
    let named = request.uri().authority().map(|authority| {
        let secure = authority.port_u16().is_none_or(|port| port == 443);
        Origin::from_authority(authority.as_str(), secure)
    });
    let Some(Ok(named)) = named else {
        return full(pages::bad_request());
    };
    let origin = match context.access.at(named.host(), named.port()) {
        Ok(origin) => origin.clone(),
        Err(refusal) => return context.refuse(&refusal),
    };
    let upgrade = hyper::upgrade::on(request);
    let tunnel = Arc::clone(context);
    context.tasks.spawn(async move {
        let upgraded = match upgrade.await {
            Ok(upgraded) => upgraded,
            Err(err) => return tracing::debug!(%err, "preview tunnel not opened"),
        };
        if origin.secure() {
            // TLS: the browser and the server speak with each other.
            pipe(TokioIo::new(upgraded), &origin).await;
        } else {
            http(upgraded, tunnel, Mode::Tunnel(origin)).await;
        }
    });
    Response::new(empty())
}

/// Carries the bytes between the browser and the server at `origin`, once
/// the browser asked for the origin's host: not another site the same
/// server has. A host that is an address is asked for by none.
async fn pipe(mut browser: TokioIo<Upgraded>, origin: &Origin) {
    let Ok(Some(hello)) = tokio::time::timeout(HELLO_WITHIN, sni::read(&mut browser)).await else {
        return tracing::debug!(%origin, "preview tunnel without a TLS hello");
    };
    let is_address = origin.host().trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok();
    let asked = match &hello.name {
        Some(name) => name == origin.host(),
        None => is_address,
    };
    if !asked {
        return tracing::debug!(%origin, name = ?hello.name, "preview tunnel to another site refused");
    }
    let server = match target::addresses(origin).await {
        Ok(addresses) => target::connect(&addresses).await,
        Err(unreachable) => Err(unreachable),
    };
    let Ok(mut server) = server else { return };
    if server.write_all(&hello.read).await.is_err() {
        return;
    }
    let _ = tokio::io::copy_bidirectional(&mut browser, &mut server).await;
}

/// Passes a request on to its server at `origin`, and the answer back.
async fn forward(
    mut request: Request<Incoming>,
    origin: Origin,
    context: &Context,
) -> Response<Body> {
    let server = match target::addresses(&origin).await {
        Ok(addresses) => target::connect(&addresses).await,
        Err(unreachable) => Err(unreachable),
    };
    let server = match server {
        Ok(server) => server,
        Err(unreachable) => return full(pages::unreachable(&origin, &unreachable)),
    };
    let (mut sender, connection) = match client::Builder::new()
        .preserve_header_case(true)
        .handshake(TokioIo::new(server))
        .await
    {
        Ok(handshake) => handshake,
        Err(err) => {
            tracing::debug!(%err, "preview server not reached");
            return full(pages::unreachable(&origin, &Unreachable::NotRunning));
        }
    };
    context.tasks.spawn(async move {
        if let Err(err) = connection.with_upgrades().await {
            tracing::debug!(%err, "preview server connection ended");
        }
    });

    // A WebSocket, the one upgrade a page asks for.
    let websocket = request
        .headers()
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("websocket"));
    let browser_upgrade = websocket.then(|| hyper::upgrade::on(&mut request));
    let (mut parts, body) = request.into_parts();
    parts.uri = parts
        .uri
        .path_and_query()
        .and_then(|path| Uri::builder().path_and_query(path.clone()).build().ok())
        .unwrap_or_else(|| Uri::from_static("/"));
    let upgrade = websocket.then(|| parts.headers.get(header::UPGRADE).cloned()).flatten();
    strip_hop_headers(&mut parts.headers);
    if let Some(upgrade) = upgrade {
        parts.headers.insert(header::UPGRADE, upgrade);
        parts.headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    }
    // The browser's key, handed to the web app when it asked for
    // credentials, goes no further.
    if parts.headers.get(header::AUTHORIZATION).is_some_and(|value| context.key.is_in(value)) {
        parts.headers.remove(header::AUTHORIZATION);
    }
    // The origin checked, not another site of the same server.
    let Ok(host) = HeaderValue::from_str(&origin.host_and_port()) else {
        return full(pages::bad_request());
    };
    parts.headers.insert(header::HOST, host);
    let mut response = match sender.send_request(Request::from_parts(parts, body)).await {
        Ok(response) => response,
        Err(err) => {
            tracing::debug!(%err, "preview server did not answer");
            return full(pages::unreachable(&origin, &Unreachable::NotRunning));
        }
    };
    let switched = response.status() == StatusCode::SWITCHING_PROTOCOLS;
    if switched && let Some(browser_upgrade) = browser_upgrade {
        let server_upgrade = hyper::upgrade::on(&mut response);
        context.tasks.spawn(async move {
            if let (Ok(browser), Ok(server)) = tokio::join!(browser_upgrade, server_upgrade) {
                let (mut browser, mut server) = (TokioIo::new(browser), TokioIo::new(server));
                let _ = tokio::io::copy_bidirectional(&mut browser, &mut server).await;
            }
        });
    }
    // The app's browser would answer the web app's request for credentials
    // with the key, again and again: it sees the page that comes with it.
    if response.status() == StatusCode::UNAUTHORIZED {
        response.headers_mut().remove(header::WWW_AUTHENTICATE);
    }
    // A server that asks for proxy credentials asks the browser for the
    // key: it is not floon that asks.
    if response.status() == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        return full(pages::unreachable(&origin, &Unreachable::NotRunning));
    }
    if !switched {
        strip_hop_headers(response.headers_mut());
    }
    response.map(BodyExt::boxed)
}

/// Removes the headers meant for one connection, and those its
/// `Connection` names.
fn strip_hop_headers(headers: &mut hyper::HeaderMap) {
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

fn full(response: Response<Bytes>) -> Response<Body> {
    response.map(|body| Full::new(body).map_err(|never| match never {}).boxed())
}

fn empty() -> Body {
    Empty::new().map_err(|never| match never {}).boxed()
}

/// What runs for a connection besides its requests: tunnels, upgrades,
/// the connections to servers.
#[derive(Default)]
struct Tasks(Mutex<JoinSet<()>>);

impl Tasks {
    fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Those that ended go, rather than stay until the connection does.
        while tasks.try_join_next().is_some() {}
        tasks.spawn(task);
    }

    /// Returns once every task ended, those started meanwhile too.
    async fn all_ended(&self) {
        loop {
            let mut running =
                std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
            if running.is_empty() {
                return;
            }
            while running.join_next().await.is_some() {}
        }
    }
}

/// Ends a connection's tasks when it ends.
struct AbortOnDrop(Arc<Context>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.tasks.0.lock().unwrap_or_else(PoisonError::into_inner).abort_all();
    }
}
