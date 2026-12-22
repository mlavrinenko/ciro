mod config;
mod limits;
#[cfg(test)]
mod schema;

use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use config::Config;
use futures::TryStreamExt;
use oi_kit_providers::base::MessageStream;
use oi_kit_providers::conversation::{message::Message, token_usage::Usage};
use oi_kit_providers::model::ModelConfig;

/// Send one completion request using piped stdin as context.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Target as [prompt@]profile.
    #[arg(required_unless_present_any = ["check_config", "config_path"])]
    target: Option<String>,

    /// Literal question. Optional with a system prompt and piped context.
    question: Option<String>,

    /// Read the question from a UTF-8 file instead.
    #[arg(short = 'f', long, value_name = "PATH", conflicts_with = "question")]
    prompt_file: Option<PathBuf>,

    /// Read only this YAML or JSON config, overriding CIRO_CONFIG and user config.
    #[arg(short, long, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Print the default user config path without reading the file.
    #[arg(long, exclusive = true)]
    config_path: bool,

    /// Validate the configuration offline and exit.
    #[arg(long, conflicts_with_all = ["target", "question", "prompt_file", "stats"])]
    check_config: bool,

    /// Validate the request offline without loading credentials or sending it.
    #[arg(long, conflicts_with = "check_config")]
    dry: bool,

    /// Print usage and elapsed time to stderr, or local token estimates with --dry.
    #[arg(long)]
    stats: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if cli.config_path {
        println!("{}", Config::default_path()?.display());
        return Ok(());
    }
    let config = Config::load(cli.config)?;
    let Some(target) = cli.target else {
        return Ok(());
    };
    let (profile, system) = config.resolve(&target)?;
    let question = match cli.prompt_file {
        Some(path) => read_file(&path)?.trim_end().to_owned(),
        None => cli.question.unwrap_or_default(),
    };
    ensure!(
        !question.trim().is_empty() || !system.trim().is_empty(),
        "provide a question, --prompt-file, or a system prompt"
    );
    let mut model = profile.model.clone();
    let text = user_message(&mut model, system, &read_context()?, &question);
    ensure!(
        !text.trim().is_empty(),
        "provide a question or pipe context on stdin"
    );
    let preview = cli.dry && cli.stats;
    if preview || profile.limits.requires_estimate() {
        let estimate = profile.limits.estimate(system, &text, model.max_tokens);
        if preview {
            eprintln!("Dry run: {target} ({})\n{estimate}", model.model_name);
        }
        estimate.check()?;
    }
    if cli.dry {
        return Ok(());
    }
    let provider = config.provider(&profile.provider)?;
    let messages = [Message::user().with_text(text)];

    let start = Instant::now();
    let stream = provider.stream(&model, system, &messages, &[]).await?;
    write_response(stream, cli.stats, start).await
}

fn user_message(model: &mut ModelConfig, system: &str, context: &str, question: &str) -> String {
    let mut prefix = if context.trim().is_empty() {
        String::new()
    } else {
        format!("<context>\n{context}\n</context>\n\n")
    };
    if let Some(params) = &mut model.request_params {
        for value in params
            .values_mut()
            .filter(|v| v.as_str() == Some("{cache_key}"))
        {
            let mut hash = blake3::Hasher::new();
            for part in [model.model_name.as_str(), system, &prefix] {
                hash.update(&(part.len() as u64).to_le_bytes());
                hash.update(part.as_bytes());
            }
            *value = hash.finalize().to_hex().to_string().into();
        }
    }
    prefix.push_str(question);
    prefix
}

async fn write_response(mut stream: MessageStream, show_stats: bool, start: Instant) -> Result<()> {
    let mut stdout = io::stdout().lock();
    let mut usage = Usage::default();
    let mut wrote_text = false;
    let mut truncated = false;
    while let Some((message, report)) = stream.try_next().await? {
        if let Some(report) = report {
            usage = report.usage;
        }
        if let Some(message) = message {
            truncated |= message.metadata.output_token_limit_reached;
            let text = message.as_concat_text();
            if !text.is_empty() {
                stdout.write_all(text.as_bytes())?;
                stdout.flush()?;
                wrote_text = true;
            }
        }
    }
    if show_stats {
        if wrote_text && stdout.is_terminal() && io::stderr().is_terminal() {
            eprintln!();
        }
        eprintln!(
            "{}  Duration: {:.2}s",
            stats(usage),
            start.elapsed().as_secs_f64()
        );
    }
    ensure!(
        !truncated,
        "provider reached the output token limit; the answer is incomplete"
    );
    ensure!(wrote_text, "provider returned no text");
    Ok(())
}

fn stats(usage: Usage) -> String {
    let count = |value: Option<i64>| value.map_or_else(|| "n/a".into(), |n| n.to_string());
    let cached = match (usage.cache_read_input_tokens, usage.input_tokens) {
        (Some(cached), Some(total)) if total > 0 => {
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

fn read_file(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))
}

fn read_context() -> Result<String> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Ok(String::new());
    }
    io::read_to_string(stdin.lock()).context("failed to read stdin")
}
