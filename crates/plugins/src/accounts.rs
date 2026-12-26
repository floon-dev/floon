//! Requests that plugins make as the user: floon makes them with the sign-in
//! git has for the host, so that no plugin sees a password or token, and
//! none has to be typed in.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use protocol::{AccountFetch, Answer, ErrorCode, Failure, Fetched, PluginQuestion};
use tokio::sync::Semaphore;
use url::Url;

use crate::{fit, proxy::Host};

/// The most that comes back of a request.
const MOST_BYTES: u64 = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(60);
/// Requests of all plugins at once.
const MOST_AT_ONCE: usize = 24;
const MOST_REDIRECTS: usize = 5;
/// How long it counts that git has no sign-in: the user may sign in.
const NONE_FOR: Duration = Duration::from_secs(60);
/// What of a body the user sees who is asked.
const MOST_SHOWN: usize = 300;
/// Said by floon alone: who asks, where, and whether it is a change. Some
/// servers take a method from a header over the one of the request.
const OURS: [&str; 9] = [
    "authorization",
    "cookie",
    "host",
    "connection",
    "content-length",
    "proxy-authorization",
    "x-http-method",
    "x-http-method-override",
    "x-method-override",
];

/// The sign-ins found so far, kept in memory only.
#[derive(Clone)]
pub(crate) struct Accounts {
    known: Arc<std::sync::Mutex<HashMap<String, Known>>>,
    places: Arc<Semaphore>,
    agent: ureq::Agent,
    sign_in: fn(&str, &str) -> Option<String>,
}

/// The sign-in of a host; locked while git is asked, so that it is once.
type Known = Arc<std::sync::Mutex<Option<(Option<String>, Instant)>>>;

/// A request that was found right.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Request {
    pub(crate) fetch: AccountFetch,
    url: Url,
    /// Whose sign-in is used: `github.com` for `api.github.com`.
    account: String,
}

/// The host a manifest names under `accounts`: one alone.
pub(crate) fn account(text: &str) -> Result<Host, String> {
    let wrong = || format!("a host such as \"github.com\", not {text:?}");
    text.parse::<Host>().ok().filter(|host| host.name().is_some()).ok_or_else(wrong)
}

impl Request {
    /// `fetch`, if it is to one of the `accounts` or its `api.`.
    pub(crate) fn of(fetch: AccountFetch, accounts: &[String]) -> Result<Self, String> {
        let url = Url::parse(&fetch.url).map_err(|err| format!("{:?}: {err}", fetch.url))?;
        let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else {
            return Err(format!("{:?} names no host", fetch.url));
        };
        if !url.username().is_empty() || url.password().is_some() {
            return Err("Leave the sign-in out of the address: floon has it".to_owned());
        }
        let account = accounts.iter().find(|account| {
            let Ok(named) = account.parse::<Host>() else { return false };
            let here = named.is(host, port)
                || host.strip_prefix("api.").is_some_and(|host| named.is(host, port));
            // In the open only to a computer at home, or this one.
            here && (url.scheme() == "https" || url.scheme() == "http" && named.is_near())
        });
        let account = account.cloned().ok_or_else(|| {
            format!("`accounts` in plugin.toml does not name the host of {}", fetch.url)
        })?;
        if let Some(name) =
            fetch.headers.keys().find(|name| OURS.contains(&name.to_ascii_lowercase().as_str()))
        {
            return Err(format!("The header {name} is for floon to say"));
        }
        Ok(Self { fetch, url, account })
    }

    /// Asks the user whether it may change something, in floon's own words:
    /// what the plugin says of it, and what it really is.
    pub(crate) fn question(&self) -> PluginQuestion {
        // One line, so that it cannot pass for what floon says below it.
        let mut parts: Vec<String> = self.fetch.why.iter().cloned().map(fit::message).collect();
        parts.push(format!("{} {}", self.fetch.method(), self.url));
        if let Some(body) = self.fetch.body.as_deref().filter(|body| !body.is_empty()) {
            let shown: String = body.chars().take(MOST_SHOWN).collect();
            let more = if shown.len() < body.len() { "…" } else { "" };
            parts.push(format!("{shown}{more}"));
        }
        PluginQuestion {
            title: format!("Change this on {} as you?", self.account),
            text: Some(parts.join("\n\n")),
            fields: Vec::new(),
            confirm: Some("Allow".to_owned()),
        }
    }
}

impl Accounts {
    pub(crate) fn new() -> Self {
        Self::with(engine::sign_in)
    }

    fn with(sign_in: fn(&str, &str) -> Option<String>) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(TIMEOUT))
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(format!("{}/{}", meta::APP_NAME, meta::VERSION))
            .build()
            .into();
        Self {
            known: Arc::default(),
            places: Arc::new(Semaphore::new(MOST_AT_ONCE)),
            agent,
            sign_in,
        }
    }

    /// Makes `request`; what comes back goes on in `answer`.
    pub(crate) fn fetch(
        &self,
        request: Request,
        answer: impl FnOnce(Result<Answer, Failure>) + Send + 'static,
    ) {
        let accounts = self.clone();
        tokio::spawn(async move {
            let Ok(place) = Arc::clone(&accounts.places).acquire_owned().await else { return };
            let host = request.url.host_str().unwrap_or_default().to_owned();
            let fetched = tokio::task::spawn_blocking(move || {
                let _place = place;
                accounts.run(&request)
            });
            answer(match fetched.await {
                Ok(Ok(fetched)) => Ok(Answer::Fetched(fetched)),
                Ok(Err(why)) => {
                    let why = format!("{host} could not be reached: {why}");
                    Err(Failure::new(ErrorCode::Unreachable, why))
                }
                Err(_) => Err(Failure::new(ErrorCode::Internal, "floon ran into a bug")),
            });
        });
    }

    fn run(&self, request: &Request) -> Result<Fetched, ureq::Error> {
        let used = self.sign_in_of(request, None);
        let fetched = self.follow(request, used.as_deref())?;
        if fetched.status != 401 || used.is_none() {
            return Ok(fetched);
        }
        // It ran out, or was taken back: git may have another by now.
        match self.sign_in_of(request, used.as_deref()) {
            another if another == used => Ok(fetched),
            another => self.follow(request, another.as_deref()),
        }
    }

    /// The sign-in for `request`, looked up again if it is the one `refused`.
    fn sign_in_of(&self, request: &Request, refused: Option<&str>) -> Option<String> {
        let host = &request.account;
        let of_host = {
            let mut known = self.known.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Arc::clone(known.entry(host.clone()).or_default())
        };
        let mut known = of_host.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((sign_in, since)) = &*known {
            let counts = match sign_in {
                Some(sign_in) => refused != Some(sign_in.as_str()),
                None => since.elapsed() < NONE_FOR,
            };
            if counts {
                return sign_in.clone();
            }
        }
        let sign_in = (self.sign_in)(request.url.scheme(), host);
        *known = Some((sign_in.clone(), Instant::now()));
        sign_in
    }

    /// Makes `request`, and where that only reads goes on to where the host
    /// points: a file GitHub keeps elsewhere, say. The sign-in stays with the
    /// host it is for.
    fn follow(&self, request: &Request, sign_in: Option<&str>) -> Result<Fetched, ureq::Error> {
        let mut url = request.url.clone();
        for _ in 0..=MOST_REDIRECTS {
            let own = url.origin() == request.url.origin();
            let fetched = self.once(request, &url, sign_in.filter(|_| own))?;
            let on = matches!(fetched.status, 301 | 302 | 303 | 307 | 308);
            let next = fetched.headers.get("location").and_then(|to| url.join(to).ok());
            match next.filter(|_| on && request.fetch.only_reads()) {
                Some(next) if next.scheme() == "https" || next.origin() == url.origin() => {
                    url = next;
                }
                _ => return Ok(Fetched { signed_in: sign_in.is_some(), ..fetched }),
            }
        }
        Err(ureq::Error::TooManyRedirects)
    }

    fn once(
        &self,
        request: &Request,
        url: &Url,
        sign_in: Option<&str>,
    ) -> Result<Fetched, ureq::Error> {
        let mut asked = ureq::http::Request::builder()
            .method(request.fetch.method().as_str())
            .uri(url.as_str());
        for (name, value) in &request.fetch.headers {
            asked = asked.header(name, value);
        }
        if let Some(sign_in) = sign_in {
            asked = asked.header("authorization", format!("Bearer {sign_in}"));
        }
        let mut answer = match &request.fetch.body {
            Some(body) => self.agent.run(asked.body(body.as_str())?)?,
            None => self.agent.run(asked.body(())?)?,
        };
        let body = answer.body_mut().with_config().limit(MOST_BYTES).read_to_vec()?;
        let headers = answer.headers().iter().filter(|(name, _)| *name != "set-cookie");
        Ok(Fetched {
            status: answer.status().as_u16(),
            headers: headers
                .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.into())))
                .collect(),
            body: String::from_utf8_lossy(&body).into_owned(),
            signed_in: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::mpsc,
    };

    use super::*;

    fn fetch(url: &str) -> AccountFetch {
        AccountFetch { url: url.into(), ..AccountFetch::default() }
    }

    fn accounts(hosts: &[&str]) -> Vec<String> {
        hosts.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_sign_in_goes_to_its_host_only() {
        let github = accounts(&["github.com"]);
        let of = |url: &str| Request::of(fetch(url), &github).map(|request| request.account);
        assert_eq!(of("https://api.github.com/user").as_deref(), Ok("github.com"));
        assert_eq!(of("https://github.com/ada/shop").as_deref(), Ok("github.com"));
        for other in [
            "https://github.com.evil.example/",
            "https://evil.example/github.com",
            "https://apigithub.com/",
            "https://gist.github.com/",
            "https://github.com@evil.example/",
            "https://ada:secret@github.com/",
            "https://github.com:8443/",
            "http://api.github.com/user",
            "file:///etc/passwd",
            "github.com",
        ] {
            assert!(of(other).is_err(), "{other}");
        }
        let mut signs_in = fetch("https://api.github.com/user");
        signs_in.headers.insert("Authorization".into(), "Bearer mine".into());
        assert!(Request::of(signs_in, &github).is_err());
        let mut disguised = fetch("https://api.github.com/user");
        disguised.headers.insert("X-HTTP-Method-Override".into(), "DELETE".into());
        assert!(Request::of(disguised, &github).is_err());
    }

    #[test]
    fn an_account_is_one_host() {
        assert!(account("github.com").is_ok() && account("git.home.lan:8080").is_ok());
        for wrong in ["*", "*.github.com", "https://github.com", ""] {
            assert!(account(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_user_is_told_what_a_change_really_is() {
        let change = AccountFetch {
            method: Some("post".into()),
            why: Some("Say\nhello".into()),
            body: Some("x".repeat(1000)),
            ..fetch("https://api.github.com/repos/ada/shop/issues")
        };
        assert!(!change.only_reads());
        let request = Request::of(change, &accounts(&["github.com"])).unwrap();
        let asked = request.question();
        assert_eq!(asked.title, "Change this on github.com as you?");
        let text = asked.text.unwrap();
        assert!(
            text.starts_with(
                "Say hello\n\nPOST https://api.github.com/repos/ada/shop/issues\n\nxxx"
            )
        );
        assert!(text.ends_with("x…") && text.len() < 500);
    }

    /// A server that gives `answers` in turn, and what it was asked.
    fn server(answers: Vec<String>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let (tell, asked) = mpsc::channel();
        std::thread::spawn(move || {
            for answer in answers {
                let (stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let head: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                tell.send(head.join("\n").to_lowercase()).unwrap();
                (&stream).write_all(answer.as_bytes()).unwrap();
            }
        });
        (host, asked)
    }

    fn says(status: &str, headers: &str, body: &str) -> String {
        let length = body.len();
        format!(
            "HTTP/1.1 {status}\r\n{headers}content-length: {length}\r\nconnection: close\r\n\r\n{body}"
        )
    }

    #[test]
    fn it_is_signed_in_but_not_where_the_host_points_to() {
        let (elsewhere, asked_there) = server(vec![says("200 OK", "", "a log")]);
        let to = format!("location: http://{elsewhere}/log\r\n");
        let (host, asked) = server(vec![
            says("200 OK", "etag: \"1\"\r\nset-cookie: a=b\r\n", "hello"),
            says("302 Found", &to, ""),
        ]);
        let known = Accounts::with(|_, _| Some("t0ken".into()));
        let get = |path: &str| {
            let hosts = accounts(&[&host]);
            known.run(&Request::of(fetch(&format!("http://{host}{path}")), &hosts).unwrap())
        };
        let hello = get("/hello").unwrap();
        assert_eq!((hello.status, hello.body.as_str(), hello.signed_in), (200, "hello", true));
        assert_eq!(hello.headers.get("etag").map(String::as_str), Some("\"1\""));
        assert!(!hello.headers.contains_key("set-cookie"));
        assert!(asked.recv().unwrap().contains("authorization: bearer t0ken"));
        // To another host in the open: not followed.
        let log = get("/log").unwrap();
        assert_eq!(log.status, 302);
        assert!(asked_there.try_recv().is_err());
    }

    #[test]
    fn one_refused_is_looked_up_again_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static LOOKED: AtomicUsize = AtomicUsize::new(0);
        let (host, asked) = server(vec![
            says("401 Unauthorized", "", ""),
            says("200 OK", "", "in"),
            says("200 OK", "", "again"),
        ]);
        let known =
            Accounts::with(|_, _| Some(format!("t{}", LOOKED.fetch_add(1, Ordering::SeqCst))));
        let request = Request::of(fetch(&format!("http://{host}/")), &accounts(&[&host])).unwrap();
        assert_eq!(known.run(&request).unwrap().body, "in");
        assert_eq!(known.run(&request).unwrap().body, "again");
        let said: Vec<_> = asked.iter().take(3).collect();
        assert!(said[0].contains("bearer t0") && said[1].contains("bearer t1"));
        assert!(said[2].contains("bearer t1"));
        assert_eq!(LOOKED.load(Ordering::SeqCst), 2);
    }
}
