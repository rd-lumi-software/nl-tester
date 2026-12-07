//! Normalize the public testcase contract into the existing component plan.
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(default)]
    name: String,
    #[serde(default = "object")]
    data: Value,
    components: BTreeMap<String, Component>,
    runs: BTreeMap<String, Run>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    #[serde(default)]
    action: BTreeMap<String, Binding>,
    #[serde(default)]
    expect: BTreeMap<String, Binding>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    flow: String,
    #[serde(rename = "with", default = "object")]
    arguments: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    steps: serde_yaml::Value,
    #[serde(default)]
    cleanup: Option<serde_yaml::Value>,
}
fn object() -> Value {
    json!({})
}

pub(super) fn names(path: &Path) -> Result<Vec<String>> {
    let yaml: serde_yaml::Value = serde_yaml::from_str(&std::fs::read_to_string(path)?)?;
    if yaml.get("runs").is_none() {
        return Ok(vec![]);
    }
    let doc: Document = serde_yaml::from_value(yaml)?;
    ensure!(!doc.runs.is_empty(), "runs must not be empty");
    super::model::check_names(doc.runs.keys())?;
    Ok(doc.runs.into_keys().collect())
}

pub(super) fn normalize(
    yaml: serde_yaml::Value,
    selected: Option<&str>,
    record: Option<&Value>,
) -> Result<(serde_yaml::Value, Option<String>)> {
    if yaml.get("runs").is_none() {
        ensure!(
            selected.is_none() && record.is_none(),
            "--run/--data require a testcase with runs"
        );
        return Ok((yaml, None));
    }
    let mut doc: Document = serde_yaml::from_value(yaml)?;
    ensure!(doc.data.is_object(), "data must be an object");
    ensure!(!doc.runs.is_empty(), "runs must not be empty");
    super::model::check_names(doc.runs.keys())?;
    let selected = match selected {
        Some(name) => name.to_owned(),
        None if doc.runs.len() == 1 => doc.runs.keys().next().unwrap().clone(),
        None => bail!(
            "multiple runs available; select one with --run: {}",
            doc.runs.keys().cloned().collect::<Vec<_>>().join(", ")
        ),
    };
    let run = doc
        .runs
        .remove(&selected)
        .with_context(|| format!("unknown run: {selected}"))?;
    if let Some(record) = record {
        ensure!(record.is_object(), "data record must be an object");
        overlay(&mut doc.data, record);
    }
    let mut components = serde_json::Map::new();
    for (name, component) in doc.components {
        let mut groups = serde_json::Map::new();
        for (kind, bindings) in [("action", component.action), ("expect", component.expect)] {
            let mut values = serde_json::Map::new();
            for (name, binding) in bindings {
                ensure!(binding.arguments.is_object(), "with must be an object");
                values.insert(
                    name,
                    json!({"flow": binding.flow, "input": binding.arguments}),
                );
            }
            groups.insert(kind.into(), Value::Object(values));
        }
        components.insert(name, Value::Object(groups));
    }
    let mut root =
        serde_yaml::to_value(json!({"name":doc.name,"inputs":doc.data,"components":components}))?;
    root["steps"] = run.steps;
    if let Some(cleanup) = run.cleanup {
        let mut lifecycle = serde_yaml::Mapping::new();
        lifecycle.insert("teardown".into(), cleanup);
        root["lifecycle"] = serde_yaml::Value::Mapping(lifecycle);
    }
    Ok((root, Some(selected)))
}

pub(super) fn overlay(base: &mut Value, record: &Value) {
    if let (Some(base), Some(record)) = (base.as_object_mut(), record.as_object()) {
        for (key, value) in record {
            match base.get_mut(key) {
                Some(current) if current.is_object() && value.is_object() => {
                    overlay(current, value)
                }
                _ => {
                    base.insert(key.clone(), value.clone());
                }
            }
        }
    }
}
