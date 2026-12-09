//! What agents ask the user, read from the prompt at the bottom of their
//! screen: whether they ask at all ([`asks_user`]), and what, with which
//! answers ([`question`]). Agents show a permission or a choice as a
//! question above a numbered list, the chosen option behind a pointer
//! (`❯ 1. Yes`), and take the number as the answer. Some lists have no
//! numbers: the pointer moves with the arrow keys and Enter chooses. Older
//! programs ask `(y/n)` and take the letter and Enter.

use std::hash::{DefaultHasher, Hash, Hasher};

use protocol::Question;
use term::{KeyCode, KeyInput, Modifiers, Screen};

/// Lines with text at the bottom of the screen where a pending prompt
/// shows. Prompts answered earlier have scrolled further up.
const PROMPT_LINES: usize = 12;

/// Lines above a question that say what it is about, at most.
const DETAIL_LINES: usize = 6;

/// Phrases of prompts that ask the user, lowercase. Agents show them for
/// permissions, choices and confirmations.
const QUESTIONS: [&str; 14] = [
    "do you want to proceed",
    "do you want to make this edit",
    "do you want to create",
    "do you want to allow",
    "would you like to proceed",
    "would you like to run",
    "would you like to make",
    "esc to cancel",
    "allow execution",
    "apply this change?",
    "waiting for user confirmation",
    "(y)es/(n)o",
    "[y/n]",
    "(y/n)",
];

/// Pointers agents draw in front of the chosen option of a list:
/// Antigravity CLI's is a plain `>`.
const POINTERS: [char; 5] = ['❯', '›', '▶', '→', '>'];

/// Characters of the boxes and rules agents draw around prompts.
const FRAME: [char; 8] = ['│', '╭', '╮', '╰', '╯', '─', '┃', '━'];

/// A question an agent asks, and the keys that give each answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) question: Question,
    answers: Vec<Vec<KeyInput>>,
}

impl Asked {
    /// The keys that pick the answer at `option`.
    pub(crate) fn keys(&self, option: usize) -> Option<&[KeyInput]> {
        self.answers.get(option).map(Vec::as_slice)
    }
}

/// Whether an agent's screen shows a prompt that asks the user.
pub(crate) fn asks_user(screen: &Screen) -> bool {
    asks(&text(screen))
}

/// What the agent's screen asks, where it can be read with its answers.
pub(crate) fn question(screen: &Screen) -> Option<Asked> {
    read(&text(screen))
}

/// All of a screen's text.
fn text(screen: &Screen) -> String {
    let size = screen.size();
    screen.text_between((0, 0), (size.cols.saturating_sub(1), size.rows.saturating_sub(1)))
}

/// The last lines of `text` that hold anything, in order, without the
/// frames drawn around them: a rule, or a box's edge, is left empty, where
/// a prompt starts.
fn bottom(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text
        .lines()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.trim_matches(|c: char| c.is_whitespace() || FRAME.contains(&c)))
        .take(PROMPT_LINES)
        .collect();
    lines.reverse();
    lines
}

/// Whether the last lines of `text` ask the user.
fn asks(text: &str) -> bool {
    let lines = bottom(text);
    let lower = lines.join("\n").to_lowercase();
    QUESTIONS.iter().any(|question| lower.contains(question))
        || lines.iter().any(|line| option(line).is_some_and(|option| option.pointed))
}

/// An option of a list: `❯ 1. Yes`, or `2. No` without the pointer.
#[derive(Debug, PartialEq, Eq)]
struct Choice<'a> {
    number: usize,
    label: &'a str,
    /// The pointer is on it.
    pointed: bool,
}

fn option(line: &str) -> Option<Choice<'_>> {
    let line = line.trim_start();
    let rest = line.trim_start_matches(POINTERS);
    let pointed = rest.len() < line.len();
    let rest = rest.trim_start();
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let label = rest[digits..].strip_prefix(". ")?.trim();
    let number = rest[..digits].parse().ok()?;
    (!label.is_empty()).then_some(Choice { number, label, pointed })
}

/// The question in the last lines of `text`, with its answers.
fn read(text: &str) -> Option<Asked> {
    let lines = bottom(text);
    numbered(&lines).or_else(|| pointed(text)).or_else(|| yes_no(&lines))
}

/// A question above a numbered list, answered by the option's number. The
/// list is the last that counts up from 1; lines between its options, an
/// option's label running on, are left out.
fn numbered(lines: &[&str]) -> Option<Asked> {
    let start = lines.iter().rposition(|line| option(line).is_some_and(|o| o.number == 1))?;
    let mut labels: Vec<&str> = Vec::new();
    for line in &lines[start..] {
        match option(line) {
            Some(choice) if choice.number == labels.len() + 1 => labels.push(choice.label),
            Some(_) => break,
            None => {}
        }
    }
    // A key per answer: the digits 1 to 9.
    labels.truncate(9);
    if labels.len() < 2 {
        return None;
    }
    let (text, detail) = asked_in(&lines[..start])?;
    let answers = ('1'..='9').take(labels.len()).map(|digit| vec![key(KeyCode::Char(digit))]);
    Some(Asked { question: question_of(text, detail, &labels), answers: answers.collect() })
}

/// A question above a list without numbers, with a hint below it such as
/// `Enter to confirm` (Antigravity CLI: `enter Confirm`): answered by moving the pointer to the option and
/// Enter. The options are the lines whose text starts where the pointed
/// one's does.
fn pointed(text: &str) -> Option<Asked> {
    let lines = bottom_raw(text);
    let at = lines.iter().rposition(|line| {
        let line = line.trim_start();
        line.starts_with(POINTERS) && option(line).is_none()
    })?;
    let hint = |line: &&str| {
        let line = line.to_lowercase();
        line.contains("enter to") || line.contains("enter confirm")
    };
    if !lines[at + 1..].iter().any(hint) {
        return None;
    }
    let column = label_column(lines[at])?;
    let in_list = |line: &&&str| {
        line.chars().take_while(|c| c.is_whitespace() || POINTERS.contains(c)).count() == column
            && !line.trim().is_empty()
            && !hint(line)
    };
    let first = at - lines[..at].iter().rev().take_while(in_list).count();
    let last = at + lines[at + 1..].iter().take_while(in_list).count();
    let labels: Vec<&str> = lines[first..=last]
        .iter()
        .map(|line| {
            line.trim_start_matches(|c: char| c.is_whitespace() || POINTERS.contains(&c)).trim_end()
        })
        .collect();
    if labels.len() < 2 || labels.len() > 9 {
        return None;
    }
    let above: Vec<&str> = lines[..first].iter().map(|line| line.trim()).collect();
    let (text, detail) = asked_in(&above)?;
    let pointer = at - first;
    let answers = (0..labels.len()).map(|option| {
        let (code, moves) = if option < pointer {
            (KeyCode::Up, pointer - option)
        } else {
            (KeyCode::Down, option - pointer)
        };
        let mut keys = vec![key(code); moves];
        keys.push(key(KeyCode::Enter));
        keys
    });
    Some(Asked { question: question_of(text, detail, &labels), answers: answers.collect() })
}

/// The last lines of `text` that hold anything, as [`bottom`], their
/// indentation kept and a box's left edge taken off.
fn bottom_raw(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text
        .lines()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let line = line.trim_end_matches(|c: char| c.is_whitespace() || FRAME.contains(&c));
            line.strip_prefix(['│', '┃']).unwrap_or(line)
        })
        .take(PROMPT_LINES)
        .collect();
    lines.reverse();
    lines
}

/// Where the label of an option starts, in characters: after its indent
/// and pointer.
fn label_column(line: &str) -> Option<usize> {
    let column = line.chars().take_while(|c| c.is_whitespace() || POINTERS.contains(c)).count();
    (column < line.chars().count()).then_some(column)
}

/// The question in the lines above a list: the last of the prompt's lines
/// (back to its rule or box) that asks, as far as its question mark, with
/// what is said above it; or else the last line.
fn asked_in<'a>(lines: &[&'a str]) -> Option<(&'a str, Option<String>)> {
    let prompt = lines.iter().rposition(|line| line.is_empty()).map_or(0, |at| at + 1);
    let asking = lines[prompt..].iter().rposition(|line| line.contains('?')).map(|at| prompt + at);
    match asking {
        Some(at) => {
            let line = lines[at];
            let text = &line[..=line.rfind('?')?];
            Some((text, detail_above(&lines[..at])))
        }
        None => asked_above(lines),
    }
}

/// A question that asks `(y/n)`, answered by the letter and Enter.
fn yes_no(lines: &[&str]) -> Option<Asked> {
    let (at, line) = lines.iter().enumerate().rev().find(|(_, line)| {
        let lower = line.to_lowercase();
        ["(y/n)", "[y/n]", "(y)es/(n)o"].iter().any(|ask| lower.contains(ask))
    })?;
    let detail = detail_above(&lines[..at]);
    let answers = ['y', 'n'].map(|letter| vec![key(KeyCode::Char(letter)), key(KeyCode::Enter)]);
    Some(Asked { question: question_of(line, detail, &["Yes", "No"]), answers: answers.to_vec() })
}

/// The question right above a list, and what is said above it.
fn asked_above<'a>(lines: &[&'a str]) -> Option<(&'a str, Option<String>)> {
    let (text, above) = lines.split_last().filter(|(text, _)| !text.is_empty())?;
    Some((text, detail_above(above)))
}

/// What a question is about: the lines above it, back to the rule or box
/// the agent draws around its prompt, a few at most.
fn detail_above(lines: &[&str]) -> Option<String> {
    let mut detail: Vec<&str> = lines
        .iter()
        .rev()
        .take_while(|line| !line.is_empty())
        .take(DETAIL_LINES)
        .copied()
        .collect();
    detail.reverse();
    (!detail.is_empty()).then(|| detail.join("\n"))
}

fn question_of(text: &str, detail: Option<String>, options: &[&str]) -> Question {
    let options: Vec<String> = options.iter().map(|label| (*label).to_owned()).collect();
    let text = text.trim().to_owned();
    let mut hasher = DefaultHasher::new();
    (&text, &detail, &options).hash(&mut hasher);
    Question { id: format!("{:016x}", hasher.finish()), text, detail, options }
}

fn key(code: KeyCode) -> KeyInput {
    KeyInput::new(code, Modifiers::empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERMISSION: &str = "\
● I'll clean up first.
────────────────────────────────────────
 Bash command

   rm -rf build
   Remove the build folder

 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for rm commands in /src/app
   3. No, and tell Claude what to do differently (esc)
";

    #[test]
    fn prompts_that_ask_the_user_are_recognised() {
        assert!(asks(PERMISSION));
        assert!(asks("❯ 2. Change the figures\nEnter to select · Esc to cancel"));
        assert!(asks("Run tests? (Y)es/(N)o [Yes]:"));
        assert!(option("  › 1. Allow once").unwrap().pointed);
        // An idle agent: its input box and help line.
        assert!(!asks("● Done. All tests pass.\n╭──────╮\n│ > │\n╰──────╯\n  ? for shortcuts"));
        assert!(option("❯ 1.5 is the version").is_none());
        assert!(!option("> fix bug 1. then").is_some_and(|o| o.pointed));
        // A prompt answered long ago is no longer at the bottom.
        let answered = format!("Do you want to proceed?\n❯ 1. Yes\n{}", "output\n".repeat(20));
        assert!(!asks(&answered));
    }

    #[test]
    fn permissions_are_read_with_their_options() {
        let asked = read(PERMISSION).unwrap();
        let question = &asked.question;
        assert_eq!(question.text, "Do you want to proceed?");
        assert_eq!(
            question.detail.as_deref(),
            Some("Bash command\nrm -rf build\nRemove the build folder")
        );
        assert_eq!(question.options.len(), 3);
        assert_eq!(question.options[1], "Yes, and don't ask again for rm commands in /src/app");
        assert_eq!(asked.keys(2), Some([key(KeyCode::Char('3'))].as_slice()));
        assert_eq!(asked.keys(3), None);
    }

    #[test]
    fn permissions_behind_a_plain_pointer_are_read() {
        let screen = "\
> Run the shell command: date
● Ran (date) (ctrl+o to expand)
Command
────────────────────────────────────────
Requesting permission for:
   date
Run this command?
> 1. Yes, run command
  2. Yes, and always allow in this conversation for commands that start with 'date'
  3. Yes, and always allow for commands that start with 'date' (Persist to settings.json)
  4. No, cancel
  ↑/↓ Navigate · tab Amend · ctrl+g edit/expand command
esc to cancel                                         Gemini 4 Hydrogen · high
";
        assert!(asks(screen));
        let asked = read(screen).unwrap();
        assert_eq!(asked.question.text, "Run this command?");
        assert_eq!(asked.question.detail.as_deref(), Some("Requesting permission for:\ndate"));
        assert_eq!(asked.question.options.len(), 4);
        assert_eq!(asked.question.options[3], "No, cancel");
        assert_eq!(asked.keys(3), Some([key(KeyCode::Char('4'))].as_slice()));
        // Its input line, idle, asks nothing.
        assert!(!asks("  Created hello.txt.\n────\n>\n────\n? for shortcuts      Gemini 4"));
    }

    #[test]
    fn a_folder_to_trust_is_answered_with_arrows_and_enter() {
        let screen = "\
Accessing workspace:

/src/shop

Do you trust the contents of this project?

Antigravity CLI requires permission to read, edit, and execute files here.

> Yes, I trust this folder
  No, exit

  ↑/↓ Navigate · enter Confirm
";
        let asked = read(screen).unwrap();
        assert_eq!(asked.question.text, "Do you trust the contents of this project?");
        assert_eq!(asked.question.options, ["Yes, I trust this folder", "No, exit"]);
        let down_enter = [key(KeyCode::Down), key(KeyCode::Enter)];
        assert_eq!(asked.keys(1), Some(down_enter.as_slice()));
    }

    #[test]
    fn questions_in_boxes_are_read_without_the_box() {
        let boxed = "╭────────────╮\n│ Edit file  │\n│ Do you want to make this edit? │\n│ ❯ 1. Yes │\n│   2. No  │\n╰────────────╯";
        let question = read(boxed).unwrap().question;
        assert_eq!(question.text, "Do you want to make this edit?");
        assert_eq!(question.detail.as_deref(), Some("Edit file"));
        assert_eq!(question.options, ["Yes", "No"]);
    }

    #[test]
    fn the_same_question_keeps_its_id_and_another_gets_its_own() {
        let first = read(PERMISSION).unwrap().question;
        assert_eq!(read(PERMISSION).unwrap().question.id, first.id);
        let other = read(&PERMISSION.replace("rm -rf build", "rm -rf dist")).unwrap().question;
        assert_ne!(other.id, first.id);
    }

    #[test]
    fn yes_or_no_is_answered_with_the_letter() {
        let asked = read("Add file.rs to the chat?\nRun tests? (Y)es/(N)o [Yes]:").unwrap();
        assert_eq!(asked.question.text, "Run tests? (Y)es/(N)o [Yes]:");
        assert_eq!(asked.question.options, ["Yes", "No"]);
        assert_eq!(asked.keys(1), Some([key(KeyCode::Char('n')), key(KeyCode::Enter)].as_slice()));
    }

    /// Claude Code asks this in a folder it does not know yet.
    const TRUST: &str = "\
────────────────────────────────────────
 Accessing workspace:

 /home/me/work

 Quick safety check: Is this a project you created or one you trust? (Like your own code, a
 well-known open source project, or work from your team).

 Security guide

 ❯ 1. Yes, I trust this folder
   2. No, exit
";

    #[test]
    fn the_question_is_the_line_that_asks() {
        let asked = read(TRUST).unwrap();
        assert_eq!(
            asked.question.text,
            "Quick safety check: Is this a project you created or one you trust?"
        );
        assert_eq!(asked.question.options, ["Yes, I trust this folder", "No, exit"]);
        // Not a line of the agent's output, above its prompt.
        let earlier = "● Shall I go on?\n────\nPick one\n❯ 1. A\n  2. B";
        assert_eq!(read(earlier).unwrap().question.text, "Pick one");
    }

    #[test]
    fn lists_without_numbers_are_answered_with_arrows_and_enter() {
        let unnumbered = TRUST.replace(
            "❯ 1. Yes, I trust this folder\n   2. No, exit",
            "❯ No, exit\n   Yes, I trust this folder",
        ) + "\n Enter to confirm · Esc to cancel\n";
        let asked = read(&unnumbered).unwrap();
        assert_eq!(
            asked.question.text,
            "Quick safety check: Is this a project you created or one you trust?"
        );
        assert_eq!(asked.question.detail.as_deref(), Some("Accessing workspace:\n/home/me/work"));
        assert_eq!(asked.question.options, ["No, exit", "Yes, I trust this folder"]);
        assert_eq!(asked.keys(0), Some([key(KeyCode::Enter)].as_slice()));
        assert_eq!(asked.keys(1), Some([key(KeyCode::Down), key(KeyCode::Enter)].as_slice()));
        // The pointer further down: up to the first.
        let moved = unnumbered.replace("❯ No, exit\n   Yes", "  No, exit\n ❯ Yes");
        assert_eq!(
            read(&moved).unwrap().keys(0),
            Some([key(KeyCode::Up), key(KeyCode::Enter)].as_slice())
        );
        // Without a hint to press Enter, a pointer is no question.
        assert!(read("Steps:\n❯ build\n  test").is_none());
    }

    #[test]
    fn lists_that_do_not_count_up_from_one_ask_nothing() {
        assert!(read("Steps:\n1. build\n").is_none());
        assert!(read("Steps:\n2. build\n3. test").is_none());
        assert!(read("● Done.\n> ").is_none());
    }
}
