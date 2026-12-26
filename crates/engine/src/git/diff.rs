//! Diffs to review changes: of a file on disk against the last commit, and
//! of a file as a commit changed it; and the files a commit changed. Only
//! reads.

use std::path::{Path, PathBuf};

use protocol::{DiffLine, DiffSource, FileDiff, FileStatus, Hunk, LineKind};

use super::{Git, words};

/// The tree of no files: what the first commit is compared with.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Most lines of a diff kept; the rest is cut off. Diffs come with the
/// whole file around the changes, which the viewer folds.
const MAX_LINES: usize = 200_000;

/// Lines of context asked for: the whole file.
const WHOLE_FILE: &str = "-U1000000";

/// The changes of the file `source` names.
pub(crate) fn diff(source: &DiffSource) -> Result<FileDiff, String> {
    let repository = source.repository();
    let relative = |path: &Path| path.strip_prefix(repository).unwrap_or(path).to_owned();
    let path = relative(source.path());
    let git =
        Git::new(repository).args(["diff", "--no-ext-diff", "--no-textconv", "-M", WHOLE_FILE]);
    let output = match source {
        DiffSource::WorkTree { .. } => {
            let status = super::status(repository).map_err(|err| err.to_string())?;
            let file_status = status.status.of(source.path());
            if file_status == Some(FileStatus::Untracked) {
                // A new file: all of it added. `--no-index` ends with 1
                // where files differ.
                let output = Git::new(repository)
                    .args([
                        "diff",
                        "--no-ext-diff",
                        "--no-textconv",
                        WHOLE_FILE,
                        "--no-index",
                        "--",
                        "/dev/null",
                    ])
                    .arg(&path)
                    .output()
                    .map_err(|err| err.to_string())?;
                if output.status.code() != Some(1) && !output.status.success() {
                    return Err(output.error());
                }
                return Ok(parse(&output.stdout));
            }
            let base = if status.status.head.is_some() { "HEAD" } else { EMPTY_TREE };
            let mut paths = vec![path];
            paths.extend(status.origins.get(source.path()).map(|from| relative(from)));
            git.arg(base).arg("--").args(paths).run()?
        }
        DiffSource::Commit { commit, since, .. } => {
            let parent = parent(repository, since.as_deref().unwrap_or(commit));
            git.args(["--end-of-options", parent.as_str(), commit.as_str(), "--"])
                .arg(path)
                .run()?
        }
    };
    Ok(parse(&output.stdout))
}

/// The first parent of `commit`, or the empty tree for the first commit.
fn parent(repository: &Path, commit: &str) -> String {
    Git::new(repository)
        .args(["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{commit}^1")])
        .read()
        .unwrap_or_else(|_| EMPTY_TREE.to_owned())
}

/// The whole message of `commit`, without the blank lines it ends in.
pub(crate) fn commit_message(repository: &Path, commit: &str) -> Option<String> {
    let message = Git::new(repository)
        .args(["log", "-1", "--no-show-signature", "--format=%B", "--end-of-options", commit, "--"])
        .read()
        .ok()?;
    Some(message.trim_end().to_owned())
}

/// The files `commit` changed, against its first parent, by absolute path;
/// with `since`, the files the commits from that one up to `commit`
/// changed together, against the first parent of `since`.
pub(crate) fn commit_files(
    repository: &Path,
    commit: &str,
    since: Option<&str>,
) -> Result<Vec<(PathBuf, FileStatus)>, String> {
    let parent = parent(repository, since.unwrap_or(commit));
    let output = Git::new(repository)
        .args(["diff", "--name-status", "-z", "-M", "--end-of-options", &parent, commit, "--"])
        .run()?;
    let mut fields = output.stdout.split(|byte| *byte == 0).filter(|field| !field.is_empty());
    let mut files = Vec::new();
    while let Some(letters) = fields.next() {
        let status = match letters.first() {
            Some(b'A') => FileStatus::Added,
            Some(b'D') => FileStatus::Deleted,
            Some(b'R' | b'C') => {
                fields.next(); // Where it was.
                FileStatus::Renamed
            }
            _ => FileStatus::Modified,
        };
        if let Some(path) = fields.next() {
            files.push((repository.join(String::from_utf8_lossy(path).as_ref()), status));
        }
    }
    Ok(files)
}

/// Reads a unified diff of one file.
fn parse(output: &[u8]) -> FileDiff {
    let text = String::from_utf8_lossy(output);
    let mut diff = FileDiff::default();
    let (mut old, mut new) = (0, 0);
    let mut lines = 0;
    for line in text.lines() {
        if let Some(header) = line.strip_prefix("@@ ") {
            let Some((ranges, context)) = header.split_once(" @@") else { continue };
            let mut ranges = ranges.split(' ');
            let start = |range: Option<&str>| {
                range
                    .and_then(|range| range[1..].split(',').next())
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0)
            };
            (old, new) = (start(ranges.next()), start(ranges.next()));
            diff.hunks.push(Hunk {
                old_start: old,
                new_start: new,
                context: context.trim().to_owned(),
                lines: Vec::new(),
            });
            continue;
        }
        let Some(hunk) = diff.hunks.last_mut() else {
            // The header: where the file was, and whether it is binary.
            if let Some(from) = line.strip_prefix("rename from ") {
                diff.old_path = Some(PathBuf::from(from));
            }
            if line.starts_with("Binary files ") || line == "GIT binary patch" {
                diff.binary = true;
            }
            continue;
        };
        if lines == MAX_LINES {
            diff.truncated = true;
            break;
        }
        let (kind, text) = match line.split_at_checked(1) {
            Some(("+", text)) => (LineKind::Added, text),
            Some(("-", text)) => (LineKind::Removed, text),
            Some((" ", text)) => (LineKind::Context, text),
            // "\ No newline at end of file", or the end.
            _ => continue,
        };
        let (old_no, new_no) = match kind {
            LineKind::Added => (None, Some(new)),
            LineKind::Removed => (Some(old), None),
            LineKind::Context => (Some(old), Some(new)),
        };
        old += u32::from(old_no.is_some());
        new += u32::from(new_no.is_some());
        let text = text.to_owned();
        hunk.lines.push(DiffLine { kind, old: old_no, new: new_no, text, changed: Vec::new() });
        lines += 1;
    }
    for hunk in &mut diff.hunks {
        words::mark(&mut hunk.lines);
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_number_their_lines() {
        let output = b"diff --git a/a.rs b/b.rs\nsimilarity index 90%\nrename from a.rs\nrename to b.rs\n\
--- a/a.rs\n+++ b/b.rs\n@@ -1,3 +1,3 @@ fn main()\n one\n-two\n+zwei\n three\n\\ No newline at end of file\n";
        let diff = parse(output);
        assert_eq!(diff.old_path, Some(PathBuf::from("a.rs")));
        let hunk = &diff.hunks[0];
        assert_eq!(hunk.context, "fn main()");
        let numbers: Vec<_> =
            hunk.lines.iter().map(|line| (line.kind, line.old, line.new)).collect();
        assert_eq!(
            numbers,
            [
                (LineKind::Context, Some(1), Some(1)),
                (LineKind::Removed, Some(2), None),
                (LineKind::Added, None, Some(2)),
                (LineKind::Context, Some(3), Some(3)),
            ]
        );
        assert_eq!(diff.counts(), (1, 1));
        assert!(parse(b"diff --git a/x b/x\nBinary files a/x and b/x differ\n").binary);
    }
}
