//! The models an agent offers, the one a session uses, and how it is
//! switched: each agent tells it its own way, read here into one shape.

use std::collections::HashMap;

use protocol::{EffortChoice, ModelChoice, ModelInUse};

/// The models an agent offers to its user.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Catalog {
    pub(crate) choices: Vec<ModelChoice>,
    /// The choice each other name of a model stands for, such as the
    /// full id an agent records for an alias it offers.
    pub(crate) aliases: HashMap<String, String>,
    /// What a new session uses, where the agent says.
    pub(crate) default: Option<ModelInUse>,
    /// The effort each model goes on with when none is chosen, where the
    /// agent says.
    pub(crate) own_efforts: HashMap<String, String>,
}

impl Catalog {
    pub(crate) fn choice(&self, id: &str) -> Option<&ModelChoice> {
        self.choices.iter().find(|choice| choice.id == id)
    }

    /// The choice a model's name stands for: its id, or another name of it.
    pub(crate) fn resolve(&self, name: &str) -> Option<String> {
        if self.choice(name).is_some() {
            return Some(name.to_owned());
        }
        self.aliases.get(name).cloned()
    }

    /// `effort` of `model`, if the model takes it.
    pub(crate) fn effort_of(&self, model: &str, effort: Option<&str>) -> Option<String> {
        let effort = effort?;
        let choice = self.choice(model)?;
        choice.efforts.iter().any(|known| known.id == effort).then(|| effort.to_owned())
    }

    /// The effort `model` goes on with when none is chosen.
    pub(crate) fn own_effort(&self, model: &str) -> Option<String> {
        self.effort_of(model, self.own_efforts.get(model).map(String::as_str))
    }

    /// The model `name` and its `effort`, as one of these choices.
    pub(crate) fn in_use(&self, name: &str, effort: Option<&str>) -> Option<ModelInUse> {
        let model = self.resolve(name)?;
        let effort = self.effort_of(&model, effort);
        Some(ModelInUse { model, effort })
    }
}

/// What a session's record says of its model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct InUse {
    /// The model and effort it goes on with.
    pub(crate) now: Option<ModelInUse>,
    /// Those its last answer came from: the conversation is cached for
    /// them. None before its first.
    pub(crate) replied: Option<ModelInUse>,
    /// When the record last said, in milliseconds since 1970.
    pub(crate) at: Option<u64>,
}

/// How an agent is switched to another model or effort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Switch {
    /// Its own commands, typed one after the other as the user would.
    Type(Vec<Typed>),
    /// Its program, run with these arguments.
    Run(Vec<String>),
}

/// A command typed into an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Typed {
    pub(crate) line: String,
    /// What the agent asks after it, accepted with Enter, where it may ask:
    /// the words it begins with.
    pub(crate) confirm: Option<&'static str>,
}

impl Typed {
    pub(crate) fn line(line: String) -> Self {
        Self { line, confirm: None }
    }
}

/// Puts the models of each family together, newest first, the families in
/// the order the agent first names them, and names each model's family:
/// where one has more than one model. A family is the name without its
/// versions: `Opus 5.6` and `Opus 4.6`, `GPT-6.3-Astra` and `GPT-6-Astra`.
pub(crate) fn arrange(choices: &mut Vec<ModelChoice>) {
    let read: Vec<(String, Vec<u64>)> = choices.iter().map(|choice| family(&choice.name)).collect();
    let mut families: Vec<&str> = Vec::new();
    for (name, _) in &read {
        if !families.contains(&name.as_str()) {
            families.push(name);
        }
    }
    if families.len() == choices.len() {
        return;
    }
    let rank = |at: usize| families.iter().position(|name| *name == read[at].0);
    let mut order: Vec<usize> = (0..choices.len()).collect();
    order.sort_by(|&one, &other| {
        rank(one).cmp(&rank(other)).then_with(|| read[other].1.cmp(&read[one].1))
    });
    let mut taken: Vec<Option<ModelChoice>> =
        std::mem::take(choices).into_iter().map(Some).collect();
    for at in order {
        if let Some(mut choice) = taken[at].take() {
            choice.group = Some(read[at].0.clone());
            choices.push(choice);
        }
    }
}

/// The family of a model's name, and its version: the words that are no
/// version, and the numbers of the first that is.
fn family(name: &str) -> (String, Vec<u64>) {
    let mut words = Vec::new();
    let mut version = None;
    for word in name.split([' ', '-']).filter(|word| !word.is_empty()) {
        let number = word.strip_prefix(['v', 'V']).unwrap_or(word);
        let is_version = number.starts_with(|c: char| c.is_ascii_digit())
            && number.chars().all(|c| c.is_ascii_digit() || c == '.');
        if is_version {
            version.get_or_insert_with(|| {
                number.split('.').filter_map(|part| part.parse().ok()).collect()
            });
        } else {
            words.push(word);
        }
    }
    let family = if words.is_empty() { name.to_owned() } else { words.join(" ") };
    (family, version.unwrap_or_default())
}

/// An effort as people call it.
pub(crate) fn effort(id: &str) -> EffortChoice {
    let name = match id {
        "none" => "None".to_owned(),
        "minimal" => "Minimal".to_owned(),
        "low" => "Low".to_owned(),
        "medium" => "Medium".to_owned(),
        "high" => "High".to_owned(),
        "xhigh" => "Extra high".to_owned(),
        "max" => "Max".to_owned(),
        "default" => "Default".to_owned(),
        other => {
            let mut chars = other.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
    };
    EffortChoice { id: id.to_owned(), name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn efforts_are_named_as_people_say_them() {
        assert_eq!(effort("xhigh").name, "Extra high");
        assert_eq!(effort("ultra").name, "Ultra");
        assert_eq!(effort("low").id, "low");
    }

    fn named(names: &[&str]) -> Vec<ModelChoice> {
        let choice = |name: &&str| ModelChoice {
            id: name.to_lowercase(),
            name: (*name).to_owned(),
            efforts: Vec::new(),
            group: None,
        };
        names.iter().map(choice).collect()
    }

    #[test]
    fn models_of_a_family_go_together_newest_first() {
        let mut choices = named(&[
            "Opus 5.6",
            "Fable 5.2",
            "Sonnet 5.6",
            "Opus 5.5",
            "Sonnet 4.6",
            "Opus 5",
            "Fable 5.1",
        ]);
        arrange(&mut choices);
        let names: Vec<_> = choices.iter().map(|choice| choice.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Opus 5.6",
                "Opus 5.5",
                "Opus 5",
                "Fable 5.2",
                "Fable 5.1",
                "Sonnet 5.6",
                "Sonnet 4.6"
            ]
        );
        assert_eq!(choices[1].group.as_deref(), Some("Opus"));
        let mut choices = named(&["GPT-6.3-Astra", "GPT-6.1 Terra", "GPT-6-Astra"]);
        arrange(&mut choices);
        assert_eq!(choices[1].name, "GPT-6-Astra");
        assert_eq!(choices[2].group.as_deref(), Some("GPT Terra"));
    }

    #[test]
    fn models_of_no_family_stay_as_offered() {
        let mut choices = named(&["Gemini Helium", "Gemini Hydrogen", "DeepSeek V4.1 Flash 1214"]);
        arrange(&mut choices);
        assert_eq!(
            choices,
            named(&["Gemini Helium", "Gemini Hydrogen", "DeepSeek V4.1 Flash 1214"])
        );
    }

    #[test]
    fn a_catalog_resolves_other_names_and_known_efforts() {
        let choice = ModelChoice {
            id: "opus".into(),
            name: "Opus".into(),
            efforts: vec![effort("low"), effort("high")],
            group: None,
        };
        let catalog = Catalog {
            choices: vec![choice],
            aliases: HashMap::from([("claude-opus-5-6".into(), "opus".into())]),
            default: None,
            own_efforts: HashMap::from([("opus".into(), "high".into())]),
        };
        let used = catalog.in_use("claude-opus-5-6", Some("high")).unwrap();
        assert_eq!(used, ModelInUse { model: "opus".into(), effort: Some("high".into()) });
        assert_eq!(catalog.in_use("opus", Some("max")).unwrap().effort, None);
        assert!(catalog.in_use("haiku", None).is_none());
        assert_eq!(catalog.own_effort("opus").as_deref(), Some("high"));
    }
}
