use std::collections::HashMap;
use std::time::{Duration, Instant};

use futures::TryStreamExt;
use oi_kit_providers::conversation::{message::Message, token_usage::Usage as ProviderUsage};

use serde::Serialize;

use crate::Estimate;
use crate::config::{Connection, Model, schema_slots};

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("provider '{0}' has no schema_request_params configured for --schema")]
    SchemaUnsupported(String),
    #[error("invalid JSON schema: {0}")]
    InvalidSchema(String),
    #[error("response does not match JSON schema: {0}")]
    InvalidResponse(String, Stats),
    #[error("unknown model '{0}'")]
    UnknownModel(String),
    #[error("provide a non-empty question as one argument or after --")]
    MissingQuestion,
    #[error("failed to estimate token usage: {0}")]
    Estimate(#[source] anyhow::Error),
    #[error(
        "estimated input of {} tokens exceeds input limit {limit}",
        .estimate.budgeted_input_tokens
    )]
    InputLimitExceeded { estimate: Estimate, limit: usize },
    #[error(
        "estimated input {} plus requested output {} exceeds context window {limit}",
        .estimate.budgeted_input_tokens, .estimate.max_tokens.unwrap_or_default()
    )]
    ContextLimitExceeded { estimate: Estimate, limit: usize },
    #[error("failed to load provider '{name}'")]
    Provider {
        name: String,
        #[source]
        source: anyhow::Error,
    },
    #[error("failed to start request to provider '{name}'")]
    Start {
        name: String,
        elapsed: Duration,
        #[source]
        source: anyhow::Error,
    },
    #[error("failed to stream provider response")]
    Stream(#[source] anyhow::Error, Stats),
    #[error("failed to deliver response text")]
    Output(#[source] anyhow::Error, Stats),
    #[error("provider reached the output token limit; the answer is incomplete")]
    Truncated(Stats),
    #[error("provider returned no text")]
    Empty(Stats),
}

impl Error {
    /// Elapsed time and any reported token counts once a request has been attempted.
    pub fn stats(&self) -> Option<Stats> {
        match self {
            Self::Start { elapsed, .. } => Some(Stats {
                usage: Usage::default(),
                elapsed: *elapsed,
            }),
            Self::Stream(_, stats)
            | Self::Output(_, stats)
            | Self::InvalidResponse(_, stats)
            | Self::Truncated(stats)
            | Self::Empty(stats) => Some(*stats),
            _ => None,
        }
    }
}

/// The selected identifiers, without prompt contents or connection settings.
#[derive(Clone, Copy, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Selection<'a> {
    pub alias: Option<&'a str>,
    pub provider: &'a str,
    pub model: &'a str,
}

/// Provider-reported token counts. Missing counts are null, not zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Usage {
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub total_tokens: Option<i64>,
    pub cache_read_input_tokens: Option<i64>,
    pub cache_write_input_tokens: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct Stats {
    pub usage: Usage,
    pub elapsed: Duration,
}

const CACHE_KEY: &str = "{cache_key}";

/// A prepared message. Only [`Request::ask`] resolves credentials and sends it.
pub struct Request<'a> {
    target: Target<'a>,
    text: String,
    prefix_len: usize,
    structured: Option<StructuredOutput>,
}

struct StructuredOutput {
    params: HashMap<String, serde_json::Value>,
    validator: jsonschema::Validator,
}

/// A selected model and connection, ready to receive input.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    pub(crate) selection: Selection<'a>,
    pub(crate) model: &'a Model,
    pub(crate) connection: &'a Connection,
}

impl<'a> Target<'a> {
    pub fn prepare(self, mut context: String, question: &str) -> Result<Request<'a>, Error> {
        if question.trim().is_empty() {
            return Err(Error::MissingQuestion);
        }
        if context.trim().is_empty() {
            context.clear();
        } else {
            context.insert_str(0, "<context>\n");
            if !context.ends_with('\n') {
                context.push('\n');
            }
            context.push_str("</context>\n\n");
        }
        let prefix_len = context.len();
        context.push_str(question);
        Ok(Request {
            target: self,
            text: context,
            prefix_len,
            structured: None,
        })
    }
}

impl<'a> Request<'a> {
    pub fn selection(&self) -> Selection<'a> {
        self.target.selection
    }

    /// The exact user message before provider-specific encoding.
    pub fn prompt(&self) -> &str {
        &self.text
    }

    /// Compute the key only if the effective request uses it. The question is not hashed.
    pub fn cache_key(&self) -> Option<String> {
        let model = &self.target.model.config;
        let in_headers = model
            .request_headers
            .iter()
            .flatten()
            .any(|(_, v)| v == CACHE_KEY);
        let in_params = model.request_params.iter().flatten().any(|(name, v)| {
            v == CACHE_KEY
                && !self
                    .structured
                    .as_ref()
                    .is_some_and(|s| s.params.contains_key(name))
        });
        if !in_headers && !in_params {
            return None;
        }
        let mut hash = blake3::Hasher::new();
        for part in [model.model_name.as_str(), &self.text[..self.prefix_len]] {
            hash.update(&(part.len() as u64).to_le_bytes());
            hash.update(part.as_bytes());
        }
        Some(hash.finalize().to_hex().to_string())
    }

    /// Compile a JSON Schema offline and bind it to the provider's request template.
    pub fn with_schema(mut self, json: &str) -> Result<Self, Error> {
        let mut params = self
            .target
            .connection
            .schema_request_params
            .clone()
            .ok_or_else(|| Error::SchemaUnsupported(self.selection().provider.into()))?;
        let schema = serde_json::from_str(json).map_err(|e| Error::InvalidSchema(e.to_string()))?;
        let validator =
            jsonschema::validator_for(&schema).map_err(|e| Error::InvalidSchema(e.to_string()))?;
        for value in params.values_mut() {
            schema_slots(value, &mut |slot| *slot = schema.clone());
        }
        self.structured = Some(StructuredOutput { params, validator });
        Ok(self)
    }

    /// Estimate locally, including for over-budget requests. Call [`Estimate::check`] to validate.
    pub fn estimate(&self) -> Result<Estimate, Error> {
        let model = self.target.model;
        let params = self
            .structured
            .as_ref()
            .map(|s| serde_json::to_string(&s.params).expect("JSON values serialize"));
        model
            .limits
            .estimate_with_params(&self.text, model.config.max_tokens, params.as_deref())
            .map_err(Error::Estimate)
    }

    /// Stream plain text as it arrives. With a schema, deliver only the complete validated answer.
    pub async fn ask(
        self,
        mut on_text: impl FnMut(&str) -> anyhow::Result<()>,
    ) -> Result<Stats, Error> {
        let target = self.target;
        if target.model.limits.requires_estimate() {
            self.estimate()?.check()?;
        }
        let name = target.selection.provider;
        let provider = target
            .connection
            .connect()
            .map_err(|source| Error::Provider {
                name: name.into(),
                source,
            })?;
        let mut model = target.model.config.clone();
        if let Some(key) = self.cache_key() {
            for (_, value) in model.request_params.iter_mut().flatten() {
                if value == CACHE_KEY {
                    *value = key.as_str().into();
                }
            }
            for (_, value) in model.request_headers.iter_mut().flatten() {
                if value == CACHE_KEY {
                    value.clone_from(&key);
                }
            }
        }
        let mut answer = String::new();
        let validator = if let Some(structured) = self.structured {
            model = model.with_merged_request_params(structured.params);
            Some(structured.validator)
        } else {
            None
        };
        let messages = [Message::user().with_text(self.text)];
        let start = Instant::now();
        let mut stream = provider
            .stream(&model, "", &messages, &[])
            .await
            .map_err(|source| Error::Start {
                name: name.into(),
                elapsed: start.elapsed(),
                source: source.into(),
            })?;
        let stats = |usage| Stats {
            usage,
            elapsed: start.elapsed(),
        };
        let mut usage = Usage::default();
        let mut has_text = false;
        let mut truncated = false;
        while let Some((message, report)) = stream
            .try_next()
            .await
            .map_err(|e| Error::Stream(e.into(), stats(usage)))?
        {
            if let Some(report) = report {
                usage.update(report.usage.into());
            }
            if let Some(message) = message {
                truncated |= message.metadata.output_token_limit_reached;
                let text = message.as_concat_text();
                if !text.is_empty() {
                    has_text |= !text.trim().is_empty();
                    if validator.is_some() {
                        answer.push_str(&text);
                    } else {
                        on_text(&text).map_err(|e| Error::Output(e, stats(usage)))?;
                    }
                }
            }
        }
        let stats = stats(usage);
        if truncated {
            return Err(Error::Truncated(stats));
        }
        if !has_text {
            return Err(Error::Empty(stats));
        }
        if let Some(validator) = validator {
            let value = serde_json::from_str(&answer)
                .map_err(|e| Error::InvalidResponse(e.to_string(), stats))?;
            validator
                .validate(&value)
                .map_err(|e| Error::InvalidResponse(e.masked().to_string(), stats))?;
            on_text(&answer).map_err(|e| Error::Output(e, stats))?;
        }
        Ok(stats)
    }
}

impl Usage {
    // Stream updates are snapshots, not deltas, and can omit previously reported counters.
    fn update(&mut self, latest: Self) {
        self.input_tokens = latest.input_tokens.or(self.input_tokens);
        self.output_tokens = latest.output_tokens.or(self.output_tokens);
        self.total_tokens = latest.total_tokens.or(self.total_tokens);
        self.cache_read_input_tokens = latest
            .cache_read_input_tokens
            .or(self.cache_read_input_tokens);
        self.cache_write_input_tokens = latest
            .cache_write_input_tokens
            .or(self.cache_write_input_tokens);
    }
}

impl From<ProviderUsage> for Usage {
    fn from(usage: ProviderUsage) -> Self {
        Self {
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            total_tokens: usage.total_tokens,
            cache_read_input_tokens: usage.cache_read_input_tokens,
            cache_write_input_tokens: usage.cache_write_input_tokens,
        }
    }
}
