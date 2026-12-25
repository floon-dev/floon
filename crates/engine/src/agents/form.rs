//! Questions an agent asks with a tool of its own, several together and
//! with what each answer means: Claude Code's `AskUserQuestion`,
//! `OpenCode`'s `question`, Antigravity CLI's `ask_question` and Codex's
//! `request_user_input_async`. While they wait, each agent keeps them whole
//! in the record of its session, so floon reads them there rather than off
//! the screen, where long ones run out of sight. The screen tells only
//! which of them shows, and which answers are ticked already.
//!
//! They are answered as the user would: by the option's number, which
//! picks it, or ticks it where several may be chosen; then the key that
//! moves on to the next question, and, after the last, the one that
//! submits them all. An answer of the user's own goes in the row after the
//! options, the agent's `Type something`: its number, then the text,
//! pasted, then Enter.

use std::hash::{DefaultHasher, Hash, Hasher};

use protocol::{Question, QuestionPart};
use serde_json::Value;
use term::{KeyCode, KeyInput, Modifiers};

use super::question::{Answers, Asked, Input, QUESTION_LINES, Reply, bottom, option};

const ENTER: KeyInput = key(KeyCode::Enter);

/// Characters of a question that find it on the screen: enough to tell
/// it from the others, few enough to fit on a narrow one before it wraps.
const KNOWN_BY: usize = 40;

/// Questions an agent asks together, and waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Form {
    /// The agent's id of the call that asks them.
    pub id: String,
    pub questions: Vec<FormQuestion>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FormQuestion {
    pub text: String,
    /// What it is about, in a word or two, e.g. `Color`.
    pub header: Option<String>,
    pub options: Vec<FormOption>,
    /// Several options may be chosen together.
    pub several: bool,
    /// The agent takes an answer the user writes, in a row after the
    /// options.
    pub own: bool,
    /// It is answered already, while the others still wait: Codex takes
    /// the answer of each question by itself.
    pub answered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FormOption {
    pub label: String,
    /// What it means, where the agent says.
    pub description: Option<String>,
}

/// How an agent's forms are answered with keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FormKeys {
    /// How a form waiting behind the prompt opens (Codex); `None` where
    /// it shows by itself.
    pub open: Option<Opener>,
    /// Moves on from a question of several answers, once they are ticked.
    pub next: KeyInput,
    /// Moves on from a question of several answers once the last of them
    /// is written: they close the text, and do what `next` does.
    pub written_next: &'static [KeyInput],
    /// Where more than one question is asked, or several answers may be
    /// chosen, the agent asks after the last to submit them, and Enter
    /// does (Claude Code, `OpenCode`); else the last answer submits all,
    /// or Enter where it ticked several.
    pub review: bool,
}

/// How a form waiting behind the prompt opens, and what tells on the
/// screen whether it is open, or waits there still: one the user skipped
/// no longer waits, though the agent never hears of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Opener {
    pub key: KeyInput,
    /// What the screen shows while it is open.
    pub open: &'static str,
    /// What the screen shows while it waits behind the prompt.
    pub waiting: &'static str,
}

impl FormKeys {
    /// Forms with a tab for each question, and one to submit them (Claude
    /// Code): from a written answer, Tab moves on to the row that submits
    /// the question, and Enter on to the next.
    pub(crate) const TABS: Self = Self {
        open: None,
        next: key(KeyCode::Tab),
        written_next: &[key(KeyCode::Tab), key(KeyCode::Enter)],
        review: true,
    };
}

/// How the current question of a form is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FormAnswer {
    keys: FormKeys,
    /// The form waits behind the prompt.
    closed: bool,
    options: usize,
    several: bool,
    /// It takes an answer the user writes.
    own: bool,
    /// The answers ticked already, where several may be chosen.
    ticked: Vec<bool>,
    after: After,
}

/// What comes after a question's answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// The next question.
    Next,
    /// Nothing: it is the last, and its answers submit all.
    Submit,
    /// The agent asks to submit them all.
    Review,
}

impl FormAnswer {
    /// What gives the agent `reply`; `None` where it is no answer to the
    /// question.
    pub(crate) fn inputs(&self, reply: Reply) -> Option<Vec<Input>> {
        let Reply { chosen, written } = reply;
        let written = written.map(flat).filter(|text| !text.is_empty());
        let answers = chosen.len() + usize::from(written.is_some());
        if chosen.iter().any(|option| *option >= self.options)
            || (written.is_some() && !self.own)
            || answers == 0
            || (!self.several && answers > 1)
        {
            return None;
        }
        let press = |key: KeyInput| Input::Key(key);
        let mut inputs: Vec<Input> = Vec::new();
        if self.closed {
            inputs.extend(self.keys.open.map(|opener| press(opener.key)));
        }
        if self.several {
            for option in 0..self.options {
                let ticked = self.ticked.get(option).copied().unwrap_or(false);
                if chosen.contains(&option) != ticked {
                    inputs.push(press(digit(option)?));
                }
            }
        }
        let ticked_alone = self.several && written.is_none();
        match written {
            Some(text) => {
                inputs.push(press(digit(self.options)?));
                inputs.push(Input::Paste(text));
                let moves_on = if self.several { self.keys.written_next } else { &[ENTER] };
                inputs.extend(moves_on.iter().copied().map(press));
            }
            None if self.several => {
                if self.after != After::Submit {
                    inputs.push(press(self.keys.next));
                }
            }
            None => inputs.push(press(digit(chosen[0])?)),
        }
        // Enter submits them all where the agent asks to; and where ticked
        // answers end the form, which nothing else submits.
        if self.after == After::Review || (ticked_alone && self.after == After::Submit) {
            inputs.push(press(ENTER));
        }
        Some(inputs)
    }
}

/// The question of `form` the screen's `text` shows, with the keys that
/// answer it; `None` where it shows none of them, e.g. while it asks to
/// submit them, or no longer waits for them.
pub(crate) fn asked(form: &Form, keys: FormKeys, text: &str) -> Option<Asked> {
    let lines = bottom(text, QUESTION_LINES);
    let shown = flat(&lines.join(" "));
    let closed = match keys.open {
        Some(opener) if !shown.contains(&flat(opener.open)) => {
            if !shown.contains(&flat(opener.waiting)) {
                return None;
            }
            true
        }
        _ => false,
    };
    // A form behind the prompt opens on its first question not answered.
    let number = if closed {
        form.questions.iter().position(|question| !question.answered)?
    } else {
        showing(form, &lines, &shown)?
    };
    let question = &form.questions[number];
    let shown_option = |number: usize| {
        lines.iter().rev().filter_map(|line| option(line)).find(|o| o.number == number)
    };
    let ticked = (1..=question.options.len())
        .map(|number| shown_option(number).is_some_and(|o| ticks(o.label)))
        .collect();
    // The row of the user's own answer follows the options, where its
    // number is a key; a form behind the prompt shows it once opened.
    let row = question.options.len();
    let own = question.own && digit(row).is_some() && (closed || shown_option(row + 1).is_some());
    let count = form.questions.len();
    let answer = FormAnswer {
        keys,
        closed,
        options: question.options.len(),
        several: question.several,
        own,
        ticked,
        after: if form.questions[number + 1..].iter().any(|question| !question.answered) {
            After::Next
        } else if keys.review
            && (count > 1 || form.questions.iter().any(|question| question.several))
        {
            After::Review
        } else {
            After::Submit
        },
    };
    Some(Asked { question: question_of(form, number, own), answers: Answers::Form(answer) })
}

/// Which question of `form` shows: the last whose text is on the screen
/// above its first option.
fn showing(form: &Form, lines: &[&str], shown: &str) -> Option<usize> {
    let first_option = |question: &FormQuestion| {
        let label = flat(&question.options.first()?.label);
        lines
            .iter()
            .filter_map(|line| option(line))
            .any(|o| o.number == 1 && flat(unticked(o.label)).starts_with(&label))
            .then_some(())
    };
    form.questions
        .iter()
        .enumerate()
        .filter(|(_, question)| !question.answered)
        .filter_map(|(number, question)| {
            let known: String = flat(&question.text).chars().take(KNOWN_BY).collect();
            let at = shown.rfind(&known)?;
            first_option(question)?;
            Some((at, number))
        })
        .max()
        .map(|(_, number)| number)
}

/// The question at `number` of `form`, as clients show it; `own` where
/// the user may write their answer.
fn question_of(form: &Form, number: usize, own: bool) -> Question {
    let asked = &form.questions[number];
    let mut hasher = DefaultHasher::new();
    (&form.id, number).hash(&mut hasher);
    let described = asked.options.iter().any(|option| option.description.is_some());
    Question {
        id: format!("{:016x}", hasher.finish()),
        text: asked.text.clone(),
        detail: None,
        header: asked.header.clone(),
        options: asked.options.iter().map(|option| option.label.clone()).collect(),
        descriptions: if described {
            asked
                .options
                .iter()
                .map(|option| option.description.clone().unwrap_or_default())
                .collect()
        } else {
            Vec::new()
        },
        several: asked.several,
        own_answer: own,
        part: (form.questions.len() > 1)
            .then_some(QuestionPart { number: number + 1, count: form.questions.len() }),
    }
}

/// Whether an option's label starts with a ticked box: `[✔]`, `[✓]`, `[x]`.
fn ticks(label: &str) -> bool {
    let mut chars = label.chars();
    chars.next() == Some('[')
        && chars.next().is_some_and(|tick| tick != ' ')
        && chars.next() == Some(']')
}

/// An option's label without its box.
fn unticked(label: &str) -> &str {
    let mut chars = label.char_indices();
    match (chars.next(), chars.next(), chars.next()) {
        (Some((_, '[')), Some(_), Some((at, ']'))) => label[at + 1..].trim_start(),
        _ => label,
    }
}

/// `text` with its runs of white space as one space: as the screen shows
/// it, wrapped or not.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The key of the number of the option at `option`: 1 to 9.
fn digit(option: usize) -> Option<KeyInput> {
    let digit =
        char::from_digit(u32::try_from(option + 1).ok()?, 10).filter(|digit| *digit != '0')?;
    Some(key(KeyCode::Char(digit)))
}

const fn key(code: KeyCode) -> KeyInput {
    KeyInput::new(code, Modifiers::empty())
}

/// The questions of a form as Claude Code and `OpenCode` write them:
/// `question`, `header`, `options` of `label` and `description`, whether
/// several may be chosen, under the key `several`, and whether the user
/// may write an answer, `custom`.
pub(crate) fn questions(questions: &Value, several: &str) -> Option<Vec<FormQuestion>> {
    // All or none: the keys that answer one depend on those after it.
    let questions = questions
        .as_array()?
        .iter()
        .map(|question| {
            Some(FormQuestion {
                text: question["question"].as_str()?.to_owned(),
                header: question["header"]
                    .as_str()
                    .filter(|header| !header.is_empty())
                    .map(str::to_owned),
                options: options(&question["options"])?,
                several: question[several].as_bool().unwrap_or(false),
                // OpenCode's may be turned off; Claude Code's never is.
                own: question["custom"].as_bool().unwrap_or(true),
                answered: false,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!questions.is_empty()).then_some(questions)
}

/// The options of a question: plain labels, or objects of a `label` and
/// a `description`.
pub(crate) fn options(options: &Value) -> Option<Vec<FormOption>> {
    let options: Vec<FormOption> = options
        .as_array()?
        .iter()
        .filter_map(|option| match option {
            Value::String(label) => Some(FormOption { label: label.clone(), description: None }),
            _ => Some(FormOption {
                label: option["label"].as_str()?.to_owned(),
                description: option["description"]
                    .as_str()
                    .filter(|description| !description.is_empty())
                    .map(str::to_owned),
            }),
        })
        .collect();
    (!options.is_empty()).then_some(options)
}

#[cfg(test)]
mod tests {
    use protocol::AgentKind;

    use super::*;
    use crate::agents;

    /// Claude Code's form of two questions, the second of several answers.
    fn colors_and_fruits() -> Form {
        let option = |label: &str, description: &str| FormOption {
            label: label.to_owned(),
            description: Some(description.to_owned()),
        };
        Form {
            id: "toolu_1".to_owned(),
            questions: vec![
                FormQuestion {
                    text: "Which color do you prefer?".to_owned(),
                    header: Some("Color".to_owned()),
                    options: vec![
                        option("Red", "A warm, bold color."),
                        option("Green", "A calm, natural color."),
                        option("Blue", "A cool, steady color."),
                    ],
                    several: false,
                    own: true,
                    answered: false,
                },
                FormQuestion {
                    text: "Which fruits do you like? (pick any)".to_owned(),
                    header: Some("Fruits".to_owned()),
                    options: vec![
                        option("Apple", "Crisp and sweet."),
                        option("Pear", "Soft and juicy."),
                        option("Plum", "Sweet and tart."),
                    ],
                    several: true,
                    own: true,
                    answered: false,
                },
            ],
        }
    }

    const FIRST: &str = "\
❯ Ask me two questions.
────────────────────────────────────────────────
←  ☐ Color  ☐ Fruits  ✔ Submit  →
Which color do you prefer?
❯ 1. Red
     A warm, bold color.
  2. Green
     A calm, natural color.
  3. Blue
     A cool, steady color.
  4. Type something.
────────────────────────────────────────────────
  5. Chat about this
Enter to select · Tab/Arrow keys to navigate · Esc to cancel
";

    const SECOND: &str = "\
❯ Ask me two questions.
────────────────────────────────────────────────
←  ☒ Color  ☐ Fruits  ✔ Submit  →
Which fruits do you like? (pick any)
❯ 1. [✔] Apple
         Crisp and sweet.
  2. [ ] Pear
         Soft and juicy.
  3. [ ] Plum
         Sweet and tart.
  4. [ ] Type something
     Submit
────────────────────────────────────────────────
  5. Chat about this
Enter to select · Tab/Arrow keys to navigate · Esc to cancel
";

    fn key(code: KeyCode) -> KeyInput {
        KeyInput::new(code, Modifiers::empty())
    }

    #[test]
    fn the_question_that_shows_is_asked_whole() {
        let asked = asked(&colors_and_fruits(), FormKeys::TABS, FIRST).unwrap();
        let question = &asked.question;
        assert_eq!(question.text, "Which color do you prefer?");
        assert_eq!(question.header.as_deref(), Some("Color"));
        assert_eq!(question.options, ["Red", "Green", "Blue"]);
        assert_eq!(question.descriptions[1], "A calm, natural color.");
        assert_eq!(question.part, Some(QuestionPart { number: 1, count: 2 }));
        assert!(!question.several);
        // A number answers it, and the form moves on.
        assert_eq!(asked.keys(&[1]), Some(vec![key(KeyCode::Char('2'))]));
        assert_eq!(asked.keys(&[0, 1]), None);
        assert_eq!(asked.keys(&[3]), None);
    }

    #[test]
    fn a_question_seen_before_its_form_is_still_the_one_that_shows() {
        let claude = AgentKind::ClaudeCode;
        let form = colors_and_fruits();
        // The form comes a moment after the question shows.
        let [seen] = &agents::asked_in(claude, None, FIRST).collect::<Vec<_>>()[..] else {
            panic!("asked once");
        };
        let ways: Vec<Asked> = agents::asked_in(claude, Some(&form), FIRST).collect();
        assert_ne!(ways[0].question.id, seen.question.id);
        assert_eq!(ways[1], *seen);
        // The form's next question is another one.
        assert!(agents::asked_in(claude, Some(&form), SECOND).all(|asked| asked != *seen));
    }

    #[test]
    fn several_answers_are_ticked_then_submitted_with_the_others() {
        let asked = asked(&colors_and_fruits(), FormKeys::TABS, SECOND).unwrap();
        assert_eq!(asked.question.text, "Which fruits do you like? (pick any)");
        assert_eq!(asked.question.part, Some(QuestionPart { number: 2, count: 2 }));
        assert!(asked.question.several);
        // Apple is ticked already: Pear is ticked, Apple unticked; then on
        // to the review, and submitted.
        let keys = [KeyCode::Char('1'), KeyCode::Char('2'), KeyCode::Tab, KeyCode::Enter];
        assert_eq!(asked.keys(&[1]), Some(keys.map(key).to_vec()));
    }

    #[test]
    fn the_review_of_the_answers_is_no_question_of_the_form() {
        let review = "\
←  ☒ Color  ☒ Fruits  ✔ Submit  →
Review your answers
 ● Which color do you prefer?
   → Green
 ● Which fruits do you like? (pick any)
   → Apple, Plum
❯ 1. Submit answers
  2. Cancel
";
        assert_eq!(asked(&colors_and_fruits(), FormKeys::TABS, review), None);
    }

    #[test]
    fn a_long_question_is_found_though_it_wraps() {
        let mut form = colors_and_fruits();
        form.questions[0].text = "How should the service work with the terminal interface, \
            today that both run in one process and phones pair from the interface?"
            .to_owned();
        let screen = FIRST.replace(
            "Which color do you prefer?",
            "│ How should the service work with the terminal\n│ interface, today that both run in one process\n│ and phones pair from the interface?",
        );
        let asked = asked(&form, FormKeys::TABS, &screen).unwrap();
        assert_eq!(asked.question.text, form.questions[0].text);
    }

    #[test]
    fn a_form_behind_the_prompt_is_opened_first() {
        let keys = agents::of(AgentKind::Codex).form_keys();
        let mut form = colors_and_fruits();
        form.questions.truncate(1);
        let closed = "? Which color do you prefer?\n  • Red\n  • Green\n  • Blue\n• Queued follow-up inputs\n  ? 1 question\n    shift+← to answer\n› Ask Codex to do anything\n";
        let asked = asked(&form, keys, closed).unwrap();
        let opened = [KeyInput::new(KeyCode::Left, Modifiers::SHIFT), key(KeyCode::Char('3'))];
        assert_eq!(asked.keys(&[2]), Some(opened.to_vec()));
        let open = "  Which color do you prefer?\n  › 1. Red\n    2. Green\n    3. Blue\n    4. Other\n  enter submit   ^] skip   shift+→ main prompt\n";
        let asked = super::asked(&form, keys, open).unwrap();
        assert_eq!(asked.keys(&[2]), Some(vec![key(KeyCode::Char('3'))]));
    }

    #[test]
    fn without_a_review_the_last_answers_submit_all() {
        let keys = agents::of(AgentKind::Antigravity).form_keys();
        let screen = "\
Question 2/2: Which fruits do you like? (pick any)
> 1. [ ] Apple
  2. [ ] Pear
  3. [ ] Plum
  4. Write-in...
  ↑/↓ Navigate · ← Back · space Toggle · enter Submit All · esc Skip
";
        let asked = asked(&colors_and_fruits(), keys, screen).unwrap();
        let keys = [KeyCode::Char('1'), KeyCode::Char('3'), KeyCode::Enter];
        assert_eq!(asked.keys(&[0, 2]), Some(keys.map(key).to_vec()));
    }

    fn inputs(asked: &Asked, chosen: &[usize], written: &str) -> Option<Vec<Input>> {
        asked.inputs(Reply { chosen, written: Some(written) })
    }

    fn keys(codes: &[KeyCode]) -> Vec<Input> {
        codes.iter().map(|code| Input::Key(key(*code))).collect()
    }

    /// The keys of `before`, the text pasted, then the keys of `after`.
    fn typed(before: &[KeyCode], text: &str, after: &[KeyCode]) -> Vec<Input> {
        let mut inputs = keys(before);
        inputs.push(Input::Paste(text.to_owned()));
        inputs.extend(keys(after));
        inputs
    }

    #[test]
    fn an_answer_of_the_users_own_goes_in_the_row_after_the_options() {
        let asked = asked(&colors_and_fruits(), FormKeys::TABS, FIRST).unwrap();
        assert!(asked.question.own_answer);
        // Its number, the text on one line, and Enter moves on.
        let written = typed(&[KeyCode::Char('4')], "purple, really", &[KeyCode::Enter]);
        assert_eq!(inputs(&asked, &[], "purple,\n really "), Some(written));
        // One answer only, and something written.
        assert_eq!(inputs(&asked, &[1], "purple"), None);
        assert_eq!(inputs(&asked, &[], "  "), None);
    }

    #[test]
    fn without_its_row_on_the_screen_no_answer_is_written() {
        let screen = FIRST.replace("  4. Type something.\n", "");
        let asked = asked(&colors_and_fruits(), FormKeys::TABS, &screen).unwrap();
        assert!(!asked.question.own_answer);
        assert_eq!(inputs(&asked, &[], "purple"), None);
        let mut form = colors_and_fruits();
        form.questions[0].own = false;
        let asked = super::asked(&form, FormKeys::TABS, FIRST).unwrap();
        assert!(!asked.question.own_answer);
    }

    #[test]
    fn a_written_answer_among_ticked_ones_moves_on_as_each_agent_takes_it() {
        // Apple is ticked already; then the text, and on to the review.
        let claude =
            asked(&colors_and_fruits(), agents::of(AgentKind::ClaudeCode).form_keys(), SECOND);
        let written =
            typed(&[KeyCode::Char('4')], "mango", &[KeyCode::Tab, KeyCode::Enter, KeyCode::Enter]);
        assert_eq!(inputs(&claude.unwrap(), &[0], "mango"), Some(written));
        let opencode =
            asked(&colors_and_fruits(), agents::of(AgentKind::OpenCode).form_keys(), SECOND);
        let written =
            typed(&[KeyCode::Char('4')], "mango", &[KeyCode::Enter, KeyCode::Tab, KeyCode::Enter]);
        assert_eq!(inputs(&opencode.unwrap(), &[0], "mango"), Some(written));
        // Antigravity's last question: Enter submits all.
        let screen = "\
Question 2/2: Which fruits do you like? (pick any)
> 1. [ ] Apple
  2. [ ] Pear
  3. [ ] Plum
  4. Write-in...
  ↑/↓ Navigate · ← Back · space Toggle · enter Submit All · esc Skip
";
        let antigravity =
            asked(&colors_and_fruits(), agents::of(AgentKind::Antigravity).form_keys(), screen);
        let written = typed(&[KeyCode::Char('1'), KeyCode::Char('4')], "mango", &[KeyCode::Enter]);
        assert_eq!(inputs(&antigravity.unwrap(), &[0], "mango"), Some(written));
    }

    #[test]
    fn questions_answered_already_are_asked_no_more() {
        let keys = agents::of(AgentKind::Codex).form_keys();
        let mut form = colors_and_fruits();
        form.questions[1].several = false;
        form.questions[0].answered = true;
        let closed = "? Which fruits do you like? (pick any)\n  • Apple\n  ? 1 question\n    shift+← to answer\n› Ask Codex to do anything\n";
        let asked = asked(&form, keys, closed).unwrap();
        assert_eq!(asked.question.part, Some(QuestionPart { number: 2, count: 2 }));
        let open = KeyInput::new(KeyCode::Left, Modifiers::SHIFT);
        let mut written = vec![Input::Key(open)];
        written.extend(typed(&[KeyCode::Char('4')], "mango", &[KeyCode::Enter]));
        assert_eq!(inputs(&asked, &[], "mango"), Some(written));
    }

    #[test]
    fn a_form_the_user_skipped_is_asked_no_more() {
        // Codex shows it neither open nor waiting, though it never heard of
        // the skip.
        let keys = agents::of(AgentKind::Codex).form_keys();
        let skipped =
            "? Which color do you prefer?\n  • Red\n  • Green\n› Ask Codex to do anything\n";
        assert_eq!(asked(&colors_and_fruits(), keys, skipped), None);
    }

    #[test]
    fn a_question_one_of_the_others_cannot_be_read_with_is_read_with_none() {
        let questions: Value = serde_json::from_str(
            r#"[{"question":"Which color?","options":[{"label":"Red"}]},{"question":"Which fruit?"}]"#,
        )
        .unwrap();
        assert_eq!(super::questions(&questions, "multiSelect"), None);
    }

    #[test]
    fn no_answer_is_written_in_a_row_whose_number_is_no_key() {
        let mut form = colors_and_fruits();
        let options =
            (1..=9).map(|n| FormOption { label: format!("Shade {n}"), description: None });
        form.questions[0].options = options.collect();
        let list: Vec<String> = (1..=10).map(|n| format!("  {n}. Shade {n}")).collect();
        let screen = format!("Which color do you prefer?\n{}\n", list.join("\n"));
        let asked = asked(&form, FormKeys::TABS, &screen).unwrap();
        assert!(!asked.question.own_answer);
    }
}
