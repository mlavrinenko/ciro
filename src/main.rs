mod cli;
mod output;

use std::env;
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use ciro::{Config, Request};

use cli::{Cli, Command, ConfigCommand, RequestArgs};
use output::Output;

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
    if matches!(cli.command, Command::Config(ConfigCommand::Path)) {
        return output.config_path(&default_path()?);
    }
    let config = load_config(cli.config)?;
    match cli.command {
        Command::Config(_) => output.config_check(),
        Command::List(resource) => output.list(resource, &config),
        Command::Dry(args) => output.dry(prepare(&config, args)?),
        Command::Ask { request, stats } => {
            let request = prepare(&config, request)?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(output.ask(request, stats))
        }
    }
}

fn default_path() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("could not resolve user config directory")?
        .join("ciro/config.yaml"))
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
    let text = fs::read_to_string(&path).with_context(|| {
        if use_default {
            format!(
                "could not read the default config at {}; create it or pass --config PATH",
                path.display()
            )
        } else {
            format!("failed to read {}", path.display())
        }
    })?;
    Config::parse(&text).with_context(|| format!("invalid configuration in {}", path.display()))
}

fn prepare(config: &Config, args: RequestArgs) -> Result<Request<'_>> {
    let target = config.select(&args.profile, args.prompt.as_deref())?;
    let question = match args.question_file {
        Some(path) => fs::read_to_string(&path)
            .with_context(|| format!("failed to read question file {}", path.display()))?
            .trim_end()
            .to_owned(),
        None => args.question.unwrap_or_default(),
    };
    let mut context = String::new();
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        stdin
            .lock()
            .read_to_string(&mut context)
            .context("failed to read stdin")?;
    }
    Ok(target.prepare(context, &question)?)
}
