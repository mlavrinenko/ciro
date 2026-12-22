use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Parser;
use futures::TryStreamExt;
use oi_kit_providers::base::{MessageStream, Provider};
use oi_kit_providers::conversation::message::Message;
use oi_kit_providers::declarative::{EnvKeyResolver, from_json};
use oi_kit_providers::model::ModelConfig;
use serde::Deserialize;

/// Send one completion request using piped stdin as context.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Target as `[prompt@]profile`.
    #[arg(value_name = "TARGET")]
    target: String,

    /// Prompt text, or a path to a file containing the prompt.
    prompt: String,
}

#[derive(Deserialize)]
struct Profile {
    provider: String,
    model: String,
    system: Option<String>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let Cli { target, prompt } = Cli::parse();
    let config_dir = config_dir()?;
    let (prompt_name, profile_name) = match target.split_once('@') {
        Some((prompt, profile)) => (Some(prompt), profile),
        None => (None, target.as_str()),
    };
    ensure!(!profile_name.is_empty(), "profile name must not be empty");
    ensure!(prompt_name != Some(""), "prompt name must not be empty");

    let profile = load_profile(&config_dir, profile_name)?;
    let provider = load_provider(&config_dir, &profile.provider)?;
    let model = ModelConfig::new(&profile.model);
    let system = match prompt_name {
        Some(name) => load_prompt(&config_dir, name)?,
        None => profile.system.unwrap_or_default(),
    };
    let context = read_context()?;
    let prompt = match Path::new(&prompt).is_file() {
        true => read_file(Path::new(&prompt))?.trim_end().to_owned(),
        false => prompt,
    };
    let user_text = build_user_message(&prompt, &context);
    let messages = [Message::user().with_text(user_text)];

    let stream = provider.stream(&model, &system, &messages, &[]).await?;
    write_response(stream).await?;

    Ok(())
}

async fn write_response(mut stream: MessageStream) -> Result<()> {
    let mut stdout = io::stdout().lock();
    while let Some((message, _usage)) = stream.try_next().await? {
        if let Some(message) = message {
            write_message(&mut stdout, &message)?;
        }
    }
    Ok(())
}

fn write_message(stdout: &mut impl Write, message: &Message) -> Result<()> {
    let text = message.as_concat_text();
    if text.is_empty() {
        return Ok(());
    }
    stdout.write_all(text.as_bytes())?;
    stdout.flush()?;
    Ok(())
}

fn config_dir() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("could not resolve user config directory")?
        .join("ciro"))
}

fn config_path(config_dir: &Path, kind: &str, name: &str, ext: &str) -> PathBuf {
    config_dir.join(kind).join(format!("{name}.{ext}"))
}

fn read_file(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))
}

fn load_profile(config_dir: &Path, name: &str) -> Result<Profile> {
    let path = config_path(config_dir, "profile", name, "json");
    serde_json::from_str(&read_file(&path)?)
        .with_context(|| format!("failed to parse {}", path.display()))
}

fn load_prompt(config_dir: &Path, name: &str) -> Result<String> {
    read_file(&config_path(config_dir, "prompts", name, "md"))
}

fn load_provider(config_dir: &Path, name: &str) -> Result<Box<dyn Provider>> {
    let path = config_path(config_dir, "providers", name, "json");
    from_json(&read_file(&path)?, None, EnvKeyResolver)
        .with_context(|| format!("failed to load provider {}", path.display()))
}

fn read_context() -> Result<String> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Ok(String::new());
    }
    io::read_to_string(stdin.lock()).context("failed to read stdin")
}

fn build_user_message(prompt: &str, context: &str) -> String {
    match context.trim() {
        "" => prompt.to_owned(),
        context => format!("{prompt}\n\n<context>\n{context}\n</context>"),
    }
}
