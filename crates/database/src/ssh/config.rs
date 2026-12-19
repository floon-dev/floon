//! What `~/.ssh/config` says of a host: its real name, port, user and
//! keys, as `ssh` reads them. The first value found wins; `Match` blocks
//! are skipped.

use std::path::{Path, PathBuf};

/// What `~/.ssh/config` says of a host; none of it when it says nothing.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub host_name: Option<String>,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub identity_files: Vec<PathBuf>,
}

/// What `~/.ssh/config` says of `host`.
pub fn lookup(host: &str) -> Found {
    let Some(home) = std::env::home_dir() else { return Found::default() };
    let mut found = Found::default();
    read(&home.join(".ssh/config"), host, &home, &mut found, 0);
    found
}

/// Reads `file` into `found`, for `host`: `Include`s up to a depth.
fn read(file: &Path, host: &str, home: &Path, found: &mut Found, depth: u8) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    apply(&text, host, home, found, depth);
}

fn apply(text: &str, host: &str, home: &Path, found: &mut Found, depth: u8) {
    // Lines before the first `Host` hold for every host.
    let mut applies = true;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (keyword, value) = match line.split_once(|c: char| c.is_whitespace() || c == '=') {
            Some((keyword, value)) => (keyword, value.trim_start_matches([' ', '\t', '=']).trim()),
            None => (line, ""),
        };
        let value = value.trim_matches('"');
        match keyword.to_ascii_lowercase().as_str() {
            "host" => applies = matches(host, value),
            "match" => applies = false,
            _ if !applies => {}
            "hostname" if found.host_name.is_none() => {
                found.host_name = Some(value.replace("%h", host));
            }
            "port" if found.port.is_none() => found.port = value.parse().ok(),
            "user" if found.user.is_none() => found.user = Some(value.to_owned()),
            "identityfile" if !value.eq_ignore_ascii_case("none") => {
                let value = value.replace("%h", host).replace("%d", &home.to_string_lossy());
                found.identity_files.push(super::expand_home(&value));
            }
            "include" if depth < 8 => {
                for pattern in value.split_whitespace() {
                    let pattern = super::expand_home(pattern);
                    let pattern = if pattern.is_absolute() {
                        pattern
                    } else {
                        home.join(".ssh").join(pattern)
                    };
                    for file in expand(&pattern) {
                        read(&file, host, home, found, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether `host` is one of `patterns`: none of the negated ones, and one
/// of the others.
fn matches(host: &str, patterns: &str) -> bool {
    let mut any = false;
    for pattern in patterns.split_whitespace() {
        if let Some(negated) = pattern.strip_prefix('!') {
            if wildcard(negated, host) {
                return false;
            }
        } else if wildcard(pattern, host) {
            any = true;
        }
    }
    any
}

/// `*` for any characters, `?` for one; letters in any case.
fn wildcard(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((at, from)) = star {
            p = at + 1;
            t = from + 1;
            star = Some((at, from + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// The files `pattern` names: a wildcard in its last part only.
fn expand(pattern: &Path) -> Vec<PathBuf> {
    let name = pattern.file_name().map(|name| name.to_string_lossy().into_owned());
    match (pattern.parent(), name) {
        (Some(folder), Some(name)) if name.contains(['*', '?']) => {
            let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| wildcard(&name, &entry.file_name().to_string_lossy()))
                .map(|entry| entry.path())
                .collect();
            files.sort();
            files
        }
        _ => vec![pattern.to_owned()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_value_found_wins() {
        let text = "\
User everyone

Host prod !prod-old *.live
    HostName 10.0.0.%h
    Port = 2222
    IdentityFile ~/.ssh/prod
Host *
    User nobody
    Port 22
    IdentityFile %d/.ssh/other
Match host x
    User matched
";
        let home = Path::new("/home/me");
        let mut found = Found::default();
        apply(text, "prod", home, &mut found, 0);
        assert_eq!(found.host_name.as_deref(), Some("10.0.0.prod"));
        assert_eq!(found.port, Some(2222));
        assert_eq!(found.user.as_deref(), Some("everyone"));
        assert_eq!(found.identity_files.len(), 2);
        assert!(found.identity_files[1].ends_with(".ssh/other"));

        let mut old = Found::default();
        apply(text, "prod-old", home, &mut old, 0);
        assert_eq!((old.host_name, old.port), (None, Some(22)));
        let mut live = Found::default();
        apply(text, "db.LIVE", home, &mut live, 0);
        assert_eq!(live.port, Some(2222));
    }

    #[test]
    fn wildcards() {
        assert!(wildcard("*", "anything"));
        assert!(wildcard("db-?.example.*", "db-1.example.com"));
        assert!(!wildcard("db-?.example.*", "db-12.example.com"));
        assert!(wildcard("*.a*b", "x.aXXb"));
        assert!(!matches("a", "!a *"));
    }
}
