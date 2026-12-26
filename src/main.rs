mod cli;
mod output;

use std::env;
use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use ciro::{Config, Error};

use cli::Cli;
use output::Output;

const BUNDLED_CONFIG: &str = include_str!("../res/config.yaml");

fn main() -> ExitCode {
    let cli = Cli::read();
    let output = Output { json: cli.json };
    match run(cli, &output) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            output.error(&error);
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli, output: &Output) -> Result<()> {
    if let Some(path) = cli.install.as_ref() {
        return install(path.as_deref(), cli.dry, output);
    }
    let question = cli.question();
    if question.trim().is_empty() {
        return Err(Error::MissingQuestion.into());
    }
    let config = load_config(cli.config)?;
    let target = config.select(cli.model.as_deref())?;
    let mut request = target.prepare(read_context(cli.files)?, &question)?;
    if let Some(path) = cli.schema {
        let schema = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        request = request.with_schema(&schema)?;
    }
    if cli.dry {
        return output.dry(request);
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(output.ask(request, cli.stats))
}

fn default_path() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("could not resolve user config directory")?
        .join("ciro/config.yaml"))
}

fn install(path: Option<&Path>, dry: bool, output: &Output) -> Result<()> {
    let path = match path {
        Some(path) => path.to_owned(),
        None => default_path()?,
    };
    if path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("config already exists at {}", path.display()),
        )
        .into());
    }
    if dry {
        return output.install(&path, true);
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .with_context(|| format!("failed to write {}", path.display()))?;
    file.write_all(BUNDLED_CONFIG.as_bytes())
        .context("failed to write config")?;
    output.install(&path, false)
}

fn load_config(path: Option<PathBuf>) -> Result<Config> {
    let use_default = path.is_none();
    let path = match path {
        Some(path) => path,
        None => match env::var("CIRO_CONFIG") {
            Ok(text) => {
                return Config::parse(&text)
                    .context("invalid CIRO_CONFIG (expected inline YAML or JSON)");
            }
            Err(env::VarError::NotPresent) => default_path()?,
            Err(env::VarError::NotUnicode(_)) => bail!("CIRO_CONFIG is not valid UTF-8"),
        },
    };
    let text = match fs::read_to_string(&path) {
        Err(e) if use_default && e.kind() == io::ErrorKind::NotFound => {
            return Err(io::Error::new(
                e.kind(),
                format!(
                    "no config at {}; run 'ciro --install' to create it",
                    path.display()
                ),
            )
            .into());
        }
        result => result.with_context(|| format!("failed to read {}", path.display()))?,
    };
    Config::parse(&text).with_context(|| format!("invalid configuration in {}", path.display()))
}

fn read_context(mut files: Vec<String>) -> Result<String> {
    let mut context = String::new();
    let stdin = io::stdin();
    let implicit = files.is_empty();
    if implicit && !stdin.is_terminal() {
        files.push("-".into());
    }
    for path in files {
        let label = if path == "-" { "/dev/stdin" } else { &path };
        let escaped = label
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        context.push_str(&format!("<file path=\"{escaped}\">\n"));
        let start = context.len();
        if path == "-" {
            stdin
                .lock()
                .read_to_string(&mut context)
                .context("failed to read stdin")?;
        } else {
            fs::File::open(&path)
                .and_then(|mut file| file.read_to_string(&mut context))
                .with_context(|| format!("failed to read {path}"))?;
        }
        if implicit && context[start..].trim().is_empty() {
            context.clear();
            break;
        }
        context.push_str("\n</file>\n");
    }
    Ok(context)
}
