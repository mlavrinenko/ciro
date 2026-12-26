use std::io::{self, IsTerminal, Write};
use std::path::Path;

use anyhow::{Context, Result};
use ciro::report::{ErrorCode, Report};
use ciro::{Error, Estimate, Request, Selection, Stats};
use num_format::{Locale, ToFormattedString};

pub struct Output {
    pub json: bool,
}

fn write_json(mut writer: impl Write, report: Report<'_>) -> Result<()> {
    serde_json::to_writer(&mut writer, &report).map_err(io::Error::from)?;
    writeln!(writer)?;
    writer.flush()?;
    Ok(())
}

impl Output {
    pub fn install(&self, path: &Path, dry: bool) -> Result<()> {
        let path = path.to_string_lossy();
        if self.json {
            return write_json(io::stdout().lock(), Report::Install { path: &path, dry });
        }
        let verb = if dry {
            "Would install config to"
        } else {
            "Installed config to"
        };
        Ok(writeln!(io::stdout(), "{verb} {path}")?)
    }

    pub fn dry(&self, request: Request<'_>) -> Result<()> {
        let selection = request.selection();
        let estimate = request.estimate()?;
        if !self.json {
            write_dry_run(io::stdout().lock(), selection, &estimate)?;
        }
        estimate.check()?;
        if self.json {
            return write_json(
                io::stdout().lock(),
                Report::Dry {
                    selection,
                    estimate,
                    prompt: request.prompt(),
                    cache_key: request.cache_key(),
                },
            );
        }
        Ok(())
    }

    pub async fn ask(&self, request: Request<'_>, show_stats: bool) -> Result<()> {
        let selection = request.selection();
        if self.json {
            let mut answer = String::new();
            let stats = request
                .ask(|text| {
                    answer.push_str(text);
                    Ok(())
                })
                .await?;
            return write_json(
                io::stdout().lock(),
                Report::Response {
                    selection,
                    text: answer,
                    usage: stats.usage,
                    duration_ms: stats.elapsed.as_millis(),
                },
            )
            .map_err(|e| Error::Output(e, stats).into());
        }

        let mut stdout = io::stdout();
        let mut needs_newline = false;
        let result = request
            .ask(|text| {
                needs_newline = !text.ends_with('\n');
                stdout
                    .write_all(text.as_bytes())
                    .context("failed to write response to stdout")?;
                stdout.flush().context("failed to flush stdout")
            })
            .await;
        if needs_newline && stdout.is_terminal() {
            writeln!(stdout)?;
        }
        if show_stats {
            let stats = match &result {
                Ok(stats) => Some(*stats),
                Err(error) => error.stats(),
            };
            if let Some(stats) = stats {
                print_stats(&stats);
            }
        }
        result?;
        Ok(())
    }

    pub fn error(&self, error: &anyhow::Error) {
        let domain = error.downcast_ref::<Error>();
        let message = format!("{error:#}");
        if !self.json {
            eprintln!("error: {message}");
            return;
        }
        let code = match domain {
            Some(error) => ErrorCode::from(error),
            None if error.is::<io::Error>() => ErrorCode::IoError,
            None => ErrorCode::InvalidConfig,
        };
        let estimate = match domain {
            Some(
                Error::InputLimitExceeded { estimate, .. }
                | Error::ContextLimitExceeded { estimate, .. },
            ) => Some(*estimate),
            _ => None,
        };
        let stats = domain.and_then(Error::stats);
        let _ = write_json(
            io::stderr().lock(),
            Report::Error {
                code,
                message,
                estimate,
                usage: stats.map(|s| s.usage),
                duration_ms: stats.map(|s| s.elapsed.as_millis()),
            },
        );
    }
}

fn write_dry_run(
    mut out: impl Write,
    selection: Selection<'_>,
    estimate: &Estimate,
) -> io::Result<()> {
    let num = |n: usize| n.to_formatted_string(&Locale::en);
    if let Some(alias) = selection.alias {
        writeln!(out, "Alias            {alias}")?;
    }
    writeln!(out, "Provider         {}", selection.provider)?;
    writeln!(out, "Model            {}", selection.model)?;
    writeln!(out, "\nEstimated input  {}", num(estimate.input_tokens))?;
    let margin = estimate.limits.margin_percent;
    if margin != 0 {
        let budgeted = num(estimate.budgeted_input_tokens);
        writeln!(out, "Budgeted input   {budgeted} ({margin}% margin)")?;
    }
    if let Some(limit) = estimate.limits.input {
        writeln!(out, "Input limit      {}", num(limit))?;
    }
    let cap = estimate
        .max_tokens
        .map_or_else(|| "not set (no tokens reserved)".into(), num);
    writeln!(out, "Output cap       {cap}")?;
    if let Some(limit) = estimate.limits.context {
        let total = estimate.total();
        let percent = 100.0 * total as f64 / limit as f64;
        let balance = if total > limit { "over" } else { "remaining" };
        let delta = total.abs_diff(limit);
        let unit = if delta == 1 { "token" } else { "tokens" };
        return writeln!(
            out,
            "Context          {} / {} ({percent:.1}%), {} {unit} {balance}",
            num(total),
            num(limit),
            num(delta)
        );
    }
    Ok(())
}

fn print_stats(stats: &Stats) {
    let usage = stats.usage;
    let count = |value: Option<i64>| value.map_or_else(|| "n/a".into(), |n| n.to_string());
    let cached = match (usage.cache_read_input_tokens, usage.input_tokens) {
        (Some(cached), Some(total)) if total > 0 && (0..=total).contains(&cached) => {
            format!("{cached} ({:.1}%)", 100.0 * cached as f64 / total as f64)
        }
        (cached, _) => count(cached),
    };
    eprintln!(
        "Input: {}  Cached: {cached}  Output: {}  Duration: {:.2}s",
        count(usage.input_tokens),
        count(usage.output_tokens),
        stats.elapsed.as_secs_f64()
    );
}
