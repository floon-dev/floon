//! The one way out of a plugin's sandbox: a proxy for HTTP and HTTPS that
//! lets it reach the hosts its manifest names, and looks up no other name.

use std::{
    fmt,
    io::{self, ErrorKind},
    net::{IpAddr, Ipv6Addr, SocketAddr},
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    time::timeout,
};

use crate::log::Log;

/// How long a host may take to answer a connection.
const CONNECT: Duration = Duration::from_secs(20);
/// How long a plugin may take to say where to.
const ASK: Duration = Duration::from_secs(10);
/// The longest head of a request.
const HEAD: usize = 64 * 1024;
const MOST_CONNECTIONS: usize = 64;

/// A host of a manifest: `api.github.com`, `*.example.com` for all below
/// it, `*` for all; each on the ports of the web, or on the one given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Host {
    name: Name,
    port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Name {
    Any,
    Below(String),
    Exactly(String),
}

impl FromStr for Host {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || {
            format!(
                "a host such as \"api.github.com\", \"*.github.com\" or \"localhost:8080\", not {text:?}"
            )
        };
        let (name, port) = split_port(text).ok_or_else(wrong)?;
        let is_name = |name: &str| {
            let letter = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            !name.is_empty()
                && name.split('.').all(|part| !part.is_empty() && part.chars().all(letter))
        };
        let name = name.to_ascii_lowercase();
        let name = if name == "*" {
            Name::Any
        } else if let Some(below) = name.strip_prefix("*.") {
            Name::Below(is_name(below).then(|| below.to_owned()).ok_or_else(wrong)?)
        } else if is_name(&name) || name.parse::<Ipv6Addr>().is_ok() {
            Name::Exactly(name)
        } else {
            return Err(wrong());
        };
        Ok(Self { name, port })
    }
}

impl Host {
    /// Its name, if it is one host alone.
    pub(crate) fn name(&self) -> Option<&str> {
        if let Name::Exactly(name) = &self.name { Some(name) } else { None }
    }

    pub(crate) fn is(&self, name: &str, port: u16) -> bool {
        let named = match &self.name {
            Name::Any => true,
            Name::Below(below) => name
                .strip_suffix(below)
                .is_some_and(|front| front.len() > 1 && front.ends_with('.')),
            Name::Exactly(exactly) => name == exactly,
        };
        named && self.port.map_or(port == 443 || port == 80, |own| own == port)
    }

    /// Whether it names a computer at home or this one: then, and only
    /// then, it may be there.
    pub(crate) fn is_near(&self) -> bool {
        const NEAR: [&str; 5] = [".local", ".lan", ".internal", ".home.arpa", ".localhost"];
        let Some(name) = self.name() else { return false };
        name.parse::<IpAddr>().is_ok()
            || !name.contains('.')
            || NEAR.iter().any(|ending| name.ends_with(ending))
    }
}

/// `name:port` or `name`, with an IPv6 address in brackets.
fn split_port(text: &str) -> Option<(&str, Option<u16>)> {
    if let Some(rest) = text.strip_prefix('[') {
        let (name, rest) = rest.split_once(']')?;
        return match rest.strip_prefix(':') {
            Some(port) => Some((name, Some(port.parse().ok()?))),
            None => rest.is_empty().then_some((name, None)),
        };
    }
    match text.split_once(':') {
        Some((name, port)) => Some((name, Some(port.parse().ok()?))),
        None => Some((text, None)),
    }
}

/// Serves the connections of one plugin until dropped or aborted.
pub(crate) async fn serve(listener: TcpListener, hosts: Vec<Host>, log: Log) {
    let hosts = Arc::new(hosts);
    let places = Arc::new(Semaphore::new(MOST_CONNECTIONS));
    let mut connections = tokio::task::JoinSet::new();
    loop {
        while connections.try_join_next().is_some() {}
        let Ok(place) = Arc::clone(&places).acquire_owned().await else { return };
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(err) => {
                tracing::debug!(%err, "a plugin's connection was not taken");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let (hosts, log) = (Arc::clone(&hosts), log.clone());
        connections.spawn(async move {
            let _place = place;
            if let Err(err) = connection(stream, &hosts, &log).await {
                tracing::debug!(%err, "a plugin's connection broke");
            }
        });
    }
}

async fn connection(mut plugin: TcpStream, hosts: &[Host], log: &Log) -> io::Result<()> {
    let Ok(asked) = timeout(ASK, read_head(&mut plugin)).await else { return Ok(()) };
    let (head, rest) = asked?;
    let Some(asked) = Asked::read(&head) else {
        return refuse(&mut plugin, "400 Bad Request", "Not a request to a proxy").await;
    };
    let mut host = match timeout(CONNECT, connect(&asked, hosts)).await {
        Ok(Ok(host)) => host,
        Ok(Err(refused)) => {
            log.note(&refused.to_string());
            let status = match refused {
                Refused::Unreachable(..) => "502 Bad Gateway",
                _ => "403 Forbidden",
            };
            return refuse(&mut plugin, status, &refused.to_string()).await;
        }
        Err(_) => {
            let why = format!("{} does not answer", asked.name);
            return refuse(&mut plugin, "504 Gateway Timeout", &why).await;
        }
    };
    match &asked.pass_on {
        Some(head) => host.write_all(head.as_bytes()).await?,
        None => plugin.write_all(b"HTTP/1.1 200 Connected\r\n\r\n").await?,
    }
    host.write_all(&rest).await?;
    copy_bidirectional(&mut plugin, &mut host).await.map(drop)
}

/// Reads up to the end of the request's head: that, and what came after.
async fn read_head(stream: &mut TcpStream) -> io::Result<(String, Vec<u8>)> {
    let mut read = Vec::new();
    loop {
        if let Some(end) = read.windows(4).position(|four| four == b"\r\n\r\n") {
            let rest = read.split_off(end + 4);
            let head = String::from_utf8(read).map_err(|_| ErrorKind::InvalidData)?;
            return Ok((head, rest));
        }
        if read.len() > HEAD {
            return Err(ErrorKind::InvalidData.into());
        }
        if stream.read_buf(&mut read).await? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
    }
}

async fn refuse(stream: &mut TcpStream, status: &str, why: &str) -> io::Result<()> {
    let length = why.len() + 1;
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{why}\n"
    );
    stream.write_all(answer.as_bytes()).await?;
    stream.shutdown().await
}

/// Where a request is to go.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    name: String,
    port: u16,
    /// The request's head for the host itself; none where the plugin speaks
    /// with it directly, for HTTPS.
    pass_on: Option<String>,
}

impl Asked {
    fn read(head: &str) -> Option<Self> {
        let (first, headers) = head.split_once("\r\n")?;
        let mut words = first.split(' ');
        let (method, target, version) = (words.next()?, words.next()?, words.next()?);
        if method == "CONNECT" {
            let (name, port) = split_port(target)?;
            return Some(Self { name: name.to_ascii_lowercase(), port: port?, pass_on: None });
        }
        let url = url::Url::parse(target).ok().filter(|url| url.scheme() == "http")?;
        let name = url.host_str()?.trim_matches(['[', ']']).to_ascii_lowercase();
        let query = url.query().map(|query| format!("?{query}")).unwrap_or_default();
        let mut pass_on = format!("{method} {}{query} {version}\r\n", url.path());
        // One request for each connection: the next may be for another host.
        let upgrades = headers.lines().any(|line| is_header(line, "upgrade"));
        for line in headers.lines().filter(|line| !line.is_empty()) {
            let of_the_proxy =
                is_header(line, "proxy-connection") || is_header(line, "proxy-authorization");
            if !of_the_proxy && (upgrades || !is_header(line, "connection")) {
                pass_on.push_str(line);
                pass_on.push_str("\r\n");
            }
        }
        pass_on.push_str(if upgrades { "\r\n" } else { "Connection: close\r\n\r\n" });
        Some(Self { name, port: url.port_or_known_default()?, pass_on: Some(pass_on) })
    }
}

fn is_header(line: &str, name: &str) -> bool {
    line.split_once(':').is_some_and(|(own, _)| own.trim().eq_ignore_ascii_case(name))
}

#[derive(Debug)]
enum Refused {
    NotNamed(String, u16),
    Near(String),
    Unreachable(String, io::Error),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotNamed(name, port) => {
                let port =
                    if matches!(port, 80 | 443) { String::new() } else { format!(":{port}") };
                write!(
                    f,
                    "Not allowed to reach {name}{port}: `net` in plugin.toml does not name it"
                )
            }
            Self::Near(name) => {
                write!(f, "Not allowed to reach {name}: it leads to this computer or its network")
            }
            Self::Unreachable(name, err) => write!(f, "{name} cannot be reached: {err}"),
        }
    }
}

async fn connect(asked: &Asked, hosts: &[Host]) -> Result<TcpStream, Refused> {
    let Asked { name, port, .. } = asked;
    let allowing: Vec<&Host> = hosts.iter().filter(|host| host.is(name, *port)).collect();
    if allowing.is_empty() {
        return Err(Refused::NotNamed(name.clone(), *port));
    }
    let unreachable = |err| Refused::Unreachable(name.clone(), err);
    let found = tokio::net::lookup_host((&**name, *port)).await.map_err(unreachable)?;
    let mut found: Vec<SocketAddr> = found.collect();
    // A name of the web that leads home would let a plugin at what trusts
    // this computer, such as a router or a database.
    if !allowing.iter().any(|host| host.is_near()) {
        found.retain(|address| !is_near(address.ip()));
        if found.is_empty() {
            return Err(Refused::Near(name.clone()));
        }
    }
    // The addresses looked at, not the name once more.
    TcpStream::connect(&found[..]).await.map_err(unreachable)
}

/// Whether an address is this computer's, or of a network beside it.
fn is_near(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let [first, second, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || first == 0
                || (first == 100 && (64..128).contains(&second))
        }
        IpAddr::V6(v6) => match v6.to_ipv4() {
            Some(v4) if v6 != Ipv6Addr::LOCALHOST => is_near(v4.into()),
            _ => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_unique_local()
                    || v6.is_unicast_link_local()
                    || v6.is_multicast()
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(text: &str) -> Host {
        text.parse().unwrap()
    }

    #[test]
    fn a_host_is_itself_and_no_other() {
        assert!(host("api.github.com").is("api.github.com", 443));
        assert!(host("API.github.com").is("api.github.com", 80));
        assert!(!host("api.github.com").is("api.github.com", 22));
        assert!(!host("github.com").is("api.github.com", 443));
        assert!(!host("github.com").is("evilgithub.com", 443));
        assert!(host("*.github.com").is("a.b.github.com", 443));
        assert!(!host("*.github.com").is("github.com", 443));
        assert!(!host("*.github.com").is("evilgithub.com", 443));
        assert!(host("db.lan:5432").is("db.lan", 5432) && !host("db.lan:5432").is("db.lan", 443));
        assert!(host("[::1]:80").is("::1", 80));
        for wrong in ["", "https://x.com", "x.com/a", "x..com", "*x.com", "x.com:http", "a b"] {
            assert!(wrong.parse::<Host>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn addresses_at_home_are_near() {
        let near = |address: &str| is_near(address.parse().unwrap());
        for address in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.1",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(near(address), "{address}");
        }
        assert!(!near("140.82.121.6") && !near("2606:4700::1111"));
        assert!(host("localhost:80").is_near() && host("192.168.0.1").is_near());
        assert!(!host("example.com").is_near() && !host("*").is_near());
    }

    #[test]
    fn a_plain_request_is_passed_on_as_the_host_expects_it() {
        let head = "GET http://x.com:8080/a?b=c HTTP/1.1\r\nHost: x.com\r\nProxy-Connection: keep-alive\r\nConnection: keep-alive\r\n\r\n";
        let asked = Asked::read(head).unwrap();
        assert_eq!((&*asked.name, asked.port), ("x.com", 8080));
        let passed_on = "GET /a?b=c HTTP/1.1\r\nHost: x.com\r\nConnection: close\r\n\r\n";
        assert_eq!(asked.pass_on.unwrap(), passed_on);
        let asked = Asked::read("CONNECT X.com:443 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(asked, Asked { name: "x.com".into(), port: 443, pass_on: None });
        assert!(Asked::read("GET / HTTP/1.1\r\n\r\n").is_none());
    }

    #[tokio::test]
    async fn only_hosts_named_are_reached() {
        // A host that says what it was asked.
        let web = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = web.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = web.accept().await {
                let (head, _) = read_head(&mut stream).await.unwrap();
                let said = format!("HTTP/1.1 200 OK\r\n\r\n{}", head.lines().next().unwrap());
                stream.write_all(said.as_bytes()).await.unwrap();
            }
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = listener.local_addr().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("log");
        let hosts = vec![host(&format!("localhost:{port}")), host("*")];
        tokio::spawn(serve(listener, hosts, Log::at(&log)));
        let ask = async |request: String| {
            let mut stream = TcpStream::connect(proxy).await.unwrap();
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            answer
        };
        let answer = ask(format!("GET http://localhost:{port}/hi HTTP/1.1\r\n\r\n")).await;
        assert!(answer.ends_with("GET /hi HTTP/1.1"), "{answer}");
        // Its address is not its name, and `*` means the web.
        let answer = ask(format!("GET http://127.0.0.1:{port}/ HTTP/1.1\r\n\r\n")).await;
        assert!(answer.starts_with("HTTP/1.1 403") && answer.contains("does not name"), "{answer}");
        let answer = ask("CONNECT 127.0.0.1:443 HTTP/1.1\r\n\r\n".into()).await;
        assert!(answer.starts_with("HTTP/1.1 403") && answer.contains("this computer"), "{answer}");
        assert_eq!(std::fs::read_to_string(log).unwrap().lines().count(), 2);
    }
}
