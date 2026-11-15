use async_trait::async_trait;
use async_trait::async_trait as async_trait_macro;
use lumi_tester::adapter::AdapterRegistry;
use lumi_tester::adapter::{
    AdapterObservationError, AdapterResult, AdapterStatus, TargetAdapter, TargetScope,
};
use lumi_tester::driver::traits::{PlatformDriver, Selector, SwipeDirection};
use lumi_tester::parser::types::{ComponentSource, ComponentSpec};
use lumi_tester::parser::types::{TargetId, TestCommand};
use lumi_tester::runner::context::TestContext;
use lumi_tester::scenario::{
    load_scenario_bundle_v2, run_implementation_v2, Actor, CommandOutputSourceV2, CommandResultV2,
    ExecutionKind, ExistingCommandBridgeV2, HelperCallV2, HelperInputBindingV2, HelperV2,
    ImplementationItemV2, ImplementationKeyV2, ImplementationV2, InvocationIdentityV2,
    PrimitiveTypeV2, ScenarioCommandBridgeV2, TypeSpecV2, TypedObservationV2, UiObservationFieldV2,
};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

struct FakeBridge {
    commands: Vec<(Actor, String, bool)>,
    fail_command_index: Option<usize>,
    unsupported_source: bool,
}

impl FakeBridge {
    fn new() -> Self {
        Self {
            commands: Vec::new(),
            fail_command_index: None,
            unsupported_source: false,
        }
    }
}

#[async_trait]
impl ScenarioCommandBridgeV2 for FakeBridge {
    async fn execute_command(
        &mut self,
        actor: &Actor,
        command: &TestCommand,
        identity: &InvocationIdentityV2,
    ) -> Result<CommandResultV2, String> {
        self.commands.push((
            actor.clone(),
            command.display_name().into(),
            matches!(
                command,
                TestCommand::V3(
                    lumi_tester::hc::backends::v3::runtime::types::V3Command::HcDispatch(_)
                )
            ),
        ));
        if self.fail_command_index == Some(identity.command_index) {
            return Err("injected command artifact error".into());
        }
        Ok(CommandResultV2 {
            target_id: identity.target_id.clone(),
            core_step_id: identity.core_step_id.clone(),
            correlation_id: identity.correlation_id.clone(),
            status: AdapterStatus::Passed,
            command: command.display_name().into(),
            actor: actor.clone(),
            implementation: identity.implementation.clone(),
            command_path: identity.command_path.clone(),
            command_index: identity.command_index,
            source: match actor {
                Actor::App => "fake-platform-driver",
                Actor::Hc => "fake-hc-backend",
                Actor::Device => "fake-device",
            }
            .into(),
            captured_at_utc: "2026-11-15T00:00:00Z".into(),
            normalized: Some(serde_yaml::from_str("- {value: true}").unwrap()),
            raw_evidence: None,
            raw_refs: vec![format!("raw/fake/{}.json", identity.command_index)],
            message: "fake command completed".into(),
        })
    }

    async fn observe_ui(
        &mut self,
        _actor: &Actor,
        _selector: &Value,
        field: UiObservationFieldV2,
        _identity: &InvocationIdentityV2,
    ) -> Result<TypedObservationV2, String> {
        Ok(TypedObservationV2 {
            value: match field {
                UiObservationFieldV2::Text => Value::String("Ready".into()),
                UiObservationFieldV2::Visible => Value::Bool(true),
            },
            source: "fake-app-ui".into(),
            captured_at_utc: "2026-11-15T00:00:00Z".into(),
            raw_refs: vec!["raw/fake/ui.json".into()],
        })
    }

    async fn observe_source(
        &mut self,
        _actor: &Actor,
        _source: &str,
        _target_id: &str,
        _identity: &InvocationIdentityV2,
    ) -> Result<BTreeMap<String, TypedObservationV2>, AdapterObservationError> {
        if self.unsupported_source {
            return Err(AdapterObservationError::Unsupported(
                "no active collector for observation source".into(),
            ));
        }
        Ok(BTreeMap::from([(
            "value".into(),
            TypedObservationV2 {
                value: Value::Bool(true),
                source: "fake-observer".into(),
                captured_at_utc: "2026-11-15T00:00:00Z".into(),
                raw_refs: vec!["raw/fake/observation.json".into()],
            },
        )]))
    }
}

fn fixture_bundle() -> lumi_tester::scenario::ContractBundleV2 {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scenario-v2/scenario.yaml");
    load_scenario_bundle_v2(&path).unwrap()
}

#[tokio::test]
async fn same_action_uses_actor_specific_command_implementations_and_typed_outputs() {
    let bundle = fixture_bundle();
    let app = bundle
        .profile
        .implementations
        .iter()
        .find(|implementation| {
            implementation.actor == Actor::App && implementation.action == "power.set"
        })
        .unwrap();
    let hc = bundle
        .profile
        .implementations
        .iter()
        .find(|implementation| {
            implementation.actor == Actor::Hc && implementation.action == "power.set"
        })
        .unwrap();
    let app_inputs = BTreeMap::from([
        ("target".into(), Value::String("Power".into())),
        ("desired".into(), Value::Bool(true)),
    ]);
    let hc_inputs = BTreeMap::from([
        ("target".into(), Value::String("1001".into())),
        ("desired".into(), Value::Bool(true)),
        ("previous".into(), Value::Bool(false)),
    ]);
    let mut bridge = FakeBridge::new();

    let app_result = run_implementation_v2(
        &mut bridge,
        app,
        &bundle.profile.helpers,
        &bundle.profile.observation_sources,
        &app_inputs,
        "app-target",
        "app.set",
        0,
        "case-1",
    )
    .await
    .unwrap();
    let hc_result = run_implementation_v2(
        &mut bridge,
        hc,
        &bundle.profile.helpers,
        &bundle.profile.observation_sources,
        &hc_inputs,
        "1001",
        "hc.set",
        0,
        "case-1",
    )
    .await
    .unwrap();

    assert_eq!(app_result.status, AdapterStatus::Passed);
    assert!(app_result.commands[0].command.starts_with("tapOn"));
    assert!(app_result.commands[1].command.starts_with("wait"));
    assert!(app_result
        .commands
        .iter()
        .all(|command| command.actor == Actor::App));
    assert_eq!(hc_result.status, AdapterStatus::Passed);
    assert_eq!(hc_result.target_id, "1001");
    assert_eq!(hc_result.core_step_id, "hc.set");
    assert_eq!(hc_result.correlation_id, "case-1");
    assert_eq!(hc_result.commands.len(), 1);
    assert_eq!(hc_result.commands[0].actor, Actor::Hc);
    assert_eq!(hc_result.commands[0].core_step_id, "hc.set");
    assert_eq!(hc_result.commands[0].target_id, "1001");
    assert!(
        bridge.commands[2].2,
        "v2 fixture must select dispatch-only control"
    );
    assert_eq!(hc_result.outputs["state"], Value::Bool(true));
    assert_eq!(hc_result.raw_refs.len(), 1);
}

#[tokio::test]
async fn helper_outputs_are_returned_into_each_invocation_scope() {
    let helper = HelperV2 {
        inputs: BTreeMap::from([(
            "target".into(),
            TypeSpecV2::Primitive(PrimitiveTypeV2::DecimalId),
        )]),
        outputs: BTreeMap::from([(
            "state".into(),
            TypeSpecV2::Primitive(PrimitiveTypeV2::Boolean),
        )]),
        steps: vec![ImplementationItemV2::Command {
            command: serde_yaml::from_str("hcGetState: {entity: {from: input, name: target}}")
                .unwrap(),
            capture: BTreeMap::from([(
                "state".into(),
                CommandOutputSourceV2::Command {
                    pointer: "/0/value".into(),
                },
            )]),
        }],
    };
    let implementation = ImplementationV2 {
        actor: Actor::Hc,
        execution: ExecutionKind::Read,
        action: "power.read-via-helper".into(),
        inputs: BTreeMap::from([(
            "target".into(),
            TypeSpecV2::Primitive(PrimitiveTypeV2::DecimalId),
        )]),
        outputs: BTreeMap::from([(
            "observed".into(),
            TypeSpecV2::Primitive(PrimitiveTypeV2::Boolean),
        )]),
        steps: vec![ImplementationItemV2::Call {
            call: HelperCallV2 {
                helper: "read-state".into(),
                inputs: BTreeMap::from([(
                    "target".into(),
                    HelperInputBindingV2::Input {
                        name: "target".into(),
                    },
                )]),
                outputs: BTreeMap::from([("observed".into(), "state".into())]),
            },
        }],
        observation_sources: Vec::new(),
    };
    let helpers = BTreeMap::from([("read-state".into(), helper)]);
    let inputs = BTreeMap::from([("target".into(), Value::String("501".into()))]);
    let mut bridge = FakeBridge::new();

    let first = run_implementation_v2(
        &mut bridge,
        &implementation,
        &helpers,
        &BTreeMap::new(),
        &inputs,
        "501",
        "read-1",
        0,
        "case-1",
    )
    .await
    .unwrap();
    let second = run_implementation_v2(
        &mut bridge,
        &implementation,
        &helpers,
        &BTreeMap::new(),
        &inputs,
        "501",
        "read-2",
        1,
        "case-2",
    )
    .await
    .unwrap();

    assert_eq!(first.outputs["observed"], Value::Bool(true));
    assert_eq!(second.outputs["observed"], Value::Bool(true));
    assert_eq!(bridge.commands.len(), 2);
}

#[tokio::test]
async fn actual_command_inputs_are_preparsed_before_any_command_is_dispatched() {
    let implementation = ImplementationV2 {
        actor: Actor::Hc,
        execution: ExecutionKind::Read,
        action: "power.read-with-preflight".into(),
        inputs: BTreeMap::from([(
            "target".into(),
            TypeSpecV2::Primitive(PrimitiveTypeV2::String),
        )]),
        outputs: BTreeMap::new(),
        steps: vec![
            ImplementationItemV2::Command {
                command: serde_yaml::from_str("hcHealth: null").unwrap(),
                capture: BTreeMap::new(),
            },
            ImplementationItemV2::Command {
                command: serde_yaml::from_str("hcGetState: {entity: {from: input, name: target}}")
                    .unwrap(),
                capture: BTreeMap::new(),
            },
        ],
        observation_sources: Vec::new(),
    };
    let inputs = BTreeMap::from([("target".into(), Value::String("not-a-decimal-id".into()))]);
    let mut bridge = FakeBridge::new();
    let result = run_implementation_v2(
        &mut bridge,
        &implementation,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &inputs,
        "not-a-decimal-id",
        "read-invalid",
        0,
        "case-invalid",
    )
    .await;

    assert!(result.unwrap_err().contains("decimal u64 string"));
    assert!(bridge.commands.is_empty());
}

#[tokio::test]
async fn command_outputs_keep_the_read_source_time_and_raw_references() {
    let implementation = ImplementationV2 {
        actor: Actor::Hc,
        execution: ExecutionKind::Read,
        action: "power.read-with-provenance".into(),
        inputs: BTreeMap::new(),
        outputs: BTreeMap::from([(
            "state".into(),
            TypeSpecV2::Primitive(PrimitiveTypeV2::Boolean),
        )]),
        steps: vec![ImplementationItemV2::Command {
            command: serde_yaml::from_str("hcGetState: {entity: '1001'}").unwrap(),
            capture: BTreeMap::from([(
                "state".into(),
                CommandOutputSourceV2::Command {
                    pointer: "/0/value".into(),
                },
            )]),
        }],
        observation_sources: Vec::new(),
    };
    let mut bridge = FakeBridge::new();

    let result = run_implementation_v2(
        &mut bridge,
        &implementation,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        "1001",
        "hc.read",
        0,
        "case-1",
    )
    .await
    .unwrap();

    let observation = &result.observations["state"];
    assert_eq!(observation.value, Value::Bool(true));
    assert_eq!(observation.source, "fake-hc-backend");
    assert_eq!(observation.captured_at_utc, "2026-11-15T00:00:00Z");
    assert_eq!(observation.raw_refs, vec!["raw/fake/0.json"]);
}

#[tokio::test]
async fn missing_command_output_preserves_command_evidence_in_failed_result() {
    let implementation = ImplementationV2 {
        actor: Actor::Hc,
        execution: ExecutionKind::Read,
        action: "power.read-with-missing-output".into(),
        inputs: BTreeMap::new(),
        outputs: BTreeMap::from([(
            "state".into(),
            TypeSpecV2::Primitive(PrimitiveTypeV2::Boolean),
        )]),
        steps: vec![ImplementationItemV2::Command {
            command: serde_yaml::from_str("hcGetState: {entity: '1001'}").unwrap(),
            capture: BTreeMap::from([(
                "state".into(),
                CommandOutputSourceV2::Command {
                    pointer: "/0/missing".into(),
                },
            )]),
        }],
        observation_sources: Vec::new(),
    };
    let mut bridge = FakeBridge::new();

    let result = run_implementation_v2(
        &mut bridge,
        &implementation,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        "1001",
        "hc.read",
        0,
        "case-1",
    )
    .await
    .unwrap();

    assert_eq!(result.status, AdapterStatus::Failed);
    assert_eq!(result.commands.len(), 1);
    assert_eq!(result.raw_refs, vec!["raw/fake/0.json"]);
    assert!(result
        .error
        .unwrap()
        .contains("command output 'state' is missing"));
}

#[tokio::test]
async fn artifact_write_error_returns_the_collected_raw_value_with_the_command_error() {
    let output =
        std::env::temp_dir().join(format!("lumi-v2-blocked-output-{}", uuid::Uuid::new_v4()));
    std::fs::write(&output, "blocks artifact directory creation").unwrap();
    let mut adapters: BTreeMap<Actor, Box<dyn TargetAdapter>> = BTreeMap::new();
    adapters.insert(Actor::App, Box::new(RawEvidenceAdapter));
    let context = TestContext::new(Path::new("."), Some(&output), false, None);
    let mut bridge = ExistingCommandBridgeV2::new(adapters, context, &output);
    let identity = InvocationIdentityV2 {
        target_id: "app-1".into(),
        core_step_id: "app.tap".into(),
        implementation: ImplementationKeyV2 {
            actor: Actor::App,
            execution: ExecutionKind::Act,
            action: "power.set".into(),
        },
        command_path: vec![0],
        command_index: 0,
        correlation_id: "case-1".into(),
    };
    let command = serde_yaml::from_str::<Value>("tap: {text: Power}").unwrap();
    let command = lumi_tester::parser::yaml::parse_command_value(&command)
        .unwrap()
        .unwrap();

    let result = bridge
        .execute_command(&Actor::App, &command, &identity)
        .await
        .unwrap();

    assert_eq!(result.status, AdapterStatus::Error);
    assert!(result.message.contains("artifact"));
    let serialized = serde_json::to_value(result).unwrap();
    assert_eq!(
        serialized["rawEvidence"],
        serde_json::json!({"frame": "retained"})
    );
    assert!(serialized["rawRefs"].as_array().unwrap().is_empty());
    let _ = std::fs::remove_file(output);
}

#[tokio::test]
async fn command_error_keeps_earlier_raw_refs_and_step_attribution() {
    let implementation = ImplementationV2 {
        actor: Actor::Hc,
        execution: ExecutionKind::Read,
        action: "power.read-after-health".into(),
        inputs: BTreeMap::from([(
            "target".into(),
            TypeSpecV2::Primitive(PrimitiveTypeV2::DecimalId),
        )]),
        outputs: BTreeMap::new(),
        steps: vec![
            ImplementationItemV2::Command {
                command: serde_yaml::from_str("hcHealth: null").unwrap(),
                capture: BTreeMap::new(),
            },
            ImplementationItemV2::Command {
                command: serde_yaml::from_str("hcGetState: {entity: {from: input, name: target}}")
                    .unwrap(),
                capture: BTreeMap::new(),
            },
        ],
        observation_sources: Vec::new(),
    };
    let inputs = BTreeMap::from([("target".into(), Value::String("1001".into()))]);
    let mut bridge = FakeBridge::new();
    bridge.fail_command_index = Some(1);

    let result = run_implementation_v2(
        &mut bridge,
        &implementation,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &inputs,
        "1001",
        "hc.read-state",
        0,
        "case-1",
    )
    .await
    .unwrap();

    assert_eq!(result.status, AdapterStatus::Failed);
    assert_eq!(result.core_step_id, "hc.read-state");
    assert_eq!(result.commands.len(), 1);
    assert_eq!(result.commands[0].core_step_id, "hc.read-state");
    assert_eq!(result.commands[0].command_index, 0);
    assert_eq!(result.raw_refs, vec!["raw/fake/0.json"]);
    assert!(result
        .error
        .unwrap()
        .contains("injected command artifact error"));
}

#[tokio::test]
async fn unsupported_observation_source_is_reported_as_a_gap_without_dispatch() {
    let bundle = fixture_bundle();
    let implementation = bundle
        .profile
        .implementations
        .iter()
        .find(|implementation| {
            implementation.actor == Actor::Hc
                && implementation.execution == ExecutionKind::Observe
                && implementation.action == "power.observe"
        })
        .unwrap();
    let inputs = BTreeMap::from([("target".into(), Value::String("1001".into()))]);
    let mut bridge = FakeBridge::new();
    bridge.unsupported_source = true;

    let result = run_implementation_v2(
        &mut bridge,
        implementation,
        &bundle.profile.helpers,
        &bundle.profile.observation_sources,
        &inputs,
        "1001",
        "hc.observe",
        0,
        "case-1",
    )
    .await
    .unwrap();
    let serialized = serde_json::to_value(result).unwrap();

    assert_eq!(serialized["status"], "blocked");
    assert_eq!(
        serialized["observationGaps"]["hc-state.value"],
        "no active collector for observation source"
    );
    assert!(bridge.commands.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_command_bridge_uses_fake_platform_driver_for_commands_and_typed_ui_reads() {
    use std::path::PathBuf;

    let output = std::env::temp_dir().join(format!("lumi-v2-bridge-{}", uuid::Uuid::new_v4()));
    let component = ComponentSpec {
        target: lumi_tester::parser::types::TargetId::App,
        platform: "android".into(),
        app_id: None,
        profile: None,
        capabilities: Vec::new(),
        source: ComponentSource::Canonical,
    };
    let registry = AdapterRegistry::standard();
    let adapter = registry
        .create_app_with_driver(
            &component,
            Box::new(FakePlatformDriver::new(
                "ON",
                Arc::new(Mutex::new(Vec::new())),
            )),
            Path::new("."),
            &output,
        )
        .unwrap();
    let mut adapters = BTreeMap::new();
    adapters.insert(Actor::App, adapter);
    let context = TestContext::new(Path::new("."), Some(&output), false, None);
    let mut bridge = ExistingCommandBridgeV2::new(adapters, context, &output);
    let implementation = ImplementationKeyV2 {
        actor: Actor::App,
        execution: ExecutionKind::Act,
        action: "power.set".into(),
    };
    let identity = InvocationIdentityV2 {
        target_id: "app-1".into(),
        core_step_id: "app.set".into(),
        implementation,
        command_path: vec![0],
        command_index: 0,
        correlation_id: "case-app-1".into(),
    };
    let command = serde_yaml::from_str::<Value>("tap: {text: Power}").unwrap();
    let command = lumi_tester::parser::yaml::parse_command_value(&command)
        .unwrap()
        .unwrap();
    let result = bridge
        .execute_command(&Actor::App, &command, &identity)
        .await
        .unwrap();
    let observation = bridge
        .observe_ui(
            &Actor::App,
            &serde_yaml::from_str::<Value>("{text: Power}").unwrap(),
            UiObservationFieldV2::Text,
            &identity,
        )
        .await
        .unwrap();

    assert_eq!(result.status, AdapterStatus::Passed);
    assert_eq!(observation.value, Value::String("OFF".into()));
    assert_eq!(observation.source, "app-ui");
    assert_eq!(observation.raw_refs.len(), 1);
    assert!(output.join(&observation.raw_refs[0]).is_file());
    let _ = std::fs::remove_dir_all(PathBuf::from(output));
}

#[tokio::test(flavor = "multi_thread")]
async fn app_toggle_profile_reads_state_before_tapping_and_skips_repeat_or_unknown_state() {
    async fn run_set_power(
        initial_state: &str,
        desired_state: &str,
    ) -> (AdapterStatus, Vec<String>, String) {
        let output = std::env::temp_dir().join(format!("lumi-v2-toggle-{}", uuid::Uuid::new_v4()));
        let events = Arc::new(Mutex::new(Vec::new()));
        let driver = FakePlatformDriver::new(initial_state, events.clone());
        let component = ComponentSpec {
            target: TargetId::App,
            platform: "android".into(),
            app_id: None,
            profile: None,
            capabilities: Vec::new(),
            source: ComponentSource::Canonical,
        };
        let adapter = AdapterRegistry::standard()
            .create_app_with_driver(
                &component,
                Box::new(driver.clone()),
                Path::new("."),
                &output,
            )
            .unwrap();
        let mut adapters = BTreeMap::new();
        adapters.insert(Actor::App, adapter);
        let context = TestContext::new(Path::new("."), Some(&output), false, None);
        let mut bridge = ExistingCommandBridgeV2::new(adapters, context, &output);
        let current_label = if desired_state == "ON" { "OFF" } else { "ON" };
        let implementation = ImplementationV2 {
            actor: Actor::App,
            execution: ExecutionKind::Act,
            action: "power.set".into(),
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
            steps: vec![
                ImplementationItemV2::Command {
                    command: serde_yaml::from_str(
                        "waitUntilVisible: {regex: '^(ON|OFF)$', timeout: 1}",
                    )
                    .unwrap(),
                    capture: BTreeMap::new(),
                },
                ImplementationItemV2::Command {
                    command: serde_yaml::from_str(&format!(
                        "tap: {{text: Power}}\nwhen: {{visible: '{current_label}'}}"
                    ))
                    .unwrap(),
                    capture: BTreeMap::new(),
                },
            ],
            observation_sources: Vec::new(),
        };
        let result = run_implementation_v2(
            &mut bridge,
            &implementation,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            "app-1",
            "app.set-power",
            0,
            "case-toggle",
        )
        .await
        .unwrap();
        let actual_state = driver.state.lock().unwrap().clone();
        let events = events.lock().unwrap().clone();
        let _ = std::fs::remove_dir_all(output);
        (result.status, events, actual_state)
    }

    let (status, events, state) = run_set_power("OFF", "ON").await;
    assert_eq!(status, AdapterStatus::Passed);
    assert_eq!(state, "ON");
    assert_eq!(events, ["read:^(ON|OFF)$", "read:OFF", "tap"]);

    let (status, events, state) = run_set_power("ON", "ON").await;
    assert_eq!(status, AdapterStatus::Passed);
    assert_eq!(state, "ON");
    assert_eq!(events, ["read:^(ON|OFF)$", "read:OFF"]);

    let (status, events, state) = run_set_power("ON", "OFF").await;
    assert_eq!(status, AdapterStatus::Passed);
    assert_eq!(state, "OFF");
    assert_eq!(events, ["read:^(ON|OFF)$", "read:ON", "tap"]);

    let (status, events, state) = run_set_power("UNKNOWN", "ON").await;
    assert_eq!(status, AdapterStatus::Failed);
    assert_eq!(state, "UNKNOWN");
    assert_eq!(events, ["read:^(ON|OFF)$"]);
}

#[derive(Clone)]
struct FakePlatformDriver {
    state: Arc<Mutex<String>>,
    events: Arc<Mutex<Vec<String>>>,
}

impl FakePlatformDriver {
    fn new(state: &str, events: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            state: Arc::new(Mutex::new(state.to_owned())),
            events,
        }
    }

    fn matches_state(&self, selector: &Selector) -> bool {
        let state = self.state.lock().unwrap().clone();
        match selector {
            Selector::Text(text, _, _) => text == "Power" || text == &state,
            Selector::TextRegex(regex, _) => {
                regex::Regex::new(regex).is_ok_and(|regex| regex.is_match(&state))
            }
            _ => false,
        }
    }
}

struct RawEvidenceAdapter;

impl TargetAdapter for RawEvidenceAdapter {
    fn target(&self) -> TargetId {
        TargetId::App
    }

    fn platform(&self) -> &str {
        "android"
    }

    fn adapter_name(&self) -> &str {
        "raw_evidence_fake"
    }

    fn capabilities(&self) -> &[String] {
        &[]
    }

    fn preflight(&mut self, _context: &TestContext) -> AdapterResult {
        AdapterResult::passed(self.adapter_name())
    }

    fn open(&mut self, _context: &TestContext) -> AdapterResult {
        AdapterResult::passed(self.adapter_name())
    }

    fn execute(&mut self, _command: &TestCommand, _scope: &TargetScope) -> AdapterResult {
        let mut result = AdapterResult::passed(self.adapter_name());
        result.raw_evidence = Some(serde_json::json!({"frame": "retained"}));
        result
    }

    fn close(&mut self, _context: &TestContext) -> AdapterResult {
        AdapterResult::passed(self.adapter_name())
    }
}

#[async_trait_macro]
impl PlatformDriver for FakePlatformDriver {
    fn platform_name(&self) -> &str {
        "android"
    }
    fn device_serial(&self) -> Option<String> {
        Some("fake-device".into())
    }
    async fn launch_app(&self, _app_id: &str, _clear_state: bool) -> anyhow::Result<()> {
        Ok(())
    }
    async fn stop_app(&self, _app_id: &str) -> anyhow::Result<()> {
        Ok(())
    }
    async fn tap(&self, _selector: &Selector) -> anyhow::Result<()> {
        self.events.lock().unwrap().push("tap".into());
        let mut state = self.state.lock().unwrap();
        *state = if *state == "ON" { "OFF" } else { "ON" }.into();
        Ok(())
    }
    async fn long_press(&self, _selector: &Selector, _duration_ms: u64) -> anyhow::Result<()> {
        Ok(())
    }
    async fn double_tap(&self, _selector: &Selector) -> anyhow::Result<()> {
        Ok(())
    }
    async fn right_click(&self, _selector: &Selector) -> anyhow::Result<()> {
        Ok(())
    }
    async fn input_text(&self, _text: &str, _unicode: bool) -> anyhow::Result<()> {
        Ok(())
    }
    async fn erase_text(&self, _char_count: Option<u32>) -> anyhow::Result<()> {
        Ok(())
    }
    async fn hide_keyboard(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn swipe(
        &self,
        _direction: SwipeDirection,
        _duration_ms: Option<u64>,
        _from: Option<Selector>,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    async fn scroll_until_visible(
        &self,
        _selector: &Selector,
        _max_scrolls: u32,
        _direction: Option<SwipeDirection>,
        _from: Option<Selector>,
    ) -> anyhow::Result<bool> {
        Ok(true)
    }
    async fn is_visible(&self, selector: &Selector) -> anyhow::Result<bool> {
        self.events
            .lock()
            .unwrap()
            .push(format!("read:{}", selector_label(selector)));
        Ok(self.matches_state(selector))
    }
    async fn wait_for_element(
        &self,
        selector: &Selector,
        _timeout_ms: u64,
    ) -> anyhow::Result<bool> {
        self.events
            .lock()
            .unwrap()
            .push(format!("read:{}", selector_label(selector)));
        Ok(self.matches_state(selector))
    }
    async fn wait_for_absence(
        &self,
        _selector: &Selector,
        _timeout_ms: u64,
    ) -> anyhow::Result<bool> {
        Ok(false)
    }
    async fn get_element_text(&self, _selector: &Selector) -> anyhow::Result<String> {
        Ok(self.state.lock().unwrap().clone())
    }
    async fn open_link(&self, _url: &str, _app_id: Option<&str>) -> anyhow::Result<()> {
        Ok(())
    }
    async fn compare_screenshot(
        &self,
        _reference_path: &Path,
        _tolerance_percent: f64,
    ) -> anyhow::Result<f64> {
        Ok(0.0)
    }
    async fn take_screenshot(&self, _path: &str) -> anyhow::Result<()> {
        Ok(())
    }
    async fn start_recording(&self, _path: &str) -> anyhow::Result<()> {
        Ok(())
    }
    async fn stop_recording(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn back(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn home(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn get_screen_size(&self) -> anyhow::Result<(u32, u32)> {
        Ok((100, 100))
    }
    async fn dump_ui_hierarchy(&self) -> anyhow::Result<String> {
        Ok("<hierarchy />".into())
    }
    async fn dump_logs(&self, _limit: u32) -> anyhow::Result<String> {
        Ok(String::new())
    }
}

fn selector_label(selector: &Selector) -> String {
    match selector {
        Selector::Text(text, _, _) => text.clone(),
        Selector::TextRegex(regex, _) => regex.clone(),
        _ => format!("{selector:?}"),
    }
}
