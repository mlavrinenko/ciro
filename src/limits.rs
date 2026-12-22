use anyhow::{Result, ensure};
use serde::Deserialize;

/// Optional local token budgets. Input is estimated, not a provider token count.
#[derive(Default, Deserialize)]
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
    pub fn apply(&self, max_tokens: &mut Option<i32>) -> Result<()> {
        ensure!(
            self.input != Some(0) && self.context != Some(0),
            "token limits must be positive"
        );
        if let Some(output) = self.output {
            let requested = *max_tokens.get_or_insert(output);
            ensure!(
                output > 0 && requested > 0,
                "output limit and max_tokens must be positive"
            );
            ensure!(
                requested <= output,
                "max_tokens {requested} exceeds output limit {output}"
            );
        }
        if let (Some(context), Some(requested)) = (self.context, *max_tokens) {
            ensure!(
                requested > 0 && (requested as usize) < context,
                "max_tokens {requested} must be positive and leave input space in context window {context}"
            );
        }
        Ok(())
    }

    pub fn requires_estimate(&self) -> bool {
        self.input.is_some() || self.context.is_some()
    }

    pub fn estimate(&self, system: &str, user: &str, max_tokens: Option<i32>) -> Estimate<'_> {
        let tokenizer = bpe_openai::o200k_base();
        let tokens = tokenizer.count(system) + tokenizer.count(user);
        let budgeted = tokens + (tokens * usize::from(self.margin_percent)).div_ceil(100);
        Estimate {
            limits: self,
            tokens,
            budgeted,
            output: max_tokens,
        }
    }
}

pub struct Estimate<'a> {
    limits: &'a Limits,
    tokens: usize,
    budgeted: usize,
    output: Option<i32>,
}

impl Estimate<'_> {
    fn total(&self) -> usize {
        self.budgeted + self.output.unwrap_or_default() as usize
    }

    pub fn check(&self) -> Result<()> {
        let estimate = self.budgeted;
        if let Some(input) = self.limits.input {
            ensure!(
                estimate <= input,
                "estimated input {estimate} tokens exceeds input limit {input}"
            );
        }
        if let Some(context) = self.limits.context {
            let output = self.output.unwrap_or_default();
            ensure!(
                self.total() <= context,
                "estimated input {estimate} plus {output} requested output tokens exceeds context window {context}"
            );
        }
        Ok(())
    }
}

impl std::fmt::Display for Estimate<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Estimated input: {} tokens", self.tokens)?;
        let margin = self.limits.margin_percent;
        if margin != 0 {
            write!(f, "\nWith {margin}% margin: {} tokens", self.budgeted)?;
        }
        if let Some(input) = self.limits.input {
            write!(f, "\nInput limit: {input} tokens")?;
        }
        match self.output {
            Some(output) => write!(f, "\nOutput cap: {output} tokens")?,
            None => write!(f, "\nOutput cap: not set (no tokens reserved)")?,
        }
        if let Some(context) = self.limits.context {
            let total = self.total();
            let percent = 100.0 * total as f64 / context as f64;
            write!(f, "\nContext: {total} / {context} ({percent:.1}%)")?;
            if total <= context {
                write!(f, ", {} tokens remaining", context - total)?;
            } else {
                write!(f, ", {} tokens over", total - context)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inclusive_budgets_include_system_text_and_round_margin_up() {
        let limits = Limits {
            input: Some(3),
            context: Some(8),
            output: Some(5),
            margin_percent: 15,
        };
        let mut output = None;
        limits.apply(&mut output).unwrap();
        assert_eq!(output, Some(5));
        limits.estimate("hello", "world", output).check().unwrap();
        assert!(
            limits
                .estimate("hello there", "world", output)
                .check()
                .is_err()
        );
    }

    #[test]
    fn either_budget_alone_limits_input() {
        for (input, context) in [(Some(2), None), (None, Some(2))] {
            let limits = Limits {
                input,
                context,
                ..Default::default()
            };
            assert!(limits.requires_estimate());
            limits.estimate("hello", "world", None).check().unwrap();
            assert!(
                limits
                    .estimate("hello there", "world", None)
                    .check()
                    .is_err()
            );
        }
    }

    #[test]
    fn output_only_preserves_smaller_caps_and_skips_input_checks() {
        let limits = Limits {
            output: Some(10),
            ..Default::default()
        };
        let mut output = Some(3);
        limits.apply(&mut output).unwrap();
        assert_eq!(output, Some(3));
        assert!(!limits.requires_estimate());
    }
}
