//! The texts given to a plugin's command. Many begin with a dash, as lists
//! and tasks do in Markdown: `floon plugin run notes add "- [ ] Milk"`. They
//! are no options, though they look like some to the parser.

use std::{convert::Infallible, ffi::OsString};

/// Before a text that is no option, until it is read. Nobody types it.
const MARK: char = '\u{2060}';

/// The command line `args`, with the texts in it marked.
pub fn marked(args: impl Iterator<Item = OsString>) -> Vec<OsString> {
    let mut args: Vec<_> = args.collect();
    if args.get(1).is_some_and(|arg| arg == "plugin") && args.get(2).is_some_and(|arg| arg == "run")
    {
        for arg in &mut args[3..] {
            if let Some(text) = arg.to_str().filter(|arg| is_text(arg)) {
                *arg = format!("{MARK}{text}").into();
            }
        }
    }
    args
}

/// The name of an option has no space in it.
fn is_text(arg: &str) -> bool {
    let name = arg.split('=').next().unwrap_or(arg);
    arg.starts_with('-') && name.contains(char::is_whitespace)
}

/// A text as it was given.
#[expect(clippy::unnecessary_wraps, reason = "as the parser wants it")]
pub fn given(text: &str) -> Result<String, Infallible> {
    Ok(text.strip_prefix(MARK).unwrap_or(text).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_begins_with_a_dash_is_no_option() {
        let read = |args: &[&str]| {
            let marked = marked(args.iter().map(OsString::from)).into_iter();
            marked.map(|arg| arg.into_string().unwrap()).collect::<Vec<_>>()
        };
        let args =
            ["floon", "plugin", "run", "a", "- [ ] b", "-\nc", "--file", "--answer={\"a b\": 1}"];
        let marks = read(&args).iter().map(|arg| arg.starts_with(MARK)).collect::<Vec<_>>();
        assert_eq!(marks, [false, false, false, false, true, true, false, false]);
        assert_eq!(given(&read(&args)[4]).unwrap(), "- [ ] b");
        let other = ["floon", "plugin", "show", "- a"];
        assert_eq!(read(&other), other);
    }
}
