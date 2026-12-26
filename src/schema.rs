use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use schemars::{JsonSchema, generate::SchemaSettings, schema_for};
use serde_json::Value;

use crate::config::Definitions;
use crate::report::Report;

// Editor hints for the upstream types, not a second runtime parser. Keep these objects open.
#[allow(dead_code)]
#[derive(JsonSchema)]
#[schemars(extend("not" = {"anyOf": [{"required": ["name"]}, {"required": ["dynamic_models"]}]}))]
pub struct Provider {
    /// Extra request_params for --schema only. Use "{schema}" for the JSON Schema value. Overrides matching top-level model parameters.
    schema_request_params: Option<serde_json::Map<String, Value>>,
    /// Models available on this provider.
    #[schemars(length(min = 1))]
    models: Vec<Model>,
    /// openai, anthropic or ollama. Each also accepts the _compatible suffix.
    engine: String,
    /// Human-readable provider name. Defaults to the provider key.
    display_name: Option<String>,
    /// API base URL, including any API path prefix.
    base_url: String,
    /// Provider HTTP timeout in seconds, not a deadline across retries.
    timeout_seconds: Option<u64>,
    /// Environment variable containing the credential, not the credential itself.
    #[serde(default)]
    api_key_env: String,
    /// Fail if the configured credential environment variable is missing.
    #[serde(default = "default_requires_auth")]
    requires_auth: bool,
}

fn default_requires_auth() -> bool {
    true
}

#[allow(dead_code)]
#[derive(JsonSchema)]
#[schemars(extend("not" = {"required": ["system"]}))]
pub struct Model {
    /// Model identifier sent to the provider.
    model_name: String,
    limits: Option<crate::Limits>,
    /// Requested output cap in tokens. Defaults to limits.output when set.
    #[schemars(range(min = 1))]
    max_tokens: Option<i32>,
    /// Sampling temperature, if supported by the model.
    temperature: Option<f32>,
    #[serde(default)]
    toolshim: bool,
    /// Per-request HTTP headers. An exact "{cache_key}" value uses the same model and context digest as request_params.
    request_headers: Option<std::collections::HashMap<String, String>>,
    /// Provider-specific parameters. Use "{cache_key}" for the stable prefix digest and max_tokens for output caps.
    #[schemars(extend("not" = {"type": "object", "anyOf": [
            {"required": ["max_tokens"]}, {"required": ["max_completion_tokens"]},
            {"required": ["max_output_tokens"]},
            {"required": ["options"], "properties": {"options": {"type": "object", "required": ["num_predict"]}}}
        ]}))]
    request_params: Option<serde_json::Map<String, Value>>,
}

const SCHEMAS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schemas");

fn schemas() -> Result<Vec<(PathBuf, String)>> {
    [
        ("config", schema_for!(Definitions)),
        (
            "output",
            SchemaSettings::default()
                .for_serialize()
                .into_generator()
                .into_root_schema_for::<Report>(),
        ),
    ]
    .into_iter()
    .map(|(name, schema)| {
        Ok((
            Path::new(SCHEMAS).join(format!("{name}.schema.json")),
            serde_json::to_string_pretty(&schema)? + "\n",
        ))
    })
    .collect()
}

#[test]
#[ignore = "updates the checked-in schemas"]
fn generate() -> Result<()> {
    fs::create_dir_all(SCHEMAS).with_context(|| format!("failed to create {SCHEMAS}"))?;
    for (path, contents) in schemas()? {
        fs::write(&path, contents)
            .with_context(|| format!("failed to write {}", path.display()))?;
    }
    Ok(())
}

#[test]
fn up_to_date() -> Result<()> {
    for (path, contents) in schemas()? {
        let actual = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}; run just schemas", path.display()))?;
        assert_eq!(
            actual.replace("\r\n", "\n"),
            contents,
            "{} is stale; run just schemas",
            path.display()
        );
    }
    Ok(())
}
