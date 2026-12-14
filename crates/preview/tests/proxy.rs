//! The proxy against a web app on this computer, as a device's browser
//! speaks to it.

use std::{convert::Infallible, sync::Arc, time::Duration};

use bytes::Bytes;
use http_body_util::Full;
use hyper::{Request, Response, StatusCode, body::Incoming, header, service::service_fn};
use hyper_util::rt::TokioIo;
use model::{Origin, Preview, ProjectId, Workspace};
use preview::{Gate, Key};
use protocol::Grant;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream},
    net::TcpListener,
    sync::{mpsc, watch},
};

/// The browser's key, and the credentials it sends: `floon:` and the key,
/// in base64.
const KEY: &str = "q7Hx2mVt9LpB4nRk8sWc3e";
const CREDENTIALS: &str = "Proxy-Authorization: Basic Zmxvb246cTdIeDJtVnQ5THBCNG5SazhzV2MzZQ==\r\n";

/// A web app: answers with the host and path it was asked for; `/socket`
/// upgrades, and then echoes; `/private` asks for credentials.
async fn web_app() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let service = service_fn(|mut request: Request<Incoming>| async move {
                    if request.uri().path() == "/socket" {
                        let upgrade = hyper::upgrade::on(&mut request);
                        tokio::spawn(async move {
                            let mut socket = TokioIo::new(upgrade.await.unwrap());
                            let mut buffer = [0; 64];
                            let read = socket.read(&mut buffer).await.unwrap();
                            socket.write_all(&buffer[..read]).await.unwrap();
                        });
                        let mut response = Response::new(Full::new(Bytes::new()));
                        *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
                        let headers = response.headers_mut();
                        headers.insert(header::UPGRADE, "websocket".parse().unwrap());
                        headers.insert(header::CONNECTION, "upgrade".parse().unwrap());
                        return Ok::<_, Infallible>(response);
                    }
                    if request.uri().path() == "/hop" {
                        // Headers for one connection, its own and one it names.
                        let mut response = Response::new(Full::new(Bytes::from("hop")));
                        let headers = response.headers_mut();
                        headers.insert(header::CONNECTION, "x-private".parse().unwrap());
                        headers.insert("x-private", "1".parse().unwrap());
                        headers.insert("keep-alive", "timeout=5".parse().unwrap());
                        headers.insert("x-public", "1".parse().unwrap());
                        return Ok(response);
                    }
                    if request.uri().path() == "/proxy" {
                        let mut response = Response::new(Full::new(Bytes::new()));
                        *response.status_mut() = StatusCode::PROXY_AUTHENTICATION_REQUIRED;
                        let challenge = "Basic realm=\"other\"".parse().unwrap();
                        response.headers_mut().insert(header::PROXY_AUTHENTICATE, challenge);
                        return Ok(response);
                    }
                    if request.uri().path() == "/private" {
                        let mut response = Response::new(Full::new(Bytes::from(format!(
                            "authorization={}",
                            request.headers().contains_key(header::AUTHORIZATION)
                        ))));
                        *response.status_mut() = StatusCode::UNAUTHORIZED;
                        let challenge = "Basic realm=\"shop\"".parse().unwrap();
                        response.headers_mut().insert(header::WWW_AUTHENTICATE, challenge);
                        return Ok(response);
                    }
                    let host = request.headers().get(header::HOST).unwrap().to_str().unwrap();
                    let credentials = request.headers().contains_key(header::PROXY_AUTHORIZATION);
                    let body =
                        format!("host={host} path={} credentials={credentials}", request.uri());
                    Ok(Response::new(Full::new(Bytes::from(body))))
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .with_upgrades()
                    .await;
            });
        }
    });
    port
}

struct Browser {
    stream: DuplexStream,
    workspace: watch::Sender<Arc<Workspace>>,
    project: ProjectId,
    refused: mpsc::UnboundedReceiver<(ProjectId, Origin)>,
}

/// A browser's connection to the proxy, for a project whose web app runs
/// at `port`.
fn browser(port: u16, enabled: bool) -> Browser {
    browser_at(&format!("localhost:{port}"), enabled)
}

/// A browser's connection to the proxy, for a project whose web app is at
/// `address`.
fn browser_at(address: &str, enabled: bool) -> Browser {
    let mut workspace = Workspace::default();
    let project = workspace.add_project(Some("shop".into()), "/tmp".into());
    let preview = Preview { address: address.parse().unwrap(), also: vec![], enabled };
    workspace.set_project_preview(project, Some(preview)).unwrap();
    let (workspace, seen) = watch::channel(Arc::new(workspace));
    let (report, refused) = mpsc::unbounded_channel();
    let (stream, proxy) = tokio::io::duplex(64 * 1024);
    let gate = Gate::new(seen, project, Grant::Owner, report);
    tokio::spawn(preview::serve(proxy, gate, Key::new(KEY).unwrap()));
    Browser { stream, workspace, project, refused }
}

impl Browser {
    async fn send(&mut self, text: &str) {
        self.stream.write_all(text.as_bytes()).await.unwrap();
    }

    /// Sends a request to the proxy, with the key.
    async fn ask(&mut self, request: &str) {
        let (line, rest) = request.split_once("\r\n").unwrap();
        self.send(&format!("{line}\r\n{CREDENTIALS}{rest}")).await;
    }

    /// Reads until `until` came, or the connection ended.
    async fn read_until(&mut self, until: &str) -> String {
        let mut read = Vec::new();
        let mut buffer = [0; 4096];
        while !String::from_utf8_lossy(&read).contains(until) {
            let n = tokio::time::timeout(Duration::from_secs(5), self.stream.read(&mut buffer))
                .await
                .expect("an answer in time")
                .unwrap();
            if n == 0 {
                break;
            }
            read.extend_from_slice(&buffer[..n]);
        }
        String::from_utf8(read).unwrap()
    }
}

#[tokio::test]
async fn a_request_reaches_the_web_app_under_its_own_host() {
    let port = web_app().await;
    let mut browser = browser(port, true);
    // The Host a page sends does not lead to another site of the server.
    browser
        .ask(&format!(
            "GET http://localhost:{port}/cart?id=1 HTTP/1.1\r\nHost: other.localhost\r\n\
             Proxy-Connection: keep-alive\r\n\r\n"
        ))
        .await;
    let answer = browser.read_until("id=1").await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    // The key goes no further than floon.
    assert!(
        answer.contains(&format!("host=localhost:{port} path=/cart?id=1 credentials=false")),
        "{answer}"
    );
}

#[tokio::test]
async fn servers_not_allowed_are_refused_and_reported() {
    let port = web_app().await;
    let mut browser = browser(port, true);
    browser.ask("GET http://localhost:3306/ HTTP/1.1\r\nHost: localhost:3306\r\n\r\n").await;
    let answer = browser.read_until("</html>").await;
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    assert!(answer.contains("http://localhost:3306 is not allowed"), "{answer}");
    let (project, origin) = browser.refused.recv().await.unwrap();
    assert_eq!(project, browser.project);
    assert_eq!(origin.to_string(), "http://localhost:3306");
    // Nor through a tunnel.
    browser.ask("CONNECT 192.168.1.1:80 HTTP/1.1\r\nHost: 192.168.1.1:80\r\n\r\n").await;
    let answer = browser.read_until("</html>").await;
    assert!(answer.contains("HTTP/1.1 403"), "{answer}");
}

#[tokio::test]
async fn a_tunnel_carries_requests_each_checked() {
    let port = web_app().await;
    let mut browser = browser(port, true);
    browser
        .ask(&format!("CONNECT localhost:{port} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"))
        .await;
    let answer = browser.read_until("\r\n\r\n").await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    browser.send(&format!("GET /in HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n")).await;
    assert!(browser.read_until("path=/in").await.contains("path=/in"));
    // Another host on the same server is another origin, and not allowed.
    browser.send(&format!("GET / HTTP/1.1\r\nHost: other.localhost:{port}\r\n\r\n")).await;
    let answer = browser.read_until("</html>").await;
    assert!(answer.contains("HTTP/1.1 403"), "{answer}");
}

#[tokio::test]
async fn upgrades_carry_their_bytes() {
    let port = web_app().await;
    let mut browser = browser(port, true);
    browser
        .ask(&format!(
            "GET http://localhost:{port}/socket HTTP/1.1\r\nHost: localhost:{port}\r\n\
             Connection: Upgrade\r\nUpgrade: websocket\r\n\r\n"
        ))
        .await;
    let answer = browser.read_until("\r\n\r\n").await;
    assert!(answer.starts_with("HTTP/1.1 101"), "{answer}");
    browser.send("ping").await;
    assert_eq!(browser.read_until("ping").await, "ping");
}

#[tokio::test]
async fn turning_the_web_app_off_ends_its_connections() {
    let port = web_app().await;
    let mut browser = browser(port, true);
    browser
        .ask(&format!(
            "GET http://localhost:{port}/socket HTTP/1.1\r\nHost: localhost:{port}\r\n\
             Connection: Upgrade\r\nUpgrade: websocket\r\n\r\n"
        ))
        .await;
    browser.read_until("\r\n\r\n").await;
    browser.workspace.send_modify(|workspace| {
        let mut changed = (**workspace).clone();
        let mut preview = changed.project(browser.project).unwrap().preview.clone().unwrap();
        preview.enabled = false;
        changed.set_project_preview(browser.project, Some(preview)).unwrap();
        *workspace = Arc::new(changed);
    });
    // The connection ends: nothing more comes.
    assert_eq!(browser.read_until("never").await, "");
}

#[tokio::test]
async fn a_web_app_turned_off_says_so() {
    let port = web_app().await;
    let mut browser = browser(port, false);
    browser.ask(&format!("GET http://localhost:{port}/ HTTP/1.1\r\nHost: localhost\r\n\r\n")).await;
    let answer = browser.read_until("</html>").await;
    assert!(answer.contains("shop&#39;s web app is off"), "{answer}");
}

#[tokio::test]
async fn only_the_browser_with_the_key_is_served() {
    let port = web_app().await;
    let mut browser = browser(port, true);
    let request = format!("GET http://localhost:{port}/ HTTP/1.1\r\nHost: localhost\r\n\r\n");
    browser.send(&request).await;
    let answer = browser.read_until("</html>").await;
    assert!(answer.starts_with("HTTP/1.1 407"), "{answer}");
    assert!(answer.contains("proxy-authenticate: Basic realm=\"floon\""), "{answer}");
    // Another key is no better, and a tunnel no way around it.
    browser
        .send(&format!(
            "GET http://localhost:{port}/ HTTP/1.1\r\nHost: localhost\r\n\
             Proxy-Authorization: Basic Zmxvb246b3RoZXJrZXlvdGhlcmtleW90aGVy\r\n\r\n"
        ))
        .await;
    assert!(browser.read_until("</html>").await.starts_with("HTTP/1.1 407"));
    browser
        .send(&format!("CONNECT localhost:{port} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"))
        .await;
    assert!(browser.read_until("</html>").await.starts_with("HTTP/1.1 407"));
    // Nothing was refused for its origin: the browser is.
    assert!(browser.refused.try_recv().is_err());
    // With the key, the same connection goes on.
    browser.ask(&request).await;
    assert!(browser.read_until("credentials=false").await.contains("HTTP/1.1 200"));
}

#[tokio::test]
async fn the_web_app_neither_gets_the_key_nor_asks_the_browser_for_it() {
    let port = web_app().await;
    let mut browser = browser(port, true);
    // The browser answered the web app's request for credentials with the key.
    let answered = "Authorization: Basic Zmxvb246cTdIeDJtVnQ5THBCNG5SazhzV2MzZQ==";
    browser
        .ask(&format!(
            "GET http://localhost:{port}/private HTTP/1.1\r\nHost: localhost\r\n{answered}\r\n\r\n"
        ))
        .await;
    // The key does not reach it: it would have answered `authorization=true`.
    let answer = browser.read_until("authorization=false").await;
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
    assert!(!answer.to_lowercase().contains("www-authenticate"), "{answer}");
}

#[tokio::test]
async fn headers_for_one_connection_go_no_further() {
    let port = web_app().await;
    let mut browser = browser(port, true);
    browser
        .ask(&format!("GET http://localhost:{port}/hop HTTP/1.1\r\nHost: localhost\r\n\r\n"))
        .await;
    let answer = browser.read_until("hop").await.to_lowercase();
    assert!(answer.starts_with("http/1.1 200") && answer.contains("x-public: 1"), "{answer}");
    assert!(!answer.contains("x-private") && !answer.contains("keep-alive"), "{answer}");
}

#[tokio::test]
async fn a_web_app_that_asks_for_proxy_credentials_does_not_get_the_key() {
    let port = web_app().await;
    let mut browser = browser(port, true);
    browser
        .ask(&format!("GET http://localhost:{port}/proxy HTTP/1.1\r\nHost: localhost\r\n\r\n"))
        .await;
    let answer = browser.read_until("</html>").await;
    assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
    assert!(!answer.to_lowercase().contains("proxy-authenticate"), "{answer}");
}

/// A TLS server: echoes what it is sent.
async fn tls_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    port
}

/// A TLS `ClientHello`'s record that asks for `name`.
fn client_hello(name: &str) -> Vec<u8> {
    let name = name.as_bytes();
    let length = |n: usize| u16::try_from(n).unwrap().to_be_bytes();
    let mut extension = vec![0, 0];
    extension.extend_from_slice(&length(2 + 3 + name.len()));
    extension.extend_from_slice(&length(3 + name.len()));
    extension.push(0);
    extension.extend_from_slice(&length(name.len()));
    extension.extend_from_slice(name);
    let mut body = vec![3, 3];
    body.extend_from_slice(&[7; 32]);
    body.extend_from_slice(&[0, 0, 2, 0x13, 0x01, 1, 0]);
    body.extend_from_slice(&length(extension.len()));
    body.extend_from_slice(&extension);
    let mut record = vec![22, 3, 1];
    record.extend_from_slice(&length(4 + body.len()));
    record.extend_from_slice(&[1, 0]);
    record.extend_from_slice(&length(body.len()));
    record.extend_from_slice(&body);
    record
}

#[tokio::test]
async fn a_tls_tunnel_reaches_only_the_site_asked_for() {
    let port = tls_server().await;
    for (name, reached) in [("localhost", true), ("other.localhost", false)] {
        let mut browser = browser_at(&format!("https://localhost:{port}"), true);
        browser
            .ask(&format!("CONNECT localhost:{port} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"))
            .await;
        let answer = browser.read_until("\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        let hello = client_hello(name);
        browser.stream.write_all(&hello).await.unwrap();
        let mut echoed = vec![0; hello.len()];
        let got =
            tokio::time::timeout(Duration::from_secs(5), browser.stream.read_exact(&mut echoed))
                .await
                .expect("an answer in time");
        assert_eq!(got.is_ok() && echoed == hello, reached, "{name}");
    }
}
