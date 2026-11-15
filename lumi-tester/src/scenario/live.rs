use crate::hc::backends::v3::runtime::canonical::DecimalId;
use crate::hc::backends::v3::runtime::evidence::{
    EvidenceCollector, EvidenceConfig, EvidenceRecord,
};
use crate::hc::backends::v3::runtime::http::{
    ControlChange, HcHttpAdapter, HttpTransport, ReqwestHttpTransport, StateResponse,
};
use crate::hc::backends::v3::runtime::ssh::MAX_LOG_BYTES;
use crate::hc::backends::v3::runtime::websocket::{
    HcWsAdapter, RealWsTransport, WsTextWindowSummary, WsTransport, WsWindowEnd,
};
use crate::scenario::hc_adapter::Ssh2HcGetLogTransport;
use crate::scenario::result::{
    EvidenceItemResult, EvidenceStatus, ExpectationResult, ExpectationStatus,
};
use crate::scenario::scheduler::eligible_dispatch_at_ms;
use crate::scenario::{
    compile_scope, load_scenario_bundle, lumi_hc_v3_pilot_registry, prepare_target,
    run_cases_async, Actor, CapabilityMapping, CaseAdapter, CaseSpec, CompiledEvidencePoint,
    CompiledExpectation, ExecutionKind, ExecutionPlan, ExpectationSpec, HcCapabilityRegistry,
    HcGetLogSnapshot, HcGetLogTransport, HcLogCollector, OperationAttribution, PreparedTarget,
    RequirementStatus, RuntimeOperation, ScenarioBundle, SshProfile, TargetPreparationStatus,
    WorkloadValue,
};
use anyhow::Context;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

#[derive(Debug, Error)]
pub enum LiveRunError {
    #[error("scenario input error: {0}")]
    Input(String),
    #[error("live scenario invocation failed: {0}")]
    Invocation(String),
    #[error("live scenario was cancelled; partial artifacts at {0:?}")]
    Cancelled(PathBuf),
}

impl LiveRunError {
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Input(_) => 2,
            Self::Invocation(_) => 1,
            Self::Cancelled(_) => 130,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransportOrigin {
    Real,
    Mock,
}

impl TransportOrigin {
    fn is_mock(self) -> bool {
        self == Self::Mock
    }

    fn label(self) -> &'static str {
        match self {
            Self::Real => "real",
            Self::Mock => "mock",
        }
    }

    fn source(self, source: &str) -> String {
        if self.is_mock() && !source.starts_with("mock.") {
            format!("mock.{source}")
        } else {
            source.to_owned()
        }
    }
}

#[derive(Debug, Clone)]
struct PlannedAction {
    requested: WorkloadValue,
    interval_ms: u64,
}

#[derive(Debug, Clone)]
struct LiveSemanticContract {
    trigger_step_id: String,
    control_action: String,
    read_action: String,
    observe_actions: Vec<String>,
}

#[derive(Debug, Clone)]
struct ActionObservation {
    id: String,
    desired: bool,
    accepted: bool,
    dispatch_refs: Vec<String>,
    readback: Option<Result<(bool, Vec<String>), String>>,
}

struct PendingReadback {
    id: String,
    desired: bool,
    task: JoinHandle<Result<StateResponse, String>>,
}

pub struct LiveCaseAdapter<T, L>
where
    T: HttpTransport + 'static,
    L: HcGetLogTransport + 'static,
{
    http: Arc<Mutex<HcHttpAdapter<T>>>,
    log_collector: Arc<HcLogCollector<L>>,
    ssh: SshProfile,
    log_path: String,
    target: PreparedTarget,
    actions: BTreeMap<String, PlannedAction>,
    observe_ms: u64,
    request_ms: u64,
    output: PathBuf,
    cancelled: Arc<AtomicBool>,
    case_started: Option<tokio::time::Instant>,
    case_started_std: Option<Instant>,
    case_final: Option<bool>,
    case_final_refs: Vec<String>,
    last_dispatch_at_ms: Option<u64>,
    case_sequence: u64,
    artifact_sequence: u64,
    actions_seen: Vec<ActionObservation>,
    pending_readbacks: Vec<PendingReadback>,
    api_refs: Vec<String>,
    http_refs: Vec<String>,
    log_refs: Vec<String>,
    timeline: Vec<Value>,
    restore_ok: bool,
    template_expectations: Vec<CompiledExpectation>,
    template_evidence: Vec<CompiledEvidencePoint>,
    semantics: LiveSemanticContract,
    transport_origin: TransportOrigin,
    case_log_errors: Vec<String>,
}

impl<T, L> LiveCaseAdapter<T, L>
where
    T: HttpTransport + 'static,
    L: HcGetLogTransport + 'static,
{
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        http: HcHttpAdapter<T>,
        log_collector: HcLogCollector<L>,
        ssh: SshProfile,
        log_path: String,
        target: PreparedTarget,
        actions: BTreeMap<String, PlannedAction>,
        observe_ms: u64,
        request_ms: u64,
        output: PathBuf,
        cancelled: Arc<AtomicBool>,
        expectations: Vec<CompiledExpectation>,
        evidence: Vec<CompiledEvidencePoint>,
        semantics: LiveSemanticContract,
    ) -> Self {
        Self::new_with_origin(
            http,
            log_collector,
            ssh,
            log_path,
            target,
            actions,
            observe_ms,
            request_ms,
            output,
            cancelled,
            expectations,
            evidence,
            semantics,
            TransportOrigin::Real,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_origin(
        http: HcHttpAdapter<T>,
        log_collector: HcLogCollector<L>,
        ssh: SshProfile,
        log_path: String,
        target: PreparedTarget,
        actions: BTreeMap<String, PlannedAction>,
        observe_ms: u64,
        request_ms: u64,
        output: PathBuf,
        cancelled: Arc<AtomicBool>,
        expectations: Vec<CompiledExpectation>,
        evidence: Vec<CompiledEvidencePoint>,
        semantics: LiveSemanticContract,
        transport_origin: TransportOrigin,
    ) -> Self {
        Self {
            http: Arc::new(Mutex::new(http)),
            log_collector: Arc::new(log_collector),
            ssh,
            log_path,
            target,
            actions,
            observe_ms,
            request_ms,
            output,
            cancelled,
            case_started: None,
            case_started_std: None,
            case_final: None,
            case_final_refs: Vec::new(),
            last_dispatch_at_ms: None,
            case_sequence: 0,
            artifact_sequence: 0,
            actions_seen: Vec::new(),
            pending_readbacks: Vec::new(),
            api_refs: Vec::new(),
            http_refs: Vec::new(),
            log_refs: Vec::new(),
            timeline: Vec::new(),
            restore_ok: false,
            template_expectations: expectations,
            template_evidence: evidence,
            semantics,
            transport_origin,
            case_log_errors: Vec::new(),
        }
    }

    fn next_prefix(&mut self) -> String {
        self.artifact_sequence += 1;
        format!("{:06}", self.artifact_sequence)
    }

    fn save_http_call(&mut self, label: &str, record: &EvidenceRecord) -> Result<String, String> {
        let prefix = self.next_prefix();
        let reference = format!("raw/http/{label}/{prefix}.json");
        write_json_artifact(
            &self.output,
            &reference,
            &json!({
                "kind": record.kind,
                "payload": record.payload,
                "bytes": record.bytes,
                "redacted": record.redacted,
                "truncated": record.truncated,
                "source": self.transport_origin.source("hc-http"),
                "simulated": self.transport_origin.is_mock()
            }),
        )
        .map_err(|error| error.to_string())?;
        Ok(reference)
    }

    fn save_call(
        &mut self,
        label: &str,
        request: &EvidenceRecord,
        response: &EvidenceRecord,
    ) -> Result<Vec<String>, String> {
        Ok(vec![
            self.save_http_call(&format!("{label}-request"), request)?,
            self.save_http_call(&format!("{label}-response"), response)?,
        ])
    }

    async fn capture_log(&mut self, phase: &str) -> Result<String, String> {
        let collector = self.log_collector.clone();
        let ssh = self.ssh.clone();
        let remote_path = self.log_path.clone();
        let snapshot = tokio::task::spawn_blocking(move || {
            collector.hc_get_log(&ssh, &remote_path, MAX_LOG_BYTES)
        })
        .await
        .map_err(|_| "HC log collector task failed".to_owned())?
        .map_err(|error| error.to_string())?;
        self.store_log_snapshot(phase, snapshot)
    }

    fn store_log_snapshot(
        &mut self,
        phase: &str,
        snapshot: HcGetLogSnapshot,
    ) -> Result<String, String> {
        let raw_ref = format!("raw/logs/case-{:04}-{phase}.log", self.case_sequence);
        write_artifact(&self.output, &raw_ref, &snapshot.bytes)
            .map_err(|error| error.to_string())?;
        let metadata_ref = format!("raw/logs/case-{:04}-{phase}.json", self.case_sequence);
        write_json_artifact(
            &self.output,
            &metadata_ref,
            &json!({
                "source": self.transport_origin.source("hc.sftp"),
                "simulated": self.transport_origin.is_mock(),
                "remotePath": snapshot.remote_path,
                "rawRef": raw_ref,
                "byteCount": snapshot.bytes.len(),
                "truncated": snapshot.truncated,
                "coverageComplete": !snapshot.truncated,
                "startedAtUtc": snapshot.started_at_utc,
                "endedAtUtc": snapshot.ended_at_utc,
                "elapsedMs": snapshot.elapsed_ms
            }),
        )
        .map_err(|error| error.to_string())?;
        self.log_refs.push(raw_ref.clone());
        self.log_refs.push(metadata_ref);
        Ok(raw_ref)
    }

    async fn collect_readbacks(&mut self) {
        for pending in std::mem::take(&mut self.pending_readbacks) {
            let readback = match pending.task.await {
                Ok(Ok(response)) => {
                    let refs = self.save_call(
                        "readback",
                        &response.evidence.request,
                        &response.evidence.response,
                    );
                    match refs {
                        Ok(refs) => {
                            self.api_refs.extend(refs.clone());
                            let mapped_index = self
                                .target
                                .mapping
                                .as_ref()
                                .map(|mapping| mapping.state_vector_index);
                            let value = mapped_index
                                .and_then(|index| {
                                    response
                                        .states
                                        .iter()
                                        .find(|slot| slot.vector_index == Some(index))
                                })
                                .and_then(|slot| slot.value.as_bool());
                            match value {
                                Some(value) => Some(Ok((value, refs))),
                                None => Some(Err(
                                    "mapped API readback is missing or not boolean".into()
                                )),
                            }
                        }
                        Err(error) => Some(Err(error)),
                    }
                }
                Ok(Err(error)) => Some(Err(error)),
                Err(_) => Some(Err("HC state readback task failed".into())),
            };
            let expected = self
                .actions_seen
                .iter()
                .find(|action| action.id == pending.id)
                .map(|action| action.desired);
            let (observed, refs, result) = match &readback {
                Some(Ok((value, refs))) => (Some(*value), refs.clone(), "captured"),
                Some(Err(_)) => (None, Vec::new(), "missing"),
                None => (None, Vec::new(), "missing"),
            };
            self.timeline.push(json!({
                "event": "readback", "operationId": pending.id,
                "semanticAction": self.semantics.read_action,
                "expected": expected, "observed": observed,
                "matches": expected.zip(observed).map(|(expected, observed)| expected == observed),
                "result": result, "rawRefs": refs
            }));
            if let Some(action) = self
                .actions_seen
                .iter_mut()
                .find(|action| action.id == pending.id)
            {
                action.readback = readback;
            }
        }
    }

    fn build_expectations(&self) -> Vec<ExpectationResult> {
        self.template_expectations
            .iter()
            .map(|compiled| {
                let (status, reason, refs) = match compiled.status {
                    RequirementStatus::OutsideScope => (
                        ExpectationStatus::OutsideScope,
                        Some("expectation is outside the selected HC-only scope".into()),
                        Vec::new(),
                    ),
                    RequirementStatus::MissingSource => (
                        ExpectationStatus::Missing,
                        Some("no verified source is registered for this expectation".into()),
                        Vec::new(),
                    ),
                    RequirementStatus::Ready => self.evaluate_expectation(&compiled.spec),
                };
                ExpectationResult {
                    id: compiled.spec.id.clone(),
                    status,
                    reason,
                    evidence_refs: refs,
                    deadline_at_ms: self.observe_ms,
                }
            })
            .collect()
    }

    fn evaluate_expectation(
        &self,
        spec: &ExpectationSpec,
    ) -> (ExpectationStatus, Option<String>, Vec<String>) {
        match spec.assertion.as_str() {
            "control.accepted" => {
                if self.actions_seen.iter().all(|action| action.accepted)
                    && !self.actions_seen.is_empty()
                {
                    (
                        ExpectationStatus::Passed,
                        None,
                        self.actions_seen
                            .iter()
                            .flat_map(|action| action.dispatch_refs.clone())
                            .collect(),
                    )
                } else if self.actions_seen.iter().any(|action| !action.accepted) {
                    (
                        ExpectationStatus::Failed,
                        Some("HC control response did not report accepted status".into()),
                        self.actions_seen
                            .iter()
                            .flat_map(|action| action.dispatch_refs.clone())
                            .collect(),
                    )
                } else {
                    (
                        ExpectationStatus::Missing,
                        Some("no control response was captured".into()),
                        Vec::new(),
                    )
                }
            }
            "state.power_equals" => {
                if self.actions_seen.is_empty() {
                    return (
                        ExpectationStatus::NotRun,
                        Some("case contains no workload operation".into()),
                        Vec::new(),
                    );
                }
                let refs = self.case_final_refs.clone();
                if let Some(final_state) = self.case_final {
                    if self
                        .actions_seen
                        .last()
                        .is_some_and(|last| final_state == last.desired)
                    {
                        (ExpectationStatus::Passed, None, refs)
                    } else {
                        (
                            ExpectationStatus::Failed,
                            Some(
                                "final HC API state did not match the last requested state".into(),
                            ),
                            refs,
                        )
                    }
                } else if self
                    .actions_seen
                    .iter()
                    .any(|action| action.readback.as_ref().is_some_and(Result::is_err))
                {
                    (
                        ExpectationStatus::Missing,
                        Some("mapped API readbacks or final state were unavailable".into()),
                        refs,
                    )
                } else {
                    (
                        ExpectationStatus::Missing,
                        Some("final mapped API state was unavailable".into()),
                        refs,
                    )
                }
            }
            "control.dispatched" | "control.device_feedback_matches" | "state.power_published" => {
                let required_action = self.observation_action_for_assertion(&spec.assertion);
                let bound = required_action.is_some_and(|action| {
                    self.semantics
                        .observe_actions
                        .iter()
                        .any(|registered| registered == action)
                });
                let reason = if bound {
                    "raw WebSocket capture is available, but this live adapter has no reviewed parser/correlator for the semantic event"
                } else {
                    "the compiled template has no live binding for this semantic observation"
                };
                (ExpectationStatus::Missing, Some(reason.into()), Vec::new())
            }
            _ => (
                ExpectationStatus::Missing,
                Some("the live adapter does not implement this assertion".into()),
                Vec::new(),
            ),
        }
    }

    fn observation_action_for_assertion(&self, assertion: &str) -> Option<&'static str> {
        match assertion {
            "control.dispatched" => Some("control.dispatch_to_device"),
            "control.device_feedback_matches" => Some("control.receive_device_feedback"),
            "state.power_published" => Some("state.publish_power"),
            _ => None,
        }
    }

    fn build_evidence(&self) -> Vec<EvidenceItemResult> {
        self.template_evidence
            .iter()
            .map(|compiled| {
                let (status, refs, error) = match compiled.status {
                    RequirementStatus::OutsideScope => (
                        EvidenceStatus::Missing,
                        Vec::new(),
                        Some("evidence point is outside the selected scope".into()),
                    ),
                    RequirementStatus::MissingSource => (
                        EvidenceStatus::Missing,
                        Vec::new(),
                        Some("no verified evidence source is registered".into()),
                    ),
                    RequirementStatus::Ready => match compiled.spec.kind.as_str() {
                        "api-state" if !self.api_refs.is_empty() => {
                            (EvidenceStatus::Captured, self.api_refs.clone(), None)
                        }
                        "command-request-response" if !self.http_refs.is_empty() => {
                            (EvidenceStatus::Captured, self.http_refs.clone(), None)
                        }
                        "raw-event-stream" => (
                            EvidenceStatus::Missing,
                            Vec::new(),
                            Some("WebSocket raw stream is collected at run finalization".into()),
                        ),
                        "raw-log" if !self.case_log_errors.is_empty() => (
                            EvidenceStatus::Error,
                            self.log_refs.clone(),
                            Some(self.case_log_errors.join("; ")),
                        ),
                        "raw-log" if !self.log_refs.is_empty() => {
                            (EvidenceStatus::Captured, self.log_refs.clone(), None)
                        }
                        "related-entity-state" => (
                            EvidenceStatus::Missing,
                            Vec::new(),
                            Some("no physical-group relation was supplied by discovery".into()),
                        ),
                        _ => (
                            EvidenceStatus::Missing,
                            Vec::new(),
                            Some("no artifact was captured for this evidence point".into()),
                        ),
                    },
                };
                EvidenceItemResult {
                    id: compiled.spec.id.clone(),
                    status,
                    source: Some(
                        self.transport_origin
                            .source(compiled.source.as_deref().unwrap_or("hc-api")),
                    ),
                    raw_refs: refs,
                    coverage_start_ms: self.case_started_std.map(|_| 0),
                    coverage_end_ms: self
                        .case_started_std
                        .map(|started| started.elapsed().as_millis().min(u64::MAX as u128) as u64),
                    coverage_complete: error.is_none(),
                    error,
                }
            })
            .collect()
    }
}

#[async_trait::async_trait]
impl<T, L> CaseAdapter for LiveCaseAdapter<T, L>
where
    T: HttpTransport + 'static,
    L: HcGetLogTransport + 'static,
{
    async fn read_baseline(&mut self, target_id: &str) -> Result<BTreeMap<String, String>, String> {
        if target_id != self.target.entity_id.as_str() {
            return Err("case target does not match the prepared discovery target".into());
        }
        self.case_sequence += 1;
        self.case_started = None;
        self.case_started_std = None;
        self.case_final = None;
        self.case_final_refs.clear();
        self.last_dispatch_at_ms = None;
        self.actions_seen.clear();
        self.api_refs.clear();
        self.http_refs.clear();
        self.log_refs.clear();
        self.case_log_errors.clear();
        self.restore_ok = false;

        let response = {
            let mut http = self.http.lock().await;
            read_power_state(
                &mut http,
                &self.semantics.read_action,
                &self.target.device_id,
            )
            .await?
        };
        let refs = self.save_call(
            "baseline",
            &response.evidence.request,
            &response.evidence.response,
        )?;
        self.api_refs.extend(refs);
        let state_index = self
            .target
            .mapping
            .as_ref()
            .ok_or_else(|| "target has no capability mapping".to_owned())?
            .state_vector_index;
        let baseline_state = response
            .states
            .iter()
            .find(|state| state.vector_index == Some(state_index));
        let baseline = baseline_state
            .and_then(|state| state.value.as_bool())
            .ok_or_else(|| "fresh mapped baseline state is missing or not boolean".to_owned())?;
        match self.capture_log("before-case").await {
            Ok(_) => {}
            Err(error) => {
                self.case_log_errors.push(format!("before-case: {error}"));
                self.timeline.push(json!({
                    "event": "log_capture_error", "phase": "before-case", "reason": error
                }));
            }
        }
        self.case_started = Some(tokio::time::Instant::now());
        self.case_started_std = Some(Instant::now());
        self.timeline.push(json!({
            "event": "capture_baseline", "targetId": target_id, "value": baseline,
            "semanticAction": self.semantics.read_action,
            "source": self.transport_origin.source("hc-api"),
            "observedAt": baseline_state.map(|state| state.observed_at.clone()),
            "simulated": self.transport_origin.is_mock()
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
        if target_id != self.target.entity_id.as_str() {
            return Err("operation target does not match the prepared discovery target".into());
        }
        let baseline = available_values
            .get("baseline.power")
            .ok_or_else(|| "baseline.power is missing".to_owned())?
            .parse::<bool>()
            .map_err(|_| "baseline.power is not boolean".to_owned())?;
        let planned_action = self
            .actions
            .get(&operation.id)
            .ok_or_else(|| "operation is absent from the compiled workload".to_owned())?;
        let requested = planned_action.requested.clone();
        let interval_ms = planned_action.interval_ms;
        let desired = match &requested {
            WorkloadValue::Boolean(value) => *value,
            WorkloadValue::Symbolic(crate::scenario::SymbolicWorkloadValue::Baseline) => baseline,
            WorkloadValue::Symbolic(crate::scenario::SymbolicWorkloadValue::OppositeBaseline) => {
                !baseline
            }
        };
        let case_start = self
            .case_started
            .ok_or_else(|| "case baseline was not captured".to_owned())?;
        let eligible_ms = eligible_dispatch_at_ms(
            operation.dispatch_at_ms,
            self.last_dispatch_at_ms,
            interval_ms,
        );
        let planned = case_start + Duration::from_millis(eligible_ms);
        tokio::time::sleep_until(planned).await;
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("run was cancelled before control dispatch".into());
        }
        let change = control_change_for_semantic_action(
            &self.target,
            &self.semantics.control_action,
            desired,
        )?;
        let mut http =
            tokio::time::timeout(Duration::from_millis(self.request_ms), self.http.lock())
                .await
                .map_err(|_| "HC control request lock timed out".to_owned())?;
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("run was cancelled before control dispatch".into());
        }
        let dispatched = tokio::time::Instant::now();
        let dispatch_at_ms = self
            .case_started_std
            .unwrap()
            .elapsed()
            .as_millis()
            .min(u64::MAX as u128) as u64;
        self.last_dispatch_at_ms = Some(dispatch_at_ms);
        let response = tokio::time::timeout(
            Duration::from_millis(self.request_ms),
            http.dispatch(&self.target.device_id, &[change]),
        )
        .await
        .map_err(|_| "HC control request timed out".to_owned())?
        .map_err(|error| error.to_string())?;
        drop(http);
        let refs = self.save_call(
            "control",
            &response.evidence.request,
            &response.evidence.response,
        )?;
        self.http_refs.extend(refs.clone());
        let accepted = response.body.get("status").and_then(Value::as_bool) == Some(true);
        self.timeline.push(json!({
            "event": "control_dispatch", "operationId": operation.id, "targetId": target_id,
            "triggerStepId": self.semantics.trigger_step_id,
            "semanticAction": self.semantics.control_action,
            "plannedAtMs": operation.dispatch_at_ms, "eligibleAtMs": eligible_ms,
            "actualAtMs": dispatch_at_ms, "latenessMs": dispatch_at_ms.saturating_sub(operation.dispatch_at_ms),
            "accepted": accepted, "requestRef": refs[0], "responseRef": refs[1]
        }));
        let http = self.http.clone();
        let device_id = self.target.device_id.clone();
        let deadline = dispatched + Duration::from_millis(self.observe_ms);
        let request_ms = self.request_ms;
        let read_action = self.semantics.read_action.clone();
        let task = tokio::spawn(async move {
            tokio::time::sleep_until(deadline).await;
            tokio::time::timeout(Duration::from_millis(request_ms), async {
                let mut http = http.lock().await;
                read_power_state(&mut http, &read_action, &device_id).await
            })
            .await
            .map_err(|_| "HC state readback timed out".to_owned())?
        });
        self.pending_readbacks.push(PendingReadback {
            id: operation.id.clone(),
            desired,
            task,
        });
        self.actions_seen.push(ActionObservation {
            id: operation.id.clone(),
            desired,
            accepted,
            dispatch_refs: refs,
            readback: None,
        });
        Ok(BTreeMap::from([(
            "current.power".into(),
            desired.to_string(),
        )]))
    }

    async fn execute_with_evidence(
        &mut self,
        target_id: &str,
        operation: &RuntimeOperation,
        available_values: &BTreeMap<String, String>,
    ) -> Result<crate::scenario::OperationExecution, String> {
        let outputs = self.execute(target_id, operation, available_values).await?;
        let raw_refs = self
            .actions_seen
            .last()
            .map(|action| action.dispatch_refs.clone())
            .unwrap_or_default();
        Ok(crate::scenario::OperationExecution {
            outputs,
            output_source: Some("scenario-workload".into()),
            raw_refs,
        })
    }

    async fn read_final_state(
        &mut self,
        target_id: &str,
        _baseline_values: &BTreeMap<String, String>,
        _values: &BTreeMap<String, String>,
    ) -> Result<Option<crate::scenario::OperationExecution>, String> {
        self.collect_readbacks().await;
        if target_id != self.target.entity_id.as_str() {
            return Err("final-state target does not match the prepared discovery target".into());
        }
        let response = match tokio::time::timeout(Duration::from_millis(self.request_ms), async {
            let mut http = self.http.lock().await;
            read_power_state(
                &mut http,
                &self.semantics.read_action,
                &self.target.device_id,
            )
            .await
        })
        .await
        {
            Ok(Ok(response)) => response,
            Ok(Err(error)) => {
                self.timeline.push(json!({
                    "event": "capture_final_state_error",
                    "targetId": target_id,
                    "reason": error,
                    "simulated": self.transport_origin.is_mock()
                }));
                return Err(error);
            }
            Err(_) => {
                let error = "HC final-state read timed out".to_owned();
                self.timeline.push(json!({
                    "event": "capture_final_state_error",
                    "targetId": target_id,
                    "reason": error,
                    "simulated": self.transport_origin.is_mock()
                }));
                return Err(error);
            }
        };
        let final_refs = self.save_call(
            "final-state",
            &response.evidence.request,
            &response.evidence.response,
        )?;
        self.api_refs.extend(final_refs.clone());
        self.case_final_refs = final_refs.clone();
        let mapping = self
            .target
            .mapping
            .as_ref()
            .ok_or_else(|| "target has no capability mapping".to_owned())?;
        self.case_final = response
            .states
            .iter()
            .find(|state| state.vector_index == Some(mapping.state_vector_index))
            .and_then(|state| state.value.as_bool());
        self.timeline.push(json!({
            "event": "capture_final_state",
            "targetId": target_id,
            "value": self.case_final,
            "semanticAction": self.semantics.read_action,
            "source": self.transport_origin.source("hc-api"),
            "requestRef": final_refs[0],
            "responseRef": final_refs[1],
            "simulated": self.transport_origin.is_mock()
        }));
        let outputs = self
            .case_final
            .map(|value| BTreeMap::from([("current.power".into(), value.to_string())]))
            .unwrap_or_default();
        Ok(Some(crate::scenario::OperationExecution {
            outputs,
            output_source: Some(self.transport_origin.source("hc-api")),
            raw_refs: final_refs,
        }))
    }

    fn expected_final_state_outputs(&self) -> Vec<String> {
        vec!["current.power".into()]
    }

    async fn restore(
        &mut self,
        target_id: &str,
        baseline_values: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        if target_id != self.target.entity_id.as_str() {
            return Err("restore target does not match the prepared discovery target".into());
        }
        let baseline = baseline_values
            .get("baseline.power")
            .ok_or_else(|| "baseline.power is missing".to_owned())?
            .parse::<bool>()
            .map_err(|_| "baseline.power is not boolean".to_owned())?;
        let change = control_change_for_semantic_action(
            &self.target,
            &self.semantics.control_action,
            baseline,
        )?;
        let response = tokio::time::timeout(
            Duration::from_millis(self.request_ms),
            self.http
                .lock()
                .await
                .dispatch(&self.target.device_id, &[change]),
        )
        .await
        .map_err(|_| "HC restore control timed out".to_owned())?
        .map_err(|error| error.to_string())?;
        let refs = self.save_call(
            "restore",
            &response.evidence.request,
            &response.evidence.response,
        )?;
        self.http_refs.extend(refs.clone());
        tokio::time::sleep(Duration::from_millis(self.observe_ms)).await;
        let verify = tokio::time::timeout(Duration::from_millis(self.request_ms), async {
            let mut http = self.http.lock().await;
            read_power_state(
                &mut http,
                &self.semantics.read_action,
                &self.target.device_id,
            )
            .await
        })
        .await
        .map_err(|_| "HC restore verification timed out".to_owned())??;
        let verify_refs = self.save_call(
            "restore-verify",
            &verify.evidence.request,
            &verify.evidence.response,
        )?;
        self.api_refs.extend(verify_refs.clone());
        let mapping = self
            .target
            .mapping
            .as_ref()
            .ok_or_else(|| "target has no capability mapping".to_owned())?;
        self.restore_ok = verify
            .states
            .iter()
            .find(|state| state.vector_index == Some(mapping.state_vector_index))
            .and_then(|state| state.value.as_bool())
            == Some(baseline)
            && response.body.get("status").and_then(Value::as_bool) == Some(true);
        self.timeline.push(json!({
            "event": "restore_baseline", "targetId": target_id, "value": baseline,
            "semanticAction": self.semantics.control_action,
            "matched": self.restore_ok, "requestRef": refs[0], "responseRef": refs[1],
            "verifyRequestRef": verify_refs[0], "verifyResponseRef": verify_refs[1]
        }));
        if self.restore_ok {
            Ok(())
        } else {
            Err("HC restore verification did not match the captured baseline".into())
        }
    }

    async fn finalize(
        &mut self,
        _target_id: &str,
        _variant_id: &str,
        _cycle: u32,
    ) -> (Vec<ExpectationResult>, Vec<EvidenceItemResult>) {
        self.collect_readbacks().await;
        match self.capture_log("after-cleanup").await {
            Ok(_) => {}
            Err(error) => {
                self.case_log_errors.push(format!("after-cleanup: {error}"));
                self.timeline.push(json!({
                    "event": "log_capture_error", "phase": "after-cleanup", "reason": error
                }));
            }
        }
        (self.build_expectations(), self.build_evidence())
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

pub async fn run_live(
    scenario_path: &Path,
    output_override: Option<&Path>,
    as_json: bool,
) -> Result<PathBuf, LiveRunError> {
    let http_transport =
        ReqwestHttpTransport::new().map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    run_live_with_transports(
        scenario_path,
        output_override,
        as_json,
        http_transport,
        RealWsTransport,
        Ssh2HcGetLogTransport::default(),
        TransportOrigin::Real,
    )
    .await
}

fn live_semantic_contract(plan: &ExecutionPlan) -> Result<LiveSemanticContract, LiveRunError> {
    if !plan.can_execute {
        return Err(LiveRunError::Input(format!(
            "compiled template has unresolved HC actions: {}",
            plan.diagnostics.join("; ")
        )));
    }
    let entrypoint = plan.entrypoint.as_ref().ok_or_else(|| {
        LiveRunError::Input("compiled plan has no target capability entrypoint".into())
    })?;
    if entrypoint.actor != Actor::Hc
        || entrypoint.capability != "switch.power"
        || entrypoint.action != "switch.set_power"
    {
        return Err(LiveRunError::Input(
            "live pilot only binds HC switch.power to switch.set_power".into(),
        ));
    }
    let read_is_bound = plan.steps.iter().any(|step| {
        step.actor == Actor::Hc
            && step.step.execution == ExecutionKind::Read
            && step.step.action == "switch.read_power"
            && step.status == RequirementStatus::Ready
            && step.source.as_deref() == Some("live-api")
    });
    if !read_is_bound {
        return Err(LiveRunError::Input(
            "template has no compiled HC switch.read_power binding to live-api".into(),
        ));
    }
    let mut observe_actions = plan
        .steps
        .iter()
        .filter(|step| {
            step.actor == Actor::Hc
                && step.step.execution == ExecutionKind::Observe
                && step.status == RequirementStatus::Ready
                && step.source.as_deref() == Some("hc-events")
        })
        .map(|step| step.step.action.clone())
        .collect::<Vec<_>>();
    observe_actions.sort();
    observe_actions.dedup();
    Ok(LiveSemanticContract {
        trigger_step_id: entrypoint.trigger_step_id.clone(),
        control_action: entrypoint.action.clone(),
        read_action: "switch.read_power".into(),
        observe_actions,
    })
}

fn websocket_channel_for_target(target: &PreparedTarget) -> String {
    format!("cell:{}", target.entity_id.as_str())
}

fn control_change_for_semantic_action(
    target: &PreparedTarget,
    action: &str,
    desired: bool,
) -> Result<ControlChange, String> {
    if target.capability != "switch.power" || action != "switch.set_power" {
        return Err(format!("unsupported live HC semantic action '{action}'"));
    }
    target
        .control_change(Value::Bool(desired))
        .map_err(|error| error.to_string())
}

async fn read_power_state<T: HttpTransport>(
    http: &mut HcHttpAdapter<T>,
    action: &str,
    device_id: &DecimalId,
) -> Result<StateResponse, String> {
    if action != "switch.read_power" {
        return Err(format!("unsupported live HC read action '{action}'"));
    }
    http.state(device_id)
        .await
        .map_err(|error| error.to_string())
}

async fn run_live_with_transports<T, W, L>(
    scenario_path: &Path,
    output_override: Option<&Path>,
    as_json: bool,
    http_transport: T,
    websocket_transport: W,
    log_transport: L,
    transport_origin: TransportOrigin,
) -> Result<PathBuf, LiveRunError>
where
    T: HttpTransport + 'static,
    W: WsTransport + 'static,
    L: HcGetLogTransport + 'static,
{
    let bundle = load_scenario_bundle(scenario_path)
        .map_err(|error| LiveRunError::Input(error.to_string()))?;
    validate_live_bundle(&bundle)?;
    let plan = compile_scope(
        &bundle.template,
        &bundle.scenario,
        &lumi_hc_v3_pilot_registry(),
    )
    .map_err(|error| LiveRunError::Input(error.to_string()))?;
    let semantics = live_semantic_contract(&plan)?;
    let target_id = &bundle.scenario.targets.allowlist[0];
    let output_root = output_root(&bundle, output_override)?;
    fs::create_dir_all(&output_root)
        .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    let run_id = format!("live-{}", uuid::Uuid::new_v4());
    let run_dir = output_root.join(&run_id);
    fs::create_dir(&run_dir).map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel_handler = cancelled.clone();
    ctrlc::set_handler(move || cancel_handler.store(true, Ordering::SeqCst))
        .map_err(|error| LiveRunError::Invocation(error.to_string()))?;

    let http_evidence = evidence_collector()?;
    let mut http = HcHttpAdapter::new(
        http_transport,
        bundle.profile.hc.http.base_url.clone(),
        Duration::from_millis(bundle.scenario.timeouts.request_ms),
        1,
        http_evidence,
    )
    .map_err(|error| LiveRunError::Input(error.to_string()))?;
    let discovery = http
        .discover()
        .await
        .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    let entity = discovery
        .entities
        .iter()
        .find(|entity| entity.entity.entity_id.as_str() == target_id)
        .ok_or_else(|| {
            LiveRunError::Input("the allowlisted target is absent from fresh HC discovery".into())
        })?
        .clone();
    let registry = capability_registry(&bundle.profile.hc.capability_mappings);
    let state = read_power_state(&mut http, &semantics.read_action, &entity.entity.device_id)
        .await
        .map_err(LiveRunError::Invocation)?;
    let states = state.states.clone();
    let prepared = prepare_target(
        &entity,
        &states,
        &bundle.scenario.targets.capability,
        &registry,
    );
    if prepared.status != TargetPreparationStatus::Ready {
        return Err(LiveRunError::Input(
            prepared
                .reason
                .unwrap_or_else(|| "target mapping/baseline is incomplete".into()),
        ));
    }
    if prepared.entity_id.as_str() != target_id {
        return Err(LiveRunError::Input(
            "discovery target identity changed while preparing the run".into(),
        ));
    }

    let discovery_refs = save_discovery(
        &run_dir,
        &discovery.evidence.request,
        &discovery.evidence.response,
        transport_origin,
    )
    .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    write_json_artifact(
        &run_dir,
        "discovery.json",
        &json!({
            "executionMode": "live", "source": transport_origin.source("hc-api"),
            "simulated": transport_origin.is_mock(), "targetCount": 1,
            "selectedTarget": {
                "entityId": prepared.entity_id.as_str(), "deviceId": prepared.device_id.as_str(),
                "physicalGroup": prepared.physical_group, "capability": prepared.capability,
                "mapping": prepared.mapping, "baseline": prepared.baseline,
            },
            "requestRef": discovery_refs[0], "responseRef": discovery_refs[1]
        }),
    )
    .map_err(|error| LiveRunError::Invocation(error.to_string()))?;

    let (cases, actions) = build_cases(&bundle, &prepared)?;
    let ws_capture_duration = estimate_capture_duration(&bundle, cases.len())?;
    let target_channel = websocket_channel_for_target(&prepared);
    let mut websocket = HcWsAdapter::new(
        websocket_transport,
        bundle.profile.hc.websocket.url.clone(),
        Duration::from_millis(bundle.scenario.timeouts.request_ms),
        1,
        evidence_collector()?,
    )
    .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    websocket
        .subscribe(&[target_channel.clone()])
        .await
        .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    let ws_subscribe_evidence = websocket.evidence().to_vec();
    let ws_subscribe_refs =
        save_ws_subscribe_evidence(&run_dir, &ws_subscribe_evidence, transport_origin)
            .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    let ws_frames = Arc::new(std::sync::Mutex::new(Vec::new()));
    let frames_for_capture = ws_frames.clone();
    let ws_store = DirectoryRawArtifactStore::new(run_dir.clone());
    let ws_task = tokio::spawn(async move {
        let mut collector = crate::scenario::RawStreamCollector::new(
            ws_store,
            "ws/events",
            transport_origin.source("hc-events"),
        )
        .map_err(|error| error.to_string())?;
        let started = Instant::now();
        let summary = websocket
            .collect_text_window_with_sink(ws_capture_duration, |frame| {
                let record = collector
                    .record_frame(&frame.bytes, &frame.received_at_utc, frame.monotonic_ms)
                    .map_err(|_| ())?;
                frames_for_capture.lock().unwrap().push((
                    frame.bytes.clone(),
                    frame.monotonic_ms,
                    record.raw_ref,
                ));
                Ok(())
            })
            .await
            .map_err(|error| error.to_string())?;
        let end_reason = match &summary.end {
            WsWindowEnd::WindowElapsed => "window_elapsed",
            WsWindowEnd::StreamClosed => "stream_closed",
            WsWindowEnd::SourceError(_) => "source_error",
            WsWindowEnd::CaptureSinkError => "capture_sink_error",
        };
        let collection = collector
            .finish(end_reason, summary.coverage_complete)
            .map_err(|error| error.to_string())?;
        Ok::<_, String>((summary, collection, started.elapsed().as_millis() as u64))
    });

    let actions = actions;
    let mut adapter = LiveCaseAdapter::new_with_origin(
        http,
        HcLogCollector::new(log_transport),
        bundle.profile.hc.ssh.clone(),
        bundle
            .profile
            .hc
            .logs
            .get("home-controller")
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        prepared,
        actions,
        bundle.scenario.timeouts.observe_ms,
        bundle.scenario.timeouts.request_ms,
        run_dir.clone(),
        cancelled,
        plan.expectations,
        plan.evidence_points,
        semantics.clone(),
        transport_origin,
    );
    adapter.timeline.push(json!({
        "event": "ws_subscribe", "channel": target_channel,
        "semanticActions": semantics.observe_actions, "rawRefs": ws_subscribe_refs
    }));
    let mut run = run_cases_async(&mut adapter, &cases).await;
    run.run_id = run_id.clone();
    let mut timeline = std::mem::take(&mut adapter.timeline);
    apply_transport_origin_to_timeline(&mut timeline, transport_origin);
    let mut ws_result = match ws_task.await {
        Ok(Ok((summary, collection, elapsed_ms))) => Ok((summary, collection, elapsed_ms)),
        Ok(Err(error)) => Err(error),
        Err(_) => Err("WebSocket collector task failed".into()),
    };
    if run.cancelled {
        ws_result = Err("run cancelled before the requested event-capture window completed".into());
    }
    let mut cases_json = serde_json::to_value(&run.cases)
        .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    let ws_refs = match &ws_result {
        Ok((summary, collection, _)) => {
            let refs = ws_frames
                .lock()
                .unwrap()
                .iter()
                .map(|(_, _, reference)| format!("raw/{reference}"))
                .collect::<Vec<_>>();
            update_ws_evidence(
                &mut cases_json,
                &refs,
                summary.coverage_complete,
                transport_origin,
            );
            write_json_artifact(
                &run_dir,
                "raw/ws/events/run-summary.json",
                &json!({ "window": ws_window_summary_value(summary), "collection": collection }),
            )
            .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
            refs
        }
        Err(error) => {
            let refs = ws_frames
                .lock()
                .unwrap()
                .iter()
                .map(|(_, _, reference)| format!("raw/{reference}"))
                .collect::<Vec<_>>();
            update_ws_error(&mut cases_json, &refs, error, transport_origin);
            refs
        }
    };
    let effective_inputs = json!({
        "executionMode": "live", "simulated": transport_origin.is_mock(),
        "transportOrigin": transport_origin.label(), "scenario": bundle.scenario_path,
        "template": bundle.template_path, "profile": bundle.profile_path,
        "credentialRefs": { "privateKeyFile": bundle.profile.hc.ssh.private_key_file, "passphraseFile": bundle.profile.hc.ssh.passphrase_file },
        "targetAllowlist": bundle.scenario.targets.allowlist, "targetCount": 1,
        "capability": bundle.scenario.targets.capability, "workloadVariants": bundle.scenario.workload.variants
    });
    let results = json!({
        "schemaVersion": crate::scenario::SCHEMA_VERSION, "runId": run.run_id, "executionMode": "live",
        "simulated": transport_origin.is_mock(), "transportOrigin": transport_origin.label(),
        "realHcEvidence": !transport_origin.is_mock(), "cancelled": run.cancelled,
        "cases": cases_json
    });
    let run_manifest = json!({
        "schemaVersion": crate::scenario::SCHEMA_VERSION, "runId": run.run_id, "executionMode": "live",
        "simulated": transport_origin.is_mock(), "transportOrigin": transport_origin.label(),
        "realHcEvidence": !transport_origin.is_mock(), "cancelled": run.cancelled,
        "scenarioId": bundle.scenario.id, "templateId": bundle.template.id,
        "templateVersion": bundle.template.version, "scope": bundle.scenario.scope.as_str(),
        "targetCount": 1, "caseCount": run.cases.len(), "runtimeMode": "wall-clock",
        "websocketEvidenceRefs": ws_refs
    });
    write_json_artifact(&run_dir, "run.json", &run_manifest)
        .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    write_json_artifact(&run_dir, "effective-inputs.json", &effective_inputs)
        .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    write_json_artifact(&run_dir, "test-results.json", &results)
        .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    write_json_lines(&run_dir, "timeline.jsonl", &timeline)
        .map_err(|error| LiveRunError::Invocation(error.to_string()))?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&json!({ "runId": run.run_id, "executionMode": "live", "cancelled": run.cancelled, "caseCount": run.cases.len(), "artifactDirectory": run_dir })).unwrap());
    } else {
        println!(
            "Live run {} {}: {} case(s), artifacts at {}",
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
        Err(LiveRunError::Cancelled(run_dir))
    } else {
        Ok(run_dir)
    }
}

fn validate_live_bundle(bundle: &ScenarioBundle) -> Result<(), LiveRunError> {
    if bundle.profile.hc.adapter != "lumi-iot-v3" {
        return Err(LiveRunError::Input(
            "live mode requires profile hc.adapter: lumi-iot-v3".into(),
        ));
    }
    if bundle.scenario.scope != crate::scenario::Scope::HcOnly {
        return Err(LiveRunError::Input(
            "the live pilot currently supports HC-only scope".into(),
        ));
    }
    if bundle.scenario.targets.selection != crate::scenario::SelectionMode::Allowlist
        || bundle.scenario.targets.allowlist.len() != 1
    {
        return Err(LiveRunError::Input(
            "live pilot requires selection: allowlist with exactly one entity ID".into(),
        ));
    }
    if !bundle.profile.hc.logs.contains_key("home-controller") {
        return Err(LiveRunError::Input(
            "live profile needs the home-controller SFTP log path".into(),
        ));
    }
    if bundle.scenario.capture.redact || bundle.scenario.capture.truncate {
        return Err(LiveRunError::Input(
            "live raw capture cannot request redaction or truncation".into(),
        ));
    }
    Ok(())
}

fn capability_registry(mappings: &[CapabilityMapping]) -> HcCapabilityRegistry {
    let mut registry = HcCapabilityRegistry::default();
    for mapping in mappings {
        registry.register(mapping.clone());
    }
    registry
}

fn build_cases(
    bundle: &ScenarioBundle,
    target: &PreparedTarget,
) -> Result<(Vec<CaseSpec>, BTreeMap<String, PlannedAction>), LiveRunError> {
    let mut cases = Vec::new();
    let mut actions = BTreeMap::new();
    let mut sequence = 0_u64;
    for variant in &bundle.scenario.workload.variants {
        for cycle in 1..=variant.cycles {
            sequence += 1;
            let mut operations = Vec::new();
            let mut dispatch_at_ms = 0_u64;
            for (index, requested) in variant.sequence.iter().enumerate() {
                let operation_id = format!("case-{sequence:04}-op-{index:04}");
                operations.push(RuntimeOperation {
                    id: operation_id.clone(),
                    requires: vec!["baseline.power".into()],
                    dispatch_at_ms,
                    expected_outputs: vec!["current.power".into()],
                    attribution: Some(OperationAttribution {
                        core_step_id: "hc.dispatches-command".into(),
                        implementation: "hc.switch.set_power".into(),
                        command_index: 0,
                        resolved_inputs: BTreeMap::from([
                            ("requestedState".into(), json!(requested)),
                            ("intervalMs".into(), json!(variant.interval_ms)),
                        ]),
                    }),
                });
                actions.insert(
                    operation_id,
                    PlannedAction {
                        requested: requested.clone(),
                        interval_ms: variant.interval_ms,
                    },
                );
                dispatch_at_ms = dispatch_at_ms.saturating_add(variant.interval_ms);
            }
            cases.push(CaseSpec {
                target_id: target.entity_id.as_str().into(),
                variant_id: variant.id.clone(),
                cycle,
                core_id: Some(bundle.template.id.clone()),
                core_version: Some(bundle.template.version.clone()),
                matrix_values: BTreeMap::from([
                    ("targetId".into(), json!(target.entity_id.as_str())),
                    ("variantId".into(), json!(variant.id)),
                    ("cycle".into(), json!(cycle)),
                ]),
                operations,
            });
        }
    }
    if cases.is_empty() {
        return Err(LiveRunError::Input(
            "scenario contains no executable workload cases".into(),
        ));
    }
    Ok((cases, actions))
}

fn estimate_capture_duration(
    bundle: &ScenarioBundle,
    cases: usize,
) -> Result<Duration, LiveRunError> {
    let mut total_ms = 60_000_u64;
    for variant in &bundle.scenario.workload.variants {
        let op_count = u64::try_from(variant.sequence.len())
            .map_err(|_| LiveRunError::Input("workload size is too large".into()))?;
        let per_case = op_count
            .saturating_sub(1)
            .saturating_mul(variant.interval_ms)
            .saturating_add(bundle.scenario.timeouts.observe_ms.saturating_mul(2))
            .saturating_add(bundle.scenario.timeouts.request_ms.saturating_mul(3));
        total_ms = total_ms.saturating_add(per_case.saturating_mul(u64::from(variant.cycles)));
    }
    total_ms =
        total_ms.saturating_add((cases as u64).saturating_mul(bundle.scenario.timeouts.request_ms));
    Ok(Duration::from_millis(total_ms))
}

fn evidence_collector() -> Result<EvidenceCollector, LiveRunError> {
    EvidenceCollector::new(EvidenceConfig {
        max_raw_bytes: MAX_LOG_BYTES as usize,
        max_websocket_frames: 1_000_000,
        redact_fields: [
            "dev_key",
            "nwk_key",
            "app_key",
            "authorization",
            "cookie",
            "token",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    })
    .map_err(|error| LiveRunError::Input(error.to_string()))
}

fn output_root(
    bundle: &ScenarioBundle,
    output_override: Option<&Path>,
) -> Result<PathBuf, LiveRunError> {
    let configured = output_override.unwrap_or(&bundle.scenario.output.root);
    if configured.is_absolute() {
        return Ok(configured.to_path_buf());
    }
    if output_override.is_some() {
        return std::env::current_dir()
            .map(|cwd| cwd.join(configured))
            .map_err(|error| LiveRunError::Invocation(error.to_string()));
    }
    Ok(bundle
        .scenario_path
        .parent()
        .unwrap_or(Path::new("."))
        .join(configured))
}

fn save_discovery(
    output: &Path,
    request: &EvidenceRecord,
    response: &EvidenceRecord,
    transport_origin: TransportOrigin,
) -> Result<Vec<String>, String> {
    let request_ref = "raw/http/discovery-request.json";
    let response_ref = "raw/http/discovery-response.json";
    let wrap = |record: &EvidenceRecord| {
        json!({
            "source": transport_origin.source("hc-http"),
            "simulated": transport_origin.is_mock(),
            "record": record
        })
    };
    write_json_artifact(output, request_ref, &wrap(request)).map_err(|error| error.to_string())?;
    write_json_artifact(output, response_ref, &wrap(response))
        .map_err(|error| error.to_string())?;
    Ok(vec![request_ref.into(), response_ref.into()])
}

fn save_ws_subscribe_evidence(
    output: &Path,
    records: &[EvidenceRecord],
    transport_origin: TransportOrigin,
) -> anyhow::Result<Vec<String>> {
    records
        .iter()
        .enumerate()
        .map(|(index, record)| {
            let reference = format!("raw/ws/subscribe/{:06}.json", index + 1);
            write_json_artifact(
                output,
                &reference,
                &json!({
                    "source": transport_origin.source("hc-events"),
                    "simulated": transport_origin.is_mock(),
                    "record": record
                }),
            )?;
            Ok(reference)
        })
        .collect()
}

#[derive(Clone)]
struct DirectoryRawArtifactStore {
    root: PathBuf,
}

impl DirectoryRawArtifactStore {
    fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

impl crate::scenario::RawArtifactStore for DirectoryRawArtifactStore {
    fn write_raw(&mut self, relative_path: &str, bytes: &[u8]) -> Result<(), String> {
        write_artifact(&self.root, &format!("raw/ws/events/{relative_path}"), bytes)
            .map_err(|error| error.to_string())
    }
    fn append_index(&mut self, relative_path: &str, bytes: &[u8]) -> Result<(), String> {
        let path = safe_artifact_path(&self.root, &format!("raw/ws/events/{relative_path}"))
            .map_err(|error| error.to_string())?;
        let parent = path
            .parent()
            .ok_or_else(|| "artifact path has no parent".to_owned())?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|error| error.to_string())?;
        file.write_all(bytes)
            .and_then(|_| file.flush())
            .map_err(|error| error.to_string())
    }
    fn write_metadata(&mut self, relative_path: &str, bytes: &[u8]) -> Result<(), String> {
        self.write_raw(relative_path, bytes)
    }
}

fn safe_artifact_path(root: &Path, relative: &str) -> anyhow::Result<PathBuf> {
    let relative_path = Path::new(relative);
    if relative_path.is_absolute()
        || relative_path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        anyhow::bail!("artifact path is invalid");
    }
    Ok(root.join(relative_path))
}

fn write_artifact(root: &Path, relative: &str, bytes: &[u8]) -> anyhow::Result<()> {
    let path = safe_artifact_path(root, relative)?;
    let parent = path.parent().context("artifact path has no parent")?;
    fs::create_dir_all(parent)?;
    let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
    file.write_all(bytes)?;
    file.flush()?;
    Ok(())
}

fn write_json_artifact(root: &Path, relative: &str, value: &impl Serialize) -> anyhow::Result<()> {
    write_artifact(root, relative, &serde_json::to_vec_pretty(value)?)
}

fn write_json_lines(root: &Path, relative: &str, values: &[Value]) -> anyhow::Result<()> {
    let mut bytes = Vec::new();
    for value in values {
        bytes.extend_from_slice(&serde_json::to_vec(value)?);
        bytes.push(b'\n');
    }
    write_artifact(root, relative, &bytes)
}

fn update_ws_evidence(
    cases: &mut Value,
    refs: &[String],
    complete: bool,
    transport_origin: TransportOrigin,
) {
    let Some(cases) = ws_cases_mut(cases) else {
        return;
    };
    for case in cases {
        let Some(evidence) = case.get_mut("evidence").and_then(Value::as_array_mut) else {
            continue;
        };
        if let Some(item) = evidence
            .iter_mut()
            .find(|item| item.get("id").and_then(Value::as_str) == Some("hc-events"))
        {
            item["status"] = json!(if complete {
                EvidenceStatus::Captured
            } else {
                EvidenceStatus::Error
            });
            item["source"] = json!(transport_origin.source("hc-events"));
            item["rawRefs"] = json!(refs);
            item["coverageComplete"] = json!(complete);
            if !complete {
                item["error"] = json!("WebSocket capture ended before its requested window");
            }
        }
    }
}

fn update_ws_error(
    cases: &mut Value,
    refs: &[String],
    error: &str,
    transport_origin: TransportOrigin,
) {
    let Some(cases) = ws_cases_mut(cases) else {
        return;
    };
    for case in cases {
        let Some(evidence) = case.get_mut("evidence").and_then(Value::as_array_mut) else {
            continue;
        };
        if let Some(item) = evidence
            .iter_mut()
            .find(|item| item.get("id").and_then(Value::as_str) == Some("hc-events"))
        {
            item["status"] = json!(EvidenceStatus::Error);
            item["source"] = json!(transport_origin.source("hc-events"));
            item["rawRefs"] = json!(refs);
            item["error"] = json!(error);
            item["coverageComplete"] = Value::Bool(false);
        }
    }
}

fn ws_cases_mut(value: &mut Value) -> Option<&mut Vec<Value>> {
    match value {
        Value::Array(cases) => Some(cases),
        Value::Object(object) => object.get_mut("cases").and_then(Value::as_array_mut),
        _ => None,
    }
}

fn apply_transport_origin_to_timeline(timeline: &mut [Value], transport_origin: TransportOrigin) {
    for event in timeline {
        let Some(object) = event.as_object_mut() else {
            continue;
        };
        object.insert("simulated".into(), Value::Bool(transport_origin.is_mock()));
        object.insert(
            "transportOrigin".into(),
            Value::String(transport_origin.label().into()),
        );
        if let Some(source) = object.get("source").and_then(Value::as_str) {
            object.insert(
                "source".into(),
                Value::String(transport_origin.source(source)),
            );
        }
    }
}

fn ws_window_summary_value(summary: &WsTextWindowSummary) -> Value {
    let end = match &summary.end {
        WsWindowEnd::WindowElapsed => json!({ "kind": "window_elapsed" }),
        WsWindowEnd::StreamClosed => json!({ "kind": "stream_closed" }),
        WsWindowEnd::SourceError(message) => {
            json!({ "kind": "source_error", "message": message })
        }
        WsWindowEnd::CaptureSinkError => json!({ "kind": "capture_sink_error" }),
    };
    json!({
        "startedAtUtc": summary.started_at_utc,
        "endedAtUtc": summary.ended_at_utc,
        "elapsedMs": summary.elapsed_ms,
        "frameCount": summary.frame_count,
        "end": end,
        "coverageComplete": summary.coverage_complete,
        "capturesApplicationTextFramesOnly": summary.captures_application_text_frames_only
    })
}

#[cfg(test)]
mod tests {
    use super::{run_live_with_transports, save_ws_subscribe_evidence, TransportOrigin};
    use crate::hc::backends::v3::runtime::evidence::EvidenceRecord;
    use crate::hc::backends::v3::runtime::http::{
        HttpMethod, HttpRequest, HttpResponse, HttpTransport, HttpTransportError,
    };
    use crate::hc::backends::v3::runtime::ssh::{LogFileData, LogReadError};
    use crate::hc::backends::v3::runtime::websocket::{
        WsConnection, WsTransport, WsTransportError,
    };
    use crate::scenario::{HcGetLogTransport, SshProfile};
    use async_trait::async_trait;
    use serde_json::{json, Value};
    use std::collections::VecDeque;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[derive(Default)]
    struct LocalHttpState {
        power: bool,
        state_reads: usize,
        fail_state_read: Option<usize>,
        requests: Vec<HttpRequest>,
    }

    #[derive(Clone, Default)]
    struct LocalHttp(Arc<Mutex<LocalHttpState>>);

    #[async_trait]
    impl HttpTransport for LocalHttp {
        async fn send(
            &self,
            request: HttpRequest,
            _timeout: Duration,
        ) -> Result<HttpResponse, HttpTransportError> {
            let mut state = self.0.lock().unwrap();
            state.requests.push(request.clone());
            let response = match (request.method, request.url.as_str()) {
                (HttpMethod::Get, url) if url.ends_with("/api/devices") => Some(
                    r#"[{"id":"42","cell_model_id":7,"cell_idx":0,"protocol":"virtual"}]"#
                        .to_owned(),
                ),
                (HttpMethod::Get, url) if url.ends_with("/api/devices/42/state") => {
                    state.state_reads += 1;
                    if state.fail_state_read == Some(state.state_reads) {
                        return Err(HttpTransportError::Transport(
                            "fixture state read failed".into(),
                        ));
                    }
                    Some(json!([state.power]).to_string())
                }
                (HttpMethod::Post, url) if url.ends_with("/api/devices/42/control") => {
                    let desired = request
                        .body
                        .as_ref()
                        .and_then(Value::as_array)
                        .and_then(|changes| changes.first())
                        .and_then(|change| change.get("value"))
                        .and_then(Value::as_bool)
                        .ok_or_else(|| {
                            HttpTransportError::Transport("fixture control value missing".into())
                        })?;
                    state.power = desired;
                    Some(r#"{"status":true}"#.into())
                }
                _ => None,
            }
            .ok_or_else(|| HttpTransportError::Transport("unexpected local HTTP request".into()))?;
            Ok(HttpResponse {
                status: 200,
                body: response,
            })
        }
    }

    #[derive(Default)]
    struct LocalWsState {
        sent: Vec<String>,
        connections: usize,
    }

    #[derive(Clone, Default)]
    struct LocalWs(Arc<Mutex<LocalWsState>>);

    struct LocalWsConnection {
        state: Arc<Mutex<LocalWsState>>,
        received: VecDeque<String>,
    }

    #[async_trait]
    impl WsConnection for LocalWsConnection {
        async fn send_text(&mut self, text: String) -> Result<(), WsTransportError> {
            self.state.lock().unwrap().sent.push(text);
            Ok(())
        }

        async fn receive_text(&mut self) -> Result<Option<String>, WsTransportError> {
            Ok(self.received.pop_front())
        }

        async fn close(&mut self) {}
    }

    #[async_trait]
    impl WsTransport for LocalWs {
        async fn connect(&self, _url: &str) -> Result<Box<dyn WsConnection>, WsTransportError> {
            self.0.lock().unwrap().connections += 1;
            Ok(Box::new(LocalWsConnection {
                state: self.0.clone(),
                received: [
                    r#"{"type":"subscribe_response","payload":["cell:42"]}"#.into(),
                    r#"{"type":"data","payload":{"channel":"cell_runtime_data","data":{"cell_id":"42","content":{"type":"cell_state_changed","payload":[{"idx":0,"value":true}]}}}}"#.into(),
                ]
                .into(),
            }))
        }
    }

    #[derive(Clone, Default)]
    struct LocalLog(Arc<Mutex<usize>>);

    impl HcGetLogTransport for LocalLog {
        fn hc_get_log(
            &self,
            _ssh: &SshProfile,
            _remote_path: &str,
            _max_bytes: u64,
        ) -> Result<LogFileData, LogReadError> {
            *self.0.lock().unwrap() += 1;
            Ok(LogFileData {
                bytes: b"mock HC log\n".to_vec(),
                truncated: false,
            })
        }
    }

    fn local_bundle(root: &Path, scope: &str) -> PathBuf {
        fs::create_dir_all(root).unwrap();
        fs::write(
            root.join("template.yaml"),
            include_str!("../../tests/fixtures/scenario/template.yaml"),
        )
        .unwrap();
        fs::write(root.join("private-key.fixture"), b"fixture reference only").unwrap();
        fs::write(root.join("passphrase.fixture"), b"fixture reference only").unwrap();
        fs::write(root.join("known_hosts"), b"fixture host key\n").unwrap();
        fs::write(
            root.join("profile.yaml"),
            r#"schemaVersion: reusable-test/v1alpha1
kind: environment-profile
hc:
  adapter: lumi-iot-v3
  http: {baseUrl: http://local.fixture}
  websocket: {url: ws://local.fixture/ws}
  ssh:
    host: local.fixture
    port: 22
    user: fixture
    privateKeyFile: private-key.fixture
    passphraseFile: passphrase.fixture
    hostKeyPolicy: strict
    knownHostsFile: known_hosts
  logs:
    home-controller: /logs/home-controller.log
  capabilityMappings:
    - capability: switch.power
      protocol: virtual
      cellModelId: "7"
      inputIdx: 0
      stateVectorIndex: 0
      valueType: boolean
      allowedValues: [false, true]
      source: local-fixture
"#,
        )
        .unwrap();
        fs::write(
            root.join("scenario.yaml"),
            r#"schemaVersion: reusable-test/v1alpha1
kind: scenario-config
id: local-live-fixture
template: template.yaml
templateVersion: 0.5.0-draft
profile: profile.yaml
scope: __SCOPE__
targets:
  source: hc-api
  capability: switch.power
  selection: allowlist
  allowlist: ["42"]
  execution: sequential
workload:
  variants:
    - id: one-request
      sequence: [true]
      cycles: 1
      intervalMs: 1
timeouts:
  observeMs: 1
  requestMs: 100
failurePolicy:
  retryCount: 0
  quarantine: false
  blockNextCase: false
  continueNextCase: true
  onStepFailure: continue-independent-steps
  onUnsatisfiedDependency: record-not-run
  onMissingPrerequisite: record-failed-check-and-skip-dependent-actions
lifecycle:
  beforeCase: {hook: capture-baseline}
  afterCase:
    hook: restore-baseline
    attempts: 1
    verify: true
    onFailure: continue-including-same-target
capture:
  start: before-first-dispatch
  closeAfter: all-deadlines-and-cleanup-finished
  raw: true
  redact: false
  truncate: false
  logSnapshots: [before-case, after-cleanup]
output: {root: ./output, newRunEveryInvocation: true, resume: false}
"#
            .replace("__SCOPE__", scope),
        )
        .unwrap();
        root.join("scenario.yaml")
    }

    #[tokio::test]
    async fn local_live_run_keeps_readback_failure_independent_and_labels_mock_evidence() {
        let root = std::env::temp_dir().join(format!("lumi-live-local-{}", uuid::Uuid::new_v4()));
        let scenario = local_bundle(&root, "hc-only");
        let output = root.join("artifacts");
        let http = LocalHttp::default();
        http.0.lock().unwrap().fail_state_read = Some(3);
        let http_inspect = http.clone();
        let websocket = LocalWs::default();
        let ws_inspect = websocket.clone();
        let log = LocalLog::default();

        let run_dir = run_live_with_transports(
            &scenario,
            Some(&output),
            false,
            http,
            websocket,
            log,
            TransportOrigin::Mock,
        )
        .await
        .unwrap();

        let manifest: Value =
            serde_json::from_slice(&fs::read(run_dir.join("run.json")).unwrap()).unwrap();
        let results: Value =
            serde_json::from_slice(&fs::read(run_dir.join("test-results.json")).unwrap()).unwrap();
        assert_eq!(manifest["realHcEvidence"], false);
        assert_eq!(manifest["simulated"], true);
        assert_eq!(manifest["transportOrigin"], "mock");
        assert_eq!(results["realHcEvidence"], false);
        let case = &results["cases"][0];
        assert_eq!(case["finalState"]["status"], "completed");
        assert_eq!(case["finalState"]["outputSource"], "mock.hc-api");
        assert_eq!(case["operations"][0]["outputSource"], "scenario-workload");
        assert!(!case["operations"][0]["rawRefs"]
            .as_array()
            .unwrap()
            .is_empty());
        assert!(case["expectations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| { item["id"] == "hc-state" && item["status"] == "PASSED" }));
        assert!(case["expectations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| { item["id"] == "hc-feedback" && item["status"] == "MISSING" }));
        let events = case["evidence"].as_array().unwrap();
        let stream = events
            .iter()
            .find(|item| item["id"] == "hc-events")
            .unwrap();
        assert_eq!(stream["status"], "ERROR");
        assert_eq!(stream["source"], "mock.hc-events");
        assert_eq!(stream["coverageComplete"], false);
        let frame_ref = stream["rawRefs"][0].as_str().unwrap();
        assert!(run_dir.join(frame_ref).is_file());
        for item in events {
            if item["status"] == "CAPTURED" {
                assert!(item["source"].as_str().unwrap().starts_with("mock."));
            }
        }

        let requests = http_inspect.0.lock().unwrap().requests.clone();
        let workload_posts = requests
            .iter()
            .filter(|request| request.method == HttpMethod::Post)
            .collect::<Vec<_>>();
        assert_eq!(
            workload_posts.len(),
            2,
            "one workload dispatch and one restore"
        );
        assert_eq!(
            workload_posts[0].body.as_ref().unwrap()[0]["value"],
            true,
            "the single HC-only trigger must use the requested state"
        );
        assert_eq!(workload_posts[1].body.as_ref().unwrap()[0]["value"], false);
        let sent = &ws_inspect.0.lock().unwrap().sent;
        assert_eq!(sent.len(), 1);
        assert!(sent[0].contains("subscribe"));
        let timeline = fs::read_to_string(run_dir.join("timeline.jsonl")).unwrap();
        let timeline = timeline
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        let subscribe = timeline
            .iter()
            .position(|item| item["event"] == "ws_subscribe")
            .unwrap();
        let dispatch = timeline
            .iter()
            .position(|item| item["event"] == "control_dispatch")
            .unwrap();
        let final_state = timeline
            .iter()
            .position(|item| item["event"] == "capture_final_state")
            .unwrap();
        let restore = timeline
            .iter()
            .position(|item| item["event"] == "restore_baseline")
            .unwrap();
        assert!(subscribe < dispatch);
        assert!(final_state < restore);
        assert!(timeline.iter().all(|item| item["simulated"] == true));
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn invalid_local_live_bundle_is_rejected_before_any_transport_call() {
        let root = std::env::temp_dir().join(format!("lumi-live-invalid-{}", uuid::Uuid::new_v4()));
        let scenario = local_bundle(&root, "app-only");
        let http = LocalHttp::default();
        let http_inspect = http.clone();
        let websocket = LocalWs::default();
        let ws_inspect = websocket.clone();
        let log = LocalLog::default();
        let log_inspect = log.clone();

        let error = run_live_with_transports(
            &scenario,
            Some(&root.join("artifacts")),
            false,
            http,
            websocket,
            log,
            TransportOrigin::Mock,
        )
        .await
        .unwrap_err();

        assert!(error.to_string().contains("HC-only scope"));
        assert!(http_inspect.0.lock().unwrap().requests.is_empty());
        assert_eq!(ws_inspect.0.lock().unwrap().connections, 0);
        assert_eq!(*log_inspect.0.lock().unwrap(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn writes_each_ws_subscribe_record_under_raw_evidence() {
        let root = std::env::temp_dir().join(format!(
            "lumi-ws-subscribe-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let records = vec![EvidenceRecord {
            kind: "ws_request".into(),
            payload: "{\"cmd\":\"subscribe\"}".into(),
            bytes: 19,
            redacted: false,
            truncated: false,
        }];

        let refs = save_ws_subscribe_evidence(&root, &records, TransportOrigin::Mock).unwrap();

        assert_eq!(refs, ["raw/ws/subscribe/000001.json"]);
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(&refs[0])).unwrap()).unwrap();
        assert_eq!(saved["source"], "mock.hc-events");
        assert_eq!(saved["simulated"], true);
        assert_eq!(saved["record"]["kind"], "ws_request");
        assert_eq!(saved["record"]["payload"], "{\"cmd\":\"subscribe\"}");
        std::fs::remove_dir_all(root).unwrap();
    }
}
