//! Serializable reports for clients that need a single, self-contained result.

use serde::Serialize;

use crate::{Error, Estimate, Selection, Usage};

#[derive(Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Report<'a> {
    Dry {
        #[serde(flatten)]
        selection: Selection<'a>,
        estimate: Estimate,
        /// Assembled user message, including file contents and stdin. Only present on a successful dry run.
        prompt: &'a str,
        /// Model and context digest, or null if no request parameter or header uses "{cache_key}".
        cache_key: Option<String>,
    },
    Response {
        #[serde(flatten)]
        selection: Selection<'a>,
        text: String,
        usage: Usage,
        duration_ms: u128,
    },
    Install {
        path: &'a str,
        dry: bool,
    },
    Error {
        code: ErrorCode,
        message: String,
        /// Present when the request exceeds a local input or context limit.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, schemars(with = "Estimate"))]
        estimate: Option<Estimate>,
        /// Last known token counts for an attempted request. Unreported counts are null.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, schemars(with = "Usage"))]
        usage: Option<Usage>,
        /// Elapsed time for an attempted request.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, schemars(with = "u128"))]
        duration_ms: Option<u128>,
    },
}

/// Stable identifiers for callers. Human-readable error messages can change.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ErrorCode {
    InvalidConfig,
    SchemaUnsupported,
    InvalidSchema,
    InvalidResponse,
    IoError,
    UnknownModel,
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
            Error::SchemaUnsupported(_) => Self::SchemaUnsupported,
            Error::InvalidSchema(_) => Self::InvalidSchema,
            Error::InvalidResponse(..) => Self::InvalidResponse,
            Error::UnknownModel(_) => Self::UnknownModel,
            Error::MissingQuestion => Self::MissingQuestion,
            Error::InputLimitExceeded { .. } => Self::InputLimitExceeded,
            Error::ContextLimitExceeded { .. } => Self::ContextLimitExceeded,
            Error::Estimate(_) => Self::EstimateFailed,
            Error::Provider { .. } => Self::ProviderUnavailable,
            Error::Start { .. } => Self::RequestFailed,
            Error::Stream(..) => Self::StreamFailed,
            Error::Truncated(_) => Self::OutputLimitReached,
            Error::Empty(_) => Self::EmptyResponse,
            Error::Output(..) => Self::OutputFailed,
        }
    }
}
