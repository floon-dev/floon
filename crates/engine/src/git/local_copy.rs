//! floon's local copy of a remote, for session sync: a bare repository
//! of floon's own, one per remote, never the project's `.git`.
//!
//! It holds only floon's refs. My versions are written as commits under
//! `refs/floon/…`, as they are pushed. What the remote has is fetched
//! under `refs/remote/floon/…`: commits and trees only, a partial clone,
//! as listing needs no more; the blobs a version needs come when it is
//! continued, all in one request.
//!
//! Every operation that writes takes the copy's lock, as all floons of a
//! user share it. Nothing reaches the network without a timeout, and
//! nothing ever asks: a push that needs a password fails at once. Blobs
//! are never fetched behind floon's back (`GIT_NO_LAZY_FETCH`).

use std::{
    collections::HashMap,
    fmt::Write as _,
    path::{Path, PathBuf},
};

use super::{Git, Network};
use crate::file_lock::FileLock;

/// Where floon keeps what the remote has.
const REMOTE: &str = "refs/remote/";
/// The prefix of all of floon's refs.
pub(crate) const PREFIX: &str = "refs/floon/";
/// The file of the push queue: a ref a line.
const QUEUE: &str = "floon-queue";
/// Who writes floon's commits: nobody's name or address.
const COMMITTER: &str = "floon <sync@floon.invalid>";

/// A ref on the remote, and the commit it points to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoteRef {
    pub name: String,
    pub commit: String,
}

/// How the push of a ref went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pushed {
    /// The remote has it now.
    Done,
    /// The remote has something this copy doesn't: it went on elsewhere.
    Behind,
    /// The remote refused it, saying why: a rule of the host, or secret
    /// scanning.
    Refused(String),
}

/// A commit to write.
#[derive(Debug)]
pub(crate) struct NewCommit<'a> {
    /// The ref it goes on, under [`PREFIX`].
    pub reference: &'a str,
    /// The commit it follows; `None` for a new ref.
    pub parent: Option<&'a str>,
    pub message: &'a str,
    /// Files added or changed, by path.
    pub put: Vec<(&'a str, &'a [u8])>,
    /// Paths of the parent's tree it no longer has.
    pub remove: Vec<&'a str>,
}

/// floon's local copy of one remote.
#[derive(Debug)]
pub(crate) struct LocalCopy {
    dir: PathBuf,
}

impl LocalCopy {
    /// The copy in `dir` of the remote at `url`, made if there is none.
    pub(crate) fn open(dir: &Path, url: &str) -> Result<Self, String> {
        let copy = Self { dir: dir.to_path_buf() };
        let _lock = copy.lock()?;
        if !dir.join("HEAD").is_file() {
            Git::new(Path::new(".")).args(["init", "--quiet", "--bare"]).arg(dir).run()?;
            for (key, value) in [
                // A partial clone: blobs are fetched when asked for.
                ("core.repositoryformatversion", "1"),
                ("extensions.partialClone", "origin"),
                ("remote.origin.promisor", "true"),
                ("remote.origin.partialclonefilter", "blob:none"),
                // Never packed away behind floon's back while it works.
                ("gc.auto", "0"),
            ] {
                copy.git().args(["config", key, value]).run()?;
            }
        }
        let current = copy.git().args(["config", "--get", "remote.origin.url"]).read().ok();
        if current.as_deref() != Some(url) {
            copy.git().args(["config", "remote.origin.url", url]).run()?;
        }
        Ok(copy)
    }

    /// Writes `commit` and puts its ref on it; the new commit. Refused if
    /// the ref has gone on from `commit.parent` meanwhile.
    pub(crate) fn commit(&self, commit: &NewCommit<'_>) -> Result<String, String> {
        if !commit.reference.starts_with(PREFIX) || !plain(commit.reference) {
            return Err(format!("not a ref of floon's: {}", commit.reference));
        }
        let _lock = self.lock()?;
        let mut stream = Vec::new();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let _ = write!(
            Text(&mut stream),
            "commit {}\ncommitter {COMMITTER} {now} +0000\n",
            commit.reference
        );
        data(&mut stream, commit.message.as_bytes());
        if let Some(parent) = commit.parent {
            if !is_oid(parent) {
                return Err(format!("not a commit: {parent}"));
            }
            let _ = writeln!(Text(&mut stream), "from {parent}");
        }
        for path in &commit.remove {
            check_path(path)?;
            let _ = writeln!(Text(&mut stream), "D {path}");
        }
        for (path, bytes) in &commit.put {
            check_path(path)?;
            let _ = writeln!(Text(&mut stream), "M 100644 inline {path}");
            data(&mut stream, bytes);
        }
        stream.extend_from_slice(b"done\n");
        self.git()
            .args(["fast-import", "--quiet", "--done"])
            .input(stream)
            .patient()
            .run()
            .map_err(|err| format!("Could not save the sync: {err}"))?;
        self.git().args(["rev-parse", "--verify", "--end-of-options", commit.reference]).read()
    }

    /// The commit `reference` points to here, if it is here.
    pub(crate) fn tip(&self, reference: &str) -> Option<String> {
        let reference = format!("{reference}^{{commit}}");
        self.git()
            .args(["rev-parse", "--verify", "--quiet", "--end-of-options", &reference])
            .read()
            .ok()
    }

    /// The message of `commit`.
    pub(crate) fn message(&self, commit: &str) -> Result<String, String> {
        if !is_oid(commit) {
            return Err(format!("not a commit: {commit}"));
        }
        self.git().args(["log", "-1", "--format=%B", commit]).read()
    }

    /// The files of `commit`: each path, and its blob.
    pub(crate) fn files(&self, commit: &str) -> Result<HashMap<String, String>, String> {
        if !is_oid(commit) {
            return Err(format!("not a commit: {commit}"));
        }
        let listed = self.git().args(["ls-tree", "-r", "-z", "--full-tree", commit]).run()?;
        let mut files = HashMap::new();
        for entry in listed.stdout.split(|&byte| byte == 0).filter(|entry| !entry.is_empty()) {
            // `<mode> blob <oid>\t<path>`
            let entry = String::from_utf8_lossy(entry);
            let Some((info, path)) = entry.split_once('\t') else { continue };
            if let [_, "blob", oid] = info.split(' ').collect::<Vec<_>>()[..] {
                files.insert(path.to_owned(), oid.to_owned());
            }
        }
        Ok(files)
    }

    /// The contents of the blobs `oids`. Those not here are fetched first,
    /// in one request.
    pub(crate) fn read(&self, oids: &[&str]) -> Result<HashMap<String, Vec<u8>>, String> {
        if let Some(odd) = oids.iter().find(|oid| !is_oid(oid)) {
            return Err(format!("not an object: {odd}"));
        }
        let missing = self.missing(oids)?;
        if !missing.is_empty() {
            let _lock = self.lock()?;
            let wanted = lines(&missing);
            self.git()
                .args(["fetch", "--quiet", "--no-write-fetch-head", "--filter=blob:none"])
                .args(["--stdin", "origin"])
                .input(wanted)
                .network(Network::Background)
                .patient()
                .run()
                .map_err(|err| format!("Could not download the session: {err}"))?;
        }
        let output = self.git().args(["cat-file", "--batch"]).input(lines(oids)).run()?;
        parse_batch(&output.stdout)
    }

    /// Those of `oids` that are not here.
    fn missing(&self, oids: &[&str]) -> Result<Vec<String>, String> {
        let output = self.git().args(["cat-file", "--batch-check"]).input(lines(oids)).run()?;
        Ok(output
            .stdout()
            .lines()
            .filter_map(|line| line.strip_suffix(" missing"))
            .map(str::to_owned)
            .collect())
    }

    /// floon's refs on the remote under `prefix` (under [`PREFIX`]):
    /// only those are sent.
    pub(crate) fn list(&self, prefix: &str) -> Result<Vec<RemoteRef>, String> {
        if !prefix.starts_with(PREFIX) || !plain(prefix) {
            return Err(format!("not a prefix of floon's: {prefix}"));
        }
        let pattern = format!("{}/*", prefix.trim_end_matches('/'));
        let listed = self
            .git()
            .args(["ls-remote", "--refs", "origin", &pattern])
            .network(Network::Background)
            .read()?;
        Ok(listed
            .lines()
            .filter_map(|line| {
                let (commit, name) = line.split_once('\t')?;
                (is_oid(commit) && name.starts_with(prefix))
                    .then(|| RemoteRef { name: name.to_owned(), commit: commit.to_owned() })
            })
            .collect())
    }

    /// Fetches the commits and trees of `refs` from the remote, under
    /// [`REMOTE`]; no blobs.
    pub(crate) fn fetch(&self, refs: &[&str]) -> Result<(), String> {
        if refs.is_empty() {
            return Ok(());
        }
        let mut specs = Vec::with_capacity(refs.len());
        for reference in refs {
            if !reference.starts_with(PREFIX) || !plain(reference) {
                return Err(format!("not a ref of floon's: {reference}"));
            }
            specs.push(format!("+{reference}:{}", remote_name(reference)));
        }
        let _lock = self.lock()?;
        self.git()
            .args(["fetch", "--quiet", "--no-tags", "--no-write-fetch-head", "--filter=blob:none"])
            .arg("origin")
            .args(&specs)
            .network(Network::Background)
            .run()
            .map(drop)
            .map_err(|err| format!("Could not fetch from the remote: {err}"))
    }

    /// The commit the remote had for `reference` when it was last
    /// fetched.
    pub(crate) fn fetched(&self, reference: &str) -> Option<String> {
        self.tip(&remote_name(reference))
    }

    /// Puts `reference` here on what was fetched of it, as this computer
    /// takes the remote's version; the commit. Refused if it holds
    /// commits the remote's doesn't: they would be lost.
    pub(crate) fn take_fetched(&self, reference: &str) -> Result<String, String> {
        if !reference.starts_with(PREFIX) || !plain(reference) {
            return Err(format!("not a ref of floon's: {reference}"));
        }
        let _lock = self.lock()?;
        let fetched =
            self.fetched(reference).ok_or_else(|| format!("{reference} was not fetched"))?;
        if let Some(here) = self.tip(reference)
            && !self.is_ancestor(&here, &fetched)
        {
            return Err("this computer has turns of it the remote doesn't".into());
        }
        self.git().args(["update-ref", "--end-of-options", reference, &fetched]).run()?;
        Ok(fetched)
    }

    /// Puts `reference` here on what was fetched of it, whatever it held:
    /// once floon kept this computer's turns in another version.
    pub(crate) fn drop_to_fetched(&self, reference: &str) -> Result<String, String> {
        if !reference.starts_with(PREFIX) || !plain(reference) {
            return Err(format!("not a ref of floon's: {reference}"));
        }
        let _lock = self.lock()?;
        let fetched =
            self.fetched(reference).ok_or_else(|| format!("{reference} was not fetched"))?;
        self.git().args(["update-ref", "--end-of-options", reference, &fetched]).run()?;
        Ok(fetched)
    }

    /// The newest commit `one` and `other` both come from, if any.
    pub(crate) fn common(&self, one: &str, other: &str) -> Option<String> {
        if !is_oid(one) || !is_oid(other) {
            return None;
        }
        self.git().args(["merge-base", one, other]).read().ok().filter(|base| is_oid(base))
    }

    /// Whether `ancestor` is `commit` or comes before it.
    pub(crate) fn is_ancestor(&self, ancestor: &str, commit: &str) -> bool {
        is_oid(ancestor)
            && is_oid(commit)
            && self.git().args(["merge-base", "--is-ancestor", ancestor, commit]).succeeds()
    }

    /// Puts `reference` in the push queue: it goes with the next push,
    /// also of another floon, or after a restart.
    pub(crate) fn queue(&self, reference: &str) -> Result<(), String> {
        let _lock = self.lock()?;
        let mut queued = self.queued_locked();
        if !queued.iter().any(|queued| queued == reference) {
            queued.push(reference.to_owned());
            self.write_queue(&queued)?;
        }
        Ok(())
    }

    /// Takes `reference` out of the push queue, e.g. once floon kept its
    /// turns in a new version.
    pub(crate) fn unqueue(&self, reference: &str) -> Result<(), String> {
        let _lock = self.lock()?;
        let queued: Vec<String> =
            self.queued_locked().into_iter().filter(|queued| queued != reference).collect();
        self.write_queue(&queued)
    }

    /// The refs waiting to be pushed.
    pub(crate) fn queued(&self) -> Result<Vec<String>, String> {
        let _lock = self.lock()?;
        Ok(self.queued_locked())
    }

    /// Pushes the refs waiting, in one push; how each went. Those pushed
    /// leave the queue; those behind or refused stay, for floon to
    /// decide. An error if the remote could not be reached at all: all
    /// stay.
    pub(crate) fn push_queued(&self) -> Result<Vec<(String, Pushed)>, String> {
        let _lock = self.lock()?;
        let queued = self.queued_locked();
        let refs: Vec<&str> = queued.iter().map(String::as_str).collect();
        let pushed = self.push_locked(&refs)?;
        let left: Vec<String> = queued
            .into_iter()
            .filter(|queued| {
                !pushed.iter().any(|(name, how)| name == queued && *how == Pushed::Done)
            })
            .collect();
        self.write_queue(&left)?;
        Ok(pushed)
    }

    fn queued_locked(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.join(QUEUE)).unwrap_or_default();
        text.lines()
            .filter(|line| line.starts_with(PREFIX) && plain(line))
            .map(str::to_owned)
            .collect()
    }

    fn write_queue(&self, queued: &[String]) -> Result<(), String> {
        let text = lines(queued);
        let path = self.dir.join(QUEUE);
        let temporary = self.dir.join(format!("{QUEUE}.new"));
        std::fs::write(&temporary, text)
            .and_then(|()| std::fs::rename(&temporary, &path))
            .map_err(|err| format!("Could not keep the push queue: {err}"))
    }

    /// Pushes `refs` as they are here, never forced; how each went. An
    /// error if the remote could not be reached at all.
    pub(crate) fn push(&self, refs: &[&str]) -> Result<Vec<(String, Pushed)>, String> {
        let _lock = self.lock()?;
        self.push_locked(refs)
    }

    fn push_locked(&self, refs: &[&str]) -> Result<Vec<(String, Pushed)>, String> {
        if refs.is_empty() {
            return Ok(Vec::new());
        }
        let mut specs = Vec::with_capacity(refs.len());
        for reference in refs {
            if !reference.starts_with(PREFIX) || !plain(reference) {
                return Err(format!("not a ref of floon's: {reference}"));
            }
            specs.push(format!("{reference}:{reference}"));
        }
        let output = self
            .git()
            // Not thin: a thin pack would read the parent's blobs, which
            // this copy needn't have, as bases for deltas. Sealed objects
            // don't make deltas anyway.
            .args(["push", "--porcelain", "--no-verify", "--no-thin", "origin"])
            .args(&specs)
            .network(Network::Background)
            .patient()
            .output()
            .map_err(|err| format!("Could not push: {err}"))?;
        let pushed = parse_push(&output.stdout());
        if pushed.is_empty() {
            return Err(output.error());
        }
        // What the remote has now, as if fetched.
        for (reference, how) in &pushed {
            if *how == Pushed::Done
                && let Some(commit) = self.tip(reference)
            {
                let _ = self
                    .git()
                    .args(["update-ref", "--end-of-options", &remote_name(reference), &commit])
                    .run();
            }
        }
        Ok(pushed)
    }

    /// Git in this copy. It never fetches what is missing by itself.
    fn git(&self) -> Git {
        Git::new(&self.dir).env("GIT_NO_LAZY_FETCH", "1")
    }

    /// Holds the copy for this floon until dropped.
    fn lock(&self) -> Result<FileLock, String> {
        FileLock::take(&self.dir.join("floon.lock")).map_err(|err| format!("Could not lock: {err}"))
    }
}

/// The folder name of the local copy of the remote at `url`: its host,
/// owner and name, so that every address of one repository shares one
/// copy: `git@github.com:a/b` and `https://github.com/a/b.git` are
/// `github.com/a/b`. A remote that is a folder is `local/<its path>`.
pub(crate) fn copy_name(url: &str) -> String {
    let url = url.trim();
    let (host, path) = if let Some((_, rest)) = url.split_once("://") {
        if url.starts_with("file://") {
            ("local", rest)
        } else {
            let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = authority.rsplit('@').next().unwrap_or(authority);
            (host.split(':').next().unwrap_or(host), path)
        }
    } else if let Some((authority, path)) = url.split_once(':')
        && !authority.contains('/')
        && authority.len() > 1
    {
        // `user@host:owner/name`; not `C:\…`.
        (authority.rsplit('@').next().unwrap_or(authority), path)
    } else {
        ("local", url)
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    std::iter::once(host)
        .chain(path.split('/').filter(|part| !part.is_empty()))
        .map(|part| {
            let part: String = part
                .to_lowercase()
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' }
                })
                .collect();
            if part.chars().all(|c| c == '.') { "-".to_owned() } else { part }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Where the commit the remote has of `reference` is kept here.
fn remote_name(reference: &str) -> String {
    format!("{REMOTE}{}", reference.strip_prefix("refs/").unwrap_or(reference))
}

/// How each ref went, from what `git push --porcelain` printed:
/// `<flag>\t<from>:<to>\t<summary>` per ref.
fn parse_push(printed: &str) -> Vec<(String, Pushed)> {
    printed
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let flag = fields.next()?;
            let (_, to) = fields.next()?.split_once(':')?;
            let summary = fields.next().unwrap_or_default().trim();
            let how = match flag {
                " " | "*" | "=" | "+" => Pushed::Done,
                "!" if summary.contains("fetch first") || summary.contains("non-fast-forward") => {
                    Pushed::Behind
                }
                "!" => Pushed::Refused(summary.to_owned()),
                _ => return None,
            };
            Some((to.to_owned(), how))
        })
        .collect()
}

/// The blobs `git cat-file --batch` printed: `<oid> blob <size>\n` and
/// the content, or `<oid> missing`.
fn parse_batch(mut printed: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut blobs = HashMap::new();
    while !printed.is_empty() {
        let end = printed.iter().position(|&b| b == b'\n').ok_or("a cut-off answer from git")?;
        let header = String::from_utf8_lossy(&printed[..end]).into_owned();
        printed = &printed[end + 1..];
        let fields: Vec<&str> = header.split(' ').collect();
        match fields[..] {
            [oid, "blob", size] => {
                let size: usize = size.parse().map_err(|_| "an odd answer from git")?;
                let content = printed.get(..size).ok_or("a cut-off answer from git")?;
                blobs.insert(oid.to_owned(), content.to_vec());
                printed = printed.get(size + 1..).unwrap_or_default();
            }
            [oid, "missing"] => return Err(format!("{oid} is missing")),
            _ => return Err(format!("not a blob: {header}")),
        }
    }
    Ok(blobs)
}

/// `items`, a line each.
fn lines(items: &[impl AsRef<str>]) -> Vec<u8> {
    let mut text = Vec::new();
    for item in items {
        text.extend_from_slice(item.as_ref().as_bytes());
        text.push(b'\n');
    }
    text
}

/// Appends `bytes` as fast-import's `data` to `stream`.
fn data(stream: &mut Vec<u8>, bytes: &[u8]) {
    let _ = writeln!(Text(stream), "data {}", bytes.len());
    stream.extend_from_slice(bytes);
    stream.push(b'\n');
}

/// Paths in floon's trees: `manifest`, `p/<name>`, `i/<name>`.
fn check_path(path: &str) -> Result<(), String> {
    let plain = !path.is_empty()
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'));
    if plain { Ok(()) } else { Err(format!("not a path of floon's: {path}")) }
}

/// Whether a ref's name is only lowercase letters, digits, `-`, `_`, `.`
/// and `/`: floon's ref names, safe as arguments and in fast-import.
fn plain(name: &str) -> bool {
    !name.contains("..")
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_./".contains(&b))
}

/// Whether `oid` is a full object id.
fn is_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Writes text into bytes.
struct Text<'a>(&'a mut Vec<u8>);

impl std::fmt::Write for Text<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}
