use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct Plan {
    pub name: String,
    pub run: Option<String>,
    pub inputs: Value,
    pub profiles: BTreeMap<String, Value>,
    pub components: BTreeMap<String, Component>,
    pub steps: Vec<Invocation>,
    pub setup: Vec<Invocation>,
    pub teardown: Vec<Invocation>,
    pub flows: BTreeMap<PathBuf, Flow>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    #[serde(default = "object")]
    pub input: Value,
    #[serde(default)]
    pub action: BTreeMap<String, Binding>,
    #[serde(default)]
    pub expect: BTreeMap<String, Binding>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub flow: PathBuf,
    #[serde(default = "object")]
    pub input: Value,
    #[serde(default)]
    pub output: BTreeMap<String, Value>,
}
#[derive(Debug)]
pub struct Invocation {
    pub number: usize,
    pub reference: String,
    pub component: String,
    pub kind: String,
    pub name: String,
}
#[derive(Debug)]
pub struct Flow {
    pub path: PathBuf,
    pub header: Value,
    pub commands: Vec<Value>,
}
fn object() -> Value {
    serde_json::json!({})
}
pub fn is_component(path: &Path) -> Result<bool> {
    let source =
        std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let first = serde_yaml::Deserializer::from_str(&source)
        .next()
        .context("empty YAML document")?;
    let header = serde_yaml::Value::deserialize(first)?;
    Ok(header
        .as_mapping()
        .is_some_and(|m| m.contains_key(serde_yaml::Value::String("components".into()))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    #[serde(default)]
    name: String,
    #[serde(default)]
    profile: Option<PathBuf>,
    #[serde(default = "object")]
    inputs: Value,
    components: BTreeMap<String, Component>,
    steps: serde_yaml::Value,
    #[serde(default)]
    lifecycle: Lifecycle,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lifecycle {
    setup: Option<serde_yaml::Value>,
    teardown: Option<serde_yaml::Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    version: u64,
    components: BTreeMap<String, ProfileComponent>,
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct ProfileComponent {
    #[serde(default = "object")]
    data: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ui: Option<Value>,
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}
pub(super) fn check_names<'a>(names: impl Iterator<Item = &'a String>) -> Result<()> {
    for name in names {
        if !valid_name(name) {
            bail!("invalid name: {name}");
        }
    }
    Ok(())
}
fn map(value: &Value, field: &str) -> Result<()> {
    if !value.is_object() {
        bail!("{field} must be an object");
    }
    Ok(())
}
fn literal_path(base: &Path, path: &Path) -> Result<PathBuf> {
    let text = path.to_str().context("path must be UTF-8")?;
    if text.is_empty() || text.contains("${") {
        bail!("flow/profile path must be a nonempty literal");
    }
    base.join(path)
        .canonicalize()
        .with_context(|| format!("missing file {}", base.join(path).display()))
}

fn run_flow_path(value: &Value) -> Result<&str> {
    if let Some(path) = value.as_str() {
        return Ok(path);
    }
    let fields = value
        .as_object()
        .context("runFlow requires a literal path or map")?;
    if fields.contains_key("path") && fields.contains_key("file") {
        bail!("runFlow cannot declare both path and file");
    }
    fields
        .get("path")
        .or_else(|| fields.get("file"))
        .and_then(Value::as_str)
        .context("runFlow requires a literal path field (file alias accepted)")
}

pub fn load(path: &Path) -> Result<Plan> {
    load_selected(path, None, None)
}

pub fn run_names(path: &Path) -> Result<Vec<String>> {
    super::document::names(path)
}

pub fn load_selected(path: &Path, selected: Option<&str>, record: Option<&Value>) -> Result<Plan> {
    let path = path
        .canonicalize()
        .with_context(|| format!("missing file {}", path.display()))?;
    let base = path.parent().context("root path has no parent")?;
    let source = std::fs::read_to_string(&path)?;
    // Parse through YAML Value first: serde_yaml rejects duplicate mapping keys at every depth.
    let yaml: serde_yaml::Value = serde_yaml::from_str(&source)
        .context("component document must be a single YAML mapping")?;
    let (yaml, run) = super::document::normalize(yaml, selected, record)?;
    let mut root: Root = serde_yaml::from_value(yaml)?;
    map(&root.inputs, "inputs")?;
    check_names(root.components.keys())?;
    let mut flows = BTreeMap::new();
    for component in root.components.values_mut() {
        map(&component.input, "component.input")?;
        check_names(component.action.keys())?;
        check_names(component.expect.keys())?;
        for binding in component
            .action
            .values_mut()
            .chain(component.expect.values_mut())
        {
            map(&binding.input, "binding.input")?;
            check_names(binding.output.keys())?;
            binding.flow = literal_path(base, &binding.flow)?;
            read_flow(&binding.flow, &mut flows, &mut Vec::new())?;
        }
    }
    let mut used = BTreeSet::new();
    let setup = invocations(
        root.lifecycle.setup.as_ref(),
        &root.components,
        &mut used,
        run.is_some(),
    )?;
    let steps = invocations(
        Some(&root.steps),
        &root.components,
        &mut used,
        run.is_some(),
    )?;
    let teardown = invocations(
        root.lifecycle.teardown.as_ref(),
        &root.components,
        &mut used,
        run.is_some(),
    )?;
    let profiles = if let Some(profile) = root.profile {
        let file = literal_path(base, &profile)?;
        let yaml: serde_yaml::Value = serde_yaml::from_str(&std::fs::read_to_string(&file)?)?;
        let profile: Profile = serde_yaml::from_value(yaml)
            .context("invalid profile (secrets are unsupported in prototype)")?;
        if profile.version != 1 {
            bail!("profile version must be 1");
        }
        check_names(profile.components.keys())?;
        profile
            .components
            .into_iter()
            .map(|(name, p)| {
                if let Some(ui) = &p.ui {
                    map(ui, "profile.ui")?;
                }
                Ok((name, serde_json::to_value(p)?))
            })
            .collect::<Result<BTreeMap<_, _>>>()?
    } else {
        BTreeMap::new()
    };
    let plan = Plan {
        name: root.name,
        run,
        inputs: root.inputs,
        profiles,
        components: root.components,
        steps,
        setup,
        teardown,
        flows,
    };
    validate_variables(&plan)?;
    Ok(plan)
}

fn validate_variables(plan: &Plan) -> Result<()> {
    let mut available: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for invocation in plan.setup.iter().chain(&plan.steps).chain(&plan.teardown) {
        let component = &plan.components[&invocation.component];
        let binding = if invocation.kind == "action" {
            &component.action[&invocation.name]
        } else {
            &component.expect[&invocation.name]
        };
        let profile = plan
            .profiles
            .get(&invocation.component)
            .cloned()
            .unwrap_or_else(object);
        let scope =
            serde_json::json!({"inputs": plan.inputs, "data": plan.inputs, "profile": profile});
        let check = |value: &Value| check_variables(value, &scope, &available);
        check(&component.input)?;
        check(&binding.input)?;
        for value in binding.output.values() {
            check(value)?;
        }
        if plan.run.is_some() {
            super::boundary::validate(plan, binding, &scope)?;
        }
        check_flow_variables(&binding.flow, &plan.flows, &check, &mut BTreeSet::new())?;
        let mut exports: BTreeSet<String> = binding.output.keys().cloned().collect();
        if let Some(output) = plan.flows[&binding.flow]
            .header
            .get("output")
            .and_then(Value::as_object)
        {
            exports.extend(output.keys().cloned());
        }
        available.insert(invocation.reference.clone(), exports);
    }
    Ok(())
}

fn check_flow_variables(
    path: &Path,
    flows: &BTreeMap<PathBuf, Flow>,
    check: &impl Fn(&Value) -> Result<()>,
    visited: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    if !visited.insert(path.to_path_buf()) {
        return Ok(());
    }
    let flow = &flows[path];
    check(&flow.header)?;
    for command in &flow.commands {
        check(command)?;
    }
    fn children(value: &Value, base: &Path, result: &mut Vec<PathBuf>) -> Result<()> {
        match value {
            Value::Object(map) => {
                if let Some(flow) = map.get("runFlow") {
                    let child = run_flow_path(flow)?;
                    result.push(literal_path(base, Path::new(child))?);
                }
                if map.contains_key("match") {
                    if let Some(cases) = map.get("cases").and_then(Value::as_object) {
                        for branch in cases.values().chain(map.get("default")) {
                            children(branch, base, result)?;
                        }
                    }
                }
            }
            Value::Array(array) => {
                for value in array {
                    children(value, base, result)?;
                }
            }
            _ => (),
        }
        Ok(())
    }
    let mut paths = Vec::new();
    for command in &flow.commands {
        children(command, path.parent().context("flow parent")?, &mut paths)?;
    }
    for child in paths {
        check_flow_variables(&child, flows, check, visited)?;
    }
    Ok(())
}

fn check_variables(
    value: &Value,
    scope: &Value,
    available: &BTreeMap<String, BTreeSet<String>>,
) -> Result<()> {
    match value {
        Value::String(text) => {
            let mut rest = text.as_str();
            while let Some(start) = rest.find("${") {
                rest = &rest[start + 2..];
                let end = rest.find('}').context("unterminated variable expression")?;
                let path = &rest[..end];
                if let Some(output) = path.strip_prefix("outputs.") {
                    let parts: Vec<_> = output.split('.').collect();
                    if parts.len() < 4 {
                        bail!("output reference requires component.kind.binding.key: {path}");
                    }
                    let producer = parts[..3].join(".");
                    if !available
                        .get(&producer)
                        .is_some_and(|keys| keys.contains(parts[3]))
                    {
                        bail!("output reference is forward, unscheduled, or undeclared: {path}");
                    }
                } else if path == "data"
                    || path.starts_with("data.")
                    || path.starts_with("inputs.")
                    || path.starts_with("profile.")
                {
                    resolve(&Value::String(format!("${{{path}}}")), scope)?;
                }
                rest = &rest[end + 1..];
            }
        }
        Value::Array(array) => {
            for value in array {
                check_variables(value, scope, available)?;
            }
        }
        Value::Object(map) => {
            for value in map.values() {
                check_variables(value, scope, available)?;
            }
        }
        _ => (),
    }
    Ok(())
}

fn invocations(
    value: Option<&serde_yaml::Value>,
    components: &BTreeMap<String, Component>,
    used: &mut BTreeSet<String>,
    allow_gaps: bool,
) -> Result<Vec<Invocation>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let mapping = value
        .as_mapping()
        .context("numbered references must be a mapping")?;
    if mapping.is_empty() {
        bail!("numbered references must not be empty");
    }
    let mut sorted = BTreeMap::new();
    for (number, reference) in mapping {
        let number = number
            .as_u64()
            .filter(|n| *n > 0)
            .context("step keys must be positive YAML integers")?;
        sorted.insert(
            usize::try_from(number)?,
            reference
                .as_str()
                .context("step reference must be a string")?,
        );
    }
    let mut result = Vec::new();
    for (index, (number, reference)) in sorted.into_iter().enumerate() {
        if !allow_gaps && number != index + 1 {
            bail!("step numbers must be contiguous from 1");
        }
        let parts: Vec<_> = reference.split('.').collect();
        if parts.len() != 3 || !parts.iter().all(|p| valid_name(p)) {
            bail!("invalid reference: {reference}");
        }
        let component = components
            .get(parts[0])
            .with_context(|| format!("unknown component in {reference}"))?;
        let bindings = match parts[1] {
            "action" => &component.action,
            "expect" => &component.expect,
            _ => bail!("invalid reference kind in {reference}"),
        };
        if !bindings.contains_key(parts[2]) {
            bail!("unknown binding {reference}");
        }
        if !used.insert(reference.to_string()) {
            bail!("repeated reference {reference}; exports must be unique");
        }
        result.push(Invocation {
            number,
            reference: reference.into(),
            component: parts[0].into(),
            kind: parts[1].into(),
            name: parts[2].into(),
        });
    }
    Ok(result)
}

fn read_flow(
    path: &Path,
    flows: &mut BTreeMap<PathBuf, Flow>,
    stack: &mut Vec<PathBuf>,
) -> Result<()> {
    if stack.iter().any(|p| p == path) {
        bail!("runFlow cycle at {}", path.display());
    }
    if stack.len() >= 32 {
        bail!("runFlow depth exceeds 32");
    }
    // Walk cached flows again: a shared child may be reached through a deeper path.
    let source = std::fs::read_to_string(path)?;
    // The Lumi separator permits an empty header. A leading `---` is a YAML
    // document start, so a YAML multi-document reader alone cannot represent it.
    let mut offset = 0;
    let mut boundary = None;
    for line in source.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            boundary = Some((offset, offset + line.len()));
            break;
        }
        offset += line.len();
    }
    let (end, start) = boundary.context("flow requires canonical header --- commands")?;
    let header: serde_yaml::Value = serde_yaml::from_str(&source[..end])?;
    let commands: serde_yaml::Value = serde_yaml::from_str(&source[start..])?;
    let header = if header.is_null() {
        object()
    } else {
        serde_json::to_value(header)?
    };
    map(&header, "flow header")?;
    for field in ["input", "output", "env"] {
        if let Some(value) = header.get(field) {
            map(value, field)?;
        }
    }
    if let Some(output) = header.get("output").and_then(Value::as_object) {
        check_names(output.keys())?;
    }
    let commands: Vec<Value> = serde_json::from_value(serde_json::to_value(commands)?)
        .context("flow commands must be a sequence")?;
    stack.push(path.to_path_buf());
    walk_commands(
        &commands,
        path.parent().context("flow has no parent")?,
        flows,
        stack,
    )?;
    stack.pop();
    flows.insert(
        path.to_path_buf(),
        Flow {
            path: path.to_path_buf(),
            header,
            commands,
        },
    );
    Ok(())
}

fn walk_commands(
    commands: &[Value],
    base: &Path,
    flows: &mut BTreeMap<PathBuf, Flow>,
    stack: &mut Vec<PathBuf>,
) -> Result<()> {
    for command in commands {
        let Some(mapping) = command.as_object() else {
            if command.is_string() {
                crate::parser::yaml::parse_command_value(&serde_yaml::to_value(command)?)?
                    .context("empty command")?;
                continue;
            }
            bail!("command must be a string or mapping");
        };
        if let Some(when) = mapping.get("when") {
            if !when.is_boolean() && !when.is_string() {
                bail!("component when requires a boolean expression");
            }
        }
        for unsupported in ["repeat", "forEach", "retry", "conditional", "commands"] {
            if mapping.contains_key(unsupported) {
                bail!("{unsupported} is unsupported in component prototype");
            }
        }
        if let Some(flow) = mapping.get("runFlow") {
            let path = run_flow_path(flow)?;
            read_flow(&literal_path(base, Path::new(path))?, flows, stack)?;
        }
        if mapping.contains_key("match") {
            if mapping
                .keys()
                .any(|key| !matches!(key.as_str(), "match" | "cases" | "default" | "when"))
            {
                bail!("unknown field in match command");
            }
            let cases = mapping
                .get("cases")
                .and_then(Value::as_object)
                .context("match.cases must be an object")?;
            for branch in cases.values().chain(mapping.get("default")) {
                let commands = branch
                    .as_array()
                    .context("match branch must be a sequence")?;
                walk_commands(commands, base, flows, stack)?;
            }
        } else {
            let actions: Vec<_> = mapping.keys().filter(|k| k.as_str() != "when").collect();
            if actions.len() != 1 {
                bail!("command requires exactly one action");
            }
            let key = actions[0].as_str();
            if !matches!(
                key,
                "httpRequest"
                    | "setVar"
                    | "assertVar"
                    | "wait"
                    | "runFlow"
                    | "wsConnect"
                    | "wsSend"
                    | "wsReceive"
                    | "wsMark"
                    | "wsClose"
            ) {
                let mut leaf = mapping.clone();
                leaf.remove("when");
                crate::parser::yaml::parse_command_value(&serde_yaml::to_value(Value::Object(
                    leaf,
                ))?)?
                .context("empty command")?;
            }
        }
    }
    Ok(())
}

pub fn resolve(value: &Value, scope: &Value) -> Result<Value> {
    match value {
        Value::Array(values) => values
            .iter()
            .map(|v| resolve(v, scope))
            .collect::<Result<Vec<_>>>()
            .map(Value::Array),
        Value::Object(values) => values
            .iter()
            .map(|(k, v)| Ok((k.clone(), resolve(v, scope)?)))
            .collect::<Result<serde_json::Map<_, _>>>()
            .map(Value::Object),
        Value::String(text) => {
            let lookup = |path: &str| -> Result<Value> {
                if path.is_empty() {
                    bail!("empty variable path");
                }
                let mut current = scope;
                for part in path.split('.') {
                    current = (if current.is_array() {
                        part.parse::<usize>()
                            .ok()
                            .and_then(|index| current.get(index))
                    } else {
                        current.get(part)
                    })
                    .with_context(|| format!("unresolved variable {path}"))?;
                }
                Ok(current.clone())
            };
            if text.starts_with("${")
                && text.ends_with('}')
                && !text[2..text.len() - 1].contains("${")
                && !text[2..text.len() - 1].contains('}')
            {
                return lookup(&text[2..text.len() - 1]);
            }
            let mut remaining = text.as_str();
            let mut result = String::new();
            while let Some(start) = remaining.find("${") {
                result.push_str(&remaining[..start]);
                let rest = &remaining[start + 2..];
                let end = rest.find('}').context("unterminated variable expression")?;
                let value = lookup(&rest[..end])?;
                match value {
                    Value::String(s) => result.push_str(&s),
                    Value::Number(n) => result.push_str(&n.to_string()),
                    Value::Bool(b) => result.push_str(if b { "true" } else { "false" }),
                    _ => bail!("embedded substitution requires string, number, or boolean"),
                }
                remaining = &rest[end + 1..];
            }
            result.push_str(remaining);
            Ok(Value::String(result))
        }
        _ => Ok(value.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("lumi-model-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }
        fn root(&self, steps: &str) -> PathBuf {
            self.write(
                "flow.yaml",
                "input: {flag: false}\n---\n- setVar: {name: result, value: true}\n",
            );
            self.write("root.yaml", &format!("name: sample\ncomponents:\n  Server:\n    action:\n      first: {{flow: flow.yaml}}\n      second: {{flow: flow.yaml}}\nsteps:\n{steps}\n"))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn resolves_typed_values_and_scalar_interpolation() {
        let scope = json!({"a": {"flag": false, "n": 3, "items": [1], "nil": null}});
        assert_eq!(resolve(&json!({"v": "${a.flag}", "list": "${a.items}", "n": "n=${a.n}", "nil": "${a.nil}"}), &scope).unwrap(), json!({"v":false,"list":[1],"n":"n=3","nil":null}));
        assert!(resolve(&json!("${missing}"), &scope).is_err());
        assert!(resolve(&json!("items=${a.items}"), &scope).is_err());
        assert!(resolve(&json!("nil=${a.nil}"), &scope).is_err());
    }
    #[test]
    fn loads_sorted_steps_and_preserves_explicit_header() {
        let f = Fixture::new();
        let path = f.root("  2: Server.action.second\n  1: Server.action.first");
        assert!(is_component(&path).unwrap());
        let plan = load(&path).unwrap();
        assert_eq!(plan.steps[0].reference, "Server.action.first");
        assert_eq!(
            plan.flows.values().next().unwrap().header,
            json!({"input":{"flag":false}})
        );
        assert_eq!(
            plan.flows.values().next().unwrap().commands[0]["setVar"]["value"],
            true
        );
    }
    #[test]
    fn rejects_invalid_numbering_references_and_duplicate_keys() {
        let f = Fixture::new();
        for steps in [
            "  0: Server.action.first",
            "  2: Server.action.first",
            "  '1': Server.action.first",
            "  1: Server.action.absent",
            "  1: Server.action.first\n  2: Server.action.first",
            "  1: Server.action.first\n  1: Server.action.second",
        ] {
            assert!(load(&f.root(steps)).is_err(), "accepted {steps}");
        }
    }
    #[test]
    fn legacy_detection_reads_only_header() {
        let f = Fixture::new();
        assert!(
            !is_component(&f.write("legacy.yaml", "platform: web\n---\n- see: Hello\n")).unwrap()
        );
    }
    #[test]
    fn rejects_cycles_missing_files_unknown_fields_and_dynamic_paths() {
        let f = Fixture::new();
        let path = f.root("  1: Server.action.first");
        f.write("flow.yaml", "{}\n---\n- runFlow: flow.yaml\n");
        assert!(load(&path).is_err());
        f.write("flow.yaml", "{}\n---\n- runFlow: absent.yaml\n");
        assert!(load(&path).is_err());
        f.write("flow.yaml", "{}\n---\n- runFlow: '${input.path}'\n");
        assert!(load(&path).is_err());
        f.root("  1: Server.action.first");
        let content = std::fs::read_to_string(&path).unwrap();
        f.write("root.yaml", &(content + "unknown: true\n"));
        assert!(load(&path).is_err());
    }
    #[test]
    fn loads_profile_and_nested_relative_flow() {
        let f = Fixture::new();
        let path = f.root("  1: Server.action.first");
        f.write(
            "flow.yaml",
            "{}\n---\n- runFlow: {file: nested/child.yaml}\n",
        );
        f.write(
            "nested/child.yaml",
            "output: {answer: '${local.answer}'}\n---\n- setVar: {name: answer, value: 42}\n",
        );
        f.write(
            "profile.yaml",
            "version: 1\ncomponents:\n  Server:\n    data: {port: 1234}\n",
        );
        let content = std::fs::read_to_string(&path).unwrap();
        f.write("root.yaml", &(content + "profile: profile.yaml\n"));
        let plan = load(&path).unwrap();
        assert_eq!(plan.flows.len(), 2);
        assert_eq!(plan.profiles["Server"]["data"]["port"], 1234);
    }

    #[test]
    fn rejects_forward_outputs_unknown_exports_and_missing_static_inputs() {
        let f = Fixture::new();
        let path = f.root("  1: Server.action.first\n  2: Server.action.second");
        let root = std::fs::read_to_string(&path).unwrap();
        f.write(
            "flow.yaml",
            "{}\n---\n- setVar: {name: result, value: '${outputs.Server.action.second.value}'}\n",
        );
        assert!(load(&path).is_err());
        f.write(
            "flow.yaml",
            "{}\n---\n- setVar: {name: result, value: '${inputs.absent}'}\n",
        );
        assert!(load(&path).is_err());
        f.write(
            "flow.yaml",
            "{}\n---\n- setVar: {name: result, value: true}\n",
        );
        f.write(
            "second.yaml",
            "{}\n---\n- setVar: {name: result, value: '${outputs.Server.action.first.missing}'}\n",
        );
        f.write(
            "root.yaml",
            &root.replace("second: {flow: flow.yaml}", "second: {flow: second.yaml}"),
        );
        assert!(load(&path).is_err());
    }

    #[test]
    fn rejects_unknown_commands_before_execution() {
        let f = Fixture::new();
        let path = f.root("  1: Server.action.first");
        f.write(
            "flow.yaml",
            "{}\n---\n- unknownProtocol: {url: 'http://localhost'}\n",
        );
        assert!(load(&path).is_err());
    }

    #[test]
    fn loads_run_flow_path_alias_and_rejects_ambiguous_path() {
        let f = Fixture::new();
        let path = f.root("  1: Server.action.first");
        f.write("child.yaml", "{}\n---\n- wait: 1\n");
        f.write("flow.yaml", "{}\n---\n- runFlow: {path: child.yaml}\n");
        assert_eq!(load(&path).unwrap().flows.len(), 2);
        f.write(
            "flow.yaml",
            "{}\n---\n- runFlow: {path: child.yaml, file: child.yaml}\n",
        );
        assert!(load(&path).is_err());
    }

    #[test]
    fn empty_canonical_header_and_separator_inside_text_are_supported() {
        let f = Fixture::new();
        let path = f.root("  1: Server.action.first");
        f.write(
            "flow.yaml",
            "---\n- setVar: {name: text, value: 'before---after'}\n",
        );
        let plan = load(&path).unwrap();
        let flow = plan.flows.values().next().unwrap();
        assert_eq!(flow.header, object());
        assert_eq!(flow.commands[0]["setVar"]["value"], "before---after");
    }
}
