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

    pub fn check_input(&self, system: &str, user: &str, max_tokens: Option<i32>) -> Result<()> {
        if self.input.is_none() && self.context.is_none() {
            return Ok(());
        }
        let tokenizer = bpe_openai::o200k_base();
        let tokens = tokenizer.count(system) + tokenizer.count(user);
        let estimate = tokens + (tokens * usize::from(self.margin_percent)).div_ceil(100);
        if let Some(input) = self.input {
            ensure!(
                estimate <= input,
                "estimated input {estimate} tokens exceeds input limit {input}"
            );
        }
        if let Some(context) = self.context {
            let output = max_tokens.unwrap_or_default() as usize;
            ensure!(
                estimate + output <= context,
                "estimated input {estimate} plus {output} requested output tokens exceeds context window {context}"
            );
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
        limits.check_input("hello", "world", output).unwrap();
        assert!(limits.check_input("hello there", "world", output).is_err());
    }

    #[test]
    fn either_budget_alone_limits_input() {
        for (input, context) in [(Some(2), None), (None, Some(2))] {
            let limits = Limits {
                input,
                context,
                ..Default::default()
            };
            limits.check_input("hello", "world", None).unwrap();
            assert!(limits.check_input("hello there", "world", None).is_err());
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
        limits
            .check_input(
                "system",
                "more than ten tokens of input are always allowed here",
                output,
            )
            .unwrap();
    }
}
