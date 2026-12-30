//! The prices of the models, by provider, and what tokens cost by them.

use std::collections::HashMap;

use protocol::{AgentKind, WorkTokens};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Dollars for a million tokens of each kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    /// Where none is listed, as `input`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    /// Where none is listed, as `input`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
}

/// What a model costs: its rates, and higher ones for requests that send
/// more than a number of tokens.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Price {
    #[serde(flatten)]
    pub rates: Rates,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<Tier>,
}

/// The rates of requests that send more than `over` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tier {
    pub over: u64,
    #[serde(flatten)]
    pub rates: Rates,
}

/// The prices of each provider's models, by the ids the agents record.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Table(HashMap<String, HashMap<String, Price>>);

impl Table {
    /// The prices in models.dev's list, without all else it says.
    #[must_use]
    pub fn from_list(list: &Value) -> Self {
        let mut table = HashMap::new();
        for (provider, entry) in list.as_object().into_iter().flatten() {
            let models = entry["models"].as_object().into_iter().flatten();
            let priced: HashMap<String, Price> = models
                .filter_map(|(model, about)| Some((model.clone(), price_of(&about["cost"])?)))
                .collect();
            if !priced.is_empty() {
                table.insert(provider.clone(), priced);
            }
        }
        Self(table)
    }

    /// What `tokens` of the agent `agent` cost, in millionths of a dollar;
    /// none where the price of its model is not known.
    #[must_use]
    pub fn cost(&self, agent: AgentKind, tokens: &WorkTokens) -> Option<u64> {
        let provider = tokens.provider.as_deref().unwrap_or_else(|| provider_of(agent));
        let models = self.0.get(provider)?;
        let price =
            models.get(&tokens.model).or_else(|| models.get(without_effort(&tokens.model)))?;
        Some(price.cost(tokens))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Price {
    /// What `tokens` cost, in millionths of a dollar: as rates are for a
    /// million tokens, a token's rate is its cost in millionths.
    #[must_use]
    pub fn cost(&self, tokens: &WorkTokens) -> u64 {
        let WorkTokens {
            input, cache_read, cache_write, cache_write_hour, output, requests, ..
        } = *tokens;
        let sent = (input + cache_read + cache_write) / requests.max(1);
        let tier = self.tiers.iter().filter(|tier| sent > tier.over).max_by_key(|tier| tier.over);
        let rates = tier.map_or(self.rates, |tier| tier.rates);
        #[expect(clippy::cast_precision_loss, reason = "token counts are far below 2^52")]
        let count = |tokens: u64| tokens as f64;
        let millionths = count(input) * rates.input
            + count(cache_read) * rates.cache_read.unwrap_or(rates.input)
            + count(cache_write.saturating_sub(cache_write_hour))
                * rates.cache_write.unwrap_or(rates.input)
            // Kept for an hour, it costs twice what is sent.
            + count(cache_write_hour) * 2.0 * rates.input
            + count(output) * rates.output;
        // Rounded to whole millionths, which are never negative.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a sum of counts and non-negative rates, far below u64::MAX"
        )]
        let cost = millionths.round().max(0.0) as u64;
        cost
    }
}

/// The price in a model's `cost` in the list, with its tiers by the size of
/// what a request sends.
fn price_of(cost: &Value) -> Option<Price> {
    let rates = rates_of(cost)?;
    let tiers = cost["tiers"].as_array().into_iter().flatten();
    let tiers = tiers
        .filter(|tier| tier["tier"]["type"] == "context")
        .filter_map(|tier| {
            Some(Tier { over: tier["tier"]["size"].as_u64()?, rates: rates_of(tier)? })
        })
        .collect();
    Some(Price { rates, tiers })
}

fn rates_of(cost: &Value) -> Option<Rates> {
    Some(Rates {
        input: cost["input"].as_f64()?,
        output: cost["output"].as_f64()?,
        cache_read: cost["cache_read"].as_f64(),
        cache_write: cost["cache_write"].as_f64(),
    })
}

/// The provider in the list whose models each agent uses, where its
/// tokens do not name one.
fn provider_of(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::ClaudeCode => "anthropic",
        AgentKind::Codex => "openai",
        AgentKind::Antigravity => "google",
        AgentKind::OpenCode => "opencode",
    }
}

/// A model's id without the effort Antigravity names in it, as in
/// `gemini-helium-high`.
fn without_effort(model: &str) -> &str {
    ["-minimal", "-low", "-medium", "-high"]
        .iter()
        .find_map(|effort| model.strip_suffix(effort))
        .unwrap_or(model)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn list() -> Value {
        json!({
            "anthropic": {"models": {
                "claude-opus-5-6": {"cost": {"input": 5.0, "output": 25.0, "cache_read": 0.5, "cache_write": 6.25}},
                "claude-sonnet-5-6": {"cost": {"input": 3.0, "output": 15.0,
                    "tiers": [{"tier": {"type": "context", "size": 200_000}, "input": 6.0, "output": 22.5}]}},
                "claude-free": {}
            }},
            "google": {"models": {"gemini-helium": {"cost": {"input": 2.0, "output": 12.0}}}},
            "empty": {"models": {}}
        })
    }

    fn tokens(model: &str) -> WorkTokens {
        WorkTokens { model: model.into(), requests: 1, ..WorkTokens::default() }
    }

    #[test]
    fn each_kind_of_token_costs_its_rate() {
        let table = Table::from_list(&list());
        let used = WorkTokens {
            input: 1_000,
            cache_read: 10_000,
            cache_write: 2_000,
            cache_write_hour: 1_000,
            output: 500,
            ..tokens("claude-opus-5-6")
        };
        // 1000×5 + 10000×0.5 + 1000×6.25 + 1000×2×5 + 500×25 millionths.
        assert_eq!(table.cost(AgentKind::ClaudeCode, &used), Some(38_750));
        assert_eq!(table.cost(AgentKind::ClaudeCode, &tokens("claude-free")), None);
        assert_eq!(table.cost(AgentKind::Codex, &tokens("claude-opus-5-6")), None);
    }

    #[test]
    fn large_requests_cost_their_tier() {
        let table = Table::from_list(&list());
        let small = WorkTokens { input: 100_000, output: 1_000, ..tokens("claude-sonnet-5-6") };
        assert_eq!(table.cost(AgentKind::ClaudeCode, &small), Some(315_000));
        let large = WorkTokens { input: 300_000, ..small };
        assert_eq!(table.cost(AgentKind::ClaudeCode, &large), Some(1_822_500));
        // The same, sent in two requests of half each: under the tier.
        let split = WorkTokens { requests: 2, ..large };
        assert_eq!(table.cost(AgentKind::ClaudeCode, &split), Some(915_000));
    }

    #[test]
    fn the_provider_and_effort_in_a_name_are_read() {
        let table = Table::from_list(&list());
        let helium = WorkTokens { output: 1_000, ..tokens("gemini-helium-high") };
        assert_eq!(table.cost(AgentKind::Antigravity, &helium), Some(12_000));
        let by_google = WorkTokens { provider: Some("google".into()), ..helium };
        assert_eq!(table.cost(AgentKind::OpenCode, &by_google), Some(12_000));
        assert!(!table.is_empty());
    }
}
