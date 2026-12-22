use std::io::{self, IsTerminal, Write};
use std::path::Path;

use anyhow::{Context, Result};
use ciro::report::{ErrorCode, Report};
use ciro::{Config, Error, Estimate, Request, Selection, Stats};
use comfy_table::{ContentArrangement, Table, presets::NOTHING};
use num_format::{Locale, ToFormattedString};

use crate::cli::Resource;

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
    pub fn config_path(&self, path: &Path) -> Result<()> {
        let path = path.to_string_lossy();
        if self.json {
            return write_json(io::stdout().lock(), Report::ConfigPath { path: &path });
        }
        Ok(writeln!(io::stdout(), "{path}")?)
    }

    pub fn config_check(&self) -> Result<()> {
        if self.json {
            return write_json(io::stdout().lock(), Report::ConfigCheck { valid: true });
        }
        Ok(writeln!(io::stdout(), "Configuration is valid.")?)
    }

    pub fn list(&self, resource: Resource, config: &Config) -> Result<()> {
        let mut table = Table::new();
        table
            .load_preset(NOTHING)
            .set_content_arrangement(ContentArrangement::Dynamic);
        match resource {
            Resource::Profiles => {
                let profiles = config.profiles();
                if self.json {
                    return write_json(io::stdout().lock(), Report::Profiles { profiles });
                }
                table.set_header(["PROFILE", "PROVIDER", "MODEL", "MAX OUTPUT"]);
                for p in profiles {
                    let cap = p
                        .max_tokens
                        .map_or_else(|| "not set".into(), |n| n.to_formatted_string(&Locale::en));
                    table.add_row([p.name, p.provider, p.model, &cap]);
                }
            }
            Resource::Providers => {
                let providers = config.providers();
                if self.json {
                    return write_json(io::stdout().lock(), Report::Providers { providers });
                }
                table.set_header(["PROVIDER", "ENGINE", "NAME"]);
                for p in providers {
                    table.add_row([p.name, p.engine, p.display_name]);
                }
            }
            Resource::Prompts => {
                let prompts = config.prompts();
                if self.json {
                    return write_json(io::stdout().lock(), Report::Prompts { prompts });
                }
                if prompts.is_empty() {
                    return Ok(writeln!(io::stdout(), "No named prompts configured.")?);
                }
                table.set_header(["PROMPT", "DESCRIPTION"]);
                for p in prompts {
                    table.add_row([p.name, p.description]);
                }
            }
        }
        Ok(writeln!(io::stdout(), "{}", table.trim_fmt())?)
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
            );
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
        if show_stats
            && let Ok(stats) | Err(Error::Empty(stats) | Error::Truncated(stats)) = &result
        {
            print_stats(stats);
        }
        result?;
        Ok(())
    }

    pub fn error(&self, error: &anyhow::Error) {
        let domain = error.downcast_ref::<Error>();
        let message = match domain {
            Some(Error::MissingQuestion) => "provide a question (argument or --question-file), or pipe context on stdin with a system prompt".to_owned(),
            Some(Error::UnknownProfile(_)) => format!("{error}. See `ciro list profiles`."),
            Some(Error::UnknownPrompt(_)) => format!("{error}. See `ciro list prompts`."),
            _ => format!("{error:#}"),
        };
        if !self.json {
            eprintln!("error: {message}");
            return;
        }
        let code = match domain {
            Some(error) => ErrorCode::from(error),
            None if error.is::<io::Error>() => ErrorCode::IoError,
            None => ErrorCode::InvalidConfig,
        };
        let _ = write_json(io::stderr().lock(), Report::Error { code, message });
    }
}

fn write_dry_run(
    mut out: impl Write,
    selection: Selection<'_>,
    estimate: &Estimate<'_>,
) -> io::Result<()> {
    let num = |n: usize| n.to_formatted_string(&Locale::en);
    writeln!(out, "Profile          {}", selection.profile)?;
    writeln!(out, "Provider         {}", selection.provider)?;
    writeln!(out, "Model            {}", selection.model)?;
    if let Some(prompt) = selection.prompt {
        writeln!(out, "Prompt           {prompt}")?;
    }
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
