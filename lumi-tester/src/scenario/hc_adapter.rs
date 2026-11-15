use crate::hc::backends::v3::runtime::canonical::{CanonicalEntity, DecimalId, SlotState};
use crate::hc::backends::v3::runtime::http::{
    ControlChange, ControlDispatchResponse, HcHttpAdapter, HcHttpError, HttpTransport,
};
use crate::hc::backends::v3::runtime::ssh::{read_ssh_log, LogFileData, LogReadError};
use crate::hc::backends::v3::runtime::types::validate_remote_log_path;
use crate::hc::backends::v3::runtime::websocket::{
    HcWsAdapter, HcWsError, WsTextWindowSummary, WsTransport, WsWindowEnd,
};
use crate::scenario::collector::{
    RawArtifactStore, RawCollectionSummary, RawCollectorError, RawStreamCollector,
};
use crate::scenario::{SshProfile, SymbolicWorkloadValue, WorkloadValue};
use serde_json::Value;

use std::collections::BTreeMap;

use std::time::{Duration, Instant};
use thiserror::Error;

const DEFAULT_SSH_TIMEOUT: Duration = Duration::from_secs(10);

pub use crate::scenario::types::CapabilityValueType;

pub use crate::scenario::types::CapabilityMapping;

#[derive(Debug, Clone, Default)]
pub struct HcCapabilityRegistry {
    mappings: BTreeMap<(String, String, String), CapabilityMapping>,
}

impl HcCapabilityRegistry {
    pub fn register(&mut self, mapping: CapabilityMapping) {
        self.mappings.insert(
            (
                mapping.protocol.clone(),
                mapping.cell_model_id.clone(),
                mapping.capability.clone(),
            ),
            mapping,
        );
    }

    pub fn mapping_for(
        &self,
        entity: &CanonicalEntity,
        capability: &str,
    ) -> Option<&CapabilityMapping> {
        self.mappings.get(&(
            entity.entity.protocol.clone(),
            entity.entity.cell_model_id.as_str().to_owned(),
            capability.to_owned(),
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPreparationStatus {
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreparedTarget {
    pub entity_id: DecimalId,
    pub device_id: DecimalId,
    pub physical_group: Option<String>,
    pub capability: String,
    pub mapping: Option<CapabilityMapping>,
    pub baseline: Option<Value>,
    pub status: TargetPreparationStatus,
    pub reason: Option<String>,
}

impl PreparedTarget {
    pub fn resolve_workload_value(
        &self,
        requested: &WorkloadValue,
    ) -> Result<Value, TargetPrepareError> {
        if self.status != TargetPreparationStatus::Ready {
            return Err(TargetPrepareError::TargetNotReady);
        }
        let baseline = self
            .baseline
            .as_ref()
            .ok_or(TargetPrepareError::BaselineMissing)?;
        match requested {
            WorkloadValue::Boolean(value) => Ok(Value::Bool(*value)),
            WorkloadValue::Symbolic(SymbolicWorkloadValue::Baseline) => Ok(baseline.clone()),
            WorkloadValue::Symbolic(SymbolicWorkloadValue::OppositeBaseline) => baseline
                .as_bool()
                .map(|value| Value::Bool(!value))
                .ok_or(TargetPrepareError::BaselineTypeMismatch),
        }
    }

    pub fn control_change(&self, desired: Value) -> Result<ControlChange, TargetPrepareError> {
        if self.status != TargetPreparationStatus::Ready {
            return Err(TargetPrepareError::TargetNotReady);
        }
        let mapping = self
            .mapping
            .as_ref()
            .ok_or(TargetPrepareError::MappingMissing)?;
        if !value_matches(mapping, &desired) {
            return Err(TargetPrepareError::ValueOutsideContract);
        }
        Ok(ControlChange {
            idx: mapping.input_idx,
            value: desired,
        })
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TargetPrepareError {
    #[error("target has no usable capability mapping and baseline")]
    TargetNotReady,
    #[error("capability mapping is missing")]
    MappingMissing,
    #[error("baseline state is missing")]
    BaselineMissing,
    #[error("baseline value does not match the mapped type")]
    BaselineTypeMismatch,
    #[error("requested value is outside the mapped type/range")]
    ValueOutsideContract,
}

pub use crate::hc::backends::v3::runtime::ssh::host_key_policy_accepts;

pub fn prepare_target(
    entity: &CanonicalEntity,
    states: &[SlotState],
    capability: &str,
    registry: &HcCapabilityRegistry,
) -> PreparedTarget {
    let physical_group = entity
        .raw
        .get("physical_group")
        .or_else(|| entity.raw.get("physicalGroup"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let Some(mapping) = registry.mapping_for(entity, capability).cloned() else {
        return PreparedTarget {
            entity_id: entity.entity.entity_id.clone(),
            device_id: entity.entity.device_id.clone(),
            physical_group,
            capability: capability.to_owned(),
            mapping: None,
            baseline: None,
            status: TargetPreparationStatus::Failed,
            reason: Some("no exact protocol/model capability mapping is registered".into()),
        };
    };
    let Some(state) = states
        .iter()
        .find(|state| state.vector_index == Some(mapping.state_vector_index))
    else {
        return failed_target(
            entity,
            capability,
            physical_group,
            mapping,
            "mapped baseline state index is absent",
        );
    };
    if state.entity.device_id != entity.entity.device_id || !value_matches(&mapping, &state.value) {
        return failed_target(
            entity,
            capability,
            physical_group,
            mapping,
            "mapped baseline state type/value is invalid",
        );
    }
    PreparedTarget {
        entity_id: entity.entity.entity_id.clone(),
        device_id: entity.entity.device_id.clone(),
        physical_group,
        capability: capability.to_owned(),
        mapping: Some(mapping),
        baseline: Some(state.value.clone()),
        status: TargetPreparationStatus::Ready,
        reason: None,
    }
}

fn failed_target(
    entity: &CanonicalEntity,
    capability: &str,
    physical_group: Option<String>,
    mapping: CapabilityMapping,
    reason: &str,
) -> PreparedTarget {
    PreparedTarget {
        entity_id: entity.entity.entity_id.clone(),
        device_id: entity.entity.device_id.clone(),
        physical_group,
        capability: capability.to_owned(),
        mapping: Some(mapping),
        baseline: None,
        status: TargetPreparationStatus::Failed,
        reason: Some(reason.into()),
    }
}

fn value_matches(mapping: &CapabilityMapping, value: &Value) -> bool {
    mapping.value_type == CapabilityValueType::Boolean
        && value.is_boolean()
        && !mapping.allowed_values.is_empty()
        && mapping.allowed_values.contains(value)
}

pub async fn dispatch_target<T: HttpTransport>(
    http: &mut HcHttpAdapter<T>,
    target: &PreparedTarget,
    desired: Value,
) -> Result<ControlDispatchResponse, DispatchTargetError> {
    let change = target.control_change(desired)?;
    http.dispatch(&target.device_id, &[change])
        .await
        .map_err(DispatchTargetError::Http)
}

#[derive(Debug, Error)]
pub enum DispatchTargetError {
    #[error(transparent)]
    Preparation(#[from] TargetPrepareError),
    #[error(transparent)]
    Http(#[from] HcHttpError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HcWsRawCapture {
    pub window: WsTextWindowSummary,
    pub artifacts: RawCollectionSummary,
}

#[derive(Debug, Error)]
pub enum HcWsRawCaptureError {
    #[error(transparent)]
    WebSocket(#[from] HcWsError),
    #[error(transparent)]
    Artifact(#[from] RawCollectorError),
}

/// Captures a subscribed HC WebSocket window and persists each text frame as
/// it arrives. The caller must subscribe before dispatching the operation whose
/// response it wants to observe.
pub async fn capture_hc_ws_window<T, S>(
    websocket: &mut HcWsAdapter<T>,
    duration: Duration,
    collector: &mut RawStreamCollector<S>,
) -> Result<HcWsRawCapture, HcWsRawCaptureError>
where
    T: WsTransport,
    S: RawArtifactStore,
{
    let mut artifact_error = None;
    let window = websocket
        .collect_text_window_with_sink(duration, |frame| {
            match collector.record_frame(&frame.bytes, &frame.received_at_utc, frame.monotonic_ms) {
                Ok(_) => Ok(()),
                Err(error) => {
                    artifact_error = Some(error);
                    Err(())
                }
            }
        })
        .await?;

    if let Some(error) = artifact_error {
        let _ = collector.finish("capture_sink_error", false);
        return Err(HcWsRawCaptureError::Artifact(error));
    }

    let end_reason = match &window.end {
        WsWindowEnd::WindowElapsed => "window_elapsed",
        WsWindowEnd::StreamClosed => "stream_closed",
        WsWindowEnd::SourceError(_) => "source_error",
        WsWindowEnd::CaptureSinkError => "capture_sink_error",
    };
    let artifacts = collector.finish(end_reason, window.coverage_complete)?;
    Ok(HcWsRawCapture { window, artifacts })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HcGetLogSnapshot {
    pub remote_path: String,
    pub bytes: Vec<u8>,
    pub truncated: bool,
    pub started_at_utc: String,
    pub ended_at_utc: String,
    pub elapsed_ms: u64,
}

pub trait HcGetLogTransport: Send + Sync {
    fn hc_get_log(
        &self,
        ssh: &SshProfile,
        remote_path: &str,
        max_bytes: u64,
    ) -> Result<LogFileData, LogReadError>;
}

/// Direct SFTP transport for scenario profiles. Credential files are read only
/// when `hc_get_log` is invoked; profile validation/listing never opens them.
#[derive(Debug, Clone, Copy)]
pub struct Ssh2HcGetLogTransport {
    timeout: Duration,
}

impl Default for Ssh2HcGetLogTransport {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_SSH_TIMEOUT,
        }
    }
}

impl Ssh2HcGetLogTransport {
    pub fn new(timeout: Duration) -> Result<Self, LogReadError> {
        if timeout.is_zero() || timeout.as_millis() > u32::MAX as u128 {
            return Err(LogReadError::InvalidConfiguration);
        }
        Ok(Self { timeout })
    }
}

impl HcGetLogTransport for Ssh2HcGetLogTransport {
    fn hc_get_log(
        &self,
        ssh: &SshProfile,
        remote_path: &str,
        max_bytes: u64,
    ) -> Result<LogFileData, LogReadError> {
        read_ssh_log(ssh, self.timeout, remote_path, max_bytes)
    }
}

pub struct HcLogCollector<T> {
    transport: T,
}

impl<T: HcGetLogTransport> HcLogCollector<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    /// Reads bytes through the HC log primitive and preserves truncation and
    /// coverage metadata without interpreting the log contents.
    pub fn hc_get_log(
        &self,
        ssh: &SshProfile,
        remote_path: &str,
        max_bytes: u64,
    ) -> Result<HcGetLogSnapshot, LogReadError> {
        validate_remote_log_path(remote_path).map_err(|_| LogReadError::InvalidPath)?;
        if max_bytes == 0 {
            return Err(LogReadError::InvalidLimit);
        }
        let started_at_utc = chrono::Utc::now().to_rfc3339();
        let started = Instant::now();
        let log = self.transport.hc_get_log(ssh, remote_path, max_bytes)?;
        Ok(HcGetLogSnapshot {
            remote_path: remote_path.to_owned(),
            bytes: log.bytes,
            truncated: log.truncated,
            started_at_utc,
            ended_at_utc: chrono::Utc::now().to_rfc3339(),
            elapsed_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
        })
    }
}
