//! Terminal screens and input as plain data.
//!
//! What a user interface draws (a [`Screen`]) and sends to a terminal
//! (keys, mouse, scrolling, sizes), with no emulator or process behind it,
//! so interfaces and the protocol do not depend on the emulation backend.

mod input;
mod screen;

pub use input::{KeyCode, KeyInput, Modifiers, MouseAction, MouseButton, MouseInput};
pub use screen::{
    Attrs, Cell, CellWidth, Color, Cursor, CursorShape, GridSize, PromptRows, Rgb, Screen,
    ScreenInfo, ScrollPosition, TerminalColors,
};

/// Viewport scrolling.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Scroll {
    /// Scroll by a number of rows; negative scrolls up into the history.
    Lines(isize),
    /// Show the history from this row on (0 is the oldest row).
    To(u64),
    /// Back to the live screen.
    Bottom,
}

/// Sets of flags in JSON: the names of those set, in lower case, e.g.
/// `["shift", "ctrl"]`; `[]` for none. Names not known are left out, so
/// that flags added later do not break older readers.
macro_rules! flags_as_names {
    ($name:ident, [$($flag:literal),+ $(,)?]) => {
        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_seq(self.iter_names().map(|(name, _)| name.to_ascii_lowercase()))
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let names = Vec::<String>::deserialize(deserializer)?;
                Ok(names
                    .iter()
                    .filter_map(|name| Self::from_name(&name.to_ascii_uppercase()))
                    .collect())
            }
        }

        impl schemars::JsonSchema for $name {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                schemars::json_schema!({
                    "type": "array",
                    "items": { "type": "string", "enum": [$($flag),+] },
                    "uniqueItems": true,
                })
            }
        }
    };
}

flags_as_names!(Modifiers, ["shift", "alt", "ctrl", "super"]);
flags_as_names!(
    Attrs,
    ["bold", "faint", "italic", "underline", "blink", "inverse", "invisible", "strikethrough"]
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_lists_of_names() {
        let json = serde_json::to_string(&(Modifiers::SHIFT | Modifiers::CTRL)).unwrap();
        assert_eq!(json, r#"["shift","ctrl"]"#);
        let read: Modifiers = serde_json::from_str(r#"["ctrl","hyper"]"#).unwrap();
        assert_eq!(read, Modifiers::CTRL);
        assert_eq!(serde_json::to_string(&Attrs::empty()).unwrap(), "[]");
    }

    #[test]
    fn schemas_name_every_flag() {
        fn names<F: bitflags::Flags + schemars::JsonSchema>() -> (serde_json::Value, Vec<String>) {
            let schema = schemars::schema_for!(F);
            let all = F::all().iter_names().map(|(name, _)| name.to_ascii_lowercase()).collect();
            (schema.as_value()["items"]["enum"].clone(), all)
        }
        let (listed, all) = names::<Modifiers>();
        assert_eq!(listed, serde_json::json!(all));
        let (listed, all) = names::<Attrs>();
        assert_eq!(listed, serde_json::json!(all));
    }
}
