pub mod evidence;
pub mod canonical;
pub mod http;
pub mod profile;
pub mod result;
pub mod ssh;
pub mod types;
pub mod websocket;

pub use evidence::{EvidenceBoundaryError, EvidenceRoot, EvidenceWriter};
pub use profile::{validate_flow, V3FlowMetadata, V3ValidationError};
pub use types::{V3Capability, V3Command, V3CommandRequirement};

use anyhow::Result as AnyResult;
use canonical::{CanonicalEntity, DecimalId, EntityRef};
use evidence::{EvidenceConfig, EvidenceRecord};
use http::{HcHttpAdapter, HcHttpError, ReqwestHttpTransport};
use result::{readback_matches, V3Category, V3Result, V3Status, EvidenceTier, RequestedChange};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use ssh::{LogFileReader, RestrictedLogReader, Ssh2SftpTransport};
use std::io::Write;
use std::time::Duration;
use types::{V3ExpectParams, V3StateParams, V3GetLogParams};
use websocket::{HcWsAdapter, HcWsError, RealWsTransport};

/// The V3 HTTP/WebSocket runtime used by the HC backend.
pub struct V3Runtime {
    http: HcHttpAdapter<ReqwestHttpTransport>,
    websocket: Option<HcWsAdapter<RealWsTransport>>,
    entities: Vec<CanonicalEntity>,
    evidence_writer: EvidenceWriter,
    log_reader: Option<Box<dyn LogFileReader>>,
    log_max_bytes: Option<u64>,
    redact_text_secrets_env: Vec<String>,
    sequence: u64,
}

impl V3Runtime {
    pub fn new(
        loaded: &profile::LoadedV3Profile,
        base_url: String,
        websocket_url: Option<String>,
        timeout: Duration,
    ) -> AnyResult<Self> {
        let log_reader = loaded
            .profile
            .ssh
            .as_ref()
            .map(|config| {
                RestrictedLogReader::new(config.clone(), Ssh2SftpTransport)
                    .map(|reader| Box::new(reader) as Box<dyn LogFileReader>)
                    .map_err(|error| anyhow::anyhow!(error.to_string()))
            })
            .transpose()?;
        Self::new_with_log_reader(loaded, base_url, websocket_url, timeout, log_reader)
    }

    pub fn new_with_log_reader(
        loaded: &profile::LoadedV3Profile,
        base_url: String,
        websocket_url: Option<String>,
        timeout: Duration,
        log_reader: Option<Box<dyn LogFileReader>>,
    ) -> AnyResult<Self> {
        if loaded.profile.retry.control_max_attempts != 0 {
            anyhow::bail!(
                "V3 HC controlMaxAttempts must be 0 because control POST is non-retried"
            );
        }
        let config = EvidenceConfig {
            max_raw_bytes: loaded.profile.evidence.max_raw_bytes as usize,
            max_websocket_frames: loaded.profile.evidence.max_websocket_frames as usize,
            redact_fields: loaded.profile.evidence.redact_fields.clone(),
        };
        let http = HcHttpAdapter::new(
            ReqwestHttpTransport::new()?,
            base_url,
            timeout,
            loaded.profile.retry.safe_http_max_attempts,
            evidence::EvidenceCollector::new(config.clone())?,
        )?;
        let websocket = websocket_url
            .map(|websocket_url| {
                HcWsAdapter::new(
                    RealWsTransport,
                    websocket_url,
                    timeout,
                    loaded.profile.retry.websocket_reconnect_max_attempts,
                    evidence::EvidenceCollector::new(config)
                        .map_err(|error| HcWsError::Evidence(error.to_string()))?,
                )
            })
            .transpose()?;
        Ok(Self {
            http,
            websocket,
            entities: Vec::new(),
            evidence_writer: loaded.open_evidence_writer()?,
            log_reader,
            log_max_bytes: loaded.profile.ssh.as_ref().map(|ssh| ssh.max_log_bytes),
            redact_text_secrets_env: loaded.profile.evidence.redact_text_secrets_env.clone(),
            sequence: 0,
        })
    }

    pub async fn execute(&mut self, command: &V3Command) -> V3Result {
        let result = match command {
            V3Command::HcHealth => self.health().await,
            V3Command::HcGetEntities => self.discover().await,
            V3Command::HcGetState(params) => self.get_state(params).await,
            V3Command::HcControl(params) => self.control(params).await,
            V3Command::HcDispatch(params) => self.dispatch(&params).await,
            V3Command::HcWaitState(params) => self.wait_state(params).await,
            V3Command::WsSubscribe(params) => self.subscribe(params).await,
            V3Command::WsExpect(params) => self.expect(params).await,
            V3Command::WsSnapshot(params) => self.snapshot(params).await,
            V3Command::HcGetLog(params) => self.get_log(params),
        };
        match result {
            Ok(result) => {
                if result.status == V3Status::Passed {
                    if let Err(error) = self.persist(&result) {
                        return V3Result::error(
                            V3Category::EvidenceError,
                            error.to_string(),
                            EvidenceTier::RealE2e,
                        );
                    }
                }
                result
            }
            Err(result) => result,
        }
    }

    async fn health(&mut self) -> std::result::Result<V3Result, V3Result> {
        let response = self.http.health().await.map_err(|error| http_result(error))?;
        let normalized = json!({ "status": response.status });
        if !response.status {
            return Err(V3Result::failed(
                V3Category::AssertionMismatch,
                "HC health/readiness returned status=false",
                EvidenceTier::RealE2e,
            ));
        }
        Ok(self.pass(
            V3Category::Preflight,
            json!({ "operation": "health" }),
            normalized.clone(),
            json!({ "status": true }),
            vec![response.evidence.request, response.evidence.response],
            normalized,
        ))
    }

    async fn discover(&mut self) -> std::result::Result<V3Result, V3Result> {
        let response = self.http.discover().await.map_err(|error| http_result(error))?;
        self.entities = response.entities.clone();
        let normalized = serde_json::to_value(&response.entities).unwrap_or(Value::Null);
        Ok(self.pass(
            V3Category::Preflight,
            json!({ "operation": "device_discovery" }),
            normalized.clone(),
            json!({ "entitiesFound": response.entities.len() }),
            vec![response.evidence.request, response.evidence.response],
            normalized,
        ))
    }

    async fn get_state(&mut self, params: &types::V3EntityParams) -> std::result::Result<V3Result, V3Result> {
        let id = parse_id(&params.entity).map_err(|error| invalid_result(error))?;
        let response = self.http.state(&id).await.map_err(|error| http_result(error))?;
        let normalized = serde_json::to_value(&response.states).unwrap_or(Value::Null);
        Ok(self.pass(
            V3Category::Preflight,
            json!({ "operation": "state_read", "entity": params.entity }),
            normalized.clone(),
            json!({ "stateRead": true }),
            vec![response.evidence.request, response.evidence.response],
            normalized,
        ))
    }

    async fn control(&mut self, params: &V3StateParams) -> std::result::Result<V3Result, V3Result> {
        let id = parse_id(&params.entity).map_err(|error| invalid_result(error))?;
        let changes = params
            .state
            .iter()
            .map(|value| {
                Ok(http::ControlChange {
                    idx: value.idx,
                    value: serde_json::to_value(&value.value)
                        .map_err(|error| V3Result::error(V3Category::InvalidPayload, error.to_string(), EvidenceTier::RealE2e))?,
                })
            })
            .collect::<std::result::Result<Vec<_>, V3Result>>()?;
        let response = self
            .http
            .control(&id, &changes)
            .await
            .map_err(|error| http_result(error))?;
        let normalized = serde_json::to_value(&response.readback.states).unwrap_or(Value::Null);
        let action = json!({
            "operation": "control",
            "entity": params.entity,
            "changes": changes.iter().map(|change| json!({ "idx": change.idx, "value": change.value })).collect::<Vec<_>>(),
        });
        Ok(self.pass(
            V3Category::ControlDispatch,
            action,
            normalized.clone(),
            json!({ "readbackMatches": response.assertion }),
            response.required_evidence,
            normalized,
        ))
    }

    async fn dispatch(&mut self, params: &V3StateParams) -> std::result::Result<V3Result, V3Result> {
        let id = parse_id(&params.entity).map_err(|error| invalid_result(error))?;
        let changes = params
            .state
            .iter()
            .map(|value| {
                Ok(http::ControlChange {
                    idx: value.idx,
                    value: serde_json::to_value(&value.value)
                        .map_err(|error| V3Result::error(V3Category::InvalidPayload, error.to_string(), EvidenceTier::RealE2e))?,
                })
            })
            .collect::<std::result::Result<Vec<_>, V3Result>>()?;
        let response = self
            .http
            .dispatch(&id, &changes)
            .await
            .map_err(|error| http_result(error))?;
        Ok(dispatch_result(params, response))
    }

    async fn wait_state(&mut self, params: &V3StateParams) -> std::result::Result<V3Result, V3Result> {
        let id = parse_id(&params.entity).map_err(|error| invalid_result(error))?;
        let requested = requested_changes(params).map_err(|error| invalid_result(error))?;
        for _ in 0..3 {
            let response = self.http.state(&id).await.map_err(|error| http_result(error))?;
            let normalized = serde_json::to_value(&response.states).unwrap_or(Value::Null);
            if readback_matches(&entity_for(&id), &requested, &response.states) {
                return Ok(self.pass(
                    V3Category::AssertionMismatch,
                    json!({ "operation": "wait_state", "entity": params.entity }),
                    normalized.clone(),
                    json!({ "readbackMatches": true }),
                    vec![response.evidence.request, response.evidence.response],
                    normalized,
                ));
            }
        }
        Err(V3Result::failed(
            V3Category::AssertionMismatch,
            "bounded state readback did not match requested state",
            EvidenceTier::RealE2e,
        ))
    }

    async fn subscribe(&mut self, params: &types::V3SubscribeParams) -> std::result::Result<V3Result, V3Result> {
        let websocket = self.websocket.as_mut().ok_or_else(|| {
            V3Result::blocked(
                V3Category::UnsupportedCapability,
                "WebSocket transport is not configured for this HC profile",
            )
        })?;
        websocket
            .subscribe(&params.channels)
            .await
            .map_err(ws_result)?;
        let evidence = websocket.evidence().to_vec();
        let normalized = json!({ "channels": params.channels });
        Ok(self.pass(
            V3Category::Preflight,
            json!({ "operation": "subscribe", "channels": params.channels }),
            normalized.clone(),
            json!({ "acknowledged": true }),
            evidence,
            normalized,
        ))
    }

    async fn expect(&mut self, params: &V3ExpectParams) -> std::result::Result<V3Result, V3Result> {
        let websocket = self.websocket.as_mut().ok_or_else(|| {
            V3Result::blocked(
                V3Category::UnsupportedCapability,
                "WebSocket transport is not configured for this HC profile",
            )
        })?;
        let id = parse_id(&params.entity).map_err(|error| invalid_result(error))?;
        let requested = requested_changes_from_event(&params.event).map_err(|error| invalid_result(error))?;
        let response = websocket
            .expect_state(&entity_for(&id), &requested, Duration::from_secs(10))
            .await
            .map_err(ws_result)?;
        let normalized = serde_json::to_value(&response.states).unwrap_or(Value::Null);
        Ok(self.pass(
            V3Category::AssertionMismatch,
            json!({ "operation": "expect_state", "entity": params.entity, "event": params.event }),
            normalized.clone(),
            json!({ "readbackMatches": true }),
            response.evidence,
            normalized,
        ))
    }

    async fn snapshot(&mut self, params: &types::V3EntityParams) -> std::result::Result<V3Result, V3Result> {
        let websocket = self.websocket.as_mut().ok_or_else(|| {
            V3Result::blocked(
                V3Category::UnsupportedCapability,
                "WebSocket transport is not configured for this HC profile",
            )
        })?;
        let id = parse_id(&params.entity).map_err(|error| invalid_result(error))?;
        let response = websocket
            .snapshot(&entity_for(&id))
            .await
            .map_err(ws_result)?;
        let normalized = serde_json::to_value(&response.states).unwrap_or(Value::Null);
        Ok(self.pass(
            V3Category::ReconnectFallback,
            json!({ "operation": "snapshot", "entity": params.entity }),
            normalized.clone(),
            json!({ "snapshotRead": true }),
            response.evidence,
            normalized,
        ))
    }

    fn get_log(&mut self, params: &V3GetLogParams) -> std::result::Result<V3Result, V3Result> {
        let Some(reader) = self.log_reader.as_ref() else {
            return Err(V3Result::error(
                V3Category::LogEvidenceError,
                "SSH log reader is not configured",
                EvidenceTier::RealE2e,
            ));
        };
        let max_bytes = self.log_max_bytes.ok_or_else(|| {
            V3Result::error(
                V3Category::LogEvidenceError,
                "SSH log byte limit is not configured",
                EvidenceTier::RealE2e,
            )
        })?;
        let mut secrets = self
            .redact_text_secrets_env
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .filter(|secret| !secret.is_empty())
            .collect::<Vec<_>>();
        secrets.extend(
            reader
                .text_secrets()
                .into_iter()
                .filter(|secret| !secret.is_empty()),
        );
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        secrets.dedup();

        let artifact_sequence = self.sequence.saturating_add(1);
        let mut file_results = Vec::with_capacity(params.files.len());
        let mut failures = 0usize;
        for file in &params.files {
            match reader.read_log(&file.path, max_bytes) {
                Ok(data) => {
                    let (bytes, redacted, truncated) =
                        redact_and_bound(&data.bytes, &secrets, max_bytes, data.truncated);
                    let filename = format!("e2e-{artifact_sequence:04}-{}.log", file.name);
                    let artifact_path = format!("logs/{filename}");
                    let write_result = self
                        .evidence_writer
                        .create_log_file(&filename)
                        .and_then(|mut output| output.write_all(&bytes).map_err(Into::into));
                    match write_result {
                        Ok(()) => {
                            let digest = Sha256::digest(&bytes);
                            let hash = digest
                                .iter()
                                .map(|byte| format!("{byte:02x}"))
                                .collect::<String>();
                            file_results.push(serde_json::json!({
                                "name": file.name,
                                "path": file.path,
                                "status": "collected",
                                "bytes": bytes.len(),
                                "sha256": hash,
                                "truncated": truncated,
                                "redacted": redacted,
                                "artifactPath": artifact_path,
                            }));
                        }
                        Err(_) => {
                            failures += 1;
                            file_results
                                .push(log_failure(file, "log artifact could not be written"));
                        }
                    }
                }
                Err(error) => {
                    failures += 1;
                    file_results.push(log_failure(file, &error.to_string()));
                }
            }
        }

        let normalized = serde_json::json!({
            "files": file_results,
            "optional": params.optional,
            "warningCount": if params.optional { failures } else { 0 },
        });
        let evidence_payload = normalized.to_string();
        let evidence = vec![EvidenceRecord {
            kind: "log_collection_metadata".into(),
            bytes: evidence_payload.len(),
            payload: evidence_payload,
            redacted: false,
            truncated: false,
        }];
        let action = serde_json::json!({
            "operation": "get_log",
            "files": params.files.iter().map(|file| &file.name).collect::<Vec<_>>(),
        });
        let assertion = serde_json::json!({
            "allFilesCollected": failures == 0,
            "warningCount": if params.optional { failures } else { 0 },
        });

        if failures > 0 && !params.optional {
            return Ok(V3Result {
                status: V3Status::Failed,
                category: V3Category::LogEvidenceError,
                message: format!("required log collection failed for {failures} file(s)"),
                retry_count: 0,
                evidence_tier: EvidenceTier::RealE2e,
                action: Some(action),
                readback: Some(normalized.clone()),
                assertion: Some(assertion),
                evidence,
                normalized: Some(normalized),
            });
        }

        let category = if failures > 0 {
            V3Category::LogEvidenceWarning
        } else {
            V3Category::LogEvidence
        };
        let mut result = V3Result::passed(
            category,
            EvidenceTier::RealE2e,
            action,
            normalized.clone(),
            assertion,
            evidence,
            Some(normalized),
        );
        if failures > 0 {
            result.message =
                format!("optional log collection completed with warnings for {failures} file(s)");
        }
        Ok(result)
    }

    fn pass(
        &self,
        category: V3Category,
        action: Value,
        readback: Value,
        assertion: Value,
        evidence: Vec<EvidenceRecord>,
        normalized: Value,
    ) -> V3Result {
        V3Result::passed(
            category,
            EvidenceTier::RealE2e,
            action,
            readback,
            assertion,
            evidence,
            Some(normalized),
        )
    }

    fn persist(&mut self, result: &V3Result) -> AnyResult<()> {
        self.sequence += 1;
        let stem = format!("e2e-{:04}", self.sequence);
        let raw = serde_json::to_vec_pretty(&result.evidence)?;
        let normalized = serde_json::to_vec_pretty(
            result.normalized.as_ref().unwrap_or(&Value::Null),
        )?;
        let mut raw_file = self.evidence_writer.create_raw_file(format!("{stem}.json"))?;
        raw_file.write_all(&raw)?;
        let mut normalized_file = self
            .evidence_writer
            .create_normalized_file(format!("{stem}.json"))?;
        normalized_file.write_all(&normalized)?;
        Ok(())
    }
}

fn dispatch_result(
    params: &V3StateParams,
    response: http::ControlDispatchResponse,
) -> V3Result {
    let response_status = response.body.get("status").and_then(Value::as_bool);
    let normalized = json!({ "response": response.body });
    let action = json!({
        "operation": "control_dispatch",
        "entity": params.entity,
        "changes": params.state.iter().map(|change| json!({ "idx": change.idx, "value": change.value })).collect::<Vec<_>>(),
    });
    let (status, message, assertion) = match response_status {
        Some(true) => (
            V3Status::Passed,
            "control dispatch response accepted".to_string(),
            Some(json!({ "accepted": true })),
        ),
        Some(false) => (
            V3Status::Failed,
            "control dispatch response returned status=false".to_string(),
            Some(json!({ "accepted": false })),
        ),
        None => (
            V3Status::Error,
            "control dispatch response requires boolean status".to_string(),
            None,
        ),
    };
    V3Result {
        status,
        category: V3Category::ControlDispatch,
        message,
        retry_count: 0,
        evidence_tier: EvidenceTier::RealE2e,
        action: Some(action),
        readback: None,
        assertion,
        evidence: vec![response.evidence.request, response.evidence.response],
        normalized: Some(normalized),
    }
}

fn log_failure(file: &types::V3LogFile, message: &str) -> Value {
    serde_json::json!({
        "name": file.name,
        "path": file.path,
        "status": "failed",
        "warning": message,
    })
}

fn redact_and_bound(
    raw: &[u8],
    secrets: &[String],
    max_bytes: u64,
    source_truncated: bool,
) -> (Vec<u8>, bool, bool) {
    const REDACTION_MARKER: &str = "[REDACTED]";

    let text = String::from_utf8_lossy(raw);
    let mut ordered_secrets: Vec<&str> = secrets
        .iter()
        .map(String::as_str)
        .filter(|secret| !secret.is_empty())
        .collect();
    ordered_secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));

    let max = usize::try_from(max_bytes).unwrap_or(usize::MAX);
    let mut output = String::with_capacity(max.min(text.len()));
    let mut redacted = false;
    let mut truncated = source_truncated;
    let incomplete_suffix_start = if source_truncated {
        incomplete_secret_suffix_start(&text, &ordered_secrets)
    } else {
        text.len()
    };
    let mut cursor = 0;

    while cursor < text.len() {
        let remainder = &text[cursor..];
        if let Some(secret) = ordered_secrets
            .iter()
            .copied()
            .find(|secret| remainder.starts_with(secret))
        {
            if output.len().saturating_add(REDACTION_MARKER.len()) > max {
                truncated = true;
                break;
            }
            output.push_str(REDACTION_MARKER);
            redacted = true;
            cursor += secret.len();
        } else {
            if source_truncated && cursor >= incomplete_suffix_start {
                break;
            }
            let character = remainder
                .chars()
                .next()
                .expect("cursor is before the end of the input");
            if output.len().saturating_add(character.len_utf8()) > max {
                truncated = true;
                break;
            }
            output.push(character);
            cursor += character.len_utf8();
        }
    }

    (output.into_bytes(), redacted, truncated)
}

fn incomplete_secret_suffix_start(text: &str, secrets: &[&str]) -> usize {
    let text_bytes = text.as_bytes();
    let mut longest_suffix = 0;

    for secret in secrets {
        let secret_bytes = secret.as_bytes();
        let pattern_len = secret_bytes.len().min(text.len().saturating_add(1));
        if pattern_len < 2 {
            continue;
        }
        let pattern = &secret_bytes[..pattern_len];
        let tail_len = pattern.len() - 1;
        let tail_start = text_bytes.len().saturating_sub(tail_len);
        let tail = &text_bytes[tail_start..];

        let mut prefix_lengths = vec![0; pattern.len()];
        for index in 1..pattern.len() {
            let mut matched = prefix_lengths[index - 1];
            while matched > 0 && pattern[index] != pattern[matched] {
                matched = prefix_lengths[matched - 1];
            }
            if pattern[index] == pattern[matched] {
                matched += 1;
            }
            prefix_lengths[index] = matched;
        }

        let mut matched = 0;
        for byte in tail {
            while matched > 0 && pattern[matched] != *byte {
                matched = prefix_lengths[matched - 1];
            }
            if pattern[matched] == *byte {
                matched += 1;
            }
            if matched == pattern.len() {
                matched = prefix_lengths[matched - 1];
            }
        }

        let suffix_start = text_bytes.len() - matched;
        if matched > longest_suffix && text.is_char_boundary(suffix_start) {
            longest_suffix = matched;
        }
    }

    text.len() - longest_suffix
}

fn parse_id(value: &str) -> AnyResult<DecimalId> {
    DecimalId::parse(&Value::String(value.to_string()), "entity")
        .map_err(|error| anyhow::anyhow!(error.to_string()))
}

fn entity_for(id: &DecimalId) -> EntityRef {
    EntityRef {
        entity_id: id.clone(),
        entity_kind: "device_cell".into(),
        cell_id: id.clone(),
        device_id: id.clone(),
        cell_model_id: DecimalId::from_u64(0),
        cell_idx: 0,
        protocol: "v3".into(),
    }
}

fn requested_changes(params: &V3StateParams) -> AnyResult<Vec<RequestedChange>> {
    params
        .state
        .iter()
        .map(|value| {
            Ok(RequestedChange {
                idx: value.idx,
                expected: serde_json::to_value(&value.value)?,
            })
        })
        .collect()
}

fn requested_changes_from_event(event: &serde_yaml::Value) -> AnyResult<Vec<RequestedChange>> {
    let state = event
        .get("state")
        .and_then(serde_yaml::Value::as_sequence)
        .ok_or_else(|| anyhow::anyhow!("V3 HC wsExpect event requires state"))?;
    state
        .iter()
        .map(|item| {
            let idx = item
                .get("idx")
                .and_then(serde_yaml::Value::as_u64)
                .ok_or_else(|| anyhow::anyhow!("V3 HC wsExpect state requires idx"))?;
            let value = item
                .get("value")
                .ok_or_else(|| anyhow::anyhow!("V3 HC wsExpect state requires value"))?;
            Ok(RequestedChange {
                idx,
                expected: serde_json::to_value(value)?,
            })
        })
        .collect()
}

fn invalid_result(error: anyhow::Error) -> V3Result {
    V3Result::error(V3Category::InvalidPayload, error.to_string(), EvidenceTier::RealE2e)
}

fn http_result(error: HcHttpError) -> V3Result {
    match error {
        HcHttpError::Blocked(message) => V3Result::blocked(V3Category::ControlDispatch, message),
        HcHttpError::ReadbackMismatch { .. } => V3Result::failed(V3Category::AssertionMismatch, error.to_string(), EvidenceTier::RealE2e),
        HcHttpError::Timeout => V3Result::error(V3Category::Timeout, error.to_string(), EvidenceTier::RealE2e),
        HcHttpError::InvalidPayload(message) => V3Result::error(V3Category::InvalidPayload, message, EvidenceTier::RealE2e),
        HcHttpError::Evidence(message) => V3Result::error(V3Category::EvidenceError, message, EvidenceTier::RealE2e),
        other => V3Result::error(V3Category::HttpError, other.to_string(), EvidenceTier::RealE2e),
    }
}

fn ws_result(error: HcWsError) -> V3Result {
    match error {
        HcWsError::Timeout => V3Result::error(V3Category::Timeout, error.to_string(), EvidenceTier::RealE2e),
        HcWsError::Evidence(message) => V3Result::error(V3Category::EvidenceError, message, EvidenceTier::RealE2e),
        HcWsError::Closed => V3Result::error(V3Category::WebsocketClosed, error.to_string(), EvidenceTier::RealE2e),
        HcWsError::Malformed(message) => V3Result::error(V3Category::ProtocolError, message, EvidenceTier::RealE2e),
        HcWsError::ReconnectExhausted => V3Result::blocked(V3Category::NotConnected, error.to_string()),
        HcWsError::Transport(message) => V3Result::error(V3Category::HttpError, message, EvidenceTier::RealE2e),
    }
}

#[cfg(test)]
mod log_tests {
    use super::*;
    use crate::hc::backends::v3::runtime::ssh::{LogFileData, LogReadError};
    use crate::hc::backends::v3::runtime::types::{V3GetLogParams, V3LogFile};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[test]
    fn dispatch_result_keeps_acceptance_separate_from_readback() {
        let evidence = http::HttpCallEvidence {
            request: evidence::EvidenceRecord {
                kind: "http_request".into(),
                payload: "POST /control".into(),
                bytes: 13,
                redacted: false,
                truncated: false,
            },
            response: evidence::EvidenceRecord {
                kind: "http_response".into(),
                payload: r#"{"status":true}"#.into(),
                bytes: 15,
                redacted: false,
                truncated: false,
            },
        };
        let result = dispatch_result(
            &V3StateParams {
                entity: "42".into(),
                state: vec![types::V3IndexedValue {
                    idx: 0,
                    value: serde_yaml::from_str("true").unwrap(),
                }],
            },
            http::ControlDispatchResponse {
                body: json!({ "status": true }),
                evidence,
            },
        );

        assert_eq!(result.status, V3Status::Passed);
        assert!(result.readback.is_none());
        assert_eq!(result.normalized.unwrap()["response"]["status"], true);
        assert_eq!(result.evidence.len(), 2);
    }

    const TEST_PROFILE: &str = r#"
implementation: lumi_iot_v3_home_controller
protocolPack: lumi_iot_v3_home_controller
protocolVersion: "0.2.0"
packVersion: "0.1.0"
target: { chip: unknown, firmware: unknown }
endpoint: { baseUrl: "http://127.0.0.1:1" }
auth: { mode: none }
capabilities: [health, device_discovery, device_state, device_control]
evidence:
  root: ./output
  maxRawBytes: 65536
  maxWebSocketFrames: 20
  redactFields: [dev_key, nwk_key, app_key, authorization, cookie, token]
ssh:
  hostEnv: TEST_HC_HOST
  portEnv: TEST_HC_PORT
  usernameEnv: TEST_HC_USERNAME
  privateKeyPathEnv: TEST_HC_PRIVATE_KEY_PATH
  passphraseFilePathEnv: TEST_HC_PASSPHRASE_FILE_PATH
  knownHostsPathEnv: TEST_HC_KNOWN_HOSTS_PATH
  timeoutMs: 500
  maxLogBytes: 1024
retry:
  safeHttpMaxAttempts: 1
  controlMaxAttempts: 0
  websocketReconnectMaxAttempts: 1
"#;

    struct FakeLogReader {
        results: HashMap<String, Result<LogFileData, LogReadError>>,
        calls: Arc<Mutex<Vec<String>>>,
        text_secrets: Vec<String>,
    }

    impl LogFileReader for FakeLogReader {
        fn read_log(&self, path: &str, _max_bytes: u64) -> Result<LogFileData, LogReadError> {
            self.calls.lock().unwrap().push(path.to_string());
            self.results
                .get(path)
                .cloned()
                .unwrap_or(Err(LogReadError::RemoteReadFailed))
        }

        fn text_secrets(&self) -> Vec<String> {
            self.text_secrets.clone()
        }
    }

    fn test_runtime(
        results: HashMap<String, Result<LogFileData, LogReadError>>,
    ) -> (V3Runtime, Arc<Mutex<Vec<String>>>, std::path::PathBuf) {
        let directory =
            std::env::temp_dir().join(format!("lumi-v3-get-log-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("flow.yaml"), "").unwrap();
        std::fs::write(directory.join("hc.yaml"), TEST_PROFILE).unwrap();
        let loaded = profile::load_profile(&directory.join("flow.yaml"), "hc.yaml").unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let reader = FakeLogReader {
            results,
            calls: calls.clone(),
            text_secrets: vec!["synthetic-redaction-marker".into()],
        };
        let runtime = V3Runtime::new_with_log_reader(
            &loaded,
            "http://127.0.0.1:1".into(),
            None,
            Duration::from_millis(500),
            Some(Box::new(reader)),
        )
        .unwrap();
        (runtime, calls, loaded.evidence_root.path().to_path_buf())
    }

    fn file(name: &str, path: &str) -> V3LogFile {
        V3LogFile {
            name: name.into(),
            path: path.into(),
        }
    }

    #[test]
    fn repeated_short_secrets_are_redacted_without_partial_markers_or_cap_overrun() {
        let raw = vec![b'x'; 64];
        let secrets = vec!["x".to_string()];

        let (output, redacted, truncated) = redact_and_bound(&raw, &secrets, 16, false);

        assert!(redacted);
        assert!(truncated);
        assert_eq!(output, b"[REDACTED]");
        assert!(output.len() <= 16);
    }

    #[test]
    fn truncated_log_drops_suffix_that_may_begin_a_secret() {
        let secrets = vec!["passphrase".to_string()];

        let (output, redacted, truncated) =
            redact_and_bound(b"line pass", &secrets, 64, true);

        assert_eq!(output, b"line ");
        assert!(!redacted);
        assert!(truncated);
    }

    #[tokio::test]
    async fn optional_file_failure_warns_and_continues_to_later_files() {
        let mut results = HashMap::new();
        results.insert(
            "/tmp/missing.log".into(),
            Err(LogReadError::RemoteReadFailed),
        );
        results.insert(
            "/tmp/next.log".into(),
            Ok(LogFileData {
                bytes: b"line synthetic-redaction-marker".to_vec(),
                truncated: false,
            }),
        );
        let (mut runtime, calls, evidence_root) = test_runtime(results);
        let result = runtime
            .execute(&V3Command::HcGetLog(V3GetLogParams {
                files: vec![
                    file("missing", "/tmp/missing.log"),
                    file("next", "/tmp/next.log"),
                ],
                optional: true,
            }))
            .await;

        assert_eq!(result.status, V3Status::Passed);
        assert_eq!(result.category, V3Category::LogEvidenceWarning);
        assert!(result.message.contains("warnings"));
        let normalized = result.normalized.unwrap();
        assert_eq!(normalized["files"][0]["status"], "failed");
        assert_eq!(normalized["files"][1]["status"], "collected");
        assert_eq!(normalized["files"][1]["redacted"], true);
        assert_eq!(
            calls.lock().unwrap().as_slice(),
            ["/tmp/missing.log", "/tmp/next.log"]
        );
        let artifact = normalized["files"][1]["artifactPath"].as_str().unwrap();
        let contents = std::fs::read(evidence_root.join(artifact)).unwrap();
        assert!(String::from_utf8_lossy(&contents).contains("[REDACTED]"));
        assert!(!String::from_utf8_lossy(&contents).contains("synthetic-redaction-marker"));
        let _ = std::fs::remove_dir_all(evidence_root.parent().unwrap());
    }

    #[tokio::test]
    async fn required_failure_fails_after_preserving_successful_artifacts() {
        let mut results = HashMap::new();
        results.insert(
            "/tmp/first.log".into(),
            Ok(LogFileData {
                bytes: b"first log".to_vec(),
                truncated: false,
            }),
        );
        results.insert(
            "/tmp/second.log".into(),
            Err(LogReadError::RemoteReadFailed),
        );
        let (mut runtime, calls, evidence_root) = test_runtime(results);
        let result = runtime
            .execute(&V3Command::HcGetLog(V3GetLogParams {
                files: vec![
                    file("first", "/tmp/first.log"),
                    file("second", "/tmp/second.log"),
                ],
                optional: false,
            }))
            .await;

        assert_eq!(result.status, V3Status::Failed);
        assert_eq!(result.category, V3Category::LogEvidenceError);
        let normalized = result.normalized.unwrap();
        assert_eq!(normalized["files"][0]["status"], "collected");
        assert_eq!(normalized["files"][1]["status"], "failed");
        assert_eq!(calls.lock().unwrap().len(), 2);
        let artifact = normalized["files"][0]["artifactPath"].as_str().unwrap();
        assert!(evidence_root.join(artifact).is_file());
        let _ = std::fs::remove_dir_all(evidence_root.parent().unwrap());
    }
}
