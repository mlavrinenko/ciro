use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::Error;

/// Optional local token budgets. Input is estimated, not a provider token count.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Total window for estimated input plus requested output.
    #[cfg_attr(test, schemars(range(min = 1)))]
    pub context: Option<usize>,
    /// Maximum estimated input, including wrapped context and question.
    #[cfg_attr(test, schemars(range(min = 1)))]
    pub input: Option<usize>,
    /// Maximum max_tokens; also its default when omitted.
    #[cfg_attr(test, schemars(range(min = 1)))]
    pub output: Option<i32>,
    /// Extra percentage for tokenizer differences and provider framing.
    #[serde(default)]
    pub margin_percent: u8,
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

    pub fn estimate(&self, text: &str, max_tokens: Option<i32>) -> Result<Estimate> {
        self.estimate_with_params(text, max_tokens, None)
    }

    pub(crate) fn estimate_with_params(
        &self,
        text: &str,
        max_tokens: Option<i32>,
        params: Option<&str>,
    ) -> Result<Estimate> {
        let output = self.max_tokens(max_tokens)?.map(|n| n as usize);
        let tokenizer = bpe_openai::o200k_base();
        let tokens = tokenizer.count(text) + params.map_or(0, |p| tokenizer.count(p));
        let percent = 100 + u128::from(self.margin_percent);
        let budgeted = usize::try_from((tokens as u128 * percent).div_ceil(100))?;
        Ok(Estimate {
            limits: *self,
            input_tokens: tokens,
            budgeted_input_tokens: budgeted,
            max_tokens: output,
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Estimate {
    pub limits: Limits,
    pub input_tokens: usize,
    pub budgeted_input_tokens: usize,
    pub max_tokens: Option<usize>,
}

impl Estimate {
    pub fn total(&self) -> usize {
        self.budgeted_input_tokens
            .saturating_add(self.max_tokens.unwrap_or_default())
    }

    pub fn check(&self) -> Result<(), Error> {
        let input = self.budgeted_input_tokens;
        if let Some(limit) = self.limits.input
            && input > limit
        {
            return Err(Error::InputLimitExceeded {
                estimate: *self,
                limit,
            });
        }
        if let Some(limit) = self.limits.context
            && self.total() > limit
        {
            return Err(Error::ContextLimitExceeded {
                estimate: *self,
                limit,
            });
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
                assert!(limits.estimate("hello", Some(n)).is_err());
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
    fn estimate_reserves_the_requested_cap_not_the_output_limit() {
        let limits = Limits {
            input: Some(1),
            context: Some(3),
            output: Some(2),
            ..Default::default()
        };
        let estimate = limits.estimate("hello", Some(1)).unwrap();
        assert_eq!(estimate.input_tokens, 1);
        assert_eq!(estimate.max_tokens, Some(1));
        assert_eq!(estimate.total(), 2);
    }

    #[test]
    fn inclusive_budgets_round_margin_up() -> Result<()> {
        let limits = Limits {
            input: Some(3),
            context: Some(8),
            output: Some(5),
            margin_percent: 15,
        };
        assert_eq!(limits.max_tokens(None)?, Some(5));
        limits.estimate("hello world", None)?.check()?;
        let over = limits.estimate("hello there world", None)?;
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
            limits.estimate("hello world", None)?.check()?;
            let over = limits.estimate("hello there world", None)?;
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
