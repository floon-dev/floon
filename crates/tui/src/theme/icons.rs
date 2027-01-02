//! Icons and symbols.

/// Symbols that are the same in every icon set.
pub mod symbols {
    pub const DOT: &str = "●";
    /// Frames of the spinner for working agents.
    pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
}

/// Glyphs of buttons and markers, from the configured icon set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Icons {
    pub expanded: &'static str,
    pub collapsed: &'static str,
    pub branch: &'static str,
    pub add: &'static str,
    pub close: &'static str,
    /// Opens the menu to split a pane.
    pub split: &'static str,
    /// Shares a session.
    pub share: &'static str,
    pub panel_left: &'static str,
    pub panel_right: &'static str,
    pub quit: &'static str,
    pub scroll_back: &'static str,
    pub scroll_forward: &'static str,
    /// Opens a list, e.g. of all tabs.
    pub list: &'static str,
    /// Saved agent sessions.
    pub history: &'static str,
    /// A session that syncs.
    pub sync: &'static str,
    /// Something went wrong, e.g. a sync.
    pub alert: &'static str,
    /// A plain terminal.
    pub terminal: &'static str,
    /// Marks a search field.
    pub search: &'static str,
    /// Expands or collapses every project.
    pub expand_all: &'static str,
    pub collapse_all: &'static str,
    /// Lists files in their folders.
    pub folders: &'static str,
    /// What the Database tool lists: a database, a folder of its tables,
    /// a table, a view and a key column.
    pub database: &'static str,
    pub folder: &'static str,
    pub table: &'static str,
    pub view: &'static str,
    pub key: &'static str,
    /// A plugin's tab.
    pub plugin: &'static str,
    /// Marks a table's filter, and its order.
    pub filter: &'static str,
    /// Runs a statement; a query console; what may only be read.
    pub run: &'static str,
    pub console: &'static str,
    pub lock: &'static str,
    /// What may be changed.
    pub edit: &'static str,
    pub sort_up: &'static str,
    pub sort_down: &'static str,
    /// Whether project badges are letter tiles of the icon font.
    pub letter_tiles: bool,
    /// Whether the file browser shows what kind each entry is, with the
    /// icon font's file icons.
    pub file_kinds: bool,
}

impl Icons {
    /// Symbols every font has.
    pub const UNICODE: Self = Self {
        expanded: "▾",
        collapsed: "▸",
        branch: "⑂",
        add: "+",
        close: "×",
        split: "⊞",
        share: "⚇",
        panel_left: "◧",
        panel_right: "◨",
        quit: "⏻",
        scroll_back: "‹",
        scroll_forward: "›",
        list: "⋯",
        history: "↺",
        sync: "⇅",
        alert: "!",
        terminal: "❯",
        search: "⌕",
        expand_all: "⌄",
        collapse_all: "⌃",
        folders: "▤",
        database: "◎",
        folder: "▭",
        table: "▦",
        view: "◇",
        key: "⚷",
        plugin: "❖",
        filter: "▿",
        run: "▶",
        console: "⌨",
        lock: "⚿",
        edit: "✎",
        sort_up: "↑",
        sort_down: "↓",
        letter_tiles: false,
        file_kinds: false,
    };

    /// Octicons, from floon's icon font (`scripts/icon-font.py` lists the
    /// same code points); every Nerd Font has them at the same places.
    pub const OCTICONS: Self = Self {
        expanded: "\u{f47c}",       // oct-chevron_down
        collapsed: "\u{f460}",      // oct-chevron_right
        branch: "\u{f418}",         // oct-git_branch
        add: "\u{f44d}",            // oct-plus
        close: "\u{f467}",          // oct-x
        split: "\u{f4b4}",          // oct-columns
        share: "\u{f415}",          // oct-person
        panel_left: "\u{f514}",     // oct-sidebar_collapse
        panel_right: "\u{f515}",    // oct-sidebar_expand
        quit: "\u{f426}",           // oct-sign_out
        scroll_back: "\u{f47d}",    // oct-chevron_left
        scroll_forward: "\u{f460}", // oct-chevron_right
        list: "\u{f4eb}",           // oct-kebab_horizontal
        history: "\u{f464}",        // oct-history
        sync: "\u{f46a}",           // oct-sync
        alert: "\u{f421}",          // oct-alert
        terminal: "\u{f489}",       // oct-terminal
        search: "\u{f422}",         // oct-search
        expand_all: "\u{f42d}",     // oct-unfold
        collapse_all: "\u{f48c}",   // oct-fold
        folders: "\u{f413}",        // oct-file_directory
        database: "\u{f472}",       // oct-database
        folder: "\u{f413}",         // oct-file_directory
        table: "\u{f525}",          // oct-table
        view: "\u{f441}",           // oct-eye
        key: "\u{f43d}",            // oct-key
        plugin: "\u{f492}",         // oct-plug
        filter: "\u{f4d7}",         // oct-filter
        run: "\u{f500}",            // oct-play
        console: "\u{f44f}",        // oct-code
        lock: "\u{f456}",           // oct-lock
        edit: "\u{f448}",           // oct-pencil
        sort_up: "\u{f519}",        // oct-sort_asc
        sort_down: "\u{f51a}",      // oct-sort_desc
        letter_tiles: true,
        file_kinds: true,
    };

    /// Where the icon font keeps its letter tiles (a rounded square with
    /// the letter cut out): U+E100 plus the distance from "0", for 0-9 and
    /// A-Z.
    const TILE_BASE: u32 = 0xE100;

    /// The badge tile of a letter or digit, if this set has tiles for it.
    #[must_use]
    pub fn tile(&self, letter: char) -> Option<char> {
        let letter = letter.to_ascii_uppercase();
        if !self.letter_tiles || !(letter.is_ascii_uppercase() || letter.is_ascii_digit()) {
            return None;
        }
        char::from_u32(Self::TILE_BASE + u32::from(letter) - u32::from('0'))
    }

    #[must_use]
    pub fn of(set: config::IconSet) -> &'static Self {
        match set {
            // Apple's Terminal does not look for icons in any font but its own.
            config::IconSet::Auto
                if meta::icon_font_installed() && !super::in_apples_terminal() =>
            {
                &Self::OCTICONS
            }
            config::IconSet::Auto | config::IconSet::Unicode => &Self::UNICODE,
            config::IconSet::Icons => &Self::OCTICONS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_font_has_every_icon() {
        let font = include_bytes!("../../../../assets/fonts/floon-icons.ttf");
        let face = ttf_parser::Face::parse(font, 0).unwrap();
        // Destructured, so a new icon cannot be left out here.
        let Icons {
            expanded,
            collapsed,
            branch,
            add,
            close,
            split,
            share,
            panel_left,
            panel_right,
            quit,
            scroll_back,
            scroll_forward,
            list,
            history,
            sync,
            alert,
            terminal,
            search,
            expand_all,
            collapse_all,
            folders,
            database,
            folder,
            table,
            view,
            key,
            plugin,
            filter,
            run,
            console,
            lock,
            edit,
            sort_up,
            sort_down,
            letter_tiles: _,
            file_kinds: _,
        } = Icons::OCTICONS;
        let icons = [
            expanded,
            collapsed,
            branch,
            add,
            close,
            split,
            share,
            panel_left,
            panel_right,
            quit,
            scroll_back,
            scroll_forward,
            list,
            history,
            sync,
            alert,
            terminal,
            search,
            expand_all,
            collapse_all,
            folders,
            database,
            folder,
            table,
            view,
            key,
            plugin,
            filter,
            run,
            console,
            lock,
            edit,
            sort_up,
            sort_down,
        ];
        for icon in icons.iter().flat_map(|icon| icon.chars()) {
            assert!(
                face.glyph_index(icon).is_some(),
                "U+{:04X} is not in the icon font",
                u32::from(icon)
            );
        }
        for letter in ('A'..='Z').chain('0'..='9') {
            let tile = Icons::OCTICONS.tile(letter).unwrap();
            assert!(face.glyph_index(tile).is_some(), "no tile for {letter}");
        }
        assert_eq!(Icons::OCTICONS.tile('é'), None);
        assert_eq!(Icons::UNICODE.tile('A'), None);
    }
}
