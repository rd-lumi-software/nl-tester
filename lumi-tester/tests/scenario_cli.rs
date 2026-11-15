use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_lumi-tester")
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/examples/hc-template-workflow")
}

fn temp_output() -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("lumi-scenario-cli-{}-{nonce}", std::process::id()))
}

struct TempOutputCleanup(PathBuf);

impl Drop for TempOutputCleanup {
    fn drop(&mut self) {
        if self.0.starts_with(std::env::temp_dir())
            && self
                .0
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("lumi-scenario-cli-"))
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn json_output(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "exit={:?}\nstdout={}\nstderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn scenario_cli_validate_list_schema_and_simulated_run_write_distinct_artifacts() {
    let fixtures = fixture_dir();
    let scenario = fixtures.join("configs/hc-switch-independent.scenario.yaml");
    let inventory = fixtures.join("fixtures/discovery-response.json");
    let output_root = temp_output();
    let _cleanup = TempOutputCleanup(output_root.clone());

    let validated = Command::new(binary())
        .args(["scenario", "validate"])
        .arg(&scenario)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(json_output(&validated)["valid"], true);

    let listed = Command::new(binary())
        .args(["scenario", "list"])
        .arg(&scenario)
        .arg("--json")
        .output()
        .unwrap();
    let listed = json_output(&listed);
    assert_eq!(listed["targetsBound"], false);
    assert_eq!(listed["executionPlan"]["runtimeImplemented"], false);

    let timing_variant = Command::new(binary())
        .args(["scenario", "validate"])
        .arg(fixtures.join("configs/hc-only.run.yaml"))
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(json_output(&timing_variant)["valid"], true);

    let schema = Command::new(binary())
        .args(["scenario", "schema", "--kind", "scenario"])
        .output()
        .unwrap();
    assert_eq!(
        json_output(&schema)["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );

    let run = Command::new(binary())
        .args(["scenario", "run"])
        .arg(&scenario)
        .arg("--simulate")
        .arg("--inventory")
        .arg(&inventory)
        .arg("--output")
        .arg(&output_root)
        .arg("--json")
        .output()
        .unwrap();
    let run = json_output(&run);
    assert_eq!(run["executionMode"], "simulated");
    assert_eq!(run["simulated"], true);
    assert_eq!(run["cancelled"], false);
    let run_dir = PathBuf::from(run["artifactDirectory"].as_str().unwrap());
    let manifest: Value =
        serde_json::from_slice(&fs::read(run_dir.join("run.json")).unwrap()).unwrap();
    assert_eq!(manifest["executionMode"], "simulated");
    assert_eq!(manifest["simulated"], true);
    assert_eq!(manifest["cancelled"], false);
    assert_eq!(manifest["realHcEvidence"], false);
    assert_eq!(manifest["runtimeMode"], "virtual-clock");

    let effective: Value =
        serde_json::from_slice(&fs::read(run_dir.join("effective-inputs.json")).unwrap()).unwrap();
    assert!(effective["credentialRefs"]["privateKeyFile"]
        .as_str()
        .unwrap()
        .ends_with("fake-key-reference.txt"));
    assert!(effective["credentialRefs"]["passphraseFile"]
        .as_str()
        .unwrap()
        .ends_with("fake-passphrase-reference.txt"));

    let discovery: Value =
        serde_json::from_slice(&fs::read(run_dir.join("discovery.json")).unwrap()).unwrap();
    assert_eq!(discovery["simulated"], true);
    assert_eq!(discovery["targets"][0]["entityId"], "9007199254740993");
    assert_eq!(discovery["targets"][0]["inputIdx"], 4);
    assert_eq!(discovery["targets"][0]["stateVectorIndex"], 1);

    let results: Value =
        serde_json::from_slice(&fs::read(run_dir.join("test-results.json")).unwrap()).unwrap();
    assert_eq!(results["realHcEvidence"], false);
    assert!(results.get("status").is_none());
    assert_eq!(results["cases"].as_array().unwrap().len(), 3);
    for case in results["cases"].as_array().unwrap() {
        assert!(case.get("status").is_none());
        assert_eq!(case["coreId"], "switch-power");
        assert_eq!(case["coreVersion"], "0.5.0-draft");
        assert_eq!(case["matrixValues"]["targetId"], "9007199254740993");
        assert_eq!(case["matrixValues"]["variantId"], case["variantId"]);
        assert_eq!(case["matrixValues"]["cycle"], case["cycle"]);
        assert_eq!(case["baseline"]["status"], "completed");
        assert_eq!(case["finalState"]["status"], "completed");
        assert_eq!(case["finalState"]["outputSource"], "mock.hc.api");
        assert!(!case["finalState"]["rawRefs"].as_array().unwrap().is_empty());
        assert_eq!(case["cleanup"]["status"], "completed");
        for operation in case["operations"].as_array().unwrap() {
            assert_eq!(
                operation["attribution"]["coreStepId"],
                "hc.dispatches-command"
            );
            assert_eq!(
                operation["attribution"]["implementation"],
                "mock.hc.switch.set_power"
            );
            assert_eq!(operation["attribution"]["commandIndex"], 0);
            assert!(operation["attribution"]["resolvedInputs"]["desiredState"].is_boolean());
            assert_eq!(operation["outputSource"], "mock.hc.api");
            assert!(!operation["rawRefs"].as_array().unwrap().is_empty());
        }
        let expectations = case["expectations"].as_array().unwrap();
        assert!(expectations.iter().any(|expectation| {
            expectation["id"] == "hc-state" && expectation["status"] == "PASSED"
        }));
        let feedback = expectations
            .iter()
            .find(|expectation| expectation["id"] == "hc-feedback")
            .expect("template feedback expectation is present");
        if case["variantId"] == "repeat-baseline" {
            assert_eq!(feedback["status"], "NOT_RUN");
        } else {
            assert_eq!(feedback["status"], "MISSING");
        }
        assert!(expectations.iter().any(|expectation| {
            expectation["id"] == "app-state" && expectation["status"] == "OUTSIDE_SCOPE"
        }));
        let evidence = case["evidence"].as_array().unwrap();
        for id in ["hc-http", "hc-api", "hc-events", "hc-log"] {
            assert!(evidence
                .iter()
                .any(|item| item["id"] == id && item["status"] == "CAPTURED"));
        }
        for item in evidence {
            assert!(item["source"].as_str().unwrap().starts_with("mock."));
            for raw_ref in item["rawRefs"].as_array().unwrap() {
                let raw_ref = raw_ref.as_str().unwrap();
                assert!(
                    run_dir.join(raw_ref).is_file(),
                    "{} references missing artifact {raw_ref}",
                    item["id"]
                );
            }
        }
        assert!(evidence
            .iter()
            .any(|item| { item["id"] == "hc-related-state" && item["status"] == "MISSING" }));
    }

    let timeline = fs::read_to_string(run_dir.join("timeline.jsonl")).unwrap();
    let timeline_records = timeline
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert!(timeline_records
        .iter()
        .all(|record| record["simulated"] == true));
    let events = timeline_records
        .iter()
        .map(|record| record["event"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    for expected in [
        "hc_get_log",
        "capture_baseline",
        "control_post",
        "websocket_frame",
        "state_readback",
        "capture_final_state",
        "restore_baseline",
    ] {
        assert!(
            events.iter().any(|event| event == expected),
            "missing {expected}"
        );
    }
    let final_state_pos = events
        .iter()
        .position(|event| event == "capture_final_state")
        .unwrap();
    let restore_pos = events
        .iter()
        .position(|event| event == "restore_baseline")
        .unwrap();
    assert!(
        final_state_pos < restore_pos,
        "final state must precede restore"
    );
    let ws_index = fs::read_to_string(run_dir.join("raw/ws/events/index.jsonl")).unwrap();
    assert_eq!(ws_index.lines().count(), 7);
    let first_ws_index: Value = serde_json::from_str(ws_index.lines().next().unwrap()).unwrap();
    assert_eq!(first_ws_index["source"], "mock.hc.websocket.text");
    let ws_raw_ref = format!("raw/{}", first_ws_index["rawRef"].as_str().unwrap());
    let ws_frame: Value =
        serde_json::from_slice(&fs::read(run_dir.join(&ws_raw_ref)).unwrap()).unwrap();
    assert_eq!(ws_frame["simulated"], true);
    let timeline_ws_ref = timeline_records
        .iter()
        .find(|record| record["event"] == "websocket_frame")
        .unwrap()["rawRef"]
        .as_str()
        .unwrap();
    assert_eq!(timeline_ws_ref, ws_raw_ref);
    assert!(run_dir.join(timeline_ws_ref).is_file());
    let http_request: Value =
        serde_json::from_slice(&fs::read(run_dir.join("raw/http/requests/000001.json")).unwrap())
            .unwrap();
    assert_eq!(http_request["simulated"], true);
    let http_response: Value =
        serde_json::from_slice(&fs::read(run_dir.join("raw/http/responses/000001.json")).unwrap())
            .unwrap();
    assert_eq!(http_response["simulated"], true);
    assert!(run_dir.join("raw/logs/case-0001-before.log").is_file());
    assert!(run_dir
        .join("raw/logs/case-0001-after-cleanup.log")
        .is_file());
    let log_metadata: Value =
        serde_json::from_slice(&fs::read(run_dir.join("raw/logs/case-0001-before.json")).unwrap())
            .unwrap();
    assert_eq!(log_metadata["simulated"], true);

    let second_run = Command::new(binary())
        .args(["scenario", "run"])
        .arg(&scenario)
        .arg("--simulate")
        .arg("--inventory")
        .arg(&inventory)
        .arg("--output")
        .arg(&output_root)
        .arg("--json")
        .output()
        .unwrap();
    let second_run = json_output(&second_run);
    assert_ne!(run["runId"], second_run["runId"]);

    let invalid_inventory = output_root.join("missing-inventory.json");
    let invalid = Command::new(binary())
        .args(["scenario", "run"])
        .arg(&scenario)
        .arg("--simulate")
        .arg("--inventory")
        .arg(invalid_inventory)
        .arg("--output")
        .arg(&output_root)
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));

    let output_blocker = output_root.join("not-a-directory");
    fs::write(&output_blocker, "placeholder").unwrap();
    let invocation_failure = Command::new(binary())
        .args(["scenario", "run"])
        .arg(&scenario)
        .arg("--simulate")
        .arg("--inventory")
        .arg(&inventory)
        .arg("--output")
        .arg(&output_blocker)
        .output()
        .unwrap();
    assert_eq!(invocation_failure.status.code(), Some(1));

    assert!(run_dir.starts_with(&output_root));
}

#[test]
fn scenario_cli_rejects_live_and_simulate_before_dispatch() {
    let scenario = fixture_dir().join("configs/hc-only.run.yaml");
    let output = Command::new(binary())
        .args(["scenario", "run"])
        .arg(scenario)
        .args(["--live", "--simulate"])
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--live") && stderr.contains("--simulate"),
        "{stderr}"
    );
}
