use std::cell::LazyCell;
use std::time::{Duration, Instant};

use futures::TryStreamExt;
use oi_kit_providers::conversation::{message::Message, token_usage::Usage};
use oi_kit_providers::model::ModelConfig;
use serde::Serialize;

use crate::config::{Connection, Profile};
use crate::{Estimate, Limits};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unknown profile '{0}'")]
    UnknownProfile(String),
    #[error("unknown prompt '{0}'")]
    UnknownPrompt(String),
    #[error("a question or both context and a system prompt are required")]
    MissingQuestion,
    #[error("failed to estimate token usage: {0}")]
    Estimate(#[source] anyhow::Error),
    #[error("estimated input of {input} tokens exceeds input limit {limit}")]
    InputLimitExceeded { input: usize, limit: usize },
    #[error(
        "estimated input {input} plus requested output {output} exceeds context window {limit}"
    )]
    ContextLimitExceeded {
        input: usize,
        output: usize,
        limit: usize,
    },
    #[error("failed to load provider '{name}'")]
    Provider {
        name: String,
        #[source]
        source: anyhow::Error,
    },
    #[error("failed to start request to provider '{name}'")]
    Start {
        name: String,
        #[source]
        source: anyhow::Error,
    },
    #[error("failed to stream provider response")]
    Stream(#[source] anyhow::Error),
    #[error("failed to deliver response text")]
    Output(#[source] anyhow::Error),
    #[error("provider reached the output token limit; the answer is incomplete")]
    Truncated(Stats),
    #[error("provider returned no text")]
    Empty(Stats),
}

/// The selected identifiers, without prompt contents or connection settings.
#[derive(Clone, Copy, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Selection<'a> {
    pub profile: &'a str,
    pub prompt: Option<&'a str>,
    pub provider: &'a str,
    pub model: &'a str,
}

#[derive(Debug)]
pub struct Stats {
    pub usage: Usage,
    pub elapsed: Duration,
}

/// A prepared message. Only [`Request::ask`] resolves credentials and sends it.
pub struct Request<'a> {
    selection: Selection<'a>,
    connection: &'a Connection,
    limits: &'a Limits,
    model: ModelConfig,
    system: &'a str,
    text: String,
}

/// A validated profile and prompt, ready to receive input.
pub struct Target<'a> {
    pub(crate) selection: Selection<'a>,
    pub(crate) profile: &'a Profile,
    pub(crate) connection: &'a Connection,
    pub(crate) system: &'a str,
}

impl<'a> Target<'a> {
    pub fn prepare(&self, mut context: String, question: &str) -> Result<Request<'a>, Error> {
        let system = self.system;
        if context.trim().is_empty() {
            context.clear();
        } else {
            context.insert_str(0, "<context>\n");
            context.push_str("\n</context>\n\n");
        }
        if question.trim().is_empty() && (system.trim().is_empty() || context.is_empty()) {
            return Err(Error::MissingQuestion);
        }
        let mut model = self.profile.model.clone();
        set_cache_key(&mut model, system, &context);
        context.push_str(question);
        Ok(Request {
            selection: self.selection,
            connection: self.connection,
            limits: &self.profile.limits,
            model,
            system,
            text: context,
        })
    }
}

impl<'a> Request<'a> {
    pub fn selection(&self) -> Selection<'a> {
        self.selection
    }

    /// Estimate locally, including for over-budget requests. Call [`Estimate::check`] to validate.
    pub fn estimate(&self) -> Result<Estimate<'a>, Error> {
        self.limits
            .estimate(self.system, &self.text, self.model.max_tokens)
            .map_err(Error::Estimate)
    }

    /// Send once, delivering text as it arrives. A later error can invalidate earlier chunks.
    pub async fn ask(
        self,
        mut on_text: impl FnMut(&str) -> anyhow::Result<()>,
    ) -> Result<Stats, Error> {
        if self.limits.requires_estimate() {
            self.estimate()?.check()?;
        }
        let name = self.selection.provider;
        let provider = self
            .connection
            .connect()
            .map_err(|source| Error::Provider {
                name: name.into(),
                source,
            })?;
        let messages = [Message::user().with_text(self.text)];
        let start = Instant::now();
        let mut stream = provider
            .stream(&self.model, self.system, &messages, &[])
            .await
            .map_err(|source| Error::Start {
                name: name.into(),
                source: source.into(),
            })?;
        let mut usage = Usage::default();
        let mut has_text = false;
        let mut truncated = false;
        while let Some((message, report)) = stream
            .try_next()
            .await
            .map_err(|e| Error::Stream(e.into()))?
        {
            if let Some(report) = report {
                usage = report.usage;
            }
            if let Some(message) = message {
                truncated |= message.metadata.output_token_limit_reached;
                let text = message.as_concat_text();
                if !text.is_empty() {
                    has_text |= !text.trim().is_empty();
                    on_text(&text).map_err(Error::Output)?;
                }
            }
        }
        let stats = Stats {
            usage,
            elapsed: start.elapsed(),
        };
        if truncated {
            return Err(Error::Truncated(stats));
        }
        if !has_text {
            return Err(Error::Empty(stats));
        }
        Ok(stats)
    }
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
