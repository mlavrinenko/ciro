use std::path::PathBuf;

use clap::{CommandFactory, Parser, error::ErrorKind};
use clap_complete::CompleteEnv;

const EXAMPLES: &str = "Examples:
  ciro -- why is the sky blue?
  git show HEAD | ciro -m deepseek/deepseek-flash 'Review the last commit for performance regressions'
  cat Cargo.toml | ciro README.md - LICENSE -- Proofread it
  ciro --dry README.md 'Summarize this'
  ciro --install
  ciro --install /tmp/ciro.yaml

With no arguments, print this help.";

/// Ask one question with optional UTF-8 files or piped stdin as context.
#[derive(Parser)]
#[command(version, after_help = EXAMPLES, override_usage = "ciro [OPTIONS] [FILE ...] QUESTION\n       ciro [OPTIONS] [FILE ...] -- WORDS...")]
pub struct Cli {
    /// Read PATH instead of inline CIRO_CONFIG, the user file or bundled defaults.
    #[arg(short, long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Select a provider/model or an alias instead of the configured default.
    #[arg(short, long, value_name = "MODEL")]
    pub model: Option<String>,

    /// Request JSON matching FILE's JSON Schema. Buffer and validate before writing.
    #[arg(long, value_name = "FILE", conflicts_with = "install")]
    pub schema: Option<PathBuf>,

    /// Estimate tokens and check budgets offline. With --json, include the full prompt and cache key.
    #[arg(long)]
    pub dry: bool,

    /// Save the bundled config to the user config path or PATH.
    #[arg(
        long,
        value_name = "PATH",
        num_args = 0..=1,
        conflicts_with_all = ["config", "model", "stats", "files", "words"]
    )]
    pub install: Option<Option<PathBuf>>,

    /// Show token usage and elapsed time on stderr.
    #[arg(long, conflicts_with_all = ["json", "dry"])]
    pub stats: bool,

    /// Write one JSON object (success: stdout, runtime error: stderr). Buffers answers.
    #[arg(long)]
    pub json: bool,

    /// Context files, then a literal question unless using --. Use - for stdin among files.
    #[arg(value_name = "FILE")]
    pub files: Vec<String>,

    /// Join all words after -- into the question, including anything resembling an option.
    #[arg(last = true, value_name = "WORDS")]
    words: Vec<String>,
}

impl Cli {
    pub fn read() -> Self {
        CompleteEnv::with_factory(Self::command)
            .var("CIRO_COMPLETE")
            .complete();
        if std::env::args_os().len() == 1 {
            let mut command = Self::command();
            command.print_help().expect("failed to print help");
            std::process::exit(0);
        }
        let mut cli = Self::parse();
        // An empty `--` must not turn the last file into a question.
        if cli.words.is_empty() {
            if std::env::args_os().any(|arg| arg == "--") {
                cli.words.push(String::new());
            } else if cli.files.last().is_some_and(|last| last != "-") {
                cli.words.extend(cli.files.pop());
            }
        }
        if cli.files.iter().filter(|s| *s == "-").count() > 1 {
            Self::command()
                .error(
                    ErrorKind::ArgumentConflict,
                    "stdin (-) can only be used once",
                )
                .exit();
        }
        cli
    }

    pub fn question(&self) -> String {
        self.words.join(" ")
    }
}
