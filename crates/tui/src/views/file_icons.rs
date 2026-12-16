//! Icons of the file browser's entries, like editors show them: a folder,
//! or what kind of file it is, tinted by language. Octicons, from floon's
//! icon font; with plain symbols, entries have no icon.

use model::ProjectColor;
use protocol::EntryKind;

/// Octicons' code points (any Nerd Font has them at the same places).
mod glyph {
    pub const FOLDER: &str = "\u{f413}"; // oct-file_directory
    pub const FOLDER_LINK: &str = "\u{f482}"; // oct-file_symlink_directory
    pub const FILE: &str = "\u{f4a5}"; // oct-file
    pub const FILE_LINK: &str = "\u{f481}"; // oct-file_symlink_file
    pub const CODE: &str = "\u{f40d}"; // oct-file_code
    pub const MEDIA: &str = "\u{f40f}"; // oct-file_media
    pub const ARCHIVE: &str = "\u{f410}"; // oct-file_zip
    pub const BINARY: &str = "\u{f471}"; // oct-file_binary
    pub const MARKDOWN: &str = "\u{f48a}"; // oct-markdown
    pub const CONFIG: &str = "\u{f423}"; // oct-gear
    pub const SHELL: &str = "\u{f489}"; // oct-terminal
    pub const LOCK: &str = "\u{f456}"; // oct-lock
    pub const DATABASE: &str = "\u{f472}"; // oct-database
    pub const README: &str = "\u{f405}"; // oct-book
    pub const LICENSE: &str = "\u{f495}"; // oct-law
    pub const MANIFEST: &str = "\u{f487}"; // oct-package
    pub const AGENT: &str = "\u{f4be}"; // a robot
    pub const IGNORE: &str = "\u{f468}"; // oct-circle_slash

    /// Every glyph, for the test that the font has them.
    #[cfg(test)]
    pub const ALL: [&str; 18] = [
        FOLDER,
        FOLDER_LINK,
        FILE,
        FILE_LINK,
        CODE,
        MEDIA,
        ARCHIVE,
        BINARY,
        MARKDOWN,
        CONFIG,
        SHELL,
        LOCK,
        DATABASE,
        README,
        LICENSE,
        MANIFEST,
        AGENT,
        IGNORE,
    ];
}

/// How an icon is colored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    /// Like secondary text: folders, plain files.
    Plain,
    /// Quieter, for what is rarely opened: locks, binaries, licenses.
    Quiet,
    Color(ProjectColor),
}

impl Tint {
    /// How an icon of this tint is drawn.
    #[must_use]
    pub fn style(self, theme: &crate::theme::Theme) -> ratatui::style::Style {
        match self {
            Self::Plain => theme.secondary,
            Self::Quiet => theme.muted,
            Self::Color(color) => ratatui::style::Style::new().fg(theme.project_color(color)),
        }
    }
}

/// The icon of an entry named `name`, and its tint.
#[must_use]
pub fn icon(name: &str, kind: EntryKind, link: bool) -> (&'static str, Tint) {
    use ProjectColor as C;
    let lower = name.to_ascii_lowercase();
    if kind == EntryKind::Folder {
        return (if link { glyph::FOLDER_LINK } else { glyph::FOLDER }, folder_tint(&lower));
    }
    if link {
        return (glyph::FILE_LINK, Tint::Plain);
    }
    let stem = lower.split('.').next().unwrap_or_default();
    // Files known by name.
    match lower.as_str() {
        "claude.md" | "agents.md" | "gemini.md" => return (glyph::AGENT, Tint::Color(C::Orange)),
        "package.json" | "composer.json" | "cargo.toml" | "pyproject.toml" | "go.mod"
        | "gemfile" | "pom.xml" | "build.gradle" | "build.gradle.kts" => {
            return (glyph::MANIFEST, Tint::Color(C::Amber));
        }
        "package-lock.json" | "go.sum" | "pnpm-lock.yaml" | "yarn.lock" => {
            return (glyph::LOCK, Tint::Quiet);
        }
        "dockerfile" | "makefile" | "justfile" | "procfile" | ".editorconfig" => {
            return (glyph::CONFIG, Tint::Plain);
        }
        ".gitignore" | ".dockerignore" | ".npmignore" | ".prettierignore" | ".eslintignore" => {
            return (glyph::IGNORE, Tint::Plain);
        }
        _ => {}
    }
    if stem.starts_with("readme") {
        return (glyph::README, Tint::Color(C::Sky));
    }
    if ["license", "licence", "copying"].iter().any(|prefix| stem.starts_with(prefix)) {
        return (glyph::LICENSE, Tint::Quiet);
    }
    // A dot at the start makes a hidden file, not an extension: `.env`
    // and `.nvmrc` are plain text, like any file of unknown kind.
    let extension = lower.strip_prefix('.').unwrap_or(&lower).rsplit_once('.');
    extension
        .and_then(|(_, extension)| by_extension(extension))
        .unwrap_or((glyph::FILE, Tint::Plain))
}

/// Folders whose name says what they hold, like editors mark them: tests
/// green, installed libraries amber. The others are plain.
fn folder_tint(lower: &str) -> Tint {
    match lower {
        "tests" | "test" | "spec" | "specs" | "__tests__" => Tint::Color(ProjectColor::Green),
        "node_modules" | "vendor" => Tint::Color(ProjectColor::Amber),
        _ => Tint::Plain,
    }
}

/// The icon of files ending in `.extension`, if it says what they are.
fn by_extension(extension: &str) -> Option<(&'static str, Tint)> {
    use ProjectColor as C;
    if let Some(color) = language(extension) {
        return Some((glyph::CODE, Tint::Color(color)));
    }
    Some(match extension {
        "md" | "mdx" | "markdown" => (glyph::MARKDOWN, Tint::Color(C::Sky)),
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => {
            (glyph::SHELL, Tint::Color(C::Green))
        }
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" | "bmp" | "avif" | "pdf" => {
            (glyph::MEDIA, Tint::Color(C::Teal))
        }
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" | "jar" => {
            (glyph::ARCHIVE, Tint::Color(C::Amber))
        }
        "sql" | "sqlite" | "sqlite3" | "db" => (glyph::DATABASE, Tint::Color(C::Cyan)),
        "lock" => (glyph::LOCK, Tint::Quiet),
        "exe" | "dll" | "so" | "dylib" | "bin" | "o" | "a" | "wasm" | "class" | "pyc" => {
            (glyph::BINARY, Tint::Quiet)
        }
        "json" | "jsonc" | "json5" | "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "env"
        | "xml" | "neon" | "properties" => (glyph::CONFIG, Tint::Plain),
        _ => return None,
    })
}

/// The color of a programming language's source files, by the color its
/// community uses, if `extension` is one.
fn language(extension: &str) -> Option<ProjectColor> {
    use ProjectColor as C;
    Some(match extension {
        "rs" | "swift" | "html" | "htm" | "svelte" => C::Orange,
        "php" | "lua" => C::Indigo,
        "js" | "mjs" | "cjs" => C::Yellow,
        "ts" | "mts" | "cts" | "tsx" | "c" | "h" | "cc" | "cpp" | "hpp" | "cxx" => C::Blue,
        "jsx" | "go" | "dart" => C::Cyan,
        "py" | "css" | "less" | "nix" => C::Sky,
        "rb" | "java" | "scala" => C::Red,
        "kt" | "kts" | "ex" | "exs" => C::Purple,
        "cs" | "hs" => C::Violet,
        "vue" => C::Emerald,
        "scss" | "sass" => C::Pink,
        "zig" => C::Amber,
        _ => return None,
    })
}

/// Draws the icon of what `name` is at `x`, as the file browser shows it,
/// where the icon font has one; returns where the name goes.
pub fn draw(
    name: &str,
    kind: EntryKind,
    x: u16,
    y: u16,
    right: u16,
    buf: &mut ratatui::buffer::Buffer,
    ctx: &super::ViewContext<'_>,
) -> u16 {
    if !ctx.theme.icons.file_kinds {
        return x;
    }
    let (glyph, tint) = icon(name, kind, false);
    super::put(buf, x, y, glyph, tint.style(&ctx.theme), right);
    x + 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_show_what_they_are() {
        let file = |name| icon(name, EntryKind::File, false).0;
        assert_eq!(icon("src", EntryKind::Folder, false).0, glyph::FOLDER);
        assert_eq!(file("main.rs"), glyph::CODE);
        assert_eq!(file("Index.PHP"), glyph::CODE);
        assert_eq!(file("README.md"), glyph::README);
        assert_eq!(file("CLAUDE.md"), glyph::AGENT);
        assert_eq!(file("notes.md"), glyph::MARKDOWN);
        assert_eq!(file(".gitignore"), glyph::IGNORE);
        assert_eq!(file(".editorconfig"), glyph::CONFIG);
        assert_eq!(file(".env"), glyph::FILE);
        assert_eq!(file(".env.example"), glyph::FILE);
        assert_eq!(file(".mcp.json"), glyph::CONFIG);
        assert_eq!(file("composer.lock"), glyph::LOCK);
        assert_eq!(file("Cargo.toml"), glyph::MANIFEST);
        assert_eq!(file("deploy.sh"), glyph::SHELL);
        assert_eq!(file("LICENSE-MIT"), glyph::LICENSE);
        assert_eq!(file("Makefile"), glyph::CONFIG);
        assert_eq!(file("notes"), glyph::FILE);
        assert_eq!(file("notes.txt"), glyph::FILE);
        assert_eq!(file(".prettierrc.cjs"), glyph::CODE);
        assert_eq!(icon("x", EntryKind::File, true).0, glyph::FILE_LINK);
    }

    #[test]
    fn folders_known_by_name_are_tinted() {
        let tint = |name| icon(name, EntryKind::Folder, false).1;
        assert_eq!(tint("tests"), Tint::Color(ProjectColor::Green));
        assert_eq!(tint("node_modules"), Tint::Color(ProjectColor::Amber));
        assert_eq!(tint("src"), Tint::Plain);
    }

    #[test]
    fn icon_font_has_every_file_icon() {
        let font = include_bytes!("../../../../assets/fonts/floon-icons.ttf");
        let face = ttf_parser::Face::parse(font, 0).unwrap();
        for icon in glyph::ALL.iter().flat_map(|icon| icon.chars()) {
            assert!(face.glyph_index(icon).is_some(), "missing U+{:04X}", u32::from(icon));
        }
    }
}
