//! The page of the guide that lists the settings, made from what they say of
//! themselves. After a change of them: `mise run guide`.

use std::{fmt::Write as _, path::Path};

use config::{Config, KeyConfig};
use serde_json::Value;

const PAGE: &str = "../../docs/guide/settings.md";

const INTRO: &str = r#"# Settings

<!-- Made from crates/config/src/lib.rs by its tests/guide.rs: do not edit. -->

floon works without any settings. What you want to be different goes into one
text file, `config.toml`. This command says where it is:

```sh
floon config path
```

The file may be missing or hold only the lines you need. floon reads it again
as soon as you save it.

```toml
[ui]
editor = "micro"

[keys]
new_tab = "alt+t"
quit = ""            # empty turns a shortcut off
```

> [!TIP]
> `floon config schema` prints all of this as a JSON schema. Your editor can
> complete the settings with it, and your agent can look them up.
"#;

#[test]
fn the_guide_lists_the_settings() {
    let page = page();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(PAGE);
    if std::env::var_os("FLOON_WRITE_GUIDE").is_some() {
        std::fs::write(&path, &page).unwrap();
    }
    let there = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(there == page, "docs/guide/settings.md is out of date: mise run guide");
}

fn page() -> String {
    let schema: Value = serde_json::from_str(&Config::json_schema()).unwrap();
    let on = |macos| {
        let config = Config { keys: KeyConfig::on(macos), ..Config::default() };
        toml::to_string(&config).unwrap()
    };
    // The file with every setting in it, in the order the code has them.
    let (linux, mac) = (on(false), on(true));
    let mut page = INTRO.to_owned();
    let mut section = &schema;
    for (line, on_mac) in linux.lines().zip(mac.lines()) {
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            let Some((_, key)) = name.split_once('.') else {
                section = described(&schema, &schema["properties"][name]);
                writeln!(page, "\n## [{name}]\n\n{}\n", text(section)).unwrap();
                page.push_str("| Setting | Default | What it does |\n|---|---|---|\n");
                continue;
            };
            let what = text(&section["properties"][key]);
            writeln!(page, "| `{key}` | none | {what} |").unwrap();
        } else if let (Some((key, value)), Some((_, on_mac))) =
            (line.split_once(" = "), on_mac.split_once(" = "))
        {
            let mut default = format!("`{value}`");
            if on_mac != value {
                write!(default, ", on a Mac `{on_mac}`").unwrap();
            }
            // What the intro says of all, and the column beside it.
            let what = text(&section["properties"][key])
                .replace(&format!(", e.g. `{value}`"), "")
                .replace(" Empty disables the shortcut.", "");
            writeln!(page, "| `{key}` | {default} | {what} |").unwrap();
        }
    }
    page
}

/// What `of` refers to, or itself.
fn described<'a>(schema: &'a Value, of: &'a Value) -> &'a Value {
    let name = of["$ref"].as_str().and_then(|name| name.rsplit('/').next());
    name.map_or(of, |name| &schema["$defs"][name])
}

/// Its description, on one line.
fn text(of: &Value) -> String {
    let text = of["description"].as_str().unwrap_or_default();
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|")
}
