//! Looking up what a method, an event or a type of floon's is made of, in
//! the types plugins are written against.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Made from the protocol, and laid out the same way throughout.
const TYPES: &str = include_str!("../sdk/floon/protocol.ts");
/// The module plugins import, and the object in it they call.
const MODULE: &str = include_str!("../sdk/floon/index.ts");
const OBJECT: &str = "floon";

type Known = BTreeMap<String, String>;

/// What `name` is: a method (`agent.prompt`), an event (`agent.attention`),
/// a type (`Workspace`) or a part of the module (`floon.marks`), and every
/// type it is made of.
#[must_use]
pub fn lookup(name: &str) -> Option<String> {
    let known = known();
    let first = known.get(name)?;
    let mut seen = BTreeSet::from([name]);
    let mut out = vec![first.clone()];
    let mut next = VecDeque::from([first]);
    while let Some(text) = next.pop_front() {
        // In comments they are only spoken of.
        let code = text.lines().filter(|line| !line.trim_start().starts_with(['/', '*']));
        for line in code {
            for word in line.split(|c: char| !c.is_ascii_alphanumeric()) {
                if let Some(made_of) = known.get(word)
                    && word != OBJECT
                    && seen.insert(word)
                {
                    out.push(made_of.clone());
                    next.push_back(made_of);
                }
            }
        }
    }
    Some(out.join("\n\n"))
}

/// Names like `name`, for one that is not there.
#[must_use]
pub fn similar(name: &str) -> Vec<String> {
    let wanted = name.to_lowercase();
    let part = wanted.rsplit('.').next().unwrap_or(&wanted);
    let like = known().into_keys().filter(|known| {
        let known = known.to_lowercase();
        let own = known.rsplit('.').next().unwrap_or(&known);
        !part.is_empty() && known.contains(part) || own.len() > 3 && part.contains(own)
    });
    like.take(12).collect()
}

fn known() -> Known {
    let mut known = declarations(TYPES);
    known.extend(module(MODULE));
    known
}

/// The types and functions of the module, and what the object in it does.
/// Of functions, how they are called.
fn module(text: &str) -> Known {
    let mut all = Known::new();
    let mut comment = Vec::new();
    let mut in_object = false;
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let code = line.trim_start();
        let pad = line.len() - code.len();
        if code.starts_with("/*") {
            comment.clear();
        }
        if code.starts_with(['/', '*']) {
            comment.push(line);
            continue;
        }
        let about = std::mem::take(&mut comment);
        if pad == 0 && !code.is_empty() {
            in_object = code == format!("export const {OBJECT} = {{");
        }
        let code = code.trim_start_matches("export ");
        let kind =
            ["type ", "interface ", "class "].iter().find_map(|kind| code.strip_prefix(kind));
        let (name, whole) = if let (0, Some(named)) = (pad, kind) {
            let mut whole = vec![line];
            let mut last = line;
            while !(last == "}"
                || last.ends_with(';') && !last.starts_with("  ")
                || ends_union(last))
            {
                let Some(more) = lines.next() else { break };
                whole.push(more);
                last = more;
            }
            (first_word(named).to_owned(), whole)
        } else if let (0, Some(named)) = (pad, code.strip_prefix("function ")) {
            (first_word(named).to_owned(), vec![line.trim_end_matches(" {")])
        } else if in_object && pad == 2 && line.ends_with(['{', ',']) && !code.starts_with('}') {
            let named = first_word(code.trim_start_matches("async "));
            (format!("{OBJECT}.{named}"), vec![line.trim_end_matches([' ', '{', ','])])
        } else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let whole = about.into_iter().chain(whole);
        let whole = whole.map(|line| if pad > 0 { line.get(pad..).unwrap_or(line) } else { line });
        all.insert(name, whole.collect::<Vec<_>>().join("\n"));
    }
    let own = format!("{OBJECT}.");
    let parts = all.iter().filter(|(name, _)| name.starts_with(&own));
    let parts: Vec<_> = parts.map(|(_, text)| text.as_str()).collect();
    let object = parts.join("\n\n");
    all.insert(OBJECT.to_owned(), object);
    all
}

/// Whether `line` is the last of several a type may be, one below the other.
fn ends_union(line: &str) -> bool {
    line.starts_with("  | ") && line.ends_with(';')
}

fn first_word(text: &str) -> &str {
    text.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or(text)
}

/// Each method, event and type with its comment. What stands in an
/// interface is a declaration of its own.
fn declarations(types: &str) -> Known {
    let mut all = Known::new();
    let mut comment = Vec::new();
    let mut lines = types.lines();
    while let Some(line) = lines.next() {
        let text = line.trim_start();
        let pad = &line[..line.len() - text.len()];
        if text.starts_with("/*") {
            comment.clear();
        }
        if text.starts_with(['/', '*']) {
            comment.push(line);
            continue;
        }
        let name = if let Some(text) = text.strip_prefix("export type ") {
            text.split([' ', '<']).next()
        } else {
            text.strip_prefix('"').and_then(|text| text.split_once("\": ")).map(|(name, _)| name)
        };
        let Some(name) = name.filter(|_| pad.len() <= 2) else {
            comment.clear();
            continue;
        };
        let mut whole = std::mem::take(&mut comment);
        whole.push(line);
        let mut last = line;
        // It ends where a line no deeper than its first does.
        while !last.ends_with(';') || last[pad.len()..].starts_with(' ') {
            let Some(more) = lines.next() else { break };
            whole.push(more);
            last = if more.len() > pad.len() { more } else { continue };
        }
        let whole = whole.iter().map(|line| line.strip_prefix(pad).unwrap_or(line));
        let whole = whole.collect::<Vec<_>>().join("\n");
        // An event and the method of the same name are both told.
        let there = all.entry(name.to_owned()).or_default();
        if !there.is_empty() {
            there.push_str("\n\n");
        }
        there.push_str(&whole);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_looked_up_with_all_it_is_made_of() {
        let prompt = lookup("agent.prompt").unwrap();
        assert!(prompt.contains("text: string;"), "{prompt}");
        assert!(prompt.contains("Needs the right `agents`."), "{prompt}");
        assert!(prompt.contains("export type PaneId = string;"), "{prompt}");
        assert!(!prompt.contains("agent.answer"), "{prompt}");
        let workspace = lookup("Workspace").unwrap();
        for part in ["projects: Array<Project>;", "root: string;", "export type Pane = {"] {
            assert!(workspace.contains(part), "{workspace}");
        }
        assert_eq!(lookup("nothing"), None);
        assert!(similar("agents.prompts").contains(&"agent.prompt".to_owned()));
    }

    #[test]
    fn the_module_is_found_too() {
        let marks = lookup("floon.marks").unwrap();
        assert!(marks.contains("async marks(marks: PluginMark[]): Promise<void>"), "{marks}");
        assert!(marks.contains("export type PluginMark = {"), "{marks}");
        assert!(lookup("panesOf").unwrap().contains("(project: Project): Pane[]"));
        let view = lookup("floon.view").unwrap();
        assert!(
            view.contains("export interface Row {") && view.contains("cells: (string"),
            "{view}"
        );
        let all = lookup("floon").unwrap();
        for part in ["data:", "call<", "on<", "async now", "command(", "async ask", "async version"]
        {
            assert!(all.contains(part), "{part}: {all}");
        }
        assert!(!all.contains("const told"), "{all}");
        assert!(known().keys().all(|name| !name.is_empty()));
    }

    #[test]
    fn everything_is_found_and_ends_where_it_should() {
        let known = declarations(TYPES);
        assert!(known.len() > 300, "{}", known.len());
        for (name, text) in &known {
            let count = |c| text.matches(c).count();
            assert_eq!(count('{'), count('}'), "{name}: {text}");
            let declared = text.lines().filter(|line| line.starts_with("export type")).count();
            assert!(declared <= 1, "{name}: {text}");
        }
    }
}
