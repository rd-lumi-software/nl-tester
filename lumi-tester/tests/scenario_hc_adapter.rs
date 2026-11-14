use lumi_tester::hc::backends::v3::runtime::canonical::{
    map_device_entity, map_state_vector, DecimalId, StateSource,
};
use lumi_tester::hc::backends::v3::runtime::http::{
    default_evidence, ControlChange, HcHttpAdapter, HcHttpError, HttpMethod, HttpResponse,
    HttpTransportError, MockHttpTransport,
};
use lumi_tester::hc::backends::v3::runtime::ssh::{LogFileData, LogReadError};
use lumi_tester::hc::backends::v3::runtime::websocket::{
    HcWsAdapter, MockWebSocketTransport, WsWindowEnd,
};
use lumi_tester::scenario::{
    capture_hc_ws_window, dispatch_target, host_key_policy_accepts, prepare_target,
    CapabilityMapping, CapabilityValueType, HcCapabilityRegistry, HcGetLogTransport,
    HcLogCollector, HostKeyPolicy, RawArtifactStore, RawStreamCollector, Ssh2HcGetLogTransport,
    SshProfile, TargetPreparationStatus, WorkloadValue,
};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn canonical_entity() -> lumi_tester::hc::backends::v3::runtime::canonical::CanonicalEntity {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/scenario/discovery-response.json")).unwrap();
    map_device_entity(&fixture["entity"]).unwrap()
}

fn discovery_state_vector() -> Value {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/scenario/discovery-response.json")).unwrap();
    fixture["stateVector"].clone()
}

fn capability_registry() -> HcCapabilityRegistry {
    let mut registry = HcCapabilityRegistry::default();
    registry.register(CapabilityMapping {
        capability: "switch.power".into(),
        protocol: "v3".into(),
        cell_model_id: "7".into(),
        input_idx: 4,
        state_vector_index: 1,
        value_type: CapabilityValueType::Boolean,
        allowed_values: vec![Value::Bool(false), Value::Bool(true)],
        source: "test_protocol_mapping".into(),
    });
    registry
}

#[test]
fn binds_only_explicit_mapping_and_typed_state_without_guessing_cell_index() {
    let entity = canonical_entity();
    let states = map_state_vector(
        &entity.entity,
        &discovery_state_vector(),
        "fixture-time",
        StateSource::HttpState,
    )
    .unwrap();
    let prepared = prepare_target(&entity, &states, "switch.power", &capability_registry());

    assert_eq!(prepared.entity_id.as_str(), "9007199254740993");
    assert_eq!(prepared.status, TargetPreparationStatus::Ready);
    assert_eq!(prepared.mapping.as_ref().unwrap().input_idx, 4);
    assert_eq!(prepared.mapping.as_ref().unwrap().state_vector_index, 1);
    assert_eq!(
        entity.entity.cell_idx, 0,
        "cell_idx is not used as a control idx"
    );
    assert_eq!(prepared.baseline, Some(Value::Bool(true)));
    assert_eq!(
        prepared
            .resolve_workload_value(&WorkloadValue::Symbolic(
                lumi_tester::scenario::SymbolicWorkloadValue::OppositeBaseline
            ))
            .unwrap(),
        Value::Bool(false)
    );
    assert_eq!(prepared.control_change(Value::Bool(false)).unwrap().idx, 4);
    assert!(prepared.control_change(json!(1)).is_err());
}

#[tokio::test]
async fn missing_mapping_or_baseline_never_dispatches_control() {
    let entity = canonical_entity();
    let states = map_state_vector(
        &entity.entity,
        &json!([true]),
        "fixture-time",
        StateSource::HttpState,
    )
    .unwrap();
    let prepared = prepare_target(
        &entity,
        &states,
        "switch.power",
        &HcCapabilityRegistry::default(),
    );
    assert_eq!(prepared.status, TargetPreparationStatus::Failed);

    let mock = MockHttpTransport::new([Err(HttpTransportError::Transport(
        "dispatch must not be attempted".into(),
    ))]);
    let inspect = mock.clone();
    let mut http = HcHttpAdapter::new(
        mock,
        "http://127.0.0.1:1",
        Duration::from_secs(1),
        1,
        default_evidence(4096, 8).unwrap(),
    )
    .unwrap();
    assert!(dispatch_target(&mut http, &prepared, Value::Bool(true))
        .await
        .is_err());
    assert!(inspect.requests().is_empty());

    let missing_baseline = prepare_target(&entity, &[], "switch.power", &capability_registry());
    assert_eq!(missing_baseline.status, TargetPreparationStatus::Failed);
}

#[tokio::test]
async fn dispatch_returns_post_response_without_implicit_readback() {
    let mock = MockHttpTransport::new([Ok(HttpResponse {
        status: 200,
        body: r#"{"status":true,"accepted":"fixture"}"#.into(),
    })]);
    let inspect = mock.clone();
    let mut http = HcHttpAdapter::new(
        mock,
        "http://127.0.0.1",
        Duration::from_secs(1),
        3,
        default_evidence(4096, 8).unwrap(),
    )
    .unwrap();

    let response = http
        .dispatch(
            &DecimalId::parse(&json!("9007199254740993"), "id").unwrap(),
            &[ControlChange {
                idx: 4,
                value: Value::Bool(true),
            }],
        )
        .await
        .unwrap();
    assert_eq!(response.body["status"], true);
    assert_eq!(response.body["accepted"], "fixture");
    let requests = inspect.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, HttpMethod::Post);
    assert_eq!(requests[0].body.as_ref().unwrap()[0]["idx"], 4);
    assert!(response.evidence.response.payload.contains("fixture"));
}

#[tokio::test]
async fn readback_mismatch_keeps_the_post_response_and_transport_error_has_no_response() {
    let mock = MockHttpTransport::new([
        Ok(HttpResponse {
            status: 200,
            body: r#"{"status":true}"#.into(),
        }),
        Ok(HttpResponse {
            status: 200,
            body: "[false]".into(),
        }),
    ]);
    let mut http = HcHttpAdapter::new(
        mock,
        "http://127.0.0.1",
        Duration::from_secs(1),
        1,
        default_evidence(4096, 8).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        http.control(
            &DecimalId::from_u64(42),
            &[ControlChange {
                idx: 0,
                value: Value::Bool(true)
            }]
        )
        .await,
        Err(HcHttpError::ReadbackMismatch { .. })
    ));
    assert!(
        http.evidence()
            .iter()
            .any(|record| record.kind == "http_response"
                && record.payload.contains("\"status\":true"))
    );

    let failed = MockHttpTransport::new([Err(HttpTransportError::Transport(
        "fixture connection refused".into(),
    ))]);
    let mut http = HcHttpAdapter::new(
        failed,
        "http://127.0.0.1",
        Duration::from_secs(1),
        1,
        default_evidence(4096, 8).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        http.dispatch(
            &DecimalId::from_u64(42),
            &[ControlChange {
                idx: 0,
                value: Value::Bool(true)
            }]
        )
        .await,
        Err(HcHttpError::Transport(_))
    ));
    assert_eq!(
        http.evidence()
            .iter()
            .filter(|record| record.kind == "http_response")
            .count(),
        0
    );
}

#[tokio::test]
async fn raw_ws_window_requires_subscribe_and_collects_all_text_frames() {
    let mock = MockWebSocketTransport::new([vec![
        r#"{"type":"subscribe_response","payload":["cell:42"]}"#.into(),
        r#"{"type":"data","payload":{"n":1}}"#.into(),
        r#"{"type":"data","payload":{"n":2}}"#.into(),
        r#"{"type":"data","payload":{"n":3}}"#.into(),
    ]]);
    let mut ws = HcWsAdapter::new(
        mock,
        "ws://127.0.0.1/ws",
        Duration::from_secs(1),
        1,
        default_evidence(4096, 1).unwrap(),
    )
    .unwrap();
    assert!(ws
        .collect_text_window(Duration::from_secs(1))
        .await
        .is_err());
    ws.subscribe(&["cell:42".into()]).await.unwrap();

    let capture = ws
        .collect_text_window(Duration::from_secs(1))
        .await
        .unwrap();
    assert_eq!(capture.frames.len(), 3);
    assert_eq!(capture.end, WsWindowEnd::StreamClosed);
    assert!(!capture.coverage_complete);
    assert!(capture.captures_application_text_frames_only);
    assert_eq!(
        std::str::from_utf8(&capture.frames[2].bytes).unwrap(),
        r#"{"type":"data","payload":{"n":3}}"#
    );
}

#[tokio::test]
async fn raw_ws_capture_streams_every_frame_to_artifacts_after_subscription() {
    let mock = MockWebSocketTransport::new([vec![
        r#"{"type":"subscribe_response","payload":["cell:42"]}"#.into(),
        r#"{"type":"data","payload":{"n":1}}"#.into(),
        r#"{"type":"data","payload":{"n":2}}"#.into(),
        r#"{"type":"data","payload":{"n":3}}"#.into(),
    ]]);
    let mut ws = HcWsAdapter::new(
        mock,
        "ws://127.0.0.1/ws",
        Duration::from_secs(1),
        1,
        default_evidence(4096, 1).unwrap(),
    )
    .unwrap();
    assert!(ws
        .collect_text_window(Duration::from_secs(1))
        .await
        .is_err());
    ws.subscribe(&["cell:42".into()]).await.unwrap();

    let store = MemoryRawStore::default();
    let mut collector = RawStreamCollector::new(store, "ws/events", "hc.websocket.text").unwrap();

    let captured = capture_hc_ws_window(&mut ws, Duration::from_secs(1), &mut collector)
        .await
        .unwrap();
    assert_eq!(captured.window.frame_count, 3);
    assert_eq!(captured.artifacts.frame_count, 3);
    assert_eq!(captured.artifacts.end_reason, "stream_closed");
    assert!(!captured.artifacts.coverage_complete);

    let store = collector.into_store();
    assert_eq!(
        store.files["frames/000003.bin"],
        br#"{"type":"data","payload":{"n":3}}"#
    );
    assert_eq!(
        std::str::from_utf8(&store.index).unwrap().lines().count(),
        3
    );
    let metadata: Value = serde_json::from_slice(&store.files["metadata.json"]).unwrap();
    assert_eq!(metadata["endReason"], "stream_closed");
}

#[derive(Default)]
struct MemoryRawStore {
    files: std::collections::BTreeMap<String, Vec<u8>>,
    index: Vec<u8>,
}

impl RawArtifactStore for MemoryRawStore {
    fn write_raw(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn append_index(&mut self, _path: &str, bytes: &[u8]) -> Result<(), String> {
        self.index.extend_from_slice(bytes);
        Ok(())
    }

    fn write_metadata(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.insert(path.to_owned(), bytes.to_vec());
        Ok(())
    }
}

#[derive(Clone)]
struct FakeLogTransport {
    paths: Arc<Mutex<Vec<String>>>,
}

impl HcGetLogTransport for FakeLogTransport {
    fn hc_get_log(
        &self,
        _ssh: &lumi_tester::scenario::SshProfile,
        remote_path: &str,
        max_bytes: u64,
    ) -> Result<LogFileData, LogReadError> {
        assert_eq!(max_bytes, 4096);
        self.paths.lock().unwrap().push(remote_path.to_owned());
        Ok(LogFileData {
            bytes: b"raw HC log bytes\n".to_vec(),
            truncated: false,
        })
    }
}

#[test]
fn log_primitive_returns_raw_bytes_and_coverage_without_interpreting_them() {
    let scenario =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scenario/scenario.yaml");
    let bundle = lumi_tester::scenario::load_scenario_bundle(&scenario).unwrap();
    assert_eq!(bundle.profile.hc.ssh.host, "127.0.0.1");
    assert_eq!(bundle.profile.hc.ssh.port, 22);
    assert_eq!(bundle.profile.hc.ssh.user, "test");
    assert_eq!(
        bundle.profile.hc.ssh.host_key_policy,
        HostKeyPolicy::LabAcceptPresentedKey
    );
    assert!(bundle.profile.hc.ssh.known_hosts_file.is_none());
    assert_eq!(
        bundle.profile.hc.ssh.private_key_file,
        scenario.parent().unwrap().join("fake-key-reference.txt")
    );
    assert_eq!(
        bundle.profile.hc.ssh.passphrase_file,
        scenario
            .parent()
            .unwrap()
            .join("fake-passphrase-reference.txt")
    );

    let paths = Arc::new(Mutex::new(Vec::new()));
    let collector = HcLogCollector::new(FakeLogTransport {
        paths: paths.clone(),
    });
    let before = collector
        .hc_get_log(
            &bundle.profile.hc.ssh,
            "/tmp/mock-home-controller.log",
            4096,
        )
        .unwrap();
    let after = collector
        .hc_get_log(
            &bundle.profile.hc.ssh,
            "/tmp/mock-home-controller.log",
            4096,
        )
        .unwrap();
    assert_eq!(before.bytes, b"raw HC log bytes\n");
    assert!(!before.truncated);
    assert!(before.started_at_utc <= before.ended_at_utc);
    assert_eq!(after.bytes, before.bytes);
    assert_eq!(paths.lock().unwrap().len(), 2);
}

#[test]
fn strict_host_key_requires_known_hosts_but_lab_policy_does_not() {
    assert!(!host_key_policy_accepts(
        &HostKeyPolicy::Strict,
        true,
        false
    ));
    assert!(host_key_policy_accepts(&HostKeyPolicy::Strict, true, true));
    assert!(!host_key_policy_accepts(
        &HostKeyPolicy::LabAcceptPresentedKey,
        false,
        false
    ));
    assert!(host_key_policy_accepts(
        &HostKeyPolicy::LabAcceptPresentedKey,
        true,
        false
    ));
}

#[test]
fn direct_ssh_log_transport_rejects_invalid_inputs_before_opening_credentials_or_network() {
    let transport = Ssh2HcGetLogTransport::default();
    let profile = SshProfile {
        host: "127.0.0.1".into(),
        port: 22,
        user: "root".into(),
        private_key_file: Path::new("fake-key-not-read").into(),
        passphrase_file: Path::new("fake-passphrase-not-read").into(),
        host_key_policy: HostKeyPolicy::LabAcceptPresentedKey,
        known_hosts_file: None,
    };

    assert_eq!(
        transport.hc_get_log(&profile, "relative.log", 16),
        Err(LogReadError::InvalidPath)
    );
    assert_eq!(
        transport.hc_get_log(&profile, "/tmp/log.txt", 0),
        Err(LogReadError::InvalidLimit)
    );
    assert_eq!(
        Ssh2HcGetLogTransport::new(Duration::ZERO).unwrap_err(),
        LogReadError::InvalidConfiguration
    );
}
