//! Executable format checks and independent acceptance cases. No Java classpath or service secrets.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn read_toml(path: impl AsRef<Path>) -> Result<Value> {
    Ok(toml::from_str(&fs::read_to_string(path)?)?)
}
fn validate(kind: &str, value: &Value) -> Result {
    let path = root().join(format!("contracts/{kind}.v1.schema.json"));
    let schema = serde_json::from_str(&fs::read_to_string(path)?)?;
    jsonschema::validator_for(&schema)?
        .validate(value)
        .map_err(|e| format!("invalid {kind} at {}", e.instance_path()).into())
}
fn observations() -> Result<Value> {
    read_toml(root().join("fixtures/regressions/observations.toml"))
}
mod formats;
mod lifecycle;
mod safety;
