use crate::adapter::{AdapterObservationError, AdapterStatus, TargetAdapter, TargetScope};
use crate::parser::types::{TargetId, TestCommand};
use crate::parser::yaml::parse_command_value;
use crate::runner::context::TestContext;
use crate::scenario::compiler::contract_v2_value_matches;
use crate::scenario::contract_v2::*;
use crate::scenario::{Actor, ExecutionKind};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::future::Future;
use std::pin::Pin;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvocationIdentityV2 {
    pub target_id: String,
    pub core_step_id: String,
    pub implementation: ImplementationKeyV2,
    pub command_path: Vec<usize>,
    pub command_index: usize,
    pub correlation_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandResultV2 {
    pub target_id: String,
    pub core_step_id: String,
    pub correlation_id: String,
    pub status: AdapterStatus,
    pub command: String,
    pub actor: Actor,
    pub implementation: ImplementationKeyV2,
    pub command_path: Vec<usize>,
    pub command_index: usize,
    pub source: String,
    pub captured_at_utc: String,
    pub normalized: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_evidence: Option<serde_json::Value>,
    pub raw_refs: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedObservationV2 {
    pub value: Value,
    pub source: String,
    pub captured_at_utc: String,
    #[serde(default)]
    pub raw_refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImplementationRunResultV2 {
    pub target_id: String,
    pub core_step_id: String,
    pub correlation_id: String,
    pub status: AdapterStatus,
    pub implementation: ImplementationKeyV2,
    pub outputs: BTreeMap<String, Value>,
    pub commands: Vec<CommandResultV2>,
    pub observations: BTreeMap<String, TypedObservationV2>,
    pub observation_gaps: BTreeMap<String, String>,
    pub raw_refs: Vec<String>,
    pub error: Option<String>,
}

#[async_trait]
pub trait ScenarioCommandBridgeV2: Send {
    async fn execute_command(
        &mut self,
        actor: &Actor,
        command: &TestCommand,
        identity: &InvocationIdentityV2,
    ) -> Result<CommandResultV2, String>;

    async fn observe_ui(
        &mut self,
        actor: &Actor,
        selector: &Value,
        field: UiObservationFieldV2,
        identity: &InvocationIdentityV2,
    ) -> Result<TypedObservationV2, String>;

    async fn observe_source(
        &mut self,
        actor: &Actor,
        source: &str,
        target_id: &str,
        identity: &InvocationIdentityV2,
    ) -> Result<BTreeMap<String, TypedObservationV2>, AdapterObservationError>;
}

/// Bridge that delegates commands to the existing multi-target adapters.
/// App commands reach `TestExecutor`/`PlatformDriver`; HC V3 commands reach
/// `HcGatewayAdapter`/`HcProtocolBackend`. It creates evidence artifacts in
/// memory-selected run directories and never creates an intermediate flow.
pub struct ExistingCommandBridgeV2 {
    adapters: BTreeMap<Actor, Box<dyn TargetAdapter>>,
    context: TestContext,
    output_root: PathBuf,
    sequence: u64,
}

impl ExistingCommandBridgeV2 {
    pub fn new(
        adapters: BTreeMap<Actor, Box<dyn TargetAdapter>>,
        mut context: TestContext,
        output_root: impl Into<PathBuf>,
    ) -> Self {
        context.vars.clear();
        Self {
            adapters,
            context,
            output_root: output_root.into(),
            sequence: 0,
        }
    }

    fn save_artifact(&mut self, category: &str, value: &Value) -> Result<String, String> {
        self.sequence = self.sequence.saturating_add(1);
        let relative = format!("raw/implementation/{category}/{:06}.json", self.sequence);
        let path = self.output_root.join(&relative);
        let parent = path
            .parent()
            .ok_or_else(|| "artifact path has no parent".to_string())?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
        fs::write(path, bytes).map_err(|error| error.to_string())?;
        Ok(relative)
    }
}

#[async_trait]
impl ScenarioCommandBridgeV2 for ExistingCommandBridgeV2 {
    async fn execute_command(
        &mut self,
        actor: &Actor,
        command: &TestCommand,
        identity: &InvocationIdentityV2,
    ) -> Result<CommandResultV2, String> {
        let Some(adapter) = self.adapters.get_mut(actor) else {
            return Err(format!("no existing Lumi adapter attached for actor {}", actor.as_str()));
        };
        self.context.vars.clear();
        adapter.update_context(&self.context);
        let target = target_id_for_actor(actor)?;
        let scope = TargetScope {
            target,
            depth: identity.command_path.len().saturating_sub(1),
            command_index: identity.command_index,
            correlation_id: identity.correlation_id.clone(),
        };
        let result = adapter.execute(command, &scope);
        let mut raw_refs = Vec::new();
        let mut status = result.status;
        let mut message = result.message;
        let mut raw_evidence = None;
        if let Some(raw) = result.raw_evidence.as_ref() {
            match serde_yaml::to_value(raw) {
                Ok(value) => match self.save_artifact("commands", &value) {
                    Ok(raw_ref) => raw_refs.push(raw_ref),
                    Err(error) => {
                        status = AdapterStatus::Error;
                        message = format!("{message}; raw evidence artifact write failed: {error}");
                        raw_evidence = Some(raw.clone());
                    }
                },
                Err(error) => {
                    status = AdapterStatus::Error;
                    message = format!("{message}; raw evidence could not be serialized: {error}");
                    raw_evidence = Some(raw.clone());
                }
            }
        }
        Ok(CommandResultV2 {
            target_id: identity.target_id.clone(),
            core_step_id: identity.core_step_id.clone(),
            correlation_id: identity.correlation_id.clone(),
            status,
            command: command.display_name(),
            actor: actor.clone(),
            implementation: identity.implementation.clone(),
            command_path: identity.command_path.clone(),
            command_index: identity.command_index,
            source: result.adapter,
            captured_at_utc: chrono::Utc::now().to_rfc3339(),
            normalized: result.normalized_evidence.map(|value| serde_yaml::to_value(value).unwrap_or(Value::Null)),
            raw_evidence,
            raw_refs,
            message,
        })
    }

    async fn observe_ui(
        &mut self,
        actor: &Actor,
        selector: &Value,
        field: UiObservationFieldV2,
        identity: &InvocationIdentityV2,
    ) -> Result<TypedObservationV2, String> {
        let Some(adapter) = self.adapters.get_mut(actor) else {
            return Err(format!("no existing Lumi adapter attached for actor {}", actor.as_str()));
        };
        let selector = serde_yaml::from_value::<crate::parser::types::TapParamsInput>(selector.clone())
            .map_err(|error| format!("invalid resolved UI selector: {error}"))?;
        let field_name = match field {
            UiObservationFieldV2::Text => "text",
            UiObservationFieldV2::Visible => "visible",
        };
        let value = adapter.observe_ui_value(&selector, field_name)?;
        let source = "app-ui".to_string();
        let captured_at_utc = chrono::Utc::now().to_rfc3339();
        let raw_ref = self.save_artifact(
            "ui",
            &serde_yaml::to_value(serde_json::json!({
                "source": source,
                "field": field_name,
                "value": value,
                "coreStepId": identity.core_step_id,
                "commandPath": identity.command_path,
                "capturedAtUtc": captured_at_utc,
            }))
            .map_err(|error| error.to_string())?,
        )?;
        Ok(TypedObservationV2 {
            value: serde_yaml::to_value(value).map_err(|error| error.to_string())?,
            source,
            captured_at_utc,
            raw_refs: vec![raw_ref],
        })
    }

    async fn observe_source(
        &mut self,
        actor: &Actor,
        source: &str,
        target_id: &str,
        identity: &InvocationIdentityV2,
    ) -> Result<BTreeMap<String, TypedObservationV2>, AdapterObservationError> {
        let Some(adapter) = self.adapters.get_mut(actor) else {
            return Err(AdapterObservationError::Failed(format!(
                "no existing Lumi adapter attached for actor {}",
                actor.as_str()
            )));
        };
        let fields = adapter.observe_source(source, target_id)?;
        let fields_yaml = serde_yaml::to_value(&fields)
            .map_err(|error| AdapterObservationError::Failed(error.to_string()))?;
        let captured_at_utc = chrono::Utc::now().to_rfc3339();
        let artifact = serde_yaml::to_value(serde_json::json!({
                "source": source,
                "targetId": target_id,
                "fields": fields_yaml,
                "coreStepId": identity.core_step_id,
                "commandPath": identity.command_path,
                "capturedAtUtc": captured_at_utc,
            }))
            .map_err(|error| AdapterObservationError::Failed(error.to_string()))?;
        let raw_ref = self.save_artifact(
            "observations",
            &artifact,
        )
        .map_err(AdapterObservationError::Failed)?;
        let fields = serde_yaml::from_value::<BTreeMap<String, Value>>(fields_yaml)
            .map_err(|error| AdapterObservationError::Failed(format!(
                "observation source must return a string-keyed object: {error}"
            )))?;
        Ok(fields
            .into_iter()
            .map(|(name, value)| {
                (
                    name,
                    TypedObservationV2 {
                        value,
                        source: source.to_string(),
                        captured_at_utc: captured_at_utc.clone(),
                        raw_refs: vec![raw_ref.clone()],
                    },
                )
            })
            .collect())
    }
}

fn target_id_for_actor(actor: &Actor) -> Result<TargetId, String> {
    match actor {
        Actor::App => Ok(TargetId::App),
        Actor::Hc => Ok(TargetId::Gateway),
        Actor::Device => Err("Device actor commands have no existing Lumi command adapter".into()),
    }
}

#[derive(Debug, Clone)]
enum PreparedOutputSourceV2 {
    Command { pointer: String },
    Ui { selector: Value, field: UiObservationFieldV2 },
}

#[derive(Debug, Clone)]
enum PreparedItemV2 {
    Command {
        command: TestCommand,
        capture: BTreeMap<String, PreparedOutputSourceV2>,
        path: Vec<usize>,
    },
    Call {
        helper: String,
        output_map: BTreeMap<String, String>,
        sequence: Vec<PreparedItemV2>,
    },
}

#[derive(Debug, Clone)]
struct SequenceOutcomeV2 {
    outputs: BTreeMap<String, Value>,
    commands: Vec<CommandResultV2>,
    observations: BTreeMap<String, TypedObservationV2>,
    raw_refs: Vec<String>,
    error: Option<String>,
}

/// Resolve and pre-parse a complete implementation (including helper calls)
/// before the first command can mutate an App or HC target.
pub async fn run_implementation_v2<B: ScenarioCommandBridgeV2>(
    bridge: &mut B,
    implementation: &ImplementationV2,
    helpers: &BTreeMap<String, HelperV2>,
    sources: &BTreeMap<String, ObservationSourceV2>,
    inputs: &BTreeMap<String, Value>,
    target_id: &str,
    core_step_id: &str,
    first_command_index: usize,
    correlation_id: &str,
) -> Result<ImplementationRunResultV2, String> {
    validate_runtime_inputs(&implementation.inputs, inputs, "implementation")?;
    let identity = InvocationIdentityV2 {
        target_id: target_id.to_string(),
        core_step_id: core_step_id.to_string(),
        implementation: implementation.key(),
        command_path: Vec::new(),
        command_index: first_command_index,
        correlation_id: correlation_id.to_string(),
    };

    if implementation.execution == ExecutionKind::Observe {
        let mut observations = BTreeMap::new();
        let mut observation_gaps = BTreeMap::new();
        let mut raw_refs = Vec::new();
        let mut outputs = BTreeMap::new();
        for source_name in &implementation.observation_sources {
            let source = sources
                .get(source_name)
                .ok_or_else(|| format!("unknown observation source '{source_name}'"))?;
            let returned = match bridge
                .observe_source(&implementation.actor, source_name, target_id, &identity)
                .await
            {
                Ok(returned) => returned,
                Err(AdapterObservationError::Unsupported(reason)) => {
                    for field_name in source.fields.keys() {
                        observation_gaps.insert(format!("{source_name}.{field_name}"), reason.clone());
                    }
                    continue;
                }
                Err(AdapterObservationError::Failed(error)) => {
                    return Ok(ImplementationRunResultV2 {
                        target_id: target_id.to_string(),
                        core_step_id: core_step_id.to_string(),
                        correlation_id: identity.correlation_id.clone(),
                        status: AdapterStatus::Error,
                        implementation: implementation.key(),
                        outputs,
                        commands: Vec::new(),
                        observations,
                        observation_gaps,
                        raw_refs,
                        error: Some(error),
                    });
                }
            };
            for (field_name, observation) in returned {
                let expected = source
                    .fields
                    .get(&field_name)
                    .ok_or_else(|| format!("source '{source_name}' returned undeclared field '{field_name}'"))?;
                if !contract_v2_value_matches(expected, &observation.value) {
                    return Ok(ImplementationRunResultV2 {
                        target_id: target_id.to_string(),
                        core_step_id: core_step_id.to_string(),
                        correlation_id: identity.correlation_id.clone(),
                        status: AdapterStatus::Failed,
                        implementation: implementation.key(),
                        outputs,
                        commands: Vec::new(),
                        observations,
                        observation_gaps,
                        raw_refs,
                        error: Some(format!("observation field '{source_name}.{field_name}' has the wrong type")),
                    });
                }
                if implementation.outputs.contains_key(&field_name) {
                    if let Some(output_type) = implementation.outputs.get(&field_name) {
                        if !contract_v2_value_matches(output_type, &observation.value) {
                            return Ok(ImplementationRunResultV2 {
                                target_id: target_id.to_string(),
                                core_step_id: core_step_id.to_string(),
                                correlation_id: identity.correlation_id.clone(),
                                status: AdapterStatus::Failed,
                                implementation: implementation.key(),
                                outputs,
                                commands: Vec::new(),
                                observations,
                                observation_gaps,
                                raw_refs,
                                error: Some(format!("observe output '{field_name}' has the wrong type")),
                            });
                        }
                    }
                    outputs.insert(field_name.clone(), observation.value.clone());
                }
                raw_refs.extend(observation.raw_refs.clone());
                observations.insert(format!("{source_name}.{field_name}"), observation);
            }
        }
        for output in implementation.outputs.keys() {
            if !outputs.contains_key(output) {
                if observation_gaps
                    .keys()
                    .any(|gap| gap.rsplit_once('.').is_some_and(|(_, field)| field == output))
                {
                    continue;
                }
                return Ok(ImplementationRunResultV2 {
                    target_id: target_id.to_string(),
                    core_step_id: core_step_id.to_string(),
                    correlation_id: identity.correlation_id.clone(),
                    status: AdapterStatus::Failed,
                    implementation: implementation.key(),
                    outputs,
                    commands: Vec::new(),
                    observations,
                    observation_gaps,
                    raw_refs,
                    error: Some(format!("observe output '{output}' was not returned by a declared collector")),
                });
            }
        }
        return Ok(ImplementationRunResultV2 {
            target_id: target_id.to_string(),
            core_step_id: core_step_id.to_string(),
            correlation_id: identity.correlation_id.clone(),
            status: if observation_gaps.is_empty() {
                AdapterStatus::Passed
            } else {
                AdapterStatus::Blocked
            },
            implementation: implementation.key(),
            outputs,
            commands: Vec::new(),
            observations,
            observation_gaps,
            raw_refs,
            error: None,
        });
    }

    let mut helper_stack = BTreeSet::new();
    let prepared = prepare_sequence_v2(
        &implementation.steps,
        inputs,
        helpers,
        &mut helper_stack,
        0,
        "implementation",
    )?;
    let mut next_command_index = first_command_index;
    let outcome = execute_sequence_v2(
        bridge,
        &implementation.actor,
        &implementation.key(),
        core_step_id,
        target_id,
        correlation_id,
        &prepared,
        &mut next_command_index,
    )
    .await;
    let (mut status, mut outputs, commands, observations, raw_refs, mut error) = match outcome {
        Ok(outcome) => {
            let status = if outcome.error.is_some() {
                AdapterStatus::Failed
            } else {
                AdapterStatus::Passed
            };
            (status, outcome.outputs, outcome.commands, outcome.observations, outcome.raw_refs, outcome.error)
        }
        Err(error) => (AdapterStatus::Error, BTreeMap::new(), Vec::new(), BTreeMap::new(), Vec::new(), Some(error)),
    };
    if status == AdapterStatus::Passed {
        for (name, output_type) in &implementation.outputs {
            match outputs.get(name) {
                Some(value) if contract_v2_value_matches(output_type, value) => {}
                Some(_) => {
                    status = AdapterStatus::Failed;
                    error = Some(format!("implementation output '{name}' has the wrong type"));
                    break;
                }
                None => {
                    status = AdapterStatus::Failed;
                    error = Some(format!("implementation output '{name}' was not captured"));
                    break;
                }
            }
        }
    }
    if status != AdapterStatus::Passed {
        outputs.clear();
    }
    Ok(ImplementationRunResultV2 {
        target_id: target_id.to_string(),
        core_step_id: core_step_id.to_string(),
        correlation_id: identity.correlation_id,
        status,
        implementation: implementation.key(),
        outputs,
        commands,
        observations,
        observation_gaps: BTreeMap::new(),
        raw_refs,
        error,
    })
}

fn validate_runtime_inputs(
    signature: &BTreeMap<String, TypeSpecV2>,
    inputs: &BTreeMap<String, Value>,
    field: &str,
) -> Result<(), String> {
    if signature.len() != inputs.len() || signature.keys().any(|name| !inputs.contains_key(name)) {
        return Err(format!("{field} input names do not match the declared signature"));
    }
    for (name, value_type) in signature {
        if !contract_v2_value_matches(value_type, &inputs[name]) {
            return Err(format!("{field} input '{name}' has the wrong type"));
        }
    }
    Ok(())
}

fn prepare_sequence_v2(
    items: &[ImplementationItemV2],
    inputs: &BTreeMap<String, Value>,
    helpers: &BTreeMap<String, HelperV2>,
    helper_stack: &mut BTreeSet<String>,
    depth: usize,
    field: &str,
) -> Result<Vec<PreparedItemV2>, String> {
    if depth > 32 {
        return Err("implementation helper nesting exceeds 32".into());
    }
    let mut prepared = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let item_field = format!("{field}[{index}]");
        match item {
            ImplementationItemV2::Command { command, capture } => {
                let command_value = resolve_input_refs(command, inputs, &item_field)?;
                let parsed = parse_command_value(&command_value)
                    .map_err(|error| format!("{item_field}: {error}"))?
                    .ok_or_else(|| format!("{item_field}: unsupported Lumi command"))?;
                if matches!(
                    parsed,
                    TestCommand::RunScript(_)
                        | TestCommand::RunPython(_)
                        | TestCommand::EvalScript(_)
                        | TestCommand::RunFlow(_)
                ) {
                    return Err(format!("{item_field}: scripts, expressions, and flow-file calls are unsupported"));
                }
                let mut resolved_capture = BTreeMap::new();
                for (name, source) in capture {
                    let source = match source {
                        CommandOutputSourceV2::Command { pointer } => {
                            PreparedOutputSourceV2::Command { pointer: pointer.clone() }
                        }
                        CommandOutputSourceV2::Ui { selector, field } => {
                            let selector = resolve_input_refs(selector, inputs, &format!("{item_field}.capture.{name}"))?;
                            serde_yaml::from_value::<crate::parser::types::TapParamsInput>(selector.clone())
                                .map_err(|error| format!("{item_field}.capture.{name}: invalid resolved UI selector: {error}"))?;
                            PreparedOutputSourceV2::Ui { selector, field: *field }
                        }
                    };
                    resolved_capture.insert(name.clone(), source);
                }
                prepared.push(PreparedItemV2::Command {
                    command: parsed,
                    capture: resolved_capture,
                    path: vec![index],
                });
            }
            ImplementationItemV2::Call { call } => {
                if !helper_stack.insert(call.helper.clone()) {
                    return Err(format!("runtime helper cycle includes '{}'", call.helper));
                }
                let helper = helpers
                    .get(&call.helper)
                    .ok_or_else(|| format!("unknown helper '{}'", call.helper))?;
                let mut helper_inputs = BTreeMap::new();
                for (name, binding) in &call.inputs {
                    let value = match binding {
                        HelperInputBindingV2::Literal { value } => value.clone(),
                        HelperInputBindingV2::Input { name } => inputs
                            .get(name)
                            .cloned()
                            .ok_or_else(|| format!("helper input reference '{name}' is unavailable"))?,
                    };
                    helper_inputs.insert(name.clone(), value);
                }
                validate_runtime_inputs(&helper.inputs, &helper_inputs, &item_field)?;
                let nested = prepare_sequence_v2(
                    &helper.steps,
                    &helper_inputs,
                    helpers,
                    helper_stack,
                    depth + 1,
                    &format!("{item_field}.call.{}", call.helper),
                )?;
                helper_stack.remove(&call.helper);
                prepared.push(PreparedItemV2::Call {
                    helper: call.helper.clone(),
                    output_map: call.outputs.clone(),
                    sequence: nested,
                });
            }
        }
    }
    Ok(prepared)
}

fn resolve_input_refs(
    value: &Value,
    inputs: &BTreeMap<String, Value>,
    field: &str,
) -> Result<Value, String> {
    match value {
        Value::Sequence(values) => values
            .iter()
            .enumerate()
            .map(|(index, value)| resolve_input_refs(value, inputs, &format!("{field}[{index}]")))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Sequence),
        Value::Mapping(mapping) => {
            let from_key = Value::String("from".into());
            if mapping.get(&from_key).and_then(Value::as_str) == Some("input") {
                if mapping.len() != 2 || !mapping.contains_key(&Value::String("name".into())) {
                    return Err(format!("{field}: typed input reference only accepts from and name"));
                }
                let name = mapping
                    .get(&Value::String("name".into()))
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("{field}: input reference name must be a string"))?;
                return inputs
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("{field}: implementation input '{name}' was not supplied"));
            }
            let mut resolved = serde_yaml::Mapping::new();
            for (key, value) in mapping {
                resolved.insert(key.clone(), resolve_input_refs(value, inputs, field)?);
            }
            Ok(Value::Mapping(resolved))
        }
        _ => Ok(value.clone()),
    }
}

fn execute_sequence_v2<'a, B: ScenarioCommandBridgeV2 + 'a>(
    bridge: &'a mut B,
    actor: &'a Actor,
    implementation: &'a ImplementationKeyV2,
    core_step_id: &'a str,
    target_id: &'a str,
    correlation_id: &'a str,
    items: &'a [PreparedItemV2],
    next_command_index: &'a mut usize,
) -> Pin<Box<dyn Future<Output = Result<SequenceOutcomeV2, String>> + Send + 'a>> {
    Box::pin(async move {
    let mut outcome = SequenceOutcomeV2 {
        outputs: BTreeMap::new(),
        commands: Vec::new(),
        observations: BTreeMap::new(),
        raw_refs: Vec::new(),
        error: None,
    };
    for item in items {
        match item {
            PreparedItemV2::Command { command, capture, path } => {
                let command_index = *next_command_index;
                *next_command_index = next_command_index.saturating_add(1);
                let identity = InvocationIdentityV2 {
                    target_id: target_id.to_string(),
                    core_step_id: core_step_id.to_string(),
                    implementation: implementation.clone(),
                    command_path: path.clone(),
                    command_index,
                    correlation_id: format!("{correlation_id}-{command_index}"),
                };
                let result = match bridge.execute_command(actor, command, &identity).await {
                    Ok(result) => result,
                    Err(error) => {
                        outcome.error = Some(error);
                        break;
                    }
                };
                outcome.raw_refs.extend(result.raw_refs.clone());
                let passed = result.status == AdapterStatus::Passed;
                let normalized = result.normalized.clone();
                let command_source = result.source.clone();
                let captured_at_utc = result.captured_at_utc.clone();
                let command_raw_refs = result.raw_refs.clone();
                outcome.commands.push(result);
                if !passed {
                    outcome.error = Some(format!("{} command failed", command.display_name()));
                    break;
                }
                for (name, source) in capture {
                    let observation = match source {
                        PreparedOutputSourceV2::Command { pointer } => {
                            let Some(value) = normalized
                                .as_ref()
                                .and_then(|value| json_pointer(value, pointer))
                                .cloned()
                            else {
                                outcome.error = Some(format!(
                                    "command output '{name}' is missing at JSON pointer '{pointer}'"
                                ));
                                break;
                            };
                            TypedObservationV2 {
                                value,
                                source: command_source.clone(),
                                captured_at_utc: captured_at_utc.clone(),
                                raw_refs: command_raw_refs.clone(),
                            }
                        }
                        PreparedOutputSourceV2::Ui { selector, field } => {
                            match bridge.observe_ui(actor, selector, *field, &identity).await {
                                Ok(observation) => {
                                    outcome.raw_refs.extend(observation.raw_refs.clone());
                                    observation
                                }
                                Err(error) => {
                                    outcome.error = Some(format!(
                                        "typed UI output '{name}' could not be read: {error}"
                                    ));
                                    break;
                                }
                            }
                        }
                    };
                    outcome.outputs.insert(name.clone(), observation.value.clone());
                    outcome.observations.insert(name.clone(), observation);
                }
                if outcome.error.is_some() {
                    break;
                }
            }
            PreparedItemV2::Call { helper, output_map, sequence } => {
                let nested = execute_sequence_v2(
                    bridge,
                    actor,
                    implementation,
                    core_step_id,
                    target_id,
                    correlation_id,
                    sequence,
                    next_command_index,
                )
                .await?;
                outcome.raw_refs.extend(nested.raw_refs);
                outcome.commands.extend(nested.commands);
                outcome.observations.extend(nested.observations.clone());
                if let Some(error) = nested.error {
                    outcome.error = Some(format!("helper '{helper}' failed: {error}"));
                    break;
                }
                for (caller_output, helper_output) in output_map {
                    let Some(value) = nested.outputs.get(helper_output).cloned() else {
                        outcome.error = Some(format!(
                            "helper '{helper}' did not produce output '{helper_output}'"
                        ));
                        break;
                    };
                    outcome.outputs.insert(caller_output.clone(), value);
                    if let Some(observation) = nested.observations.get(helper_output) {
                        outcome
                            .observations
                            .insert(caller_output.clone(), observation.clone());
                    }
                }
                if outcome.error.is_some() {
                    break;
                }
            }
        }
    }
    Ok(outcome)
    })
}

fn json_pointer<'a>(value: &'a Value, pointer: &str) -> Option<&'a Value> {
    if pointer.is_empty() {
        return Some(value);
    }
    let parts = pointer.strip_prefix('/')?.split('/');
    let mut current = value;
    for encoded in parts {
        let mut decoded = String::new();
        let mut chars = encoded.chars();
        while let Some(character) = chars.next() {
            if character == '~' {
                match chars.next()? {
                    '0' => decoded.push('~'),
                    '1' => decoded.push('/'),
                    _ => return None,
                }
            } else {
                decoded.push(character);
            }
        }
        current = match current {
            Value::Mapping(mapping) => mapping.get(&Value::String(decoded))?,
            Value::Sequence(sequence) => sequence.get(decoded.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

/// Evaluate only the closed v2alpha1 predicate set. No expression language,
/// shell, regex program, or dynamic dispatch is accepted.
pub fn evaluate_contract_predicate_v2(
    operator: &str,
    actual: &Value,
    expected: Option<&Value>,
) -> Result<bool, String> {
    match operator {
        "is-true" => Ok(actual.as_bool() == Some(true)),
        "is-false" => Ok(actual.as_bool() == Some(false)),
        "equals" => Ok(expected.is_some_and(|expected| actual == expected)),
        "not-equals" => Ok(expected.is_some_and(|expected| actual != expected)),
        "contains" => {
            let expected = expected.ok_or_else(|| "contains requires an expected value".to_string())?;
            match actual {
                Value::String(actual) => Ok(expected
                    .as_str()
                    .is_some_and(|expected| actual.contains(expected))),
                Value::Sequence(values) => Ok(values.contains(expected)),
                _ => Err("contains requires a string or list observation".into()),
            }
        }
        "greater-than" | "greater-than-or-equal" | "less-than" | "less-than-or-equal" => {
            let expected = expected
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{operator} requires a numeric expected value"))?;
            let actual = actual
                .as_f64()
                .ok_or_else(|| format!("{operator} requires a numeric observation"))?;
            Ok(match operator {
                "greater-than" => actual > expected,
                "greater-than-or-equal" => actual >= expected,
                "less-than" => actual < expected,
                _ => actual <= expected,
            })
        }
        _ => Err(format!("unsupported observation predicate '{operator}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::evaluate_contract_predicate_v2;
    use serde_yaml::Value;

    #[test]
    fn evaluates_only_declared_typed_primitive_predicates() {
        assert!(evaluate_contract_predicate_v2("equals", &Value::Bool(true), Some(&Value::Bool(true))).unwrap());
        assert!(evaluate_contract_predicate_v2("contains", &Value::String("panel-ready".into()), Some(&Value::String("ready".into()))).unwrap());
        assert!(evaluate_contract_predicate_v2("greater-than", &serde_yaml::from_str("2").unwrap(), Some(&serde_yaml::from_str("1").unwrap())).unwrap());
        assert!(evaluate_contract_predicate_v2("run-expression", &Value::Bool(true), None).is_err());
    }
}
