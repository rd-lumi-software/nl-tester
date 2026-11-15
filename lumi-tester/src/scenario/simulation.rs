use crate::hc::backends::v3::runtime::canonical::{
    map_device_entity, map_state_vector, StateSource,
};
use crate::hc::backends::v3::runtime::ssh::{LogFileData, LogReadError};
use crate::scenario::result::{
    EvidenceItemResult, EvidenceStatus, ExpectationResult, ExpectationStatus,
};
use crate::scenario::{
    compile_scope, load_scenario_bundle, run_cases, Actor, CapabilityMapping, CapabilityValueType,
    CaseAdapter, CaseSpec, CompiledEvidencePoint, CompiledExpectation, HcCapabilityRegistry,
    HcGetLogTransport, HcLogCollector, OperationAttribution, OperationExecution, RawArtifactStore,
    RawStreamCollector, RequirementStatus, RuntimeOperation, TargetPreparationStatus,
    WorkloadValue,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ScenarioRunError {
    #[error("scenario input error: {0}")]
    Input(String),
    #[error("simulated run could not be completed: {0}")]
    Invocation(String),
    #[error("simulated run was cancelled; partial artifacts at {}", artifact_directory.display())]
    Cancelled { artifact_directory: PathBuf },
}

impl ScenarioRunError {
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Input(_) => 2,
            Self::Invocation(_) => 1,
            Self::Cancelled { .. } => 130,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SimulatedDiscoveryTarget {
    entity_id: String,
    device_id: String,
    physical_group: Option<String>,
    capability: String,
    input_idx: u64,
    state_vector_index: u64,
    allowed_values: Vec<Value>,
    baseline: Value,
    mapping_source: String,
}

#[derive(Debug, Clone)]
struct SimulatedOperation {
    target_id: String,
    device_id: String,
    input_idx: u64,
    state_vector_index: usize,
    desired: bool,
    planned_at_ms: u64,
}

#[derive(Debug, Clone)]
struct SimulatedTarget {
    device_id: String,
    baseline: bool,
    state_vector: Vec<Value>,
    input_idx: u64,
    state_vector_index: usize,
}

#[derive(Default)]
struct MemoryRawStore {
    raw: BTreeMap<String, Vec<u8>>,
    index: Vec<u8>,
    metadata: Option<Vec<u8>>,
}

impl RawArtifactStore for MemoryRawStore {
    fn write_raw(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.raw.insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn append_index(&mut self, _path: &str, bytes: &[u8]) -> Result<(), String> {
        self.index.extend_from_slice(bytes);
        Ok(())
    }

    fn write_metadata(&mut self, _path: &str, bytes: &[u8]) -> Result<(), String> {
        self.metadata = Some(bytes.to_vec());
        Ok(())
    }
}

impl MemoryRawStore {
    fn into_artifacts(self) -> BTreeMap<String, Vec<u8>> {
        let mut files = self
            .raw
            .into_iter()
            .map(|(path, bytes)| (format!("raw/ws/events/{path}"), bytes))
            .collect::<BTreeMap<_, _>>();
        files.insert("raw/ws/events/index.jsonl".into(), self.index);
        if let Some(metadata) = self.metadata {
            files.insert("raw/ws/events/metadata.json".into(), metadata);
        }
        files
    }
}

#[derive(Clone, Default)]
struct SimulatedLogTransport {
    sequence: Arc<AtomicU64>,
}

impl HcGetLogTransport for SimulatedLogTransport {
    fn hc_get_log(
        &self,
        _ssh: &crate::scenario::SshProfile,
        _remote_path: &str,
        _max_bytes: u64,
    ) -> Result<LogFileData, LogReadError> {
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(LogFileData {
            bytes: format!("SIMULATED HC log snapshot {sequence}\n").into_bytes(),
            truncated: false,
        })
    }
}

struct SimulatedCaseAdapter {
    targets: BTreeMap<String, SimulatedTarget>,
    operations: BTreeMap<String, SimulatedOperation>,
    log_collector: HcLogCollector<SimulatedLogTransport>,
    ssh_profile: crate::scenario::SshProfile,
    log_path: String,
    observe_ms: u64,
    template_expectations: Vec<CompiledExpectation>,
    template_evidence: Vec<CompiledEvidencePoint>,
    virtual_now_ms: u64,
    case_sequence: u64,
    artifact_sequence: u64,
    case_readback_ok: bool,
    case_restore_ok: bool,
    case_operation_count: usize,
    case_transition_count: usize,
    case_api_refs: Vec<String>,
    case_http_refs: Vec<String>,
    case_event_refs: Vec<String>,
    case_log_refs: Vec<String>,
    raw_files: BTreeMap<String, Vec<u8>>,
    ws: RawStreamCollector<MemoryRawStore>,
    timeline: Vec<Value>,
    cancel_flag: Arc<std::sync::atomic::AtomicBool>,
}

impl SimulatedCaseAdapter {
    fn write_json(&mut self, path: &str, value: &Value) {
        self.raw_files.insert(
            path.to_owned(),
            serde_json::to_vec_pretty(value).expect("JSON value serializes"),
        );
    }

    fn capture_log(&mut self, label: &str) -> Result<String, String> {
        let snapshot = self
            .log_collector
            .hc_get_log(&self.ssh_profile, &self.log_path, 1024)
            .map_err(|error| error.to_string())?;
        let raw_ref = format!("raw/logs/{label}.log");
        let metadata_ref = format!("raw/logs/{label}.json");
        self.raw_files
            .insert(raw_ref.clone(), snapshot.bytes.clone());
        self.write_json(
            &metadata_ref,
            &json!({
                "simulated": true,
                "source": "mock.hc.get_log",
                "remotePath": snapshot.remote_path,
                "rawRef": raw_ref,
                "byteCount": snapshot.bytes.len(),
                "truncated": snapshot.truncated,
                "coverageComplete": !snapshot.truncated,
                "startedAtUtc": snapshot.started_at_utc,
                "endedAtUtc": snapshot.ended_at_utc,
                "elapsedMs": snapshot.elapsed_ms
            }),
        );
        self.case_log_refs.push(raw_ref.clone());
        self.timeline.push(json!({
            "event": "hc_get_log",
            "position": label,
            "source": "mock.hc.get_log",
            "simulated": true,
            "actualAtMs": self.virtual_now_ms,
            "rawRef": raw_ref,
            "metadataRef": metadata_ref
        }));
        Ok(raw_ref)
    }

    fn finish_artifacts(mut self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        self.ws
            .finish("simulated_run_complete", true)
            .map_err(|error| error.to_string())?;
        let store = self.ws.into_store();
        self.raw_files.extend(store.into_artifacts());
        let timeline = self
            .timeline
            .into_iter()
            .map(|value| serde_json::to_vec(&value).expect("JSON value serializes"))
            .map(|mut bytes| {
                bytes.push(b'\n');
                bytes
            })
            .flatten()
            .collect::<Vec<_>>();
        self.raw_files.insert("timeline.jsonl".into(), timeline);
        Ok(self.raw_files)
    }
}

#[async_trait::async_trait]
impl CaseAdapter for SimulatedCaseAdapter {
    async fn read_baseline(&mut self, target_id: &str) -> Result<BTreeMap<String, String>, String> {
        let baseline = self
            .targets
            .get(target_id)
            .map(|target| target.baseline)
            .ok_or_else(|| "target is not present in simulation inventory".to_owned())?;
        self.case_sequence += 1;
        self.case_readback_ok = true;
        self.case_restore_ok = false;
        self.case_operation_count = 0;
        self.case_transition_count = 0;
        self.case_api_refs.clear();
        self.case_http_refs.clear();
        self.case_event_refs.clear();
        self.case_log_refs.clear();
        self.capture_log(&format!("case-{:04}-before", self.case_sequence))?;
        self.timeline.push(json!({
            "event": "capture_baseline",
            "targetId": target_id,
            "value": baseline,
            "source": "mock.hc.api",
            "simulated": true,
            "actualAtMs": self.virtual_now_ms
        }));
        Ok(BTreeMap::from([
            ("baseline.power".into(), baseline.to_string()),
            ("current.power".into(), baseline.to_string()),
        ]))
    }

    async fn execute(
        &mut self,
        target_id: &str,
        operation: &RuntimeOperation,
        available_values: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String> {
        if !available_values.contains_key("baseline.power") {
            return Err("baseline.power is missing".into());
        }
        let plan = self
            .operations
            .get(&operation.id)
            .cloned()
            .ok_or_else(|| "operation is not present in simulation plan".to_owned())?;
        if plan.target_id != target_id {
            return Err("operation target does not match case target".into());
        }
        self.virtual_now_ms = plan.planned_at_ms;
        self.artifact_sequence += 1;
        let sequence = self.artifact_sequence;
        let request_ref = format!("raw/http/requests/{sequence:06}.json");
        let response_ref = format!("raw/http/responses/{sequence:06}.json");
        let readback_ref = format!("raw/http/readbacks/{sequence:06}.json");
        let request = json!({
            "simulated": true,
            "source": "mock.hc.http",
            "method": "POST",
            "path": format!("/api/devices/{}/control", plan.device_id),
            "body": [{"idx": plan.input_idx, "value": plan.desired}]
        });
        let response = json!({
            "simulated": true,
            "source": "mock.hc.http",
            "statusCode": 200,
            "body": {"status": true, "accepted": true}
        });
        self.write_json(&request_ref, &request);
        self.write_json(&response_ref, &response);
        self.case_http_refs.push(request_ref.clone());
        self.case_http_refs.push(response_ref.clone());
        self.timeline.push(json!({
            "event": "control_post",
            "operationId": operation.id,
            "targetId": target_id,
            "plannedAtMs": plan.planned_at_ms,
            "actualAtMs": plan.planned_at_ms,
            "latenessMs": 0,
            "simulated": true,
            "requestRef": request_ref,
            "responseRef": response_ref
        }));

        let previous_value = self
            .targets
            .get(target_id)
            .and_then(|target| target.state_vector.get(plan.state_vector_index))
            .and_then(Value::as_bool);
        if previous_value != Some(plan.desired) {
            self.case_transition_count += 1;
        }
        if let Some(target) = self.targets.get_mut(target_id) {
            if let Some(slot) = target.state_vector.get_mut(target.state_vector_index) {
                *slot = Value::Bool(plan.desired);
            }
        }
        let event = json!({
            "type": "simulated_device_state",
            "payload": {"entityId": target_id, "value": plan.desired},
            "simulated": true
        });
        let event_bytes = serde_json::to_vec(&event).map_err(|error| error.to_string())?;
        let frame = self
            .ws
            .record_frame(
                &event_bytes,
                &chrono::Utc::now().to_rfc3339(),
                self.virtual_now_ms,
            )
            .map_err(|error| error.to_string())?;
        let event_ref = format!("raw/{}", frame.raw_ref);
        self.case_event_refs.push(event_ref.clone());
        self.timeline.push(json!({
            "event": "websocket_frame",
            "operationId": operation.id,
            "simulated": true,
            "actualAtMs": self.virtual_now_ms,
            "rawRef": event_ref
        }));

        let vector = self
            .targets
            .get(target_id)
            .map(|target| target.state_vector.clone())
            .ok_or_else(|| "target state disappeared".to_owned())?;
        self.write_json(
            &readback_ref,
            &json!({
                "simulated": true,
                "source": "mock.hc.api",
                "entityId": target_id,
                "stateVector": vector,
                "matched": vector.get(plan.state_vector_index) == Some(&Value::Bool(plan.desired))
            }),
        );
        self.case_api_refs.push(readback_ref.clone());
        let matched = vector.get(plan.state_vector_index) == Some(&Value::Bool(plan.desired));
        self.case_readback_ok &= matched;
        self.case_operation_count += 1;
        self.timeline.push(json!({
            "event": "state_readback",
            "operationId": operation.id,
            "simulated": true,
            "actualAtMs": self.virtual_now_ms,
            "matched": matched,
            "rawRef": readback_ref
        }));
        Ok(BTreeMap::from([(
            "current.power".into(),
            plan.desired.to_string(),
        )]))
    }

    async fn execute_with_evidence(
        &mut self,
        target_id: &str,
        operation: &RuntimeOperation,
        available_values: &BTreeMap<String, String>,
    ) -> Result<OperationExecution, String> {
        let http_start = self.case_http_refs.len();
        let event_start = self.case_event_refs.len();
        let api_start = self.case_api_refs.len();
        let outputs = self.execute(target_id, operation, available_values).await?;
        let raw_refs = self.case_http_refs[http_start..]
            .iter()
            .chain(self.case_event_refs[event_start..].iter())
            .chain(self.case_api_refs[api_start..].iter())
            .cloned()
            .collect();
        Ok(OperationExecution {
            outputs,
            output_source: Some("mock.hc.api".into()),
            raw_refs,
        })
    }

    async fn read_final_state(
        &mut self,
        target_id: &str,
        _baseline: &BTreeMap<String, String>,
        _values: &BTreeMap<String, String>,
    ) -> Result<Option<OperationExecution>, String> {
        let target = self
            .targets
            .get(target_id)
            .ok_or_else(|| "target is not present in simulation inventory".to_owned())?;
        let state_vector = target.state_vector.clone();
        let value = state_vector
            .get(target.state_vector_index)
            .and_then(Value::as_bool)
            .ok_or_else(|| "mapped final state is missing or not boolean".to_owned())?;
        let raw_ref = format!("raw/http/final-state/case-{:04}.json", self.case_sequence);
        self.write_json(
            &raw_ref,
            &json!({
                "simulated": true,
                "source": "mock.hc.api",
                "entityId": target_id,
                "stateVector": state_vector,
                "value": value,
                "capturedAtMs": self.virtual_now_ms
            }),
        );
        self.case_api_refs.push(raw_ref.clone());
        self.timeline.push(json!({
            "event": "capture_final_state",
            "targetId": target_id,
            "value": value,
            "source": "mock.hc.api",
            "simulated": true,
            "actualAtMs": self.virtual_now_ms,
            "rawRef": raw_ref
        }));
        Ok(Some(OperationExecution {
            outputs: BTreeMap::from([("current.power".into(), value.to_string())]),
            output_source: Some("mock.hc.api".into()),
            raw_refs: vec![raw_ref],
        }))
    }

    fn expected_final_state_outputs(&self) -> Vec<String> {
        vec!["current.power".into()]
    }

    async fn restore(
        &mut self,
        target_id: &str,
        baseline: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let desired = baseline
            .get("baseline.power")
            .ok_or_else(|| "baseline.power is missing".to_owned())?
            .parse::<bool>()
            .map_err(|_| "baseline.power is not boolean".to_owned())?;
        let target = self
            .targets
            .get(target_id)
            .cloned()
            .ok_or_else(|| "target is not present in simulation inventory".to_owned())?;
        self.virtual_now_ms = self.virtual_now_ms.saturating_add(self.observe_ms);
        self.artifact_sequence += 1;
        let sequence = self.artifact_sequence;
        let request_ref = format!("raw/http/cleanup/{sequence:06}-request.json");
        let response_ref = format!("raw/http/cleanup/{sequence:06}-response.json");
        let readback_ref = format!("raw/http/cleanup/{sequence:06}-readback.json");
        self.write_json(
            &request_ref,
            &json!({
                "simulated": true,
                "source": "mock.hc.http",
                "method": "POST",
                "path": format!("/api/devices/{}/control", target.device_id),
                "body": [{"idx": target.input_idx, "value": desired}],
                "lifecycle": "restore-baseline"
            }),
        );
        self.write_json(
            &response_ref,
            &json!({"simulated": true, "statusCode": 200, "body": {"status": true}}),
        );
        self.case_http_refs.push(request_ref.clone());
        self.case_http_refs.push(response_ref.clone());
        if let Some(target) = self.targets.get_mut(target_id) {
            if let Some(slot) = target.state_vector.get_mut(target.state_vector_index) {
                *slot = Value::Bool(desired);
            }
        }
        let vector = self.targets[target_id].state_vector.clone();
        let matched = vector.get(target.state_vector_index) == Some(&Value::Bool(desired));
        self.write_json(
            &readback_ref,
            &json!({
                "simulated": true,
                "source": "mock.hc.api",
                "entityId": target_id,
                "stateVector": vector,
                "matched": matched,
                "lifecycle": "restore-baseline"
            }),
        );
        self.case_api_refs.push(readback_ref.clone());
        self.case_restore_ok = matched;
        self.timeline.push(json!({
            "event": "restore_baseline",
            "targetId": target_id,
            "plannedAtMs": self.virtual_now_ms,
            "actualAtMs": self.virtual_now_ms,
            "simulated": true,
            "requestRef": request_ref,
            "responseRef": response_ref,
            "readbackRef": readback_ref,
            "matched": matched
        }));
        if matched {
            Ok(())
        } else {
            Err("simulated restore readback did not match baseline".into())
        }
    }

    async fn finalize(
        &mut self,
        _target_id: &str,
        _variant_id: &str,
        _cycle: u32,
    ) -> (Vec<ExpectationResult>, Vec<EvidenceItemResult>) {
        let after_log = self.capture_log(&format!("case-{:04}-after-cleanup", self.case_sequence));
        let log_capture_error = after_log.as_ref().err().cloned();
        let deadline = self.virtual_now_ms;
        let expectations = self
            .template_expectations
            .iter()
            .map(|compiled| {
                let (status, reason, refs) = match compiled.status {
                    RequirementStatus::OutsideScope => (
                        ExpectationStatus::OutsideScope,
                        Some("expectation actor is outside the selected scope".into()),
                        Vec::new(),
                    ),
                    RequirementStatus::MissingSource => (
                        ExpectationStatus::Missing,
                        Some("compiled expectation has no verified source contract".into()),
                        Vec::new(),
                    ),
                    RequirementStatus::Ready => {
                        if compiled.spec.applies_to.as_deref() == Some("transition")
                            && self.case_transition_count == 0
                        {
                            (
                                ExpectationStatus::NotRun,
                                Some("case contains no state transition".into()),
                                Vec::new(),
                            )
                        } else {
                            match compiled.spec.assertion.as_str() {
                                "state.power_equals" => (
                                    if self.case_readback_ok && self.case_operation_count > 0 {
                                        ExpectationStatus::Passed
                                    } else {
                                        ExpectationStatus::Failed
                                    },
                                    (!self.case_readback_ok)
                                        .then(|| "mock API readback did not match".into()),
                                    self.case_api_refs.clone(),
                                ),
                                "control.accepted" => (
                                    if self.case_http_refs.len() >= 2 {
                                        ExpectationStatus::Passed
                                    } else {
                                        ExpectationStatus::Missing
                                    },
                                    (self.case_http_refs.is_empty())
                                        .then(|| "simulated POST response is unavailable".into()),
                                    self.case_http_refs.clone(),
                                ),
                                "state.power_published" => (
                                    if self.case_event_refs.is_empty() {
                                        ExpectationStatus::Missing
                                    } else {
                                        ExpectationStatus::Passed
                                    },
                                    self.case_event_refs.is_empty().then(|| {
                                        "simulated WebSocket state frame is unavailable".into()
                                    }),
                                    self.case_event_refs.clone(),
                                ),
                                _ => (
                                    ExpectationStatus::Missing,
                                    Some(
                                        "simulator does not implement this semantic observation"
                                            .into(),
                                    ),
                                    Vec::new(),
                                ),
                            }
                        }
                    }
                };
                expectation_result(&compiled.spec.id, status, reason, refs, deadline)
            })
            .chain(std::iter::once(expectation_result(
                "restore-state",
                if self.case_restore_ok {
                    ExpectationStatus::Passed
                } else {
                    ExpectationStatus::Failed
                },
                (!self.case_restore_ok).then(|| "mock cleanup state did not match baseline".into()),
                self.case_api_refs.last().cloned().into_iter().collect(),
                deadline,
            )))
            .collect::<Vec<_>>();
        let log_capture_complete = after_log.is_ok() && self.case_log_refs.len() >= 2;
        let evidence = self
            .template_evidence
            .iter()
            .filter(|compiled| compiled.actor == Actor::Hc)
            .map(|compiled| {
                let raw_refs = match compiled.spec.kind.as_str() {
                    "api-state" => self.case_api_refs.clone(),
                    "command-request-response" => self.case_http_refs.clone(),
                    "raw-event-stream" => self.case_event_refs.clone(),
                    "raw-log" if log_capture_complete => self.case_log_refs.clone(),
                    _ => Vec::new(),
                };
                let source = match compiled.spec.kind.as_str() {
                    "api-state" => "mock.hc.api",
                    "command-request-response" => "mock.hc.http",
                    "raw-event-stream" => "mock.hc.websocket.text",
                    "raw-log" => "mock.hc.get_log",
                    _ => "mock.unsupported",
                };
                let mut item = evidence_item(&compiled.spec.id, source, raw_refs);
                if compiled.spec.kind == "raw-log" {
                    if let Some(error) = &log_capture_error {
                        item.status = EvidenceStatus::Error;
                        item.coverage_complete = false;
                        item.error = Some(error.clone());
                    }
                }
                item
            })
            .collect();
        (expectations, evidence)
    }

    fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::SeqCst)
    }
}

fn expectation_result(
    id: &str,
    status: ExpectationStatus,
    reason: Option<String>,
    evidence_refs: Vec<String>,
    deadline_at_ms: u64,
) -> ExpectationResult {
    ExpectationResult {
        id: id.into(),
        status,
        reason,
        evidence_refs,
        deadline_at_ms,
    }
}

fn evidence_item(id: &str, source: &str, raw_refs: Vec<String>) -> EvidenceItemResult {
    let captured = !raw_refs.is_empty();
    EvidenceItemResult {
        id: id.into(),
        status: if captured {
            EvidenceStatus::Captured
        } else {
            EvidenceStatus::Missing
        },
        source: Some(source.into()),
        raw_refs,
        coverage_start_ms: captured.then_some(0),
        coverage_end_ms: captured.then_some(0),
        coverage_complete: captured,
        error: None,
    }
}

fn absolute_inventory_path(path: &Path) -> Result<PathBuf, ScenarioRunError> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .map_err(|error| ScenarioRunError::Input(error.to_string()))
    }
}

fn load_simulated_targets(
    inventory_path: &Path,
    capability: &str,
    allowlist: &[String],
) -> Result<
    (
        BTreeMap<String, SimulatedTarget>,
        Vec<SimulatedDiscoveryTarget>,
        Value,
    ),
    ScenarioRunError,
> {
    let source = fs::read_to_string(inventory_path).map_err(|error| {
        ScenarioRunError::Input(format!("cannot read simulation inventory: {error}"))
    })?;
    let document: Value = serde_json::from_str(&source).map_err(|error| {
        ScenarioRunError::Input(format!("invalid simulation inventory JSON: {error}"))
    })?;
    let records = document
        .get("targets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| vec![document.clone()]);
    let mut targets = BTreeMap::new();
    let mut report = Vec::new();

    for record in records {
        let entity_value = record
            .get("entity")
            .ok_or_else(|| ScenarioRunError::Input("inventory target is missing entity".into()))?;
        let state_vector = record.get("stateVector").ok_or_else(|| {
            ScenarioRunError::Input("inventory target is missing stateVector".into())
        })?;
        let entity = map_device_entity(entity_value).map_err(|error| {
            ScenarioRunError::Input(format!("invalid inventory entity: {error}"))
        })?;
        let states = map_state_vector(
            &entity.entity,
            state_vector,
            "simulated-fixture",
            StateSource::HttpState,
        )
        .map_err(|error| {
            ScenarioRunError::Input(format!("invalid fixture state vector: {error}"))
        })?;
        let mapping_value = record
            .get("capabilityMapping")
            .or_else(|| document.get("capabilityMapping"))
            .ok_or_else(|| {
                ScenarioRunError::Input("inventory fixture is missing capabilityMapping".into())
            })?;
        let mapping = parse_mapping(mapping_value)?;
        if mapping.capability != capability {
            continue;
        }
        let mut registry = HcCapabilityRegistry::default();
        registry.register(mapping.clone());
        let prepared = crate::scenario::prepare_target(&entity, &states, capability, &registry);
        if prepared.status != TargetPreparationStatus::Ready {
            return Err(ScenarioRunError::Input(
                prepared
                    .reason
                    .unwrap_or_else(|| "target preparation failed".into()),
            ));
        }
        let entity_id = prepared.entity_id.as_str().to_owned();
        if !allowlist.is_empty() && !allowlist.iter().any(|id| id == &entity_id) {
            continue;
        }
        let baseline = prepared
            .baseline
            .as_ref()
            .and_then(Value::as_bool)
            .ok_or_else(|| ScenarioRunError::Input("fixture baseline is not boolean".into()))?;
        let vector = state_vector
            .as_array()
            .cloned()
            .ok_or_else(|| ScenarioRunError::Input("stateVector must be an array".into()))?;
        let state_index = usize::try_from(mapping.state_vector_index)
            .map_err(|_| ScenarioRunError::Input("state vector index is out of range".into()))?;
        targets.insert(
            entity_id.clone(),
            SimulatedTarget {
                device_id: prepared.device_id.as_str().to_owned(),
                baseline,
                state_vector: vector,
                input_idx: mapping.input_idx,
                state_vector_index: state_index,
            },
        );
        report.push(SimulatedDiscoveryTarget {
            entity_id,
            device_id: prepared.device_id.as_str().to_owned(),
            physical_group: prepared.physical_group,
            capability: capability.to_owned(),
            input_idx: mapping.input_idx,
            state_vector_index: mapping.state_vector_index,
            allowed_values: mapping.allowed_values,
            baseline: Value::Bool(baseline),
            mapping_source: mapping.source,
        });
    }
    if targets.is_empty() {
        return Err(ScenarioRunError::Input(
            "simulation inventory has no target matching the configured selection".into(),
        ));
    }
    Ok((targets, report, document))
}

fn parse_mapping(value: &Value) -> Result<CapabilityMapping, ScenarioRunError> {
    let value_type = value
        .get("valueType")
        .and_then(Value::as_str)
        .ok_or_else(|| ScenarioRunError::Input("capability mapping needs valueType".into()))?;
    if value_type != "boolean" {
        return Err(ScenarioRunError::Input(
            "simulation pilot currently accepts boolean capability mappings".into(),
        ));
    }
    Ok(CapabilityMapping {
        capability: value
            .get("capability")
            .and_then(Value::as_str)
            .ok_or_else(|| ScenarioRunError::Input("mapping capability is missing".into()))?
            .into(),
        protocol: value
            .get("protocol")
            .and_then(Value::as_str)
            .ok_or_else(|| ScenarioRunError::Input("mapping protocol is missing".into()))?
            .into(),
        cell_model_id: value
            .get("cellModelId")
            .and_then(Value::as_str)
            .ok_or_else(|| ScenarioRunError::Input("mapping cellModelId must be a string".into()))?
            .into(),
        input_idx: value
            .get("inputIdx")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                ScenarioRunError::Input("mapping inputIdx must be an unsigned integer".into())
            })?,
        state_vector_index: value
            .get("stateVectorIndex")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                ScenarioRunError::Input(
                    "mapping stateVectorIndex must be an unsigned integer".into(),
                )
            })?,
        value_type: CapabilityValueType::Boolean,
        allowed_values: value
            .get("allowedValues")
            .and_then(Value::as_array)
            .cloned()
            .ok_or_else(|| {
                ScenarioRunError::Input("mapping allowedValues must be an array".into())
            })?,
        source: value
            .get("source")
            .and_then(Value::as_str)
            .ok_or_else(|| ScenarioRunError::Input("mapping source is missing".into()))?
            .into(),
    })
}

pub fn run_simulated(
    scenario_path: &Path,
    inventory_path: &Path,
    output_override: Option<&Path>,
    as_json: bool,
) -> Result<PathBuf, ScenarioRunError> {
    let bundle = load_scenario_bundle(scenario_path)
        .map_err(|error| ScenarioRunError::Input(error.to_string()))?;
    if bundle.profile.hc.adapter != "simulated" {
        return Err(ScenarioRunError::Input(
            "scenario run is local-only and requires profile adapter: simulated".into(),
        ));
    }
    let plan = compile_scope(
        &bundle.template,
        &bundle.scenario,
        &crate::scenario::lumi_hc_v3_pilot_registry(),
    )
    .map_err(|error| ScenarioRunError::Input(error.to_string()))?;
    let inventory_path = absolute_inventory_path(inventory_path)?;
    let allowlist = &bundle.scenario.targets.allowlist;
    let (targets, discovery, inventory_document) = load_simulated_targets(
        &inventory_path,
        &bundle.scenario.targets.capability,
        allowlist,
    )?;

    let mut cases = Vec::new();
    let mut operations = BTreeMap::new();
    let mut planned_at_ms = 0_u64;
    let mut case_sequence = 0_u64;
    for (target_id, target) in &targets {
        let prepared = discovery
            .iter()
            .find(|target| target.entity_id == *target_id)
            .ok_or_else(|| ScenarioRunError::Input("discovery result is missing target".into()))?;
        for variant in &bundle.scenario.workload.variants {
            for cycle in 1..=variant.cycles {
                case_sequence += 1;
                let mut runtime_operations = Vec::new();
                for (operation_index, workload_value) in variant.sequence.iter().enumerate() {
                    let desired = resolve_simulated_value(workload_value, target.baseline)?;
                    let operation_id = format!("case-{case_sequence:04}-op-{operation_index:04}");
                    runtime_operations.push(RuntimeOperation {
                        id: operation_id.clone(),
                        requires: vec!["baseline.power".into()],
                        dispatch_at_ms: planned_at_ms,
                        expected_outputs: vec!["current.power".into()],
                        attribution: Some(OperationAttribution {
                            core_step_id: "hc.dispatches-command".into(),
                            implementation: "mock.hc.switch.set_power".into(),
                            command_index: 0,
                            resolved_inputs: BTreeMap::from([
                                ("desiredState".into(), json!(desired)),
                                ("intervalMs".into(), json!(variant.interval_ms)),
                            ]),
                        }),
                    });
                    operations.insert(
                        operation_id,
                        SimulatedOperation {
                            target_id: target_id.clone(),
                            device_id: target.device_id.clone(),
                            input_idx: prepared.input_idx,
                            state_vector_index: usize::try_from(prepared.state_vector_index)
                                .map_err(|_| {
                                    ScenarioRunError::Input(
                                        "state vector index is too large".into(),
                                    )
                                })?,
                            desired,
                            planned_at_ms,
                        },
                    );
                    planned_at_ms = planned_at_ms.saturating_add(variant.interval_ms);
                }
                cases.push(CaseSpec {
                    target_id: target_id.clone(),
                    variant_id: variant.id.clone(),
                    cycle,
                    core_id: Some(bundle.template.id.clone()),
                    core_version: Some(bundle.template.version.clone()),
                    matrix_values: BTreeMap::from([
                        ("targetId".into(), json!(target_id)),
                        ("variantId".into(), json!(variant.id)),
                        ("cycle".into(), json!(cycle)),
                    ]),
                    operations: runtime_operations,
                });
                planned_at_ms = planned_at_ms.saturating_add(bundle.scenario.timeouts.observe_ms);
            }
        }
    }

    let log_path = bundle
        .profile
        .hc
        .logs
        .get("home-controller")
        .ok_or_else(|| ScenarioRunError::Input("profile has no home-controller log path".into()))?
        .to_string_lossy()
        .into_owned();
    let ws = RawStreamCollector::new(
        MemoryRawStore::default(),
        "ws/events",
        "mock.hc.websocket.text",
    )
    .map_err(|error| ScenarioRunError::Invocation(error.to_string()))?;
    let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancel_flag_handler = cancel_flag.clone();
    ctrlc::set_handler(move || {
        cancel_flag_handler.store(true, Ordering::SeqCst);
    })
    .map_err(|error| ScenarioRunError::Invocation(error.to_string()))?;
    let mut adapter = SimulatedCaseAdapter {
        targets,
        operations,
        log_collector: HcLogCollector::new(SimulatedLogTransport::default()),
        ssh_profile: bundle.profile.hc.ssh.clone(),
        log_path,
        observe_ms: bundle.scenario.timeouts.observe_ms,
        template_expectations: plan.expectations.clone(),
        template_evidence: plan.evidence_points.clone(),
        virtual_now_ms: 0,
        case_sequence: 0,
        artifact_sequence: 0,
        case_readback_ok: true,
        case_restore_ok: false,
        case_operation_count: 0,
        case_transition_count: 0,
        case_api_refs: Vec::new(),
        case_http_refs: Vec::new(),
        case_event_refs: Vec::new(),
        case_log_refs: Vec::new(),
        raw_files: BTreeMap::new(),
        ws,
        timeline: Vec::new(),
        cancel_flag,
    };
    let run = run_cases(&mut adapter, &cases);
    let raw_files = adapter
        .finish_artifacts()
        .map_err(ScenarioRunError::Invocation)?;

    let configured_output = output_override.unwrap_or(&bundle.scenario.output.root);
    let output_root = if configured_output.is_absolute() {
        configured_output.to_path_buf()
    } else if output_override.is_some() {
        std::env::current_dir()
            .map_err(|error| ScenarioRunError::Invocation(error.to_string()))?
            .join(configured_output)
    } else {
        bundle
            .scenario_path
            .parent()
            .unwrap_or(Path::new("."))
            .join(configured_output)
    };
    fs::create_dir_all(&output_root)
        .map_err(|error| ScenarioRunError::Invocation(error.to_string()))?;
    let run_dir = output_root.join(&run.run_id);
    fs::create_dir(&run_dir).map_err(|error| ScenarioRunError::Invocation(error.to_string()))?;

    let credential_refs = json!({
        "privateKeyFile": bundle.profile.hc.ssh.private_key_file,
        "passphraseFile": bundle.profile.hc.ssh.passphrase_file
    });
    let effective_inputs = json!({
        "executionMode": "simulated",
        "simulated": true,
        "scenario": bundle.scenario_path,
        "template": bundle.template_path,
        "profile": bundle.profile_path,
        "inventoryFixture": inventory_path,
        "credentialRefs": credential_refs,
        "targetCount": discovery.len(),
        "workloadVariants": bundle.scenario.workload.variants
    });
    let discovery_artifact = json!({
        "executionMode": "simulated",
        "simulated": true,
        "source": "local-fixture",
        "inventoryFixture": inventory_path,
        "targets": discovery,
        "rawFixture": inventory_document
    });
    let case_json = serde_json::to_value(&run.cases)
        .map_err(|error| ScenarioRunError::Invocation(error.to_string()))?;
    let results = json!({
        "schemaVersion": "reusable-test/v1alpha1",
        "runId": run.run_id,
        "executionMode": "simulated",
        "simulated": true,
        "realHcEvidence": false,
        "cancelled": run.cancelled,
        "cases": case_json
    });
    let run_manifest = json!({
        "schemaVersion": "reusable-test/v1alpha1",
        "runId": run.run_id,
        "executionMode": "simulated",
        "simulated": true,
        "realHcEvidence": false,
        "cancelled": run.cancelled,
        "scenarioId": bundle.scenario.id,
        "templateId": bundle.template.id,
        "templateVersion": bundle.template.version,
        "scope": bundle.scenario.scope.as_str(),
        "inventoryFixture": inventory_path,
        "caseCount": run.cases.len(),
        "runtimeMode": "virtual-clock",
        "planDiagnostics": plan.diagnostics
    });
    write_json_file(&run_dir.join("run.json"), &run_manifest)?;
    write_json_file(&run_dir.join("effective-inputs.json"), &effective_inputs)?;
    write_json_file(&run_dir.join("discovery.json"), &discovery_artifact)?;
    write_json_file(&run_dir.join("test-results.json"), &results)?;
    for (relative_path, bytes) in raw_files {
        write_raw_file(&run_dir, &relative_path, &bytes)?;
    }

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "runId": run.run_id,
                "executionMode": "simulated",
                "simulated": true,
                "cancelled": run.cancelled,
                "caseCount": run.cases.len(),
                "artifactDirectory": run_dir
            }))
            .map_err(|error| ScenarioRunError::Invocation(error.to_string()))?
        );
    } else {
        println!(
            "Simulated run {} {}: {} case(s), artifacts at {}",
            run.run_id,
            if run.cancelled {
                "cancelled"
            } else {
                "completed"
            },
            run.cases.len(),
            run_dir.display()
        );
    }
    if run.cancelled {
        Err(ScenarioRunError::Cancelled {
            artifact_directory: run_dir,
        })
    } else {
        Ok(run_dir)
    }
}

fn resolve_simulated_value(
    value: &WorkloadValue,
    baseline: bool,
) -> Result<bool, ScenarioRunError> {
    match value {
        WorkloadValue::Boolean(value) => Ok(*value),
        WorkloadValue::Symbolic(crate::scenario::SymbolicWorkloadValue::Baseline) => Ok(baseline),
        WorkloadValue::Symbolic(crate::scenario::SymbolicWorkloadValue::OppositeBaseline) => {
            Ok(!baseline)
        }
    }
}

fn write_json_file(path: &Path, value: &Value) -> Result<(), ScenarioRunError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| ScenarioRunError::Invocation(error.to_string()))?;
    }
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| ScenarioRunError::Invocation(error.to_string()))?;
    fs::write(path, bytes).map_err(|error| ScenarioRunError::Invocation(error.to_string()))
}

fn write_raw_file(root: &Path, relative_path: &str, bytes: &[u8]) -> Result<(), ScenarioRunError> {
    let relative = Path::new(relative_path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(ScenarioRunError::Invocation(
            "simulator generated an unsafe artifact path".into(),
        ));
    }
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| ScenarioRunError::Invocation(error.to_string()))?;
    }
    fs::write(path, bytes).map_err(|error| ScenarioRunError::Invocation(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::ScenarioRunError;
    use std::path::PathBuf;

    #[test]
    fn scenario_run_exit_codes_distinguish_input_invocation_and_cancellation() {
        assert_eq!(ScenarioRunError::Input("bad input".into()).exit_code(), 2);
        assert_eq!(
            ScenarioRunError::Invocation("write failed".into()).exit_code(),
            1
        );
        assert_eq!(
            ScenarioRunError::Cancelled {
                artifact_directory: PathBuf::from("partial-run"),
            }
            .exit_code(),
            130
        );
    }
}
