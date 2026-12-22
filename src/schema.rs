use std::fs;

use schemars::{JsonSchema, schema_for};
use serde_json::Value;

use crate::config::{Config, Profile};

// Editor hints for the upstream types, not a second runtime parser. Keep these objects open.
#[allow(dead_code)]
#[derive(JsonSchema)]
pub struct Provider {
    name: String,
    /// Declarative provider engine supported by oi-kit-providers.
    engine: String,
    display_name: String,
    base_url: String,
    /// Environment variable containing the credential, not the credential itself.
    api_key_env: Option<String>,
    requires_auth: Option<bool>,
    models: Vec<ProviderModel>,
}

#[allow(dead_code)]
#[derive(JsonSchema)]
struct ProviderModel {
    name: String,
    request_params: Option<serde_json::Map<String, Value>>,
}

#[allow(dead_code)]
#[derive(JsonSchema)]
#[serde(untagged)]
pub enum Model {
    Name(String),
    Config {
        model_name: String,
        max_tokens: Option<i32>,
        temperature: Option<f32>,
        toolshim: Option<bool>,
        request_params: Option<serde_json::Map<String, Value>>,
    },
}

fn schemas() -> impl Iterator<Item = (String, String)> {
    [
        ("config", schema_for!(Config)),
        ("profile", schema_for!(Profile)),
        ("provider", schema_for!(Provider)),
        ("prompt", schema_for!(String)),
    ]
    .into_iter()
    .map(|(name, schema)| {
        (
            format!("schemas/{name}.schema.json"),
            serde_json::to_string_pretty(&schema).unwrap() + "\n",
        )
    })
}

#[test]
#[ignore = "updates the checked-in schemas"]
fn generate() {
    for (path, contents) in schemas() {
        fs::write(path, contents).unwrap();
    }
}

#[test]
fn up_to_date() {
    for (path, contents) in schemas() {
        let actual = fs::read_to_string(&path).unwrap();
        assert_eq!(
            actual.replace("\r\n", "\n"),
            contents,
            "{path} is stale; run just schemas"
        );
    }
}
