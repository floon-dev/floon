//! Text typed into shells.

/// `text` as one word for a POSIX shell: as it is where nothing in it
/// would be split or expanded, else in single quotes. Backslashes stand
/// outside of them too: fish reads some within.
#[must_use]
pub fn quote(text: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "_-./+:,@%=".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        text.to_owned()
    } else {
        let mut word = String::with_capacity(text.len() + 2);
        word.push('\'');
        for c in text.chars() {
            match c {
                '\'' => word.push_str(r"'\''"),
                '\\' => word.push_str(r"'\\'"),
                c => word.push(c),
            }
        }
        word.push('\'');
        word
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_quoted_where_the_shell_would_split_them() {
        assert_eq!(quote("src/main.rs"), "src/main.rs");
        assert_eq!(quote("it's here"), r"'it'\''s here'");
        assert_eq!(quote("$HOME"), "'$HOME'");
        assert_eq!(quote(""), "''");
        assert_eq!(quote(r"a\'; b"), r"'a'\\''\''; b'");
    }
}
