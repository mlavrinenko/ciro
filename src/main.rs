mod config;
mod limits;
mod output;
#[cfg(test)]
mod schema;

use std::cell::LazyCell;
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use config::Config;
use oi_kit_providers::conversation::message::Message;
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

    /// Read the question from a UTF-8 file, trimming trailing whitespace.
    #[arg(short = 'f', long, value_name = "PATH", conflicts_with = "question")]
    prompt_file: Option<PathBuf>,

    /// Read YAML or JSON from PATH instead of inline CIRO_CONFIG or the user config.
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

    /// Write one JSON object on success: the complete answer or a --dry estimate.
    #[arg(long, conflicts_with = "check_config")]
    json: bool,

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
    if cli.check_config {
        return Ok(());
    }
    let target = cli.target.context("missing target")?;
    let (profile, system) = config.resolve(&target)?;
    let question = match cli.prompt_file {
        Some(path) => read_file(&path)?.trim_end().to_owned(),
        None => cli.question.unwrap_or_default(),
    };
    let mut text = read_context_prefix()?;
    ensure!(
        !question.trim().is_empty() || (!system.trim().is_empty() && !text.is_empty()),
        "provide a question (argument or --prompt-file), or pipe context on stdin with a system prompt"
    );
    let mut model = profile.model.clone();
    set_cache_key(&mut model, system, &text);
    text.push_str(&question);
    let output = output::Output {
        target: &target,
        profile,
        json: cli.json,
        stats: cli.stats,
    };
    if profile.limits.requires_estimate() || (cli.dry && (cli.stats || cli.json)) {
        let estimate = profile.limits.estimate(system, &text, model.max_tokens)?;
        if cli.dry {
            return output.preview(estimate);
        }
        estimate.check()?;
    }
    if cli.dry {
        return Ok(());
    }
    let provider = config.provider(&profile.provider)?;
    let messages = [Message::user().with_text(text)];

    let start = Instant::now();
    let stream = provider
        .stream(&model, system, &messages, &[])
        .await
        .with_context(|| format!("failed to start request to provider '{}'", profile.provider))?;
    output.respond(stream, start).await
}

fn set_cache_key(model: &mut ModelConfig, system: &str, prefix: &str) {
    let Some(params) = &mut model.request_params else {
        return;
    };
    let key = LazyCell::new(|| {
        let mut hash = blake3::Hasher::new();
        for part in [model.model_name.as_str(), system, prefix] {
            hash.update(&(part.len() as u64).to_le_bytes());
            hash.update(part.as_bytes());
        }
        hash.finalize().to_hex()
    });
    for value in params.values_mut() {
        if value.as_str() == Some("{cache_key}") {
            *value = key.as_str().into();
        }
    }
}

fn read_file(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))
}

fn read_context_prefix() -> Result<String> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Ok(String::new());
    }
    let mut text = String::from("<context>\n");
    let start = text.len();
    stdin
        .lock()
        .read_to_string(&mut text)
        .context("failed to read stdin")?;
    if text[start..].trim().is_empty() {
        return Ok(String::new());
    }
    text.push_str("\n</context>\n\n");
    Ok(text)
}
