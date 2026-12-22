use std::collections::BTreeMap;
use std::env;
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use oi_kit_providers::base::Provider;
use oi_kit_providers::declarative::{EnvKeyResolver, deserialize_provider_config, from_json};
use oi_kit_providers::model::ModelConfig;
use serde::{Deserialize, Deserializer, de};
use serde_json::Value;

use crate::limits::Limits;

/// One self-contained ciro configuration, in YAML or JSON.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(rename = "$schema")]
    _schema: Option<String>,
    /// Named Goose declarative provider definitions.
    #[cfg_attr(test, schemars(with = "BTreeMap<String, crate::schema::Provider>"))]
    providers: BTreeMap<String, Value>,
    /// The targets available as `ciro PROFILE`.
    profiles: BTreeMap<String, Profile>,
    /// System prompt overrides selected with `ciro PROMPT@PROFILE`.
    #[serde(default)]
    prompts: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// A key in providers.
    pub provider: String,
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

fn deserialize_model<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ModelConfig, D::Error> {
    let mut value = Value::deserialize(deserializer)?;
    if let Value::String(name) = value {
        return Ok(ModelConfig::new(name));
    }
    if let Some(fields) = value.as_object_mut() {
        // Upstream requires this field on deserialization, but defaults it to false in new().
        fields.entry("toolshim").or_insert(Value::Bool(false));
    }
    serde_json::from_value(value).map_err(de::Error::custom)
}

impl Config {
    pub fn default_path() -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .context("could not resolve user config directory")?
            .join("ciro/config.yaml"))
    }

    pub fn load(path: Option<PathBuf>) -> Result<Self> {
        let path = match path {
            Some(path) => path,
            None => match env::var("CIRO_CONFIG") {
                Ok(text) => return Self::parse(&text).context("invalid CIRO_CONFIG"),
                Err(env::VarError::NotPresent) => Self::default_path()?,
                Err(error) => return Err(error).context("invalid CIRO_CONFIG"),
            },
        };
        Self::parse(&crate::read_file(&path)?)
            .with_context(|| format!("invalid configuration in {}", path.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let mut config: Self = serde_saphyr::from_str(text)?;
        for (name, value) in &config.providers {
            // Preserve the original JSON for from_json: upstream distinguishes missing fields from defaults.
            let provider = deserialize_provider_config(&value.to_string())
                .with_context(|| format!("invalid provider '{name}'"))?;
            provider.validate_auth()?;
        }
        ensure!(!config.profiles.is_empty(), "no profiles configured");
        for (name, profile) in &mut config.profiles {
            check_name("profile", name)?;
            profile
                .limits
                .apply(&mut profile.model.max_tokens)
                .with_context(|| format!("invalid limits in profile '{name}'"))?;
            ensure!(
                config.providers.contains_key(&profile.provider),
                "profile '{name}' references unknown provider '{}'",
                profile.provider
            );
            ensure!(
                !profile.model.model_name.trim().is_empty(),
                "empty model in profile '{name}'"
            );
        }
        for name in config.prompts.keys() {
            check_name("prompt", name)?;
        }
        Ok(config)
    }

    pub fn resolve(&self, target: &str) -> Result<(&Profile, &str)> {
        let (prompt, name) = match target.split_once('@') {
            Some((prompt, name)) => (Some(prompt), name),
            None => (None, target),
        };
        let profile = self
            .profiles
            .get(name)
            .with_context(|| format!("unknown profile '{name}'"))?;
        let system = match prompt {
            Some(key) => self
                .prompts
                .get(key)
                .with_context(|| format!("unknown prompt '{key}'"))?,
            None => &profile.system,
        };
        Ok((profile, system))
    }

    pub fn provider(&self, name: &str) -> Result<Box<dyn Provider>> {
        from_json(&self.providers[name].to_string(), None, EnvKeyResolver)
            .with_context(|| format!("failed to load provider '{name}'"))
    }
}

fn check_name(kind: &str, name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty() && !name.contains('@'),
        "invalid {kind} name '{name}'"
    );
    Ok(())
}
