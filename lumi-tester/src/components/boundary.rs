//! Offline checks for explicit testcase -> child-flow argument boundaries.
use super::model::{self, Binding, Plan};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::path::Path;

pub(super) fn validate(plan: &Plan, binding: &Binding, scope: &Value) -> Result<()> {
    caller(&binding.input)?;
    let supplied = partial(&binding.input, scope)?;
    flow(plan, &binding.flow, supplied)
}

fn caller(value: &Value) -> Result<()> {
    match value {
        Value::String(text) => {
            for part in text.split("${").skip(1) {
                let path = part.split('}').next().unwrap_or("");
                let root = path.split('.').next().unwrap_or("");
                ensure!(
                    ["data", "outputs"].contains(&root),
                    "unknown with variable {path}; caller scope contains data and outputs"
                );
            }
        }
        Value::Array(values) => {
            for value in values {
                caller(value)?;
            }
        }
        Value::Object(values) => {
            for value in values.values() {
                caller(value)?;
            }
        }
        _ => (),
    }
    Ok(())
}

// Preserve runtime-dependent values rather than interpreting their contents.
fn partial(value: &Value, scope: &Value) -> Result<Value> {
    match value {
        Value::String(s) if runtime_reference(s, scope)? => Ok(value.clone()),
        Value::String(_) => model::resolve(value, scope),
        Value::Array(a) => a.iter().map(|v| partial(v, scope)).collect(),
        Value::Object(m) => Ok(Value::Object(
            m.iter()
                .map(|(k, v)| Ok((k.clone(), partial(v, scope)?)))
                .collect::<Result<_>>()?,
        )),
        _ => Ok(value.clone()),
    }
}

fn runtime_reference(text: &str, scope: &Value) -> Result<bool> {
    for token in text.split("${").skip(1) {
        let path = token.split('}').next().unwrap_or("");
        let mut parts = path.split('.');
        let Some(mut current) = scope.get(parts.next().unwrap_or("")) else {
            return Ok(true);
        };
        for part in parts {
            if current.as_str().is_some_and(|s| s.contains("${")) {
                return Ok(true);
            }
            current = if current.is_array() {
                part.parse::<usize>().ok().and_then(|i| current.get(i))
            } else {
                current.get(part)
            }
            .with_context(|| format!("unresolved variable {path}"))?;
        }
    }
    Ok(false)
}

fn check(value: &Value, input: &Value) -> Result<()> {
    match value {
        Value::String(s) => {
            let mut rest = s.as_str();
            while let Some(start) = rest.find("${") {
                rest = &rest[start + 2..];
                let end = rest.find('}').context("unterminated variable expression")?;
                let path = &rest[..end];
                if ["data", "inputs", "profile"]
                    .iter()
                    .any(|root| path == *root || path.starts_with(&format!("{root}.")))
                {
                    bail!("child flow cannot read {path}; pass it explicitly through with/input");
                }
                if let Some(path) = path.strip_prefix("input.") {
                    let mut current = input;
                    for part in path.split('.') {
                        if current.as_str().is_some_and(|s| s.contains("${")) {
                            break;
                        }
                        current = if current.is_array() {
                            part.parse::<usize>().ok().and_then(|i| current.get(i))
                        } else {
                            current.get(part)
                        }
                        .with_context(|| format!("missing input.{path}; supply it through with"))?;
                    }
                }
                rest = &rest[end + 1..];
            }
        }
        Value::Array(a) => {
            for v in a {
                check(v, input)?;
            }
        }
        Value::Object(m) => {
            for v in m.values() {
                check(v, input)?;
            }
        }
        _ => (),
    }
    Ok(())
}

fn flow(plan: &Plan, path: &Path, supplied: Value) -> Result<()> {
    let child = &plan.flows[path];
    let mut input = child
        .header
        .get("input")
        .cloned()
        .unwrap_or_else(|| json!({}));
    input
        .as_object_mut()
        .context("flow.input must be an object")?
        .extend(
            supplied
                .as_object()
                .context("with must be an object")?
                .clone(),
        );
    check(&child.header, &input)?;
    for command in &child.commands {
        commands(plan, path, command, &input)?;
    }
    Ok(())
}

fn commands(plan: &Plan, path: &Path, command: &Value, input: &Value) -> Result<()> {
    check(command, input)?;
    let resolved = partial(command, &json!({"input":input}))?;
    static_command(&resolved).with_context(|| format!("flow {}", path.display()))?;
    if let Some(params) = command.get("runFlow") {
        let file = params
            .as_str()
            .or_else(|| {
                params
                    .get("path")
                    .or_else(|| params.get("file"))
                    .and_then(Value::as_str)
            })
            .context("runFlow path required")?;
        let args = params.get("vars").cloned().unwrap_or_else(|| json!({}));
        let args = partial(&args, &json!({"input":input}))?;
        flow(
            plan,
            &path.parent().unwrap().join(file).canonicalize()?,
            args,
        )?;
    }
    if let Some(cases) = command.get("cases").and_then(Value::as_object) {
        for branch in cases.values().chain(command.get("default")) {
            for child in branch.as_array().context("match branch list required")? {
                commands(plan, path, child, input)?;
            }
        }
    }
    Ok(())
}

fn has_template(value: &Value) -> bool {
    match value {
        Value::String(s) => s.contains("${"),
        Value::Array(a) => a.iter().any(has_template),
        Value::Object(m) => m.values().any(has_template),
        _ => false,
    }
}

fn static_command(command: &Value) -> Result<()> {
    let (name, params) = super::action(command)?;
    if let Some(condition) = command.get("when") {
        ensure!(
            condition.is_boolean() || has_template(condition),
            "when must resolve to boolean"
        );
    }
    if crate::protocols::is_command(name) {
        return crate::protocols::validate(name, params);
    }
    legacy_transport(name, params)?;
    if name == "wait" && !has_template(params) {
        let ms = params
            .as_u64()
            .or_else(|| params.get("ms").and_then(Value::as_u64))
            .context("wait needs milliseconds")?;
        ensure!(ms <= 86_400_000, "wait exceeds one day");
    } else if ![
        "runFlow",
        "match",
        "setVar",
        "assertVar",
        "httpRequest",
        "wsConnect",
        "wsSend",
        "wsReceive",
        "wsMark",
        "wsClose",
    ]
    .contains(&name)
        && !has_template(params)
    {
        let leaf = if command.is_string() {
            command.clone()
        } else {
            json!({name:params})
        };
        crate::parser::yaml::parse_command_value(&serde_yaml::to_value(leaf)?)?
            .context("empty command")?;
    }
    for key in ["timeoutMs", "withinMs"] {
        if params.get(key).is_some_and(|v| !has_template(v)) {
            super::millis(params, key, 10000)?;
        }
    }
    Ok(())
}

// Legacy transport commands also receive typed testcase inputs. Check concrete
// fields before any dataset record can perform IO; leave runtime outputs deferred.
fn legacy_transport(name: &str, params: &Value) -> Result<()> {
    let strings: &[&str] = match name {
        "httpRequest" => &["url", "method", "saveAs"],
        "wsConnect" => &["session", "url", "saveAs"],
        "wsSend" => &["session", "text"],
        "wsReceive" => &["session", "after", "saveAs"],
        "wsMark" => &["session", "saveAs"],
        "wsClose" => &["session"],
        _ => return Ok(()),
    };
    for key in strings {
        if let Some(value) = params.get(*key) {
            let text = value
                .as_str()
                .with_context(|| format!("{name}.{key} must be a string"))?;
            if !has_template(value) {
                if *key == "saveAs" {
                    super::validate_local_name(text)?;
                } else if name == "httpRequest" && *key == "method" {
                    text.parse::<reqwest::Method>()
                        .context("invalid HTTP method")?;
                }
            }
        }
    }
    if matches!(name, "httpRequest" | "wsConnect") {
        if let Some(headers) = params.get("headers") {
            if !headers.is_string() || !has_template(headers) {
                super::string_map(Some(headers)).context("headers must map strings to strings")?;
            }
        }
    }
    if name == "wsConnect" {
        if let Some(buffer) = params.get("buffer") {
            for key in ["maxMessages", "maxBytes"] {
                if buffer.get(key).is_some_and(|v| !has_template(v)) {
                    super::millis(buffer, key, 1)?;
                }
            }
        }
    }
    if name == "httpRequest" {
        if let Some(expected) = params.get("expectedStatus") {
            if !expected.is_string() || !has_template(expected) {
                for status in expected
                    .as_array()
                    .context("expectedStatus must be status list")?
                {
                    ensure!(
                        status.as_u64().is_some() || has_template(status),
                        "expectedStatus entries must be unsigned integers"
                    );
                }
            }
        }
        if let Some(mapping) = params.get("saveResponse") {
            if !mapping.is_string() || !has_template(mapping) {
                for key in super::string_map(Some(mapping))
                    .context("saveResponse must map local names to string paths")?
                    .keys()
                {
                    super::validate_local_name(key)?;
                }
            }
        }
    }
    Ok(())
}
