use std::{fs, process::Command};

struct TempDir(std::path::PathBuf);
impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("lumi-protocol-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lumi-tester"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn protocol_cli_runs_without_a_device_and_writes_artifacts() {
    let dir = TempDir::new();
    let flow = dir.path().join("flow.yaml");
    let output = dir.path().join("artifacts");
    fs::create_dir(dir.path().join("subflows")).unwrap();
    fs::write(
        dir.path().join("subflows/read.yaml"),
        "platform: protocol\n---\n- runFlow: subflows/inner.yaml\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("subflows/inner.yaml"),
        "platform: protocol\n---\n- timer: {operation: read, name: clock, saveAs: childElapsed}\n",
    )
    .unwrap();
    fs::write(
        &flow,
        r#"platform: protocol
vars:
  object: '{"items":[1,true,{"literal":"${UNRESOLVED}"}]}'
---
- timer: {operation: start, name: clock}
- delay: 1
- runFlow: subflows/read.yaml
- assertValue: {actual: "${childElapsed.elapsedMs}", min: 0}
- timer: {operation: stop, name: clock, saveAs: elapsed}
- assertValue: {actual: "${elapsed.elapsedMs}", min: 0}
- assertValue: {actual: "${object.items.1}", equals: true}
- assertValue: {actual: "${object.items.0}", equals: 1}
"#,
    )
    .unwrap();
    let file = flow.to_str().unwrap();
    for verb in ["validate", "list"] {
        let result = cli(&[verb, file, "--json"]);
        assert!(
            result.status.success(),
            "{}: {}",
            verb,
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let result = cli(&[
        "run",
        file,
        "--report",
        "--events-jsonl",
        "--output",
        output.to_str().unwrap(),
    ]);
    assert!(
        result.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    for artifact in ["run.json", "test-results.json", "events.jsonl"] {
        assert!(output.join(artifact).is_file(), "missing {}", artifact);
    }
    let result = cli(&["run", file, "--snapshot"]);
    assert!(
        !result.status.success(),
        "protocol snapshots must be rejected"
    );
}

#[test]
fn protocol_ui_commands_fail_clearly_and_still_finalize() {
    let dir = TempDir::new();
    let flow = dir.path().join("ui.yaml");
    let output = dir.path().join("artifacts");
    fs::write(&flow, "platform: protocol\n---\n- tap: Missing\n").unwrap();
    let result = cli(&[
        "run",
        flow.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
    ]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("protocol"));
    assert!(output.join("run.json").is_file());
}

#[test]
fn protocol_output_remains_typed_and_literal() {
    use lumi_tester::runner::context::TestContext;
    use serde_json::json;
    let dir = TempDir::new();
    let mut context = TestContext::new(dir.path(), None, false, None);
    context
        .vars
        .insert("token".into(), "must-not-expand".into());
    context.vars.insert(
        "response".into(),
        json!({"body": {"value": "${token}", "ok": true, "items": [1, null]}}).to_string(),
    );
    assert_eq!(
        context.resolve_protocol_params(&json!({"actual":"${response.body}"})),
        json!({"actual":{"value":"${token}","ok":true,"items":[1,null]}})
    );
    assert_eq!(
        context.resolve_protocol_params(&json!("${response.body.items.1}")),
        json!(null)
    );
    let command = lumi_tester::parser::types::TestCommand::ProtocolTool {
        name: "request".into(),
        params: json!({"url":"https://user:secret@example.com","body":"private"}),
    };
    assert_eq!(command.display_name(), "request");
    context.vars.insert("PIN".into(), "1234".into());
    context.vars.insert("flag".into(), "true".into());
    context.vars.insert("qos".into(), "1".into());
    assert_eq!(
        context.resolve_protocol_params(&json!({
            "text":"${PIN}", "password":"${PIN}", "clientId":"${PIN}",
            "headers":{"X-Pin":"${PIN}", "X-Flag":"${flag}"},
            "tls":{"caFile":"${PIN}"}, "actual":"${PIN}",
            "json":{"text":"${PIN}"}, "body":{"password":"${PIN}"}, "timeoutMs":"${PIN}"
        })),
        json!({
            "text":"1234", "password":"1234", "clientId":"1234",
            "headers":{"X-Pin":"1234", "X-Flag":"true"},
            "tls":{"caFile":"1234"}, "actual":1234,
            "json":{"text":1234}, "body":{"password":1234}, "timeoutMs":1234
        })
    );
    for raw in ["1.20", "-0", " 123 ", "\"quoted\"", "{\"a\": 1}"] {
        context.vars.insert("credential".into(), raw.into());
        assert_eq!(
            context.resolve_protocol_params(&json!({
                "password":"${credential}", "text":"${credential}",
                "headers":{"X-Value":"${credential}"}
            })),
            json!({"password":raw,"text":raw,"headers":{"X-Value":raw}})
        );
    }
    context
        .vars
        .insert("HEADERS".into(), json!({"X-Value":"${token}"}).to_string());
    context
        .vars
        .insert("TLS".into(), json!({"caFile":"${token}"}).to_string());
    context
        .vars
        .insert("TOPICS".into(), json!(["1234", "${token}"]).to_string());
    assert_eq!(
        context.resolve_protocol_params(&json!({
            "headers":"${HEADERS}", "tls":"${TLS}", "subscriptions":"${TOPICS}"
        })),
        json!({
            "headers":{"X-Value":"${token}"}, "tls":{"caFile":"${token}"}, "subscriptions":["1234", "${token}"]
        })
    );
    assert_eq!(
        context.resolve_protocol_params(
            &json!({"subscriptions":["${PIN}", {"topic":"${PIN}", "qos":"${qos}"}]})
        ),
        json!({"subscriptions":["1234", {"topic":"1234", "qos":1}]})
    );
}
