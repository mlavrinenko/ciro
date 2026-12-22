use std::io::{self, IsTerminal, Write};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use futures::TryStreamExt;
use oi_kit_providers::base::MessageStream;
use oi_kit_providers::conversation::token_usage::Usage;
use serde::Serialize;

use crate::config::Profile;
use crate::limits::Estimate;

pub struct Output<'a> {
    pub target: &'a str,
    pub profile: &'a Profile,
    pub json: bool,
    pub stats: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Report<'a> {
    target: &'a str,
    provider: &'a str,
    model: &'a str,
    #[serde(flatten)]
    result: Outcome<'a>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
enum Outcome<'a> {
    DryRun {
        estimate: Estimate<'a>,
    },
    Response {
        text: String,
        #[cfg_attr(test, schemars(with = "crate::schema::Usage"))]
        usage: Usage,
        duration_ms: u128,
    },
}

impl Output<'_> {
    fn write_json(&self, result: Outcome<'_>) -> Result<()> {
        let report = Report {
            target: self.target,
            provider: &self.profile.provider,
            model: &self.profile.model.model_name,
            result,
        };
        let mut stdout = io::stdout().lock();
        serde_json::to_writer(&mut stdout, &report).context("failed to write JSON to stdout")?;
        writeln!(stdout).context("failed to write newline to stdout")?;
        stdout.flush().context("failed to flush stdout")
    }

    pub fn preview(&self, estimate: Estimate<'_>) -> Result<()> {
        if self.stats {
            eprintln!(
                "Dry run: {} ({})\n{estimate}",
                self.target, self.profile.model.model_name
            );
        }
        estimate.check()?;
        if self.json {
            self.write_json(Outcome::DryRun { estimate })?;
        }
        Ok(())
    }

    pub async fn respond(&self, mut stream: MessageStream, start: Instant) -> Result<()> {
        let mut stdout = io::stdout();
        let mut answer = String::new();
        let mut usage = Usage::default();
        let mut has_text = false;
        let mut truncated = false;
        while let Some((message, report)) = stream
            .try_next()
            .await
            .context("failed to stream provider response")?
        {
            if let Some(report) = report {
                usage = report.usage;
            }
            if let Some(message) = message {
                truncated |= message.metadata.output_token_limit_reached;
                let text = message.as_concat_text();
                has_text |= !text.trim().is_empty();
                if self.json {
                    answer.push_str(&text);
                } else if !text.is_empty() {
                    stdout
                        .write_all(text.as_bytes())
                        .context("failed to write response to stdout")?;
                    stdout.flush().context("failed to flush stdout")?;
                }
            }
        }
        let elapsed = start.elapsed();
        if self.stats {
            if !self.json && has_text && stdout.is_terminal() && io::stderr().is_terminal() {
                eprintln!();
            }
            eprintln!("{}  Duration: {:.2}s", stats(usage), elapsed.as_secs_f64());
        }
        ensure!(
            !truncated,
            "provider reached the output token limit; the answer is incomplete"
        );
        ensure!(has_text, "provider returned no text");
        if self.json {
            self.write_json(Outcome::Response {
                text: answer,
                usage,
                duration_ms: elapsed.as_millis(),
            })?;
        }
        Ok(())
    }
}

fn stats(usage: Usage) -> String {
    let count = |value: Option<i64>| value.map_or_else(|| "n/a".into(), |n| n.to_string());
    let cached = match (usage.cache_read_input_tokens, usage.input_tokens) {
        (Some(cached), Some(total)) if total > 0 && (0..=total).contains(&cached) => {
            format!("{cached} ({:.1}%)", 100.0 * cached as f64 / total as f64)
        }
        (cached, _) => count(cached),
    };
    format!(
        "Input: {}  Cached: {cached}  Output: {}",
        count(usage.input_tokens),
        count(usage.output_tokens)
    )
}
