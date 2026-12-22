use std::path::PathBuf;

use clap::{Args, CommandFactory, Parser, Subcommand, error::ErrorKind};
use clap_complete::CompleteEnv;

const EXAMPLES: &str = "Examples:
  ciro config check
  ciro list profiles
  git diff | ciro dry savant -p review
  git diff | ciro ask savant -p review --stats
  ciro ask brief 'Summarize this' --json < context.txt";

/// Send one question with optional context from stdin.
#[derive(Parser)]
#[command(version, after_help = EXAMPLES)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,

    /// Read PATH instead of inline CIRO_CONFIG or the default file (see `ciro config path`).
    #[arg(short, long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Write one JSON object (success: stdout, runtime error: stderr). Buffers answers.
    #[arg(long, global = true)]
    pub json: bool,
}

impl Cli {
    pub fn read() -> Self {
        CompleteEnv::with_factory(Self::command)
            .var("CIRO_COMPLETE")
            .complete();
        let cli = Self::parse();
        // Clap checks subcommand conflicts before propagating leading global options.
        if cli.json && matches!(cli.command, Command::Ask { stats: true, .. }) {
            Self::command()
                .error(
                    ErrorKind::ArgumentConflict,
                    "--stats cannot be used with --json; JSON already includes usage and duration",
                )
                .exit();
        }
        cli
    }
}

#[derive(Subcommand)]
pub enum Command {
    /// Send a request and stream the answer to stdout.
    Ask {
        #[command(flatten)]
        request: RequestArgs,
        /// Show token usage and elapsed time on stderr. Conflicts with --json.
        #[arg(long)]
        stats: bool,
    },
    /// Estimate tokens and check budgets offline, without credentials.
    Dry(RequestArgs),
    /// Show configured resources without contacting a provider.
    #[command(subcommand)]
    List(Resource),
    /// Locate or validate the configuration offline.
    #[command(subcommand)]
    Config(ConfigCommand),
}

#[derive(Args)]
pub struct RequestArgs {
    /// Profile to use. See `ciro list profiles`.
    pub profile: String,
    /// Literal question. Optional with a system prompt and piped context.
    pub question: Option<String>,
    /// Replace the profile's system prompt. See `ciro list prompts`.
    #[arg(short, long, value_name = "NAME")]
    pub prompt: Option<String>,
    /// Read the question from a UTF-8 file, trimming trailing whitespace.
    #[arg(short = 'f', long, value_name = "PATH", conflicts_with = "question")]
    pub question_file: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum Resource {
    /// Show models, providers and effective output caps.
    Profiles,
    /// Show named system prompts and their first lines.
    Prompts,
    /// Show connections without credentials or headers.
    Providers,
}

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Print the default user config path without reading the file.
    Path,
    /// Check all providers, profiles, prompts and token limits.
    Check,
}
