//! Experimental component flow runner. Legacy entry points retain their behavior.
mod boundary;
pub mod data;
mod document;
pub mod model;
mod socket;
mod ui;
use anyhow::{bail, ensure, Context, Result};
use model::{Binding, Invocation, Plan};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::{collections::BTreeMap, io::Write, path::Path, time::Instant};
use tokio::time::{timeout, Duration};
pub use ui::{LegacyUi, Ui};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReport {
    pub document_kind: &'static str,
    pub run_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    pub status: String,
    pub invocations: Vec<InvocationReport>,
    pub cleanup_errors: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvocationReport {
    pub phase: String,
    pub step_number: usize,
    pub reference: String,
    pub status: String,
    pub error: Option<String>,
    pub commands: Vec<Value>,
}

/// Offline graph inspection, also used by validate/list before any driver discovery.
pub fn inspect(path: &Path) -> Result<Plan> {
    inspect_selected(path, None, None)
}

pub fn inspect_selected(
    path: &Path,
    selected: Option<&str>,
    record: Option<&Value>,
) -> Result<Plan> {
    let plan = model::load_selected(path, selected, record)?;
    validate_commands(&plan)?;
    Ok(plan)
}

fn validate_commands(plan: &Plan) -> Result<()> {
    fn walk(commands: &[Value]) -> Result<()> {
        for command in commands {
            let (name, params) = action(command)?;
            if crate::protocols::is_command(name) {
                crate::protocols::validate(name, params)?;
                continue;
            }
            ensure!(
                params.get("soft") != Some(&json!(true)),
                "soft assertions are unsupported in component prototype"
            );
            let contract: Option<(&[&str], &[&str])> = match name {
                "httpRequest" => Some((
                    &[
                        "url",
                        "method",
                        "headers",
                        "body",
                        "saveResponse",
                        "saveAs",
                        "timeoutMs",
                        "expectedStatus",
                    ],
                    &["url", "method"],
                )),
                "setVar" => Some((&["name", "value"], &["name", "value"])),
                "assertVar" => Some((&["name", "expected"], &["name", "expected"])),
                "wsConnect" => Some((
                    &["session", "url", "headers", "timeoutMs", "buffer", "saveAs"],
                    &["session", "url"],
                )),
                "wsSend" => Some((&["session", "text", "json", "timeoutMs"], &["session"])),
                "wsReceive" => Some((
                    &["session", "after", "withinMs", "match", "saveAs"],
                    &["session", "after", "withinMs", "match"],
                )),
                "wsMark" => Some((&["session", "saveAs"], &["session", "saveAs"])),
                "wsClose" => Some((&["session"], &["session"])),
                "runFlow" if params.is_object() => {
                    Some((&["path", "file", "vars", "saveOutput"], &[]))
                }
                "match" => {
                    for branch in command["cases"]
                        .as_object()
                        .context("match.cases must be a map")?
                        .values()
                        .chain(command.get("default"))
                    {
                        walk(
                            branch
                                .as_array()
                                .context("match branch must be a command list")?,
                        )?;
                    }
                    None
                }
                _ => None,
            };
            if let Some((allowed, required)) = contract {
                let map = params
                    .as_object()
                    .with_context(|| format!("{name} expects a map"))?;
                for key in map.keys() {
                    ensure!(
                        allowed.contains(&key.as_str()),
                        "unknown {name} field: {key}"
                    );
                }
                for key in required {
                    ensure!(map.contains_key(*key), "missing {name}.{key}");
                }
                if name == "wsSend" {
                    ensure!(
                        map.contains_key("text") ^ map.contains_key("json"),
                        "wsSend needs exactly one of text/json"
                    );
                }
                if name == "wsConnect" {
                    if let Some(buffer) = map.get("buffer") {
                        for key in buffer.as_object().context("buffer must be a map")?.keys() {
                            ensure!(
                                ["maxMessages", "maxBytes"].contains(&key.as_str()),
                                "unknown buffer field: {key}"
                            );
                        }
                    }
                }
                for key in ["name", "saveAs"] {
                    if key == "name" && name != "setVar" {
                        continue;
                    }
                    if let Some(name) = map
                        .get(key)
                        .and_then(Value::as_str)
                        .filter(|name| !name.contains("${"))
                    {
                        validate_local_name(name)?;
                    }
                }
                for key in ["timeoutMs", "withinMs"] {
                    if let Some(value) = map
                        .get(key)
                        .filter(|value| !value.as_str().is_some_and(|s| s.contains("${")))
                    {
                        ensure!(
                            value.as_u64().is_some_and(|n| n > 0 && n <= 86_400_000),
                            "{key} must be a positive bounded integer"
                        );
                    }
                }
                if name == "wsReceive" {
                    ensure!(
                        map["match"].as_object().is_some_and(|m| !m.is_empty()),
                        "wsReceive.match must be a nonempty map"
                    );
                }
                if name == "runFlow" {
                    if let Some(vars) = map.get("vars") {
                        ensure!(vars.is_object(), "runFlow.vars must be a map");
                    }
                    if let Some(saves) = map.get("saveOutput") {
                        for (local, export) in saves
                            .as_object()
                            .context("runFlow.saveOutput must be a map")?
                        {
                            validate_local_name(local)?;
                            ensure!(
                                !export
                                    .as_str()
                                    .context("saveOutput export must be a string")?
                                    .is_empty(),
                                "saveOutput export must not be empty"
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }
    for flow in plan.flows.values() {
        walk(&flow.commands).with_context(|| format!("flow {}", flow.path.display()))?;
    }
    Ok(())
}

pub async fn run(path: &Path, output: &Path, events: bool) -> Result<RunReport> {
    let mut ui = LegacyUi::new(output);
    run_with_ui(path, output, events, &mut ui).await
}

/// Injecting UI permits local transport tests without opening a device or browser.
pub async fn run_with_ui(
    path: &Path,
    output: &Path,
    events: bool,
    ui: &mut dyn Ui,
) -> Result<RunReport> {
    let plan = inspect(path)?;
    execute_plan(plan, output, events, ui).await
}

pub async fn run_selected(
    path: &Path,
    selected: Option<&str>,
    record: Option<&Value>,
    output: &Path,
    events: bool,
) -> Result<RunReport> {
    let plan = inspect_selected(path, selected, record)?;
    let mut ui = LegacyUi::new(output);
    execute_plan(plan, output, events, &mut ui).await
}

/// Preflight every record before opening a driver or network connection.
pub async fn run_records(
    path: &Path,
    selected: Option<&str>,
    records: &[Value],
    output: &Path,
    events: bool,
) -> Result<()> {
    ensure!(!records.is_empty(), "data records must not be empty");
    let plans = records
        .iter()
        .enumerate()
        .map(|(i, record)| {
            inspect_selected(path, selected, Some(record))
                .with_context(|| format!("data record {}", i + 1))
        })
        .collect::<Result<Vec<_>>>()?;
    let run = plans.first().and_then(|plan| plan.run.clone());
    let name = plans.first().map(|plan| plan.name.clone());
    std::fs::create_dir_all(output)?;
    let mut rows = Vec::new();
    let mut failed = false;
    for (index, plan) in plans.into_iter().enumerate() {
        let folder = format!("record-{}", index + 1);
        let destination = output.join(&folder);
        let mut ui = LegacyUi::new(&destination);
        let result = execute_plan(plan, &destination, events, &mut ui).await;
        failed |= result.is_err();
        rows.push(json!({"record":index+1,"manifest":format!("{folder}/run.json"),"status":if result.is_ok(){"passed"}else{"failed"},"error":result.err().map(|e|format!("{e:#}"))}));
    }
    std::fs::write(
        output.join("run.json"),
        serde_json::to_vec_pretty(
            &json!({"documentKind":"testcase-dataset","name":name,"run":run,"status":if failed{"failed"}else{"passed"},"records":rows}),
        )?,
    )?;
    ensure!(!failed, "one or more data records failed; see run.json");
    Ok(())
}

async fn execute_plan(
    plan: Plan,
    output: &Path,
    events: bool,
    ui: &mut dyn Ui,
) -> Result<RunReport> {
    std::fs::create_dir_all(output)?;
    let event_file = if events {
        Some(std::fs::File::create(output.join("events.jsonl"))?)
    } else {
        None
    };
    let mut runner = Execution {
        plan: &plan,
        ui,
        sessions: socket::Sessions::new(),
        tools: crate::protocols::Tools::new(),
        outputs: json!({}),
        commands: vec![],
        events: event_file,
        run_id: uuid::Uuid::new_v4().to_string(),
        location: json!({}),
    };
    let mut report = RunReport {
        document_kind: if plan.run.is_some() {
            "testcase"
        } else {
            "component-prototype"
        },
        run_id: runner.run_id.clone(),
        name: plan.name.clone(),
        run: plan.run.clone(),
        status: "passed".into(),
        invocations: vec![],
        cleanup_errors: vec![],
    };
    let mut primary: Option<String> = None;
    for (phase, invocations) in [("setup", &plan.setup), ("steps", &plan.steps)] {
        for invocation in invocations {
            if primary.is_some() {
                report.invocations.push(invocation_report(
                    phase,
                    invocation,
                    "skipped",
                    None,
                    vec![],
                ));
                continue;
            }
            let result = tokio::select! {
                result = runner.invoke(invocation) => result,
                _ = tokio::signal::ctrl_c() => Err(anyhow::anyhow!("cancelled")),
            };
            let error = result.err().map(|e| format!("{e:#}"));
            let status = if error.is_some() { "failed" } else { "passed" };
            report.invocations.push(invocation_report(
                phase,
                invocation,
                status,
                error.clone(),
                std::mem::take(&mut runner.commands),
            ));
            primary = error;
        }
    }
    for invocation in &plan.teardown {
        let result = timeout(Duration::from_secs(10), runner.invoke(invocation)).await;
        let error = match result {
            Ok(result) => result.err().map(|e| format!("{e:#}")),
            Err(_) => Some("cleanup_failed: teardown timeout".into()),
        };
        if let Some(error) = &error {
            report.cleanup_errors.push(error.clone());
        }
        report.invocations.push(invocation_report(
            if plan.run.is_some() {
                "cleanup"
            } else {
                "teardown"
            },
            invocation,
            if error.is_some() { "failed" } else { "passed" },
            error,
            std::mem::take(&mut runner.commands),
        ));
    }
    report
        .cleanup_errors
        .extend(runner.sessions.close_all().await);
    report.cleanup_errors.extend(runner.tools.close_all().await);
    match timeout(Duration::from_secs(10), runner.ui.finish()).await {
        Ok(errors) => report.cleanup_errors.extend(errors),
        Err(_) => report.cleanup_errors.push("UI cleanup timed out".into()),
    }
    if primary.is_some() {
        report.status = "failed".into();
    } else if !report.cleanup_errors.is_empty() {
        report.status = "cleanup_failed".into();
    }
    if let Err(error) = runner.event(json!({"type":"runFinished","status":report.status})) {
        report
            .cleanup_errors
            .push(format!("event sink failure: {error}"));
        if primary.is_none() {
            report.status = "cleanup_failed".into();
        }
    }
    // Component reports intentionally omit variable values and raw request/message bodies.
    std::fs::write(output.join("run.json"), serde_json::to_vec_pretty(&report)?)?;
    if let Some(error) = primary {
        bail!("{error}");
    }
    ensure!(report.cleanup_errors.is_empty(), "cleanup_failed");
    Ok(report)
}

fn invocation_report(
    phase: &str,
    invocation: &Invocation,
    status: &str,
    error: Option<String>,
    commands: Vec<Value>,
) -> InvocationReport {
    InvocationReport {
        phase: phase.into(),
        step_number: invocation.number,
        reference: invocation.reference.clone(),
        status: status.into(),
        error,
        commands,
    }
}

struct Execution<'a> {
    plan: &'a Plan,
    ui: &'a mut dyn Ui,
    sessions: socket::Sessions,
    tools: crate::protocols::Tools,
    outputs: Value,
    commands: Vec<Value>,
    events: Option<std::fs::File>,
    run_id: String,
    location: Value,
}

struct Frame {
    input: Value,
    local: Map<String, Value>,
    profile: Value,
    header: Value,
}
impl Frame {
    fn scope(&self, plan: &Plan, outputs: &Value) -> Value {
        let mut scope = self.local.clone();
        scope.extend(self.input.as_object().cloned().unwrap_or_default());
        scope.insert("input".into(), self.input.clone());
        if plan.run.is_none() {
            scope.insert("inputs".into(), plan.inputs.clone());
        }
        scope.insert("local".into(), Value::Object(self.local.clone()));
        scope.insert("profile".into(), self.profile.clone());
        scope.insert("outputs".into(), outputs.clone());
        Value::Object(scope)
    }
}

impl Execution<'_> {
    fn event(&mut self, mut value: Value) -> Result<()> {
        value["runId"] = json!(self.run_id);
        if let Some(run) = &self.plan.run {
            value["run"] = json!(run);
        }
        value["location"] = self.location.clone();
        if let Some(file) = &mut self.events {
            serde_json::to_writer(&mut *file, &value)?;
            writeln!(file)?;
        }
        Ok(())
    }

    async fn invoke(&mut self, invocation: &Invocation) -> Result<()> {
        self.location = json!({"stepNumber":invocation.number,"reference":invocation.reference});
        self.event(json!({"type":"invocationStarted"}))?;
        let component = &self.plan.components[&invocation.component];
        let binding = if invocation.kind == "action" {
            &component.action[&invocation.name]
        } else {
            &component.expect[&invocation.name]
        };
        let profile = self
            .plan
            .profiles
            .get(&invocation.component)
            .cloned()
            .unwrap_or_else(|| json!({}));
        let scope = json!({"inputs":self.plan.inputs,"data":self.plan.inputs,"profile":profile,"outputs":self.outputs});
        let mut input = model::resolve(&component.input, &scope)?
            .as_object()
            .cloned()
            .context("component input must be a map")?;
        input.extend(
            model::resolve(&binding.input, &scope)?
                .as_object()
                .cloned()
                .context("binding input must be a map")?,
        );
        let exported = self
            .flow(
                &invocation.component,
                binding,
                Value::Object(input),
                profile,
            )
            .await?;
        let component_outputs = self
            .outputs
            .as_object_mut()
            .unwrap()
            .entry(invocation.component.clone())
            .or_insert_with(|| json!({}));
        let kind_outputs = component_outputs
            .as_object_mut()
            .unwrap()
            .entry(invocation.kind.clone())
            .or_insert_with(|| json!({}));
        kind_outputs[&invocation.name] = exported;
        self.event(json!({"type":"invocationPassed"}))?;
        Ok(())
    }

    async fn flow(
        &mut self,
        component: &str,
        binding: &Binding,
        supplied: Value,
        profile: Value,
    ) -> Result<Value> {
        let flow = &self.plan.flows[&binding.flow];
        let mut frame = Frame {
            input: supplied,
            local: Map::new(),
            profile,
            header: flow.header.clone(),
        };
        let mut defaults = model::resolve(
            flow.header.get("input").unwrap_or(&json!({})),
            &frame.scope(self.plan, &self.outputs),
        )?
        .as_object()
        .cloned()
        .context("flow.input must be a map")?;
        defaults.extend(
            frame
                .input
                .as_object()
                .cloned()
                .context("flow input must be map")?,
        );
        frame.input = Value::Object(defaults);
        for key in ["env", "vars"] {
            if let Some(vars) = flow.header.get(key).and_then(Value::as_object) {
                for (name, value) in vars {
                    let value = model::resolve(value, &frame.scope(self.plan, &self.outputs))?;
                    set_local(&mut frame.local, name, value)?;
                }
            }
        }
        self.execute_set(component, &flow.path, &flow.commands, &mut frame, "")
            .await?;
        let mut exports = flow
            .header
            .get("output")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        exports.extend(binding.output.clone());
        model::resolve(
            &Value::Object(exports),
            &frame.scope(self.plan, &self.outputs),
        )
    }

    async fn execute_set(
        &mut self,
        component: &str,
        path: &Path,
        commands: &[Value],
        frame: &mut Frame,
        prefix: &str,
    ) -> Result<()> {
        for (index, raw) in commands.iter().enumerate() {
            let command_path = format!("{prefix}{index}");
            let (name, params) = action(raw)?;
            if let Some(condition) = raw.get("when") {
                let enabled = model::resolve(condition, &frame.scope(self.plan, &self.outputs))?
                    .as_bool()
                    .context("prototype when must resolve to boolean")?;
                if !enabled {
                    self.commands.push(json!({"source":path,"commandPath":command_path,"command":name,"status":"skipped"}));
                    continue;
                }
            }
            let started = Instant::now();
            self.event(json!({"type":"commandStarted","source":path,"commandPath":command_path,"command":name}))?;
            let result = self
                .command(component, path, raw, name, params, frame, &command_path)
                .await;
            let error = result.as_ref().err().map(|e| format!("{e:#}"));
            let record = json!({"source":path,"commandPath":command_path,"command":name,"status":if result.is_ok(){"passed"}else{"failed"},"durationMs":started.elapsed().as_millis() as u64,"error":error});
            self.commands.push(record.clone());
            self.event(json!({"type":"commandFinished","record":record}))?;
            result
                .with_context(|| format!("{} command {command_path} ({name})", path.display()))?;
        }
        Ok(())
    }

    async fn command(
        &mut self,
        component: &str,
        path: &Path,
        raw: &Value,
        name: &str,
        params: &Value,
        frame: &mut Frame,
        command_path: &str,
    ) -> Result<()> {
        let scope = frame.scope(self.plan, &self.outputs);
        if name == "runFlow" {
            let child_path = params
                .as_str()
                .or_else(|| {
                    params
                        .get("path")
                        .or_else(|| params.get("file"))
                        .and_then(Value::as_str)
                })
                .context("runFlow path required")?;
            let file = path.parent().unwrap().join(child_path).canonicalize()?;
            let vars = model::resolve(params.get("vars").unwrap_or(&json!({})), &scope)?;
            let binding = Binding {
                flow: file,
                input: json!({}),
                output: BTreeMap::new(),
            };
            let exports =
                Box::pin(self.flow(component, &binding, vars, frame.profile.clone())).await?;
            if let Some(saves) = params.get("saveOutput") {
                let saves = saves
                    .as_object()
                    .context("runFlow.saveOutput must be a map")?;
                let mut saved = frame.local.clone();
                for (name, key) in saves {
                    let key = key
                        .as_str()
                        .context("saveOutput values must be export names")?;
                    set_local(
                        &mut saved,
                        name,
                        exports.get(key).cloned().context("child output missing")?,
                    )?;
                }
                frame.local = saved;
            }
            return Ok(());
        }
        if name == "match" {
            let value = model::resolve(params, &scope)?;
            let key = match value {
                Value::String(s) => s,
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => bail!("match requires scalar"),
            };
            let branch = raw["cases"].get(&key).or_else(|| raw.get("default"));
            if let Some(branch) = branch {
                Box::pin(self.execute_set(
                    component,
                    path,
                    branch.as_array().context("match branch list required")?,
                    frame,
                    &format!("{command_path}.case."),
                ))
                .await?;
            }
            return Ok(());
        }
        let params = model::resolve(params, &scope)?;
        if crate::protocols::is_command(name) {
            let result = self
                .tools
                .execute(
                    component,
                    name,
                    &params,
                    path.parent().unwrap_or(Path::new(".")),
                )
                .await?;
            if let Some(value) = result {
                save_as(frame, &params, value)?;
            }
            return Ok(());
        }
        let duration = millis(&params, "timeoutMs", 10000)?;
        match name {
            "setVar" => set_local(
                &mut frame.local,
                text(&params, "name")?,
                params
                    .get("value")
                    .cloned()
                    .context("setVar.value required")?,
            )?,
            "assertVar" => {
                let variable = text(&params, "name")?;
                let value = model::resolve(&json!(format!("${{{variable}}}")), &scope)?;
                ensure!(
                    value == params["expected"],
                    "assertion_failed: variable {variable} does not match expected value"
                );
            }
            "wait" => {
                let ms = params
                    .as_u64()
                    .or_else(|| params.get("ms").and_then(Value::as_u64))
                    .context("wait needs milliseconds")?;
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
            "httpRequest" => {
                let saves = http_request(&params, duration).await?;
                let mut local = frame.local.clone();
                for (name, value) in saves {
                    set_local(&mut local, &name, value)?;
                }
                frame.local = local;
            }
            "wsConnect" => {
                let headers = string_map(params.get("headers"))?;
                let limit =
                    |key, default| millis(&params["buffer"], key, default).map(|v| v as usize);
                let cursor = self
                    .sessions
                    .connect(
                        component,
                        text(&params, "session")?,
                        text(&params, "url")?,
                        &headers,
                        duration,
                        limit("maxMessages", 4096)?,
                        limit("maxBytes", 8388608)?,
                    )
                    .await?;
                save_as(frame, &params, json!(cursor))?;
            }
            "wsMark" => {
                let cursor = self
                    .sessions
                    .mark(component, text(&params, "session")?)
                    .await?;
                save_as(frame, &params, json!(cursor))?;
            }
            "wsSend" => {
                let message = if let Some(value) = params.get("json") {
                    serde_json::to_string(value)?
                } else {
                    text(&params, "text")?.to_owned()
                };
                self.sessions
                    .send(component, text(&params, "session")?, message, duration)
                    .await?;
            }
            "wsReceive" => {
                let expected: BTreeMap<String, Value> = serde_json::from_value(
                    params
                        .get("match")
                        .cloned()
                        .context("wsReceive.match required")?,
                )?;
                ensure!(!expected.is_empty(), "wsReceive.match must not be empty");
                let value = self
                    .sessions
                    .receive(
                        component,
                        text(&params, "session")?,
                        text(&params, "after")?,
                        millis(&params, "withinMs", 10000)?,
                        &expected,
                    )
                    .await?;
                save_as(frame, &params, value)?;
            }
            "wsClose" => {
                self.sessions
                    .close(component, text(&params, "session")?)
                    .await?
            }
            _ => {
                let mut header = frame
                    .header
                    .as_object()
                    .cloned()
                    .context("header map required")?;
                for key in ["input", "output", "vars", "env"] {
                    header.remove(key);
                }
                let header = model::resolve(&Value::Object(header), &scope)?;
                let command = if raw.is_string() {
                    json!(name)
                } else {
                    json!({name:params})
                };
                let profile = if self.plan.run.is_some() {
                    json!({"ui":header})
                } else {
                    frame.profile.clone()
                };
                self.ui
                    .execute(
                        component,
                        &profile,
                        &header,
                        path.parent().unwrap(),
                        &command,
                    )
                    .await?;
            }
        }
        Ok(())
    }
}

fn action(command: &Value) -> Result<(&str, &Value)> {
    if let Some(name) = command.as_str() {
        return Ok((name, &Value::Null));
    }
    let object = command
        .as_object()
        .context("command must be map or shorthand")?;
    let (name, params) = object
        .iter()
        .find(|(key, _)| !["when", "cases", "default"].contains(&key.as_str()))
        .context("command action required")?;
    Ok((name, params))
}
fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("{key} must be a string"))
}
fn millis(value: &Value, key: &str, default: u64) -> Result<u64> {
    let ms = match value.get(key) {
        Some(value) => value
            .as_u64()
            .with_context(|| format!("{key} must be positive integer"))?,
        None => default,
    };
    ensure!(
        ms > 0 && ms <= 86_400_000,
        "{key} must be between 1 and 86400000"
    );
    Ok(ms)
}
fn set_local(local: &mut Map<String, Value>, name: &str, value: Value) -> Result<()> {
    validate_local_name(name)?;
    local.insert(name.into(), value);
    Ok(())
}
fn validate_local_name(name: &str) -> Result<()> {
    ensure!(
        !["input", "inputs", "profile", "outputs", "local"].contains(&name)
            && name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        "invalid or reserved local name"
    );
    Ok(())
}
fn save_as(frame: &mut Frame, params: &Value, value: Value) -> Result<()> {
    if let Some(name) = params.get("saveAs") {
        set_local(
            &mut frame.local,
            name.as_str().context("saveAs must be string")?,
            value,
        )?;
    }
    Ok(())
}
fn string_map(value: Option<&Value>) -> Result<BTreeMap<String, String>> {
    Ok(match value {
        Some(value) => serde_json::from_value(value.clone())?,
        None => BTreeMap::new(),
    })
}

async fn http_request(params: &Value, duration: u64) -> Result<Map<String, Value>> {
    let operation = async {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| anyhow::anyhow!("transport_error: HTTP client configuration"))?;
        let method = text(params, "method")?
            .parse::<reqwest::Method>()
            .map_err(|_| anyhow::anyhow!("invalid HTTP method"))?;
        let mut request = client.request(method, text(params, "url")?);
        for (name, value) in string_map(params.get("headers"))? {
            request = request.header(name, value);
        }
        if let Some(body) = params.get("body") {
            request = if let Some(text) = body.as_str() {
                request.body(text.to_owned())
            } else {
                request.json(body)
            };
        }
        let response = request
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("transport_error: HTTP request failed"))?;
        let status = response.status().as_u16();
        let accepted = if let Some(expected) = params.get("expectedStatus") {
            expected
                .as_array()
                .context("expectedStatus must be status list")?
                .iter()
                .any(|n| n.as_u64() == Some(status as u64))
        } else {
            (200..300).contains(&status)
        };
        ensure!(
            accepted,
            "assertion_failed: unexpected HTTP status {status}"
        );
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let headers: BTreeMap<String, String> = response
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_owned()))
            .collect();
        let bytes = response
            .bytes()
            .await
            .map_err(|_| anyhow::anyhow!("transport_error: HTTP body read failed"))?;
        let body = if content_type.contains("json") {
            serde_json::from_slice(&bytes)
                .map_err(|_| anyhow::anyhow!("transport_error: invalid JSON response"))?
        } else {
            json!(String::from_utf8_lossy(&bytes))
        };
        let mut saved = Map::new();
        if let Some(mapping) = params.get("saveResponse") {
            for (name, path) in mapping.as_object().context("saveResponse must be map")? {
                let path = path.as_str().context("saveResponse path must be string")?;
                let pointer = if path.starts_with('/') {
                    path.to_owned()
                } else {
                    format!("/{}", path.replace('.', "/"))
                };
                let value = if path == "$" || path == "." {
                    &body
                } else {
                    body.pointer(&pointer)
                        .context("HTTP response path missing")?
                };
                saved.insert(name.clone(), value.clone());
            }
        }
        if let Some(name) = params.get("saveAs") {
            saved.insert(
                name.as_str().context("saveAs must be string")?.into(),
                json!({"status":status,"headers":headers,"body":body}),
            );
        }
        Ok(saved)
    };
    timeout(Duration::from_millis(duration), operation)
        .await
        .map_err(|_| anyhow::anyhow!("transport_error: HTTP timeout"))?
}
