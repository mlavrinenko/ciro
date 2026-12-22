use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};
use oi_kit_providers::base::Provider;
use oi_kit_providers::declarative::{EnvKeyResolver, deserialize_provider_config, from_json};
use oi_kit_providers::model::ModelConfig;
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Map, Value};

use crate::limits::Limits;
use crate::report::{ProfileInfo, PromptInfo, ProviderInfo};
use crate::{Error, Request, Selection, Target};

/// Validated configuration. Parsing does not resolve credentials or contact providers.
pub struct Config(Definitions);

/// One self-contained ciro configuration, in YAML or JSON.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(rename = "Config"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Definitions {
    #[serde(rename = "$schema")]
    _schema: Option<String>,
    /// Named connections. Models and model-specific parameters belong to profiles.
    #[cfg_attr(test, schemars(with = "BTreeMap<String, crate::schema::Provider>"))]
    providers: BTreeMap<String, Connection>,
    /// Profiles available to `ciro ask` and `ciro dry`.
    profiles: BTreeMap<String, Profile>,
    /// Named system prompts selected with `--prompt`.
    #[serde(default)]
    prompts: BTreeMap<String, String>,
}

// Keep upstream fields intact: its defaults depend on which keys were explicitly set.
#[derive(Deserialize, Serialize)]
pub(crate) struct Connection {
    engine: String,
    display_name: String,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

impl Connection {
    fn initialize(&mut self) -> Result<()> {
        for field in ["models", "dynamic_models"] {
            ensure!(
                !self.settings.contains_key(field),
                "remove '{field}' from the provider; configure models and request_params in profiles instead"
            );
        }
        // The upstream adapter requires a catalog even for clients that never list models.
        self.settings
            .insert("models".into(), Value::Array(Vec::new()));
        let provider = deserialize_provider_config(&serde_json::to_string(self)?)?;
        provider.validate_auth()?;
        // The adapter expands configured environment placeholders only on live requests.
        if provider.env_vars.is_none() || !provider.base_url.contains("${") {
            let url = url::Url::parse(&provider.base_url).context("invalid base_url")?;
            ensure!(
                matches!(url.scheme(), "http" | "https") && url.has_host(),
                "base_url must be an HTTP or HTTPS URL"
            );
        }
        Ok(())
    }

    pub fn connect(&self) -> Result<Box<dyn Provider>> {
        from_json(&serde_json::to_string(self)?, None, EnvKeyResolver)
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    /// A key in providers.
    provider: String,
    /// Model name or upstream ModelConfig. A request_params value of "{cache_key}" uses the stable prefix digest.
    #[serde(deserialize_with = "deserialize_model")]
    #[cfg_attr(test, schemars(with = "crate::schema::Model"))]
    pub model: ModelConfig,
    #[serde(default)]
    pub limits: Limits,
    /// Default system prompt, replaced by a named prompt when supplied.
    #[serde(default)]
    system: String,
}

impl Profile {
    fn validate(&mut self, name: &str) -> Result<()> {
        ensure!(
            !self.model.model_name.trim().is_empty(),
            "empty model in profile '{name}'"
        );
        // The upstream adapter merges request_params after applying model.max_tokens.
        if let Some(params) = &self.model.request_params {
            for key in ["max_tokens", "max_completion_tokens", "max_output_tokens"] {
                ensure!(
                    !params.contains_key(key),
                    "profile '{name}': use model.max_tokens instead of request_params.{key}"
                );
            }
            ensure!(
                params
                    .get("options")
                    .and_then(|v| v.get("num_predict"))
                    .is_none(),
                "profile '{name}': use model.max_tokens instead of request_params.options.num_predict"
            );
        }
        self.model.max_tokens = self
            .limits
            .max_tokens(self.model.max_tokens)
            .with_context(|| format!("invalid limits in profile '{name}'"))?;
        Ok(())
    }
}

fn deserialize_model<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ModelConfig, D::Error> {
    let mut value = Value::deserialize(deserializer)?;
    if let Value::String(name) = value {
        return Ok(ModelConfig::new(name));
    }
    if let Some(fields) = value.as_object_mut() {
        // Upstream requires this field on deserialization, but defaults it to false in new().
        fields.entry("toolshim").or_insert(Value::Bool(false));
    }
    serde_path_to_error::deserialize(value).map_err(de::Error::custom)
}

impl Config {
    /// Read and validate all definitions from YAML or JSON, including unused providers.
    pub fn parse(text: &str) -> Result<Self> {
        // Source excerpts can expose credentials in nearby headers, especially in inline JSON.
        let options = serde_saphyr::options! { with_snippet: false };
        let mut config: Definitions =
            serde_saphyr::with_deserializer_from_str_with_options(text, options, |de| {
                serde_path_to_error::deserialize(de).map_err(de::Error::custom)
            })?;
        for (name, provider) in &mut config.providers {
            ensure!(valid_name(name), "invalid provider name '{name}'");
            provider
                .initialize()
                .with_context(|| format!("invalid provider '{name}'"))?;
        }
        ensure!(!config.profiles.is_empty(), "no profiles configured");
        for (name, profile) in &mut config.profiles {
            ensure!(valid_name(name), "invalid profile name '{name}'");
            profile.validate(name)?;
            ensure!(
                config.providers.contains_key(&profile.provider),
                "profile '{name}' references unknown provider '{}'",
                profile.provider
            );
        }
        for name in config.prompts.keys() {
            ensure!(valid_name(name), "invalid prompt name '{name}'");
        }
        Ok(Self(config))
    }

    /// Select a profile and optional system prompt. Context precedes the question in the message.
    pub fn prepare(
        &self,
        profile: &str,
        prompt: Option<&str>,
        context: String,
        question: &str,
    ) -> Result<Request<'_>, Error> {
        self.select(profile, prompt)?.prepare(context, question)
    }

    /// Resolve names before reading potentially large or blocking input.
    pub fn select(&self, profile: &str, prompt: Option<&str>) -> Result<Target<'_>, Error> {
        let (name, profile) = self
            .0
            .profiles
            .get_key_value(profile)
            .ok_or_else(|| Error::UnknownProfile(profile.into()))?;
        let (prompt, system) = match prompt {
            Some(key) => {
                let (name, text) = self
                    .0
                    .prompts
                    .get_key_value(key)
                    .ok_or_else(|| Error::UnknownPrompt(key.into()))?;
                (Some(name.as_str()), text)
            }
            None => (None, &profile.system),
        };
        let selection = Selection {
            profile: name,
            prompt,
            provider: &profile.provider,
            model: &profile.model.model_name,
        };
        Ok(Target {
            selection,
            profile,
            connection: &self.0.providers[&profile.provider],
            system,
        })
    }

    pub fn profiles(&self) -> Vec<ProfileInfo<'_>> {
        self.0
            .profiles
            .iter()
            .map(|(name, profile)| ProfileInfo {
                name,
                provider: &profile.provider,
                model: &profile.model.model_name,
                max_tokens: profile.model.max_tokens,
            })
            .collect()
    }

    pub fn providers(&self) -> Vec<ProviderInfo<'_>> {
        self.0
            .providers
            .iter()
            .map(|(name, connection)| ProviderInfo {
                name,
                engine: &connection.engine,
                display_name: &connection.display_name,
            })
            .collect()
    }

    pub fn prompts(&self) -> Vec<PromptInfo<'_>> {
        self.0
            .prompts
            .iter()
            .map(|(name, text)| PromptInfo {
                name,
                description: text.trim().lines().next().unwrap_or_default().trim_end(),
            })
            .collect()
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(char::is_whitespace)
}
