//! What is asked over HTTP: to take a report and, by who has the password,
//! for the dashboard. Everything else leads to the website.

use std::{
    convert::Infallible,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, body::Body, header, server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use sha2::{Digest, Sha256};
use stats::{Day, Event, EventName, REPORT_PATH, Report};
use tokio::net::TcpListener;

use crate::{
    limits::Limits,
    listed::Listed,
    numbers::Numbers,
    page::{self, Shown},
};

/// No report is larger.
const MOST_BYTES: usize = 16 * 1024;

/// How long a request may take to arrive.
const ARRIVES_WITHIN: Duration = Duration::from_secs(10);

type Answer = Response<Full<Bytes>>;

#[derive(Debug)]
pub struct Server {
    pub numbers: Numbers,
    pub listed: Listed,
    /// The reports of an address.
    pub limits: Limits,
    /// The wrong passwords of an address.
    pub guesses: Limits,
    pub behind_proxy: bool,
    pub password: Option<String>,
}

/// Serves until the process ends.
pub async fn serve(listener: TcpListener, server: Arc<Server>) {
    loop {
        let (stream, address) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(err) => {
                // E.g. out of file descriptors: wait, rather than spin.
                tracing::warn!(%err, "could not accept a connection");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let server = Arc::clone(&server);
        tokio::spawn(async move {
            let answers = service_fn(move |request| {
                let server = Arc::clone(&server);
                async move { Ok::<_, Infallible>(answer(request, server, address).await) }
            });
            let ended = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(ARRIVES_WITHIN)
                .serve_connection(TokioIo::new(stream), answers)
                .await;
            if let Err(err) = ended {
                tracing::debug!(%err, "connection ended");
            }
        });
    }
}

async fn answer<B>(request: Request<B>, server: Arc<Server>, address: SocketAddr) -> Answer
where
    B: Body<Data = Bytes> + Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let path = request.uri().path().to_owned();
    let from = sender(request.headers(), address, server.behind_proxy);
    match (request.method().clone(), path.as_str()) {
        (Method::POST, REPORT_PATH) => {
            if !server.limits.take(from) {
                return plain(StatusCode::TOO_MANY_REQUESTS, "Too many reports");
            }
            let body = Limited::new(request.into_body(), MOST_BYTES).collect();
            let Ok(Ok(body)) = tokio::time::timeout(ARRIVES_WITHIN, body).await else {
                return plain(StatusCode::PAYLOAD_TOO_LARGE, "Too large or too slow");
            };
            let body = body.to_bytes();
            blocking(move || take(&server, &body)).await
        }
        (Method::GET | Method::HEAD, path) if !is_dashboard(path) => to_website(),
        (Method::GET, _) if !server.guesses.has_left(from) => {
            plain(StatusCode::TOO_MANY_REQUESTS, "Too many wrong passwords")
        }
        (Method::GET, _) if !admits(server.password.as_deref(), request.headers()) => {
            if request.headers().contains_key(header::AUTHORIZATION) {
                server.guesses.take(from);
            }
            let mut refusal = plain(StatusCode::UNAUTHORIZED, "A password is needed");
            let how = header::HeaderValue::from_static("Basic realm=\"floon\"");
            refusal.headers_mut().insert(header::WWW_AUTHENTICATE, how);
            refusal
        }
        (Method::GET, path) if path.trim_end_matches('/') == page::PATH => {
            blocking(move || dashboard(&server)).await
        }
        (Method::GET, path) => match page::file(path) {
            Some(file) => with_type(file.content, file.kind, "private, no-cache"),
            None => plain(StatusCode::NOT_FOUND, "Nothing here"),
        },
        _ => plain(StatusCode::NOT_FOUND, "Nothing here"),
    }
}

async fn blocking(work: impl FnOnce() -> Answer + Send + 'static) -> Answer {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| plain(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong"))
}

/// Adds a report to the sums of today. What is unknown in it, from a newer
/// app or made up, is left out.
fn take(server: &Server, body: &[u8]) -> Answer {
    let report = match serde_json::from_slice::<Report>(body) {
        Ok(report) if report.is_right() => report,
        _ => return plain(StatusCode::BAD_REQUEST, "Not a report"),
    };
    let mut events: Vec<Event> = Vec::new();
    for event in report.events.iter().filter(|event| event.is_right()) {
        // An app says each thing once.
        if events.contains(event) {
            continue;
        }
        if event.name == EventName::PluginInstalled {
            match server.listed.has(event.value.as_deref().unwrap_or_default()) {
                Ok(true) => {}
                Ok(false) => continue,
                // The app sends the report again later.
                Err(err) => {
                    tracing::warn!(%err, "the plugin list cannot be read");
                    return plain(StatusCode::SERVICE_UNAVAILABLE, "Try again later");
                }
            }
        }
        events.push(event.clone());
    }
    match server.numbers.add(Day::today(), &report, &events) {
        Ok(()) => plain(StatusCode::NO_CONTENT, ""),
        Err(err) => broken(&err),
    }
}

/// Whether `path` is the dashboard or a part of it.
fn is_dashboard(path: &str) -> bool {
    path.strip_prefix(page::PATH).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn to_website() -> Answer {
    let mut answer = plain(StatusCode::FOUND, "");
    let website = header::HeaderValue::from_static(meta::WEBSITE);
    answer.headers_mut().insert(header::LOCATION, website);
    answer
}

/// The page with all numbers. It loads nothing from anywhere else.
fn dashboard(server: &Server) -> Answer {
    const LOADS: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
                         img-src 'self'; font-src 'self'; frame-ancestors 'none'";
    let page = Shown::of(&server.numbers, Day::today()).map(|shown| shown.page());
    match page {
        Ok(Ok(page)) => {
            let mut answer = with_type(page, "text/html; charset=utf-8", "no-store");
            let loads = header::HeaderValue::from_static(LOADS);
            answer.headers_mut().insert(header::CONTENT_SECURITY_POLICY, loads);
            answer
        }
        Ok(Err(err)) => broken(&err),
        Err(err) => broken(&err),
    }
}

/// Who asks, to limit how much one sends and how often one guesses.
fn sender(headers: &HeaderMap, address: SocketAddr, behind_proxy: bool) -> IpAddr {
    let forwarded = || {
        let value = headers.get("x-forwarded-for")?.to_str().ok()?;
        value.rsplit(',').next()?.trim().parse().ok()
    };
    behind_proxy.then(forwarded).flatten().unwrap_or(address.ip())
}

/// Whether the password is there and right; any name goes with it.
fn admits(password: Option<&str>, headers: &HeaderMap) -> bool {
    let given = || {
        let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
        let pair = BASE64_STANDARD.decode(value.strip_prefix("Basic ")?).ok()?;
        String::from_utf8(pair).ok()?.split_once(':').map(|(_, given)| given.to_owned())
    };
    // Hashed, how long comparing takes says nothing about the password.
    let same = |a: &str, b: &str| Sha256::digest(a) == Sha256::digest(b);
    password.is_some_and(|password| given().is_some_and(|given| same(&given, password)))
}

fn plain(status: StatusCode, text: &'static str) -> Answer {
    let mut answer = with_type(text.to_owned(), "text/plain; charset=utf-8", "no-store");
    *answer.status_mut() = status;
    answer
}

fn broken(err: &dyn std::error::Error) -> Answer {
    tracing::error!(%err, "the numbers cannot be used");
    plain(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong")
}

fn with_type(body: impl Into<Bytes>, kind: &'static str, cache: &'static str) -> Answer {
    let mut answer = Response::new(Full::new(body.into()));
    let headers = answer.headers_mut();
    headers.insert(header::CONTENT_TYPE, header::HeaderValue::from_static(kind));
    headers.insert(header::CACHE_CONTROL, header::HeaderValue::from_static(cache));
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> Arc<Server> {
        Arc::new(Server {
            numbers: crate::numbers::empty(),
            // Nothing listens there.
            listed: Listed::new("http://127.0.0.1:1/".into()),
            limits: Limits::default(),
            guesses: Limits::default(),
            behind_proxy: true,
            password: Some("right".into()),
        })
    }

    async fn ask(
        server: &Arc<Server>,
        method: Method,
        path: &str,
        head: (&'static str, &str),
        body: &str,
    ) -> (StatusCode, String) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(head.0, head.1)
            .body(Full::new(Bytes::from(body.to_owned())))
            .unwrap();
        let from = "127.0.0.1:5000".parse().unwrap();
        let answer = answer(request, Arc::clone(server), from).await;
        let status = answer.status();
        let body = answer.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    const HEAD: (&str, &str) = ("x-forwarded-for", "192.0.2.1");

    #[tokio::test]
    async fn a_report_counts_and_only_the_password_shows_it() {
        let server = server();
        let report = r#"{"app":"terminal","version":"0.7.0","os":"linux","events":[
            {"name":"installed"},{"name":"installed"},{"name":"opened","value":"day"},{"name":"made.up","value":"x"}]}"#;
        let (status, _) = ask(&server, Method::POST, REPORT_PATH, HEAD, report).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let wrong = format!("Basic {}", BASE64_STANDARD.encode("me:wrong"));
        for path in ["/dashboard", "/dashboard/page.js", "/dashboard/x"] {
            for head in [HEAD, ("authorization", &wrong)] {
                let (status, said) = ask(&server, Method::GET, path, head, "").await;
                assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
                assert_eq!(said, "A password is needed");
            }
        }
        let right = format!("Basic {}", BASE64_STANDARD.encode("me:right"));
        let (status, page) =
            ask(&server, Method::GET, "/dashboard", ("authorization", &right), "").await;
        assert_eq!(status, StatusCode::OK);
        assert!(page.contains(r#""installs":{"terminal":[1]}"#), "{page}");
        // What it is made of, and nothing else.
        let known = ("authorization", right.as_str());
        for path in ["/dashboard/", "/dashboard/page.js"] {
            let (status, _) = ask(&server, Method::GET, path, known, "").await;
            assert_eq!(status, StatusCode::OK, "{path}");
        }
        let (status, _) = ask(&server, Method::GET, "/dashboard/page.rs", known, "").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        // Who only looks by lands on the website.
        for path in ["/", "/page.js", "/dashboards", REPORT_PATH] {
            let (status, said) = ask(&server, Method::GET, path, HEAD, "").await;
            assert_eq!((status, said.as_str()), (StatusCode::FOUND, ""), "{path}");
        }
    }

    #[tokio::test]
    async fn what_is_no_report_is_refused_and_an_unknown_plugin_waits_for_the_list() {
        let server = server();
        for wrong in ["", "{}", r#"{"app":"x","version":"1.0.0","os":"linux","events":[]}"#] {
            let (status, _) = ask(&server, Method::POST, REPORT_PATH, HEAD, wrong).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
        }
        let large = " ".repeat(MOST_BYTES + 1);
        let (status, _) = ask(&server, Method::POST, REPORT_PATH, HEAD, &large).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        let plugin = r#"{"app":"terminal","version":"0.7.0","os":"linux","events":[
            {"name":"plugin.installed","value":"notes"}]}"#;
        let (status, _) = ask(&server, Method::POST, REPORT_PATH, HEAD, plugin).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn one_address_cannot_guess_without_end() {
        let server = server();
        let wrong = format!("Basic {}", BASE64_STANDARD.encode("me:wrong"));
        let right = format!("Basic {}", BASE64_STANDARD.encode("me:right"));
        let ask = |known: &str| {
            let (server, known) = (Arc::clone(&server), known.to_owned());
            async move { ask(&server, Method::GET, "/dashboard", ("authorization", &known), "").await.0 }
        };
        for _ in 0..100 {
            assert_eq!(ask(&right).await, StatusCode::OK);
        }
        for _ in 0..60 {
            assert_eq!(ask(&wrong).await, StatusCode::UNAUTHORIZED);
        }
        assert_eq!(ask(&wrong).await, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(ask(&right).await, StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn one_address_cannot_send_without_end() {
        let server = server();
        let report = r#"{"app":"terminal","version":"0.7.0","os":"linux","events":[]}"#;
        let mut last = StatusCode::OK;
        for _ in 0..100 {
            last = ask(&server, Method::POST, REPORT_PATH, HEAD, report).await.0;
        }
        assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    }
}
