//! Counts on this computer, and reports it. What could not be reported
//! waits for the next time; nothing ever waits for the server.

use std::{
    fs::File,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{App, Day, Event, Period, REPORT_PATH, Report, Source};

/// How often a window looks whether another day began.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

/// The server answers at once or is not there.
const ANSWERS_WITHIN: Duration = Duration::from_secs(3);

/// Most events kept while the server cannot be reached.
const MOST_WAITING: usize = 100;

/// What is kept between starts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    /// The user turned counting off.
    off: bool,
    /// Since when something may be sent, in seconds since 1970; none until
    /// the user was told that floon counts.
    sends_from: Option<u64>,
    /// This install was counted, or is from before floon counted.
    installed: bool,
    source: Option<Source>,
    /// The last day reported as opened.
    opened: Option<Day>,
    /// What is still to be reported.
    waiting: Vec<Event>,
    /// The last report that arrived, to show the user.
    sent: Option<Sent>,
}

/// A report that arrived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub day: Day,
    pub report: Report,
}

impl Record {
    /// How long nothing may be sent yet; none if the user was not told.
    fn waits(&self) -> Option<Duration> {
        self.sends_from.map(|from| Duration::from_secs(from.saturating_sub(now())))
    }

    fn add(&mut self, event: Event) {
        if self.waiting.len() < MOST_WAITING {
            self.waiting.push(event);
        }
    }

    /// What `today` is the first time in.
    fn opened_first_in(&self, today: Day) -> Vec<Period> {
        let new = |period: &Period| {
            let of = |day: Day| match period {
                Period::Day => day,
                Period::Week => day.week(),
                Period::Month => day.month(),
            };
            self.opened.is_none_or(|last| of(last) < of(today))
        };
        Period::ALL.into_iter().filter(new).collect()
    }

    /// What is to be sent `today`, if floon is `open` then; none if nothing
    /// is new.
    fn report(&self, open: bool, today: Day) -> Option<Report> {
        let mut events = self.waiting.clone();
        if open {
            events.extend(self.opened_first_in(today).into_iter().map(Event::opened));
        }
        (!events.is_empty()).then(|| Report {
            app: App::Terminal,
            version: meta::VERSION.to_owned(),
            os: std::env::consts::OS.to_owned(),
            source: self.source,
            events,
        })
    }
}

/// Whether floon counts, for the one who asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counting {
    On,
    /// Turned off with `floon stats off`.
    Off,
    /// Turned off by the environment, or not a build of a release.
    Never,
}

/// Counts for this computer's user.
#[derive(Debug, Clone)]
pub struct Counter {
    path: PathBuf,
    /// The server; none where nothing is ever counted.
    server: Option<String>,
}

impl Counter {
    /// Keeps what it knows in `data_dir`.
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        Self { path: data_dir.join("stats.json"), server: server() }
    }

    #[must_use]
    pub fn counting(&self) -> Counting {
        match &self.server {
            None => Counting::Never,
            Some(_) if self.load().off => Counting::Off,
            Some(_) => Counting::On,
        }
    }

    /// The last report that arrived.
    #[must_use]
    pub fn sent(&self) -> Option<Sent> {
        self.load().sent
    }

    /// The report that goes out next, with floon open today; none if there
    /// is nothing new, or nothing is counted.
    #[must_use]
    pub fn next(&self) -> Option<Report> {
        let counts = self.counting() == Counting::On;
        counts.then(|| self.load().report(true, Day::today())).flatten()
    }

    /// Turns counting on or off. Off forgets what was not sent yet.
    pub fn turn(&self, on: bool) -> std::io::Result<()> {
        self.change(|record| {
            record.off = !on;
            // Who uses the command knows of it.
            record.sends_from.get_or_insert_with(now);
            record.waiting.clear();
        })
    }

    /// What to tell the user, once, before anything is sent. Short enough for
    /// a small window; `floon stats` leads to the rest.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        let counts = self.counting() == Counting::On && self.load().sends_from.is_none();
        counts.then(|| {
            format!(
                "{} counts installs and opens, anonymously. Turn off: {} stats off",
                meta::APP_DISPLAY_NAME,
                meta::APP_NAME,
            )
        })
    }

    /// The user is shown the [`notice`](Self::notice), and has `time` to turn
    /// counting off before anything is sent.
    pub fn told(&self, time: Duration) {
        self.change_logged(|record| record.sends_from = Some(now() + time.as_secs()));
    }

    /// floon is on this computer, from `source`. Counted the first time,
    /// unless it `was_used` here before floon counted.
    pub fn installed(&self, source: Source, was_used: bool) {
        if self.counting() != Counting::On || self.load().installed {
            return;
        }
        self.change_logged(|record| {
            if record.installed {
                return;
            }
            record.installed = true;
            if !was_used {
                record.source = Some(source);
                record.add(Event::installed());
            }
        });
    }

    /// A plugin of the public list was installed; it is reported behind it.
    pub fn plugin_installed(&self, id: &str) {
        if self.counting() != Counting::On {
            return;
        }
        self.change_logged(|record| record.add(Event::plugin_installed(id)));
        let counter = self.clone();
        in_background(move || counter.report(false));
    }

    /// Reports that floon is open, now and on every day it still is.
    pub fn count_opens(&self) {
        if self.server.is_none() {
            return;
        }
        let counter = self.clone();
        in_background(move || {
            loop {
                std::thread::sleep(counter.load().waits().unwrap_or(LOOK_EVERY));
                counter.report(true);
                std::thread::sleep(LOOK_EVERY);
            }
        });
    }

    /// Reports what waits and, if floon is `open`, that it is. Blocks for
    /// as long as the server takes, a few seconds at most.
    pub fn report(&self, open: bool) {
        let Some(server) = &self.server else { return };
        // Another floon that reports now does it for this one too.
        let Some(_sending) = self.lock("sending", File::try_lock) else { return };
        let record = self.load();
        if record.off || record.waits() != Some(Duration::ZERO) {
            return;
        }
        let today = Day::today();
        let Some(report) = record.report(open, today) else { return };
        if let Err(err) = send(server, &report) {
            tracing::info!(%err, "not reported, tried again later");
            return;
        }
        let sent = record.waiting.len();
        self.change_logged(|record| {
            // Others may have come behind those, or the user turned it off.
            record.waiting.drain(..sent.min(record.waiting.len()));
            if open {
                record.opened = Some(today);
            }
            record.sent = Some(Sent { day: today, report });
        });
    }

    fn load(&self) -> Record {
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Changes what is kept; one floon at a time.
    fn change(&self, change: impl FnOnce(&mut Record)) -> std::io::Result<()> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let _changing = self.lock("lock", File::lock);
        let before = self.load();
        let mut record = before.clone();
        change(&mut record);
        if record == before {
            return Ok(());
        }
        let json = serde_json::to_vec_pretty(&record).map_err(std::io::Error::other)?;
        store::write_atomic(&self.path, &json)
    }

    fn change_logged(&self, change: impl FnOnce(&mut Record)) {
        if let Err(err) = self.change(change) {
            tracing::warn!(%err, "what was counted is not kept");
        }
    }

    /// Held until dropped; none if it cannot be taken.
    fn lock<E>(&self, name: &str, take: impl FnOnce(&File) -> Result<(), E>) -> Option<File> {
        let path = self.path.with_extension(name);
        let file = File::options().create(true).truncate(false).write(true).open(path).ok()?;
        take(&file).ok()?;
        Some(file)
    }
}

/// Where this floon reports to. Only builds of a release do, for which
/// `build.yml` sets `FLOON_COUNTS`: others, tests and automated runs are
/// nobody's installs. The environment can say no.
fn server() -> Option<String> {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if set(&meta::env_var("NO_STATS")) || set("DO_NOT_TRACK") || set("CI") {
        return None;
    }
    // For tests, which bring a server of their own.
    if let Ok(server) = std::env::var(meta::env_var("STATS_URL")) {
        return Some(server);
    }
    option_env!("FLOON_COUNTS").map(|_| meta::STATS.to_owned())
}

/// In seconds since 1970.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// A thread of its own, which quitting does not wait for.
fn in_background(work: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().name("stats".into());
    if let Err(err) = thread.spawn(work) {
        tracing::warn!(%err, "not counted");
    }
}

/// Fails where it is worth another try.
fn send(server: &str, report: &Report) -> Result<(), ureq::Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(ANSWERS_WITHIN))
        .user_agent(meta::APP_NAME)
        .build()
        .into();
    match agent.post(format!("{server}{REPORT_PATH}")).send_json(report) {
        Ok(_) => Ok(()),
        // It never will be taken.
        Err(ureq::Error::StatusCode(400 | 413 | 422)) => {
            tracing::warn!("the report was refused");
            Ok(())
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::mpsc::{Receiver, channel},
    };

    use super::*;
    use crate::EventName;

    /// A server that answers each report with the next of `answers`, and
    /// what it was sent.
    fn server(answers: &'static [u16]) -> (String, Receiver<Report>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (say, heard) = channel();
        std::thread::spawn(move || {
            for status in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let line = line.trim().to_ascii_lowercase();
                    if let Some(value) = line.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                say.send(serde_json::from_slice(&body).unwrap()).unwrap();
                let answer = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                );
                reader.get_mut().write_all(answer.as_bytes()).unwrap();
            }
        });
        (address, heard)
    }

    fn counter(folder: &Path, server: &str) -> Counter {
        Counter { path: folder.join("stats.json"), server: Some(server.to_owned()) }
    }

    fn names(report: &Report) -> Vec<EventName> {
        report.events.iter().map(|event| event.name).collect()
    }

    #[test]
    fn nothing_is_sent_before_the_user_was_told() {
        let folder = tempfile::tempdir().unwrap();
        let (address, heard) = server(&[204]);
        let counter = counter(folder.path(), &address);
        counter.installed(Source::Download, false);
        counter.report(true);
        assert!(heard.try_recv().is_err());
        assert!(counter.notice().unwrap().contains("stats off"));
        assert_eq!(counter.sent(), None);
        assert_eq!(counter.next().unwrap().events.len(), 4);
        // Nor before they had the time to turn it off.
        counter.told(Duration::from_secs(600));
        assert_eq!(counter.notice(), None);
        counter.report(true);
        counter.plugin_installed("notes");
        assert!(heard.recv_timeout(Duration::from_millis(200)).is_err());
        counter.told(Duration::ZERO);
        counter.report(true);
        let report = heard.recv().unwrap();
        assert_eq!(names(&report)[0], EventName::Installed);
        assert_eq!(report.events.len(), 5, "a plugin, and opened in a day, week and month");
        assert_eq!(report.source, Some(Source::Download));
        assert_eq!(counter.sent().unwrap().report, report, "and can be looked at");
        assert_eq!(counter.next(), None);
        // The same day again: nothing is new.
        counter.report(true);
        assert!(heard.try_recv().is_err());
    }

    #[test]
    fn what_did_not_arrive_is_sent_again_and_what_is_refused_is_not() {
        let folder = tempfile::tempdir().unwrap();
        let (address, heard) = server(&[503, 400]);
        let counter = counter(folder.path(), &address);
        counter.told(Duration::ZERO);
        counter.installed(Source::InstallCommand, false);
        counter.report(false);
        assert_eq!(counter.load().waiting.len(), 1);
        counter.report(false);
        assert_eq!(counter.load().waiting.len(), 0);
        assert_eq!(heard.recv().unwrap(), heard.recv().unwrap());
    }

    #[test]
    fn an_install_counts_once_and_not_where_floon_was_used_before() {
        let folder = tempfile::tempdir().unwrap();
        let new = counter(folder.path(), "http://127.0.0.1:1");
        new.installed(Source::InstallCommand, false);
        new.installed(Source::Download, false);
        assert_eq!(new.load().waiting, [Event::installed()]);
        assert_eq!(new.load().source, Some(Source::InstallCommand));

        let folder = tempfile::tempdir().unwrap();
        let used = counter(folder.path(), "http://127.0.0.1:1");
        used.installed(Source::Download, true);
        used.installed(Source::Download, false);
        assert_eq!(used.load().waiting, []);
    }

    #[test]
    fn turned_off_it_counts_nothing_and_forgets_what_waits() {
        let folder = tempfile::tempdir().unwrap();
        let counter = counter(folder.path(), "http://127.0.0.1:1");
        counter.installed(Source::Download, false);
        counter.turn(false).unwrap();
        counter.plugin_installed("notes");
        assert_eq!(counter.load().waiting, []);
        assert_eq!((counter.counting(), counter.notice()), (Counting::Off, None));
        counter.turn(true).unwrap();
        assert_eq!(counter.counting(), Counting::On);
    }

    #[test]
    fn a_day_may_also_begin_a_week_and_a_month() {
        let last = |day: Option<u64>| Record { opened: day.map(Day), ..Record::default() };
        // 2027-01-01, a Friday.
        let today = Day(20_819);
        assert_eq!(last(None).opened_first_in(today), Period::ALL);
        assert_eq!(last(Some(20_819)).opened_first_in(today), []);
        assert_eq!(last(Some(20_818)).opened_first_in(today), [Period::Day, Period::Month]);
        assert_eq!(last(Some(20_819)).opened_first_in(Day(20_822)), [Period::Day, Period::Week]);
    }
}
