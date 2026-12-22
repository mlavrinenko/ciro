use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

/// Optional local token budgets. Input is estimated, not a provider token count.
#[derive(Default, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Total window for estimated input plus requested output.
    #[cfg_attr(test, schemars(range(min = 1)))]
    context: Option<usize>,
    /// Maximum estimated input, including system prompt, wrapped context and question.
    #[cfg_attr(test, schemars(range(min = 1)))]
    input: Option<usize>,
    /// Maximum model.max_tokens; also its default when omitted.
    #[cfg_attr(test, schemars(range(min = 1)))]
    output: Option<i32>,
    /// Extra percentage for tokenizer differences and provider framing.
    #[serde(default)]
    margin_percent: u8,
}

impl Limits {
    pub fn max_tokens(&self, requested: Option<i32>) -> Result<Option<i32>> {
        ensure!(
            self.input != Some(0) && self.context != Some(0) && self.output.is_none_or(|n| n > 0),
            "token limits must be positive"
        );
        let Some(tokens) = requested.or(self.output) else {
            return Ok(None);
        };
        ensure!(tokens > 0, "max_tokens must be positive");
        if let Some(output) = self.output {
            ensure!(
                tokens <= output,
                "max_tokens {tokens} exceeds output limit {output}"
            );
        }
        if let Some(context) = self.context {
            ensure!(
                (tokens as usize) < context,
                "max_tokens {tokens} must leave input space in context window {context}"
            );
        }
        Ok(Some(tokens))
    }

    pub fn requires_estimate(&self) -> bool {
        self.input.is_some() || self.context.is_some()
    }

    pub fn estimate(
        &self,
        system: &str,
        text: &str,
        max_tokens: Option<i32>,
    ) -> Result<Estimate<'_>> {
        let output = self.max_tokens(max_tokens)?.map(|n| n as usize);
        let tokenizer = bpe_openai::o200k_base();
        let tokens = tokenizer.count(system) + tokenizer.count(text);
        let percent = 100 + u128::from(self.margin_percent);
        let budgeted = usize::try_from((tokens as u128 * percent).div_ceil(100))?;
        Ok(Estimate {
            limits: self,
            tokens,
            budgeted,
            output,
        })
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Estimate<'a> {
    limits: &'a Limits,
    #[serde(rename = "input_tokens")]
    tokens: usize,
    #[serde(rename = "budgeted_input_tokens")]
    budgeted: usize,
    #[serde(rename = "max_tokens")]
    output: Option<usize>,
}

impl Estimate<'_> {
    fn total(&self) -> usize {
        self.budgeted
            .saturating_add(self.output.unwrap_or_default())
    }

    pub fn check(&self) -> Result<()> {
        let estimate = self.budgeted;
        if let Some(input) = self.limits.input {
            ensure!(
                estimate <= input,
                "estimated input of {} exceeds input limit {input}",
                tokens(estimate)
            );
        }
        if let Some(context) = self.limits.context {
            let output = self.output.unwrap_or_default();
            ensure!(
                self.total() <= context,
                "estimated input {estimate} plus requested output {output} exceeds context window {context}"
            );
        }
        Ok(())
    }
}

fn tokens(count: usize) -> String {
    match count {
        1 => "1 token".into(),
        _ => format!("{count} tokens"),
    }
}

impl std::fmt::Display for Estimate<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Estimated input: {}", tokens(self.tokens))?;
        let margin = self.limits.margin_percent;
        if margin != 0 {
            write!(f, "\nWith {margin}% margin: {}", tokens(self.budgeted))?;
        }
        if let Some(input) = self.limits.input {
            write!(f, "\nInput limit: {}", tokens(input))?;
        }
        match self.output {
            Some(output) => write!(f, "\nOutput cap: {}", tokens(output))?,
            None => write!(f, "\nOutput cap: not set (no tokens reserved)")?,
        }
        if let Some(context) = self.limits.context {
            let total = self.total();
            let percent = 100.0 * total as f64 / context as f64;
            write!(f, "\nContext: {total} / {context} ({percent:.1}%)")?;
            if total <= context {
                write!(f, ", {} remaining", tokens(context - total))?;
            } else {
                write!(f, ", {} over", tokens(total - context))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonpositive_requests_are_invalid_even_without_an_output_limit() {
        for input in [None, Some(10)] {
            let limits = Limits {
                input,
                ..Default::default()
            };
            for n in [-1, 0] {
                assert!(limits.max_tokens(Some(n)).is_err());
                assert!(limits.estimate("", "hello", Some(n)).is_err());
            }
        }
    }

    #[test]
    fn limits_must_be_positive_and_leave_room_for_input() {
        for (input, context, output) in [
            (Some(0), None, None),
            (None, Some(0), None),
            (None, None, Some(0)),
            (None, None, Some(-1)),
            (None, Some(10), Some(10)),
        ] {
            let limits = Limits {
                input,
                context,
                output,
                ..Default::default()
            };
            assert!(limits.max_tokens(None).is_err());
        }
    }

    #[test]
    fn preview_shows_the_requested_cap_and_singular_counts() {
        let limits = Limits {
            input: Some(1),
            context: Some(3),
            output: Some(2),
            ..Default::default()
        };
        let estimate = limits.estimate("", "hello", Some(1)).unwrap();
        assert_eq!(
            estimate.to_string(),
            "Estimated input: 1 token\nInput limit: 1 token\nOutput cap: 1 token\nContext: 2 / 3 (66.7%), 1 token remaining"
        );
    }

    #[test]
    fn inclusive_budgets_include_system_text_and_round_margin_up() -> Result<()> {
        let limits = Limits {
            input: Some(3),
            context: Some(8),
            output: Some(5),
            margin_percent: 15,
        };
        assert_eq!(limits.max_tokens(None)?, Some(5));
        limits.estimate("hello", "world", None)?.check()?;
        let over = limits.estimate("hello there", "world", None)?;
        assert!(over.check().is_err());
        Ok(())
    }

    #[test]
    fn either_budget_alone_limits_input() -> Result<()> {
        for (input, context) in [(Some(2), None), (None, Some(2))] {
            let limits = Limits {
                input,
                context,
                ..Default::default()
            };
            assert!(limits.requires_estimate());
            limits.estimate("hello", "world", None)?.check()?;
            let over = limits.estimate("hello there", "world", None)?;
            assert!(over.check().is_err());
        }
        Ok(())
    }

    #[test]
    fn output_only_preserves_smaller_caps_and_skips_input_checks() {
        let limits = Limits {
            output: Some(10),
            ..Default::default()
        };
        assert_eq!(limits.max_tokens(Some(3)).unwrap(), Some(3));
        assert!(limits.max_tokens(Some(11)).is_err());
        assert!(!limits.requires_estimate());
    }
}
