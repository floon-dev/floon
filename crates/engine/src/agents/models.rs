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

    #[test]
    fn a_catalog_resolves_other_names_and_known_efforts() {
        let choice = ModelChoice {
            id: "opus".into(),
            name: "Opus".into(),
            efforts: vec![effort("low"), effort("high")],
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
