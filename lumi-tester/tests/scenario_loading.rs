use lumi_tester::scenario::{load_scenario_bundle, Actor, ScenarioLoadError};
use std::path::Path;
use std::process::Command;

fn example_scenario() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scenario/scenario.yaml")
}

#[test]
fn loads_template_scenario_and_profile_as_one_typed_bundle() {
    let bundle = load_scenario_bundle(&example_scenario()).unwrap();
    let scenario_dir = example_scenario().parent().unwrap().to_path_buf();

    assert_eq!(bundle.template.id, "switch-power");
    assert_eq!(bundle.template.version, "0.5.0-draft");
    assert_eq!(bundle.scenario.scope.as_str(), "hc-only");
    assert_eq!(bundle.scenario.targets.source.as_str(), "hc-api");
    assert_eq!(bundle.scenario.targets.capability, "switch.power");
    assert_eq!(bundle.scenario.workload.variants.len(), 3);
    assert_eq!(bundle.scenario.timeouts.observe_ms, 75_000);
    assert_eq!(bundle.profile.hc.ssh.port, 22);
    assert_eq!(bundle.template_path, scenario_dir.join("template.yaml"));
    assert_eq!(bundle.profile_path, scenario_dir.join("profile.yaml"));
    assert_eq!(
        bundle.profile.hc.ssh.private_key_file.file_name().unwrap(),
        "fake-key-reference.txt"
    );
    assert_eq!(
        bundle.profile.hc.ssh.passphrase_file.file_name().unwrap(),
        "fake-passphrase-reference.txt"
    );
    assert_eq!(
        bundle.profile.hc.ssh.private_key_file,
        scenario_dir.join("fake-key-reference.txt")
    );

    // Loading/validation carries references only; it never reads credential contents.
    assert!(bundle.profile.hc.ssh.private_key_file.is_file());
    assert!(bundle.profile.hc.ssh.passphrase_file.is_file());
}

#[test]
fn keeps_operation_ids_and_decimal_identifiers_as_strings() {
    let bundle = load_scenario_bundle(&example_scenario()).unwrap();
    assert_eq!(
        bundle.template.parameters["target"].capability.as_deref(),
        Some("switch.power")
    );
    assert!(bundle.template.flow[&Actor::Hc]
        .iter()
        .any(|step| step.id == "hc.read-before"));
    assert_eq!(
        bundle.scenario.workload.variants[0].sequence[0],
        lumi_tester::scenario::WorkloadValue::Symbolic(
            lumi_tester::scenario::SymbolicWorkloadValue::OppositeBaseline
        )
    );

    let source = std::fs::read_to_string(example_scenario()).unwrap();
    let quoted_id = source.replace(
        "selection: all-matching",
        "selection: allowlist\n  allowlist:\n    - \"9007199254740993\"",
    );
    let parsed = lumi_tester::scenario::parse_scenario(&quoted_id, &example_scenario()).unwrap();
    assert_eq!(parsed.targets.allowlist, ["9007199254740993"]);

    let numeric_id = quoted_id.replace("\"9007199254740993\"", "9007199254740993");
    assert!(lumi_tester::scenario::parse_scenario(&numeric_id, &example_scenario()).is_err());
}

#[test]
fn rejects_unknown_fields_in_user_documents() {
    let error = lumi_tester::scenario::parse_scenario(
        "schemaVersion: reusable-test/v1alpha1\nkind: scenario-config\nid: x\ntemplate: t.yaml\ntemplateVersion: 1\nprofile: p.yaml\nscope: hc-only\nunknownPrivilege: true\n",
        Path::new("scenario.yaml"),
    )
    .unwrap_err();

    assert!(error.to_string().contains("unknown field"));
}

#[test]
fn rejects_non_boolean_workload_values_instead_of_string_coercion() {
    let error = lumi_tester::scenario::parse_workload_value("'true'").unwrap_err();
    assert!(matches!(error, ScenarioLoadError::InvalidWorkloadValue(_)));
}

#[test]
fn rejects_a_scenario_template_version_mismatch() {
    let error = lumi_tester::scenario::load_scenario_bundle_with_expected_version(
        &example_scenario(),
        Some("9.9.9"),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        ScenarioLoadError::TemplateVersionMismatch { .. }
    ));
}

#[test]
fn rejects_zero_timing_and_retry_values() {
    let source = std::fs::read_to_string(example_scenario()).unwrap();
    for invalid_source in [
        source.replacen("intervalMs: 80000", "intervalMs: 0", 1),
        source.replacen("cycles: 1", "cycles: 0", 1),
        source.replacen("observeMs: 75000", "observeMs: 0", 1),
        source.replacen("retryCount: 0", "retryCount: 1", 1),
    ] {
        assert!(
            lumi_tester::scenario::parse_scenario(&invalid_source, &example_scenario()).is_err()
        );
    }
}

#[test]
fn all_bundled_json_schemas_are_valid_json() {
    lumi_tester::scenario::cli::validate_schema_files().unwrap();
}

#[test]
fn scenario_cli_validate_list_and_schema_are_local_inspection_commands() {
    let scenario = example_scenario();
    let binary = env!("CARGO_BIN_EXE_lumi-tester");

    let validate = Command::new(binary)
        .args(["scenario", "validate"])
        .arg(&scenario)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        validate.status.success(),
        "{}",
        String::from_utf8_lossy(&validate.stderr)
    );
    assert!(String::from_utf8_lossy(&validate.stdout).contains("\"valid\": true"));

    let list = Command::new(binary)
        .args(["scenario", "list"])
        .arg(&scenario)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        list.status.success(),
        "{}",
        String::from_utf8_lossy(&list.stderr)
    );
    let listed: serde_json::Value = serde_json::from_slice(&list.stdout).unwrap();
    assert_eq!(listed["targetsBound"], false);
    assert_eq!(
        listed["executionPlan"]["entrypoint"]["action"],
        "switch.set_power"
    );
    assert_eq!(listed["executionPlan"]["runtimeImplemented"], false);
    assert!(listed["executionPlan"]["outsideScopeStepIds"]
        .as_array()
        .unwrap()
        .iter()
        .any(|id| id == "app.request-power"));
    assert!(listed["executionPlan"]["expectations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["expectation"]["id"] == "app-state" && item["status"] == "outside_scope"));

    let schema = Command::new(binary)
        .args(["scenario", "schema", "--kind", "scenario", "--json"])
        .output()
        .unwrap();
    assert!(
        schema.status.success(),
        "{}",
        String::from_utf8_lossy(&schema.stderr)
    );
    let schema: serde_json::Value = serde_json::from_slice(&schema.stdout).unwrap();
    assert_eq!(
        schema["$id"],
        "https://nlt-corp.github.io/lumi-tester/schema/scenario-config.schema.json"
    );
}
