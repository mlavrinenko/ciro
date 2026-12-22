//! Serializable reports for clients that need a single, self-contained result.

use oi_kit_providers::conversation::token_usage::Usage;
use serde::Serialize;

use crate::{Error, Estimate, Selection};

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ProfileInfo<'a> {
    pub name: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub max_tokens: Option<i32>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ProviderInfo<'a> {
    pub name: &'a str,
    pub engine: &'a str,
    pub display_name: &'a str,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PromptInfo<'a> {
    pub name: &'a str,
    pub description: &'a str,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Report<'a> {
    Dry {
        #[serde(flatten)]
        selection: Selection<'a>,
        estimate: Estimate<'a>,
    },
    Response {
        #[serde(flatten)]
        selection: Selection<'a>,
        text: String,
        #[cfg_attr(test, schemars(with = "crate::schema::Usage"))]
        usage: Usage,
        duration_ms: u128,
    },
    Profiles {
        profiles: Vec<ProfileInfo<'a>>,
    },
    Providers {
        providers: Vec<ProviderInfo<'a>>,
    },
    Prompts {
        prompts: Vec<PromptInfo<'a>>,
    },
    ConfigPath {
        path: &'a str,
    },
    ConfigCheck {
        valid: bool,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
}

/// Stable identifiers for callers. Human-readable error messages can change.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidConfig,
    IoError,
    UnknownProfile,
    UnknownPrompt,
    MissingQuestion,
    InputLimitExceeded,
    ContextLimitExceeded,
    EstimateFailed,
    ProviderUnavailable,
    RequestFailed,
    StreamFailed,
    OutputLimitReached,
    EmptyResponse,
    OutputFailed,
}

impl From<&Error> for ErrorCode {
    fn from(error: &Error) -> Self {
        match error {
            Error::UnknownProfile(_) => Self::UnknownProfile,
            Error::UnknownPrompt(_) => Self::UnknownPrompt,
            Error::MissingQuestion => Self::MissingQuestion,
            Error::InputLimitExceeded { .. } => Self::InputLimitExceeded,
            Error::ContextLimitExceeded { .. } => Self::ContextLimitExceeded,
            Error::Estimate(_) => Self::EstimateFailed,
            Error::Provider { .. } => Self::ProviderUnavailable,
            Error::Start { .. } => Self::RequestFailed,
            Error::Stream(_) => Self::StreamFailed,
            Error::Truncated(_) => Self::OutputLimitReached,
            Error::Empty(_) => Self::EmptyResponse,
            Error::Output(_) => Self::OutputFailed,
        }
    }
}
