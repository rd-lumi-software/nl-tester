use anyhow::Result;
use async_trait::async_trait;
use lumi_tester::components::{self, Ui};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("lumi-runs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
    fn flow(&self, name: &str, header: Value, commands: Value) {
        self.write(
            name,
            &format!(
                "{}---\n{}",
                serde_yaml::to_string(&header).unwrap(),
                serde_yaml::to_string(&commands).unwrap()
            ),
        );
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct RecordingUi(Vec<Value>);
#[async_trait]
impl Ui for RecordingUi {
    async fn execute(
        &mut self,
        _: &str,
        _: &Value,
        _: &Value,
        _: &Path,
        command: &Value,
    ) -> Result<()> {
        self.0.push(command.clone());
        Ok(())
    }
}

#[tokio::test]
async fn typed_explicit_inputs_nested_exports_and_numeric_gaps() {
    let ws = Workspace::new();
    ws.flow(
        "flows/child.yaml",
        json!({"output":{"value":"${input.value}"}}),
        json!([
            {"assertValue":{"actual":"${input.value.enabled}","equals":true}},
            {"assertValue":{"actual":"${input.value.level}","equals":80}}
        ]),
    );
    ws.flow("flows/main.yaml", json!({"output":{"result":"${local.result}"}}), json!([
        {"runFlow":{"path":"child.yaml","vars":{"value":"${input.payload}"},"saveOutput":{"result":"value"}}}
    ]));
    ws.flow(
        "check.yaml",
        json!({}),
        json!([
            {"assertValue":{"actual":"${input.actual}","equals":{"enabled":true,"level":80}}},
            {"assertValue":{"actual":"${input.actual.enabled}","equals":true}}
        ]),
    );
    let path = ws.write("case.yaml", "name: typed\ndata: {payload: {enabled: true, level: 80}}\ncomponents:\n  Sender:\n    action:\n      send: {flow: flows/main.yaml, with: {payload: '${data.payload}'}}\n  Reader:\n    expect:\n      correct: {flow: check.yaml, with: {actual: '${outputs.Sender.action.send.result}'}}\nruns:\n  full:\n    steps:\n      4: Reader.expect.correct\n      1: Sender.action.send\n");
    let report =
        components::run_with_ui(&path, &ws.0.join("out"), true, &mut RecordingUi::default())
            .await
            .unwrap();
    assert_eq!(report.status, "passed");
    assert_eq!(
        report
            .invocations
            .iter()
            .map(|i| i.step_number)
            .collect::<Vec<_>>(),
        vec![1, 4]
    );
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(ws.0.join("out/run.json")).unwrap()).unwrap();
    assert_eq!(manifest["run"], "full");
}

#[tokio::test]
async fn failed_steps_skip_followers_and_all_cleanup_still_runs() {
    let ws = Workspace::new();
    ws.flow(
        "fail.yaml",
        json!({}),
        json!([{"assertValue":{"actual":false,"equals":true}}]),
    );
    ws.flow("restore.yaml", json!({}), json!([{"tap":"restore"}]));
    let path=ws.write("case.yaml", "components:\n  Lab:\n    action:\n      fail: {flow: fail.yaml}\n      unused: {flow: restore.yaml}\n      badCleanup: {flow: fail.yaml}\n      restore: {flow: restore.yaml}\nruns:\n  partial:\n    steps: {1: Lab.action.fail, 3: Lab.action.unused}\n    cleanup: {2: Lab.action.badCleanup, 8: Lab.action.restore}\n");
    let mut ui = RecordingUi::default();
    assert!(
        components::run_with_ui(&path, &ws.0.join("out"), false, &mut ui)
            .await
            .is_err()
    );
    assert_eq!(ui.0, vec![json!({"tap":"restore"})]);
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(ws.0.join("out/run.json")).unwrap()).unwrap();
    assert_eq!(manifest["status"], "failed");
    assert_eq!(manifest["invocations"][1]["status"], "skipped");
    assert_eq!(manifest["invocations"][2]["phase"], "cleanup");
    assert_eq!(manifest["cleanupErrors"].as_array().unwrap().len(), 1);
}

#[test]
fn rejects_implicit_parent_data_in_child_flow_before_execution() {
    let ws = Workspace::new();
    ws.flow(
        "child.yaml",
        json!({}),
        json!([{"assertValue":{"actual":"${data.hidden}","equals":true}}]),
    );
    let path=ws.write("case.yaml","data: {hidden: true}\ncomponents:\n  A:\n    action:\n      go: {flow: child.yaml}\nruns:\n  main:\n    steps: {1: A.action.go}\n");
    let error = format!("{:#}", components::inspect(&path).unwrap_err());
    assert!(error.contains("with"), "{error}");
}

fn cli(args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_lumi-tester"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn cli_selects_runs_and_validates_all_data_records_before_io() {
    let ws = Workspace::new();
    ws.flow(
        "check.yaml",
        json!({}),
        json!([{"assertValue":{"actual":"${input.value}","equals":true}}]),
    );
    let path=ws.write("case.yaml","name: selected\ndata: {flag: true}\ncomponents:\n  A:\n    action:\n      go: {flow: check.yaml, with: {value: '${data.flag}'}}\n  Unused:\n    action:\n      phone: {flow: phone.yaml}\nruns:\n  first:\n    steps: {3: A.action.go}\n  second:\n    steps: {1: A.action.go}\n");
    ws.flow(
        "phone.yaml",
        json!({"platform":"android","appId":"missing"}),
        json!(["launchApp"]),
    );
    let path = path.to_str().unwrap();
    let listed = cli(&["list", path, "--json"]);
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listed["files"][0]["runs"].as_array().unwrap().len(), 2);
    assert!(!cli(&[
        "run",
        path,
        "--output",
        ws.0.join("ambiguous").to_str().unwrap()
    ])
    .status
    .success());
    assert!(!ws.0.join("ambiguous").exists());
    let out = ws.0.join("out");
    let ran = cli(&[
        "run",
        path,
        "--run",
        "second",
        "--output",
        out.to_str().unwrap(),
        "--events-jsonl",
    ]);
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let report: Value =
        serde_json::from_slice(&std::fs::read(out.join("run.json")).unwrap()).unwrap();
    assert_eq!(report["run"], "second");
    assert!(!cli(&["validate", path, "--run", "absent", "--json"])
        .status
        .success());
    let records = ws.write("rows.json", "[{\"flag\":true},{\"flag\":true}]");
    let ran = cli(&[
        "run",
        path,
        "--run",
        "first",
        "--data",
        records.to_str().unwrap(),
        "--output",
        ws.0.join("batch").to_str().unwrap(),
    ]);
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let one: Value =
        serde_json::from_slice(&std::fs::read(ws.0.join("batch/record-1/run.json")).unwrap())
            .unwrap();
    let two: Value =
        serde_json::from_slice(&std::fs::read(ws.0.join("batch/record-2/run.json")).unwrap())
            .unwrap();
    assert_ne!(one["runId"], two["runId"]);
    let invalid = ws.write("invalid.json", "[{\"flag\":true},42]");
    assert!(!cli(&[
        "run",
        path,
        "--run",
        "first",
        "--data",
        invalid.to_str().unwrap(),
        "--output",
        ws.0.join("invalid-out").to_str().unwrap()
    ])
    .status
    .success());
    assert!(!ws.0.join("invalid-out").exists());
}

#[test]
fn invalid_child_inputs_and_cross_run_outputs_are_rejected_offline() {
    let ws = Workspace::new();
    ws.flow(
        "child.yaml",
        json!({"output":{"answer":42}}),
        json!([{"assertValue":{"actual":"${input.required}","equals":true}}]),
    );
    let path=ws.write("case.yaml","components:\n  A:\n    action:\n      go: {flow: child.yaml}\nruns:\n  test:\n    steps: {1: A.action.go}\n");
    assert!(components::inspect(&path).is_err());
    ws.flow(
        "child.yaml",
        json!({"output":{"answer":42}}),
        json!([{"delay":1}]),
    );
    let path=ws.write("case.yaml","components:\n  A:\n    action:\n      go: {flow: child.yaml}\n      read: {flow: child.yaml, with: {v: '${outputs.A.action.go.answer}'}}\nruns:\n  producer:\n    steps: {1: A.action.go}\n  consumer:\n    steps: {1: A.action.read}\n");
    let result = cli(&["validate", path.to_str().unwrap(), "--json"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("output"));
}

#[test]
fn unknown_binding_variables_fail_offline() {
    let ws = Workspace::new();
    ws.flow("child.yaml", json!({}), json!([{"delay":{"ms":1}}]));
    let path=ws.write("case.yaml","components:\n  A:\n    action:\n      go: {flow: child.yaml, with: {value: '${missing.value}'}}\nruns:\n  main:\n    steps: {1: A.action.go}\n");
    assert!(
        components::inspect(&path).is_err(),
        "unknown caller scope must fail before IO"
    );
}

#[tokio::test]
async fn data_is_not_interpolated_twice_and_child_locals_can_be_passed_to_nested_flow() {
    let ws = Workspace::new();
    ws.flow(
        "child.yaml",
        json!({}),
        json!([{"assertValue":{"actual":"${input.payload}","equals":"${input.expected}"}}]),
    );
    ws.flow("parent.yaml",json!({}),json!([
        {"setVar":{"name":"payload","value":"${input.literal}"}},
        {"runFlow":{"path":"child.yaml","vars":{"payload":"${local.payload}","expected":"${input.literal}"}}}
    ]));
    let path=ws.write("case.yaml","data: {literal: '${data.doesNotExist}'}\ncomponents:\n  A:\n    action:\n      go: {flow: parent.yaml, with: {literal: '${data.literal}'}}\nruns:\n  main:\n    steps: {1: A.action.go}\n");
    assert!(
        components::run_with_ui(&path, &ws.0.join("out"), false, &mut RecordingUi::default())
            .await
            .is_ok()
    );
}

#[test]
fn csv_records_remain_strings_and_json_overlay_keeps_nested_defaults() {
    let ws = Workspace::new();
    ws.flow(
        "child.yaml",
        json!({}),
        json!([
            {"assertValue":{"actual":"${input.config}","equals":{"mode":"static","enabled":true}}}
        ]),
    );
    let path=ws.write("case.yaml","data: {config: {mode: dhcp, enabled: true}}\ncomponents:\n  A:\n    action:\n      go: {flow: child.yaml, with: {config: '${data.config}'}}\nruns:\n  main:\n    steps: {1: A.action.go}\n");
    let csv = ws.write("rows.csv", "enabled,level\ntrue,80\n");
    let rows = components::data::read_records(&csv).unwrap();
    assert_eq!(rows[0], json!({"enabled":"true","level":"80"}));
    let selected = components::inspect_selected(
        &path,
        Some("main"),
        Some(&json!({"config":{"mode":"static"}})),
    )
    .unwrap();
    assert_eq!(
        selected.inputs["config"],
        json!({"mode":"static","enabled":true})
    );
    let csv = ws.write("duplicate.csv", "enabled,enabled\ntrue,false\n");
    assert!(components::data::read_records(&csv).is_err());
}

#[test]
fn record_dependent_command_types_fail_before_any_record_executes() {
    let ws = Workspace::new();
    ws.flow("child.yaml", json!({}), json!([{"wait":"${input.ms}"}]));
    let path=ws.write("case.yaml","data: {ms: 1}\ncomponents:\n  A:\n    action:\n      go: {flow: child.yaml, with: {ms: '${data.ms}'}}\nruns:\n  main:\n    steps: {1: A.action.go}\n");
    let records = ws.write("rows.json", "[{\"ms\":1},{\"ms\":\"invalid\"}]");
    let out = ws.0.join("out");
    let result = cli(&[
        "run",
        path.to_str().unwrap(),
        "--data",
        records.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
    ]);
    assert!(!result.status.success());
    assert!(
        !out.exists(),
        "invalid second record must prevent the first from executing"
    );
    let records = ws.write("valid.json", "[{\"ms\":1}]");
    let result = cli(&[
        "run",
        path.to_str().unwrap(),
        "--data",
        records.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let summary: Value =
        serde_json::from_slice(&std::fs::read(out.join("run.json")).unwrap()).unwrap();
    assert_eq!(summary["run"], "main");
}

#[test]
fn legacy_transport_arguments_are_preflighted_after_input_binding() {
    let ws = Workspace::new();
    let path = ws.write("case.yaml", "components:\n  A:\n    action:\n      go: {flow: child.yaml, with: {value: '${data.value}'}}\nruns:\n  main:\n    steps: {1: A.action.go}\n");
    let cases = [
        (
            json!({"httpRequest":{"method":"GET","url":"${input.value}"}}),
            json!("http://127.0.0.1/"),
            json!(123),
        ),
        (
            json!({"httpRequest":{"method":"${input.value}","url":"http://127.0.0.1/"}}),
            json!("GET"),
            json!(false),
        ),
        (
            json!({"httpRequest":{"method":"GET","url":"http://127.0.0.1/","headers":"${input.value}"}}),
            json!({"X-Test":"yes"}),
            json!({"X-Test":123}),
        ),
        (
            json!({"httpRequest":{"method":"GET","url":"http://127.0.0.1/","expectedStatus":"${input.value}"}}),
            json!([200]),
            json!("200"),
        ),
        (
            json!({"httpRequest":{"method":"GET","url":"http://127.0.0.1/","saveResponse":"${input.value}"}}),
            json!({"answer":"body"}),
            json!({"answer":false}),
        ),
        (
            json!({"wsConnect":{"session":"socket","url":"${input.value}"}}),
            json!("ws://127.0.0.1/"),
            json!(false),
        ),
        (
            json!({"wsConnect":{"session":"socket","url":"ws://127.0.0.1/","buffer":{"maxBytes":"${input.value}"}}}),
            json!(1024),
            json!("invalid"),
        ),
        (
            json!({"wsSend":{"session":"socket","text":"${input.value}"}}),
            json!("message"),
            json!(123),
        ),
        (
            json!({"wsReceive":{"session":"socket","after":"${input.value}","withinMs":100,"match":{"ok":true}}}),
            json!("cursor"),
            json!(false),
        ),
        (
            json!({"wsMark":{"session":"socket","saveAs":"${input.value}"}}),
            json!("cursor"),
            json!(false),
        ),
        (
            json!({"wsClose":{"session":"${input.value}"}}),
            json!("socket"),
            json!(123),
        ),
    ];
    for (command, valid, invalid) in cases {
        ws.flow("child.yaml", json!({}), json!([command]));
        components::inspect_selected(&path, Some("main"), Some(&json!({"value":valid})))
            .unwrap_or_else(|error| panic!("valid {command}: {error:#}"));
        assert!(
            components::inspect_selected(&path, Some("main"), Some(&json!({"value":invalid})))
                .is_err(),
            "accepted invalid {command}"
        );
    }
}

#[test]
fn invalid_later_http_record_prevents_any_network_connection() {
    let ws = Workspace::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    ws.flow(
        "child.yaml",
        json!({}),
        json!([{"httpRequest":{"method":"GET","url":"${input.url}","timeoutMs":50}}]),
    );
    let path = ws.write("case.yaml", "components:\n  A:\n    action:\n      go: {flow: child.yaml, with: {url: '${data.url}'}}\nruns:\n  main:\n    steps: {1: A.action.go}\n");
    let rows = ws.write(
        "rows.json",
        &json!([{"url":format!("http://{}/",listener.local_addr().unwrap())},{"url":123}])
            .to_string(),
    );
    let out = ws.0.join("out");
    let result = cli(&[
        "run",
        path.to_str().unwrap(),
        "--data",
        rows.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
    ]);
    assert!(!result.status.success());
    assert!(
        !out.exists(),
        "invalid later HTTP record must fail before execution"
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
