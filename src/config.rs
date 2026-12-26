use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result, ensure};
use oi_kit_providers::base::Provider;
use oi_kit_providers::declarative::{EnvKeyResolver, deserialize_provider_config, from_json};
use oi_kit_providers::model::ModelConfig;
use serde::{Deserialize, de};
use serde_json::{Map, Value};

use crate::limits::Limits;
use crate::{Error, Request, Selection, Target};

/// Validated configuration. Parsing does not resolve credentials or contact providers.
pub struct Config {
    default: String,
    providers: BTreeMap<String, Connection>,
    models: BTreeMap<String, Model>,
}

/// One self-contained ciro configuration, in YAML or JSON.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(rename = "Config"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Definitions {
    #[serde(rename = "$schema")]
    _schema: Option<String>,
    /// Provider/model or alias to use unless overridden with --model.
    default: String,
    /// Short names for provider/model targets with optional query parameters.
    #[serde(default)]
    aliases: BTreeMap<String, String>,
    /// Named connections and their models.
    #[cfg_attr(test, schemars(with = "BTreeMap<String, crate::schema::Provider>"))]
    providers: BTreeMap<String, ProviderDefinition>,
}

#[derive(Deserialize)]
struct ProviderDefinition {
    models: Vec<ModelDefinition>,
    schema_request_params: Option<HashMap<String, Value>>,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

#[derive(Deserialize)]
struct ModelDefinition {
    #[serde(default)]
    limits: Limits,
    // Upstream accepts these at request time but skips them during deserialization.
    request_headers: Option<HashMap<String, String>>,
    #[serde(flatten)]
    settings: Map<String, Value>,
}

// Keep upstream fields intact: its defaults depend on which keys were explicitly set.
pub(crate) struct Connection {
    json: String,
    pub schema_request_params: Option<HashMap<String, Value>>,
}

pub(crate) fn schema_slots(value: &mut Value, visit: &mut impl FnMut(&mut Value)) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| schema_slots(item, visit)),
        Value::Object(map) => map.values_mut().for_each(|item| schema_slots(item, visit)),
        Value::String(s) if s == "{schema}" => visit(value),
        _ => {}
    }
}

impl Connection {
    fn new(
        name: &str,
        mut settings: Map<String, Value>,
        mut schema_request_params: Option<HashMap<String, Value>>,
    ) -> Result<Self> {
        if let Some(params) = &mut schema_request_params {
            validate_params(params, "schema_request_params")?;
            let mut found = false;
            for value in params.values_mut() {
                schema_slots(value, &mut |_| found = true);
            }
            ensure!(
                found,
                "schema_request_params must contain a {{schema}} placeholder"
            );
        }
        ensure!(
            !settings.contains_key("name"),
            "remove 'name'; the provider key is its name"
        );
        ensure!(
            !settings.contains_key("dynamic_models"),
            "remove 'dynamic_models'; ciro uses configured models only"
        );
        settings.insert("name".into(), name.into());
        settings.entry("display_name").or_insert(name.into());
        // Goose's discovery catalog is required but separate from request ModelConfig values.
        settings.insert("models".into(), Value::Array(Vec::new()));
        let json = serde_json::to_string(&settings)?;
        let provider = deserialize_provider_config(&json)?;
        provider.validate_auth()?;
        // The adapter expands configured environment placeholders only on live requests.
        if provider.env_vars.is_none() || !provider.base_url.contains("${") {
            let url = url::Url::parse(&provider.base_url).context("invalid base_url")?;
            ensure!(
                matches!(url.scheme(), "http" | "https") && url.has_host(),
                "base_url must be an HTTP or HTTPS URL"
            );
        }
        Ok(Self {
            json,
            schema_request_params,
        })
    }

    pub fn connect(&self) -> Result<Box<dyn Provider>> {
        from_json(&self.json, None, EnvKeyResolver)
    }
}

#[derive(Clone)]
pub(crate) struct Model {
    provider: String,
    pub config: ModelConfig,
    pub limits: Limits,
}

impl ModelDefinition {
    fn build(mut self, provider: &str) -> Result<Model> {
        ensure!(
            !self.settings.contains_key("system"),
            "provide the question on the command line, not in 'system'"
        );

        // Upstream requires this field on deserialization, but defaults it to false in new().
        self.settings.entry("toolshim").or_insert(false.into());
        let config: ModelConfig = serde_path_to_error::deserialize(Value::Object(self.settings))?;
        let config = config.with_request_headers(self.request_headers);
        ensure!(
            valid_name(&config.model_name),
            "invalid model name '{}'",
            config.model_name
        );
        Ok(Model {
            provider: provider.into(),
            config,
            limits: self.limits,
        })
    }
}

impl Model {
    fn apply_query(&mut self, query: &str) -> Result<()> {
        ensure!(!query.is_empty(), "empty alias query");
        let mut seen = std::collections::BTreeSet::new();
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            ensure!(
                !key.is_empty() && !value.is_empty(),
                "expected key=value in alias query"
            );
            ensure!(seen.insert(key.clone()), "duplicate parameter '{key}'");
            match key.as_ref() {
                "max_tokens" => {
                    self.config.max_tokens = Some(value.parse().context("invalid max_tokens")?)
                }
                "temperature" => {
                    self.config.temperature =
                        Some(serde_json::from_str(&value).context("invalid temperature")?)
                }
                "model" | "messages" | "stream" => anyhow::bail!("cannot override '{key}'"),
                _ => {
                    let value = serde_json::from_str(&value)
                        .unwrap_or_else(|_| Value::String(value.into_owned()));
                    self.config
                        .request_params
                        .get_or_insert_default()
                        .insert(key.into_owned(), value);
                }
            }
        }
        Ok(())
    }

    fn validate(&mut self) -> Result<()> {
        if let Some(params) = &self.config.request_params {
            validate_params(params, "request_params")?;
        }
        self.config.max_tokens = self.limits.max_tokens(self.config.max_tokens)?;
        Ok(())
    }
}

// The upstream adapter merges request_params after applying max_tokens.
fn validate_params(params: &HashMap<String, Value>, field: &str) -> Result<()> {
    for key in ["max_tokens", "max_completion_tokens", "max_output_tokens"] {
        ensure!(
            !params.contains_key(key),
            "use max_tokens instead of {field}.{key}"
        );
    }
    ensure!(
        params
            .get("options")
            .and_then(|v| v.get("num_predict"))
            .is_none(),
        "use max_tokens instead of {field}.options.num_predict"
    );
    Ok(())
}

impl Config {
    /// Read and validate all definitions from YAML or JSON, including unused providers.
    pub fn parse(text: &str) -> Result<Self> {
        // Source excerpts can expose credentials in nearby headers, especially in inline JSON.
        let options = serde_saphyr::options! { with_snippet: false };
        let definitions: Definitions =
            serde_saphyr::with_deserializer_from_str_with_options(text, options, |de| {
                serde_path_to_error::deserialize(de).map_err(de::Error::custom)
            })?;
        let mut models = BTreeMap::new();
        let mut providers = BTreeMap::new();
        for (name, provider) in definitions.providers {
            ensure!(
                valid_name(&name) && !name.contains('/'),
                "invalid provider name '{name}'"
            );
            let connection =
                Connection::new(&name, provider.settings, provider.schema_request_params)
                    .with_context(|| format!("invalid provider '{name}'"))?;
            ensure!(
                !provider.models.is_empty(),
                "no models configured for provider '{name}'"
            );
            for definition in provider.models {
                let mut model = definition
                    .build(&name)
                    .with_context(|| format!("invalid model for '{name}'"))?;
                let id = format!("{name}/{}", model.config.model_name);
                ensure!(!models.contains_key(&id), "duplicate model '{id}'");
                model
                    .validate()
                    .with_context(|| format!("invalid model '{id}'"))?;
                models.insert(id, model);
            }
            providers.insert(name, connection);
        }
        for (alias, target) in definitions.aliases {
            ensure!(
                valid_name(&alias) && !alias.contains('/'),
                "invalid alias '{alias}'"
            );
            let (id, query) = target
                .split_once('?')
                .map_or((target.as_str(), None), |(id, q)| (id, Some(q)));
            ensure!(id.contains('/'), "alias '{alias}' requires provider/model");
            let mut model = models
                .get(id)
                .with_context(|| format!("alias '{alias}' references unknown model '{id}'"))?
                .clone();
            if let Some(query) = query {
                model
                    .apply_query(query)
                    .and_then(|_| model.validate())
                    .with_context(|| format!("invalid alias '{alias}'"))?;
            }
            models.insert(alias, model);
        }
        let default = definitions.default;
        ensure!(!models.is_empty(), "no models configured");
        ensure!(
            models.contains_key(&default),
            "unknown default model '{default}'"
        );
        Ok(Self {
            default,
            providers,
            models,
        })
    }

    /// Use the default model when no selector is supplied. Context precedes the question.
    pub fn prepare(
        &self,
        selector: Option<&str>,
        context: String,
        question: &str,
    ) -> Result<Request<'_>, Error> {
        self.select(selector)?.prepare(context, question)
    }

    /// Resolve the model before reading potentially large or blocking input.
    pub fn select(&self, selector: Option<&str>) -> Result<Target<'_>, Error> {
        let selector = selector.unwrap_or(&self.default);
        let (key, model) = self
            .models
            .get_key_value(selector)
            .ok_or_else(|| Error::UnknownModel(selector.into()))?;
        Ok(Target {
            selection: Selection {
                alias: (!key.contains('/')).then_some(key),
                provider: &model.provider,
                model: &model.config.model_name,
            },
            model,
            connection: &self.providers[&model.provider],
        })
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(char::is_whitespace) && !name.contains('?')
}
