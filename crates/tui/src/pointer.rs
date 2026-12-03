//! The shape of the mouse pointer, like in desktop apps: a hand over
//! buttons, resize arrows over dividers, a text cursor over terminals.
//!
//! Uses OSC 22 (supported by Ghostty, Kitty, `WezTerm`, foot and others);
//! terminals without support ignore it.

/// A pointer shape, named after its CSS cursor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pointer {
    #[default]
    Default,
    /// Something clickable.
    Hand,
    /// Selectable text.
    Text,
    /// A vertical divider: drag left or right.
    ResizeColumns,
    /// A horizontal divider: drag up or down.
    ResizeRows,
    /// A dialog's title: drag to move it.
    Move,
}

impl Pointer {
    fn css_name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Hand => "pointer",
            Self::Text => "text",
            Self::ResizeColumns => "col-resize",
            Self::ResizeRows => "row-resize",
            Self::Move => "move",
        }
    }

    /// Asks the outer terminal to show this pointer.
    pub fn apply(self) -> std::io::Result<()> {
        crate::desktop::write_outer(&format!("\x1b]22;{}\x1b\\", self.css_name()))
    }
}
