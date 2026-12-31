//! Reusable widgets.

mod code_editor;
mod list_scroll;
mod markdown;
mod merge;
mod prose_editor;
pub mod scrollbar;
mod terminal_view;
mod text_area;
mod text_buffer;
mod text_input;

pub use code_editor::{CodeEditor, Decoration, EditorStyle};
pub use list_scroll::ListScroll;
pub use prose_editor::{Lines, ProseDrawn, ProseEditor, ProseLook, ProseStyle, TaskStep};
pub use terminal_view::TerminalView;
pub use text_area::TextArea;
pub use text_buffer::EditorOutcome;
pub use text_input::TextInput;
