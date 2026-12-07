use anyhow::Result;
use async_trait::async_trait;
use lumi_tester::components::{self, Ui};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("lumi-components-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn flow(&self, name: &str, header: Value, commands: Value) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            path,
            format!(
                "{}---\n{}",
                serde_yaml::to_string(&header).unwrap(),
                serde_yaml::to_string(&commands).unwrap()
            ),
        )
        .unwrap();
    }
    fn root(&self, value: Value) -> PathBuf {
        let path = self.0.join("case.yaml");
        // JSON numeric keys become strings; steps intentionally require YAML integers.
        let text = serde_yaml::to_string(&value).unwrap();
        let text = text
            .lines()
            .map(|line| {
                if line.trim_start().starts_with('\'') {
                    line.replacen("'1':", "1:", 1)
                        .replacen("'2':", "2:", 1)
                        .replacen("'3':", "3:", 1)
                        .replacen("'4':", "4:", 1)
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&path, text).unwrap();
        path
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct FakeUi {
    calls: Vec<Value>,
}
#[async_trait]
impl Ui for FakeUi {
    async fn execute(
        &mut self,
        _: &str,
        _: &Value,
        _: &Value,
        _: &Path,
        command: &Value,
    ) -> Result<()> {
        // Parse the same legacy UI command syntax used by the real bridge.
        lumi_tester::parser::yaml::parse_command_value(&serde_yaml::to_value(command)?)?;
        self.calls.push(command.clone());
        Ok(())
    }
}

#[test]
fn legacy_parser_does_not_silently_accept_component_document() {
    let parsed = lumi_tester::parser::yaml::parse_yaml_content(
        "components: {}\nsteps: {1: A.action.go}\n",
        Path::new("new.yaml"),
    );
    assert!(
        parsed.is_err(),
        "component documents must not become zero-command legacy flows"
    );
}

#[tokio::test]
async fn typed_outputs_and_nested_canonical_flow_reuse() {
    let ws = Workspace::new();
    ws.flow(
        "app/child.yaml",
        json!({"output":{"value":"${local.value}"}}),
        json!([
            {"setVar":{"name":"value","value":"${input.level}"}},
            {"tap":{"id":"${input.target}"}}
        ]),
    );
    ws.flow("app/main.yaml", json!({"output":{"level":"${local.result}"}}), json!([
        {"runFlow":{"path":"child.yaml","vars":{"level":"${input.level}","target":"${input.target}"},"saveOutput":{"result":"value"}}}
    ]));
    ws.flow(
        "check.yaml",
        json!({}),
        json!([
            {"assertVar":{"name":"input.level","expected":80}}
        ]),
    );
    let path = ws.root(json!({
        "inputs":{"lamp":"custom-resource","level":80},
        "components":{
            "Panel":{"input":{"target":"${inputs.lamp}","level":"${inputs.level}"},"action":{"configure":{"flow":"app/main.yaml"}}},
            "Observer":{"expect":{"correct":{"flow":"check.yaml","input":{"level":"${outputs.Panel.action.configure.level}"}}}}
        },
        "steps":{"2":"Observer.expect.correct","1":"Panel.action.configure"}
    }));
    let mut ui = FakeUi::default();
    let report = components::run_with_ui(&path, &ws.0.join("out"), true, &mut ui)
        .await
        .unwrap();
    assert_eq!(report.status, "passed");
    assert_eq!(ui.calls, vec![json!({"tap":{"id":"custom-resource"}})]);
    assert!(ws.0.join("out/run.json").exists());
    assert!(ws.0.join("out/events.jsonl").exists());
}

#[tokio::test]
async fn failure_stops_steps_runs_teardown_and_is_reported() {
    let ws = Workspace::new();
    ws.flow(
        "fail.yaml",
        json!({}),
        json!([{"assertVar":{"name":"input.actual","expected":true}}]),
    );
    ws.flow("tap.yaml", json!({}), json!([{"tap":"restore"}]));
    let path = ws.root(json!({
        "components":{"AnyName":{"input":{"actual":false},"action":{
            "fail":{"flow":"fail.yaml"},"later":{"flow":"tap.yaml"},"restore":{"flow":"tap.yaml"}
        }}},
        "steps":{"1":"AnyName.action.fail","2":"AnyName.action.later"},
        "lifecycle":{"teardown":{"1":"AnyName.action.restore"}}
    }));
    let mut ui = FakeUi::default();
    assert!(
        components::run_with_ui(&path, &ws.0.join("out"), false, &mut ui)
            .await
            .is_err()
    );
    assert_eq!(ui.calls, vec![json!({"tap":"restore"})]);
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(ws.0.join("out/run.json")).unwrap()).unwrap();
    assert_eq!(manifest["status"], "failed");
    assert_eq!(manifest["invocations"][1]["status"], "skipped");
    assert_eq!(manifest["invocations"][2]["phase"], "teardown");
}

// More business-shaped scenarios below use the same loopback transport and runner.
#[derive(Clone, Default)]
struct Service {
    value: Arc<Mutex<Value>>,
}

async fn http_service() -> (String, tokio::task::JoinHandle<()>, Service) {
    use axum::{extract::State, routing::post, Json, Router};
    async fn store(State(service): State<Service>, Json(body): Json<Value>) -> Json<Value> {
        *service.value.lock().unwrap() = body.clone();
        Json(json!({"result":body}))
    }
    let state = Service::default();
    let app = Router::new()
        .route("/store", post(store))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/store", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (url, task, state)
}

#[tokio::test]
async fn configuration_and_condition_are_yaml_data_not_rust_adapters() {
    let (url, server, state) = http_service().await;
    let ws = Workspace::new();
    ws.flow("configure.yaml", json!({"output":{"saved":"${local.saved}"}}), json!([
        {"httpRequest":{"method":"POST","url":"${input.url}","body":{"level":"${input.level}","enabled":"${input.enabled}"},"headers":{"Content-Type":"application/json"},"saveResponse":{"saved":"/result"}}},
        {"assertVar":{"name":"local.saved.level","expected":"${input.level}"}},
        {"match":"${local.saved.enabled}","cases":{"true":[{"setVar":{"name":"branch","value":"active"}}]},"default":[{"setVar":{"name":"branch","value":"inactive"}}]},
        {"assertVar":{"name":"local.branch","expected":"${input.expectedBranch}"}}
    ]));
    for (enabled, expected) in [(true, "active"), (false, "inactive")] {
        let path = ws.root(json!({
            "inputs":{"url":url,"level":42,"enabled":enabled,"branch":expected},
            "components":{"Configuration":{"input":{"url":"${inputs.url}","level":"${inputs.level}","enabled":"${inputs.enabled}","expectedBranch":"${inputs.branch}"},"action":{"save":{"flow":"configure.yaml"}}}},
            "steps":{"1":"Configuration.action.save"}
        }));
        let mut ui = FakeUi::default();
        let report = components::run_with_ui(&path, &ws.0.join("out"), false, &mut ui)
            .await
            .unwrap();
        assert_eq!(report.status, "passed");
        assert!(
            ui.calls.is_empty(),
            "protocol-only must never create a UI driver"
        );
        assert_eq!(
            *state.value.lock().unwrap(),
            json!({"level":42,"enabled":enabled})
        );
    }
    server.abort();
}

struct EmittingUi {
    send: tokio::sync::mpsc::Sender<String>,
}
#[async_trait]
impl Ui for EmittingUi {
    async fn execute(
        &mut self,
        _: &str,
        _: &Value,
        _: &Value,
        _: &Path,
        command: &Value,
    ) -> Result<()> {
        assert_eq!(command, &json!({"tap":"power"}));
        self.send
            .send(r#"{"entity":"other","on":true}"#.into())
            .await?;
        self.send
            .send(r#"{"entity":"lamp","on":true}"#.into())
            .await?;
        // The expectation has not started; a reader must already be running.
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        Ok(())
    }
}

#[tokio::test]
async fn websocket_observes_events_while_ui_action_is_running() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::{accept_async, tungstenite::Message};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let (send, mut recv) = tokio::sync::mpsc::channel::<String>(8);
    let (closed_tx, closed_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        // Application ACK is deliberate; socket open alone is not readiness.
        assert!(matches!(socket.next().await, Some(Ok(Message::Text(_)))));
        socket
            .send(Message::Text(r#"{"type":"subscribed"}"#.into()))
            .await
            .unwrap();
        loop {
            tokio::select! {
                message = recv.recv() => match message {
                    Some(message) => socket.send(Message::Text(message)).await.unwrap(),
                    None => break,
                },
                message = socket.next() => if matches!(message, Some(Ok(Message::Close(_))) | None) { break; }
            }
        }
        let _ = closed_tx.send(());
    });
    let ws = Workspace::new();
    ws.flow("watch.yaml", json!({"output":{"window":"${local.window}"}}), json!([
        {"wsConnect":{"session":"state","url":"${input.url}","saveAs":"connected"}},
        {"wsSend":{"session":"state","json":{"subscribe":"${input.entity}"}}},
        {"wsReceive":{"session":"state","after":"${local.connected}","withinMs":3000,"match":{"/json/type":"subscribed"},"saveAs":"ack"}},
        {"wsMark":{"session":"state","saveAs":"window"}}
    ]));
    ws.flow("app.yaml", json!({}), json!([{"tap":"power"}]));
    ws.flow("expect.yaml", json!({}), json!([
        {"wsReceive":{"session":"state","after":"${input.window}","withinMs":3000,"match":{"/json/entity":"${input.entity}","/json/on":true},"saveAs":"event"}},
        {"assertVar":{"name":"local.event.json.entity","expected":"lamp"}}
    ]));
    let path = ws.root(json!({
        "components":{
            "Gateway":{"input":{"url":url,"entity":"lamp"},"action":{"watch":{"flow":"watch.yaml"}},"expect":{"published":{"flow":"expect.yaml","input":{"window":"${outputs.Gateway.action.watch.window}"}}}},
            "Mobile":{"action":{"operate":{"flow":"app.yaml"}}}
        },
        "steps":{"1":"Gateway.action.watch","2":"Mobile.action.operate","3":"Gateway.expect.published"}
    }));
    let mut ui = EmittingUi { send };
    let report = components::run_with_ui(&path, &ws.0.join("out"), true, &mut ui)
        .await
        .unwrap();
    assert_eq!(report.status, "passed");
    tokio::time::timeout(std::time::Duration::from_secs(2), closed_rx)
        .await
        .unwrap()
        .unwrap();
    server.await.unwrap();
}

#[test]
fn cli_validation_lists_components_and_rejects_invalid_references() {
    let ws = Workspace::new();
    ws.flow(
        "leaf.yaml",
        json!({}),
        json!([{"setVar":{"name":"n","value":1}}]),
    );
    let path = ws.root(json!({"components":{"Arbitrary":{"action":{"go":{"flow":"leaf.yaml"}}}},"steps":{"1":"Arbitrary.action.go"}}));
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_lumi-tester"))
        .args(["list", path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(result.status.success());
    let listed: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(listed["files"][0]["documentKind"], "component-prototype");
    assert_eq!(
        listed["files"][0]["invocations"][0]["reference"],
        "Arbitrary.action.go"
    );
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_lumi-tester"))
        .args([
            "run",
            path.to_str().unwrap(),
            "--output",
            ws.0.join("cli-out").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(ws.0.join("cli-out/run.json")).unwrap()).unwrap();
    assert_eq!(manifest["status"], "passed");
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("Arbitrary.action.go", "Arbitrary.action.missing");
    std::fs::write(&path, text).unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_lumi-tester"))
        .args(["validate", path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap()["valid"],
        false
    );
}

#[tokio::test]
async fn http_status_and_missing_response_path_fail_without_using_ui() {
    use axum::{routing::get, Router};
    let app = Router::new()
        .route(
            "/error",
            get(|| async { axum::http::StatusCode::FORBIDDEN }),
        )
        .route(
            "/empty",
            get(|| async { axum::Json(json!({"other":true})) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    for (endpoint, error) in [
        ("error", "unexpected HTTP status 403"),
        ("empty", "response path missing"),
    ] {
        let ws = Workspace::new();
        ws.flow("request.yaml", json!({}), json!([
            {"httpRequest":{"method":"GET","url":format!("http://{address}/{endpoint}"),"saveResponse":{"result":"/required"}}}
        ]));
        let path = ws.root(json!({"components":{"Api":{"action":{"request":{"flow":"request.yaml"}}}},"steps":{"1":"Api.action.request"}}));
        let mut ui = FakeUi::default();
        let result = components::run_with_ui(&path, &ws.0.join("out"), false, &mut ui).await;
        assert!(format!("{:#}", result.unwrap_err()).contains(error));
        assert!(ui.calls.is_empty());
        let manifest: Value =
            serde_json::from_slice(&std::fs::read(ws.0.join("out/run.json")).unwrap()).unwrap();
        assert_eq!(manifest["status"], "failed");
    }
    server.abort();
}

struct CleanupErrorUi;
#[async_trait]
impl Ui for CleanupErrorUi {
    async fn execute(&mut self, _: &str, _: &Value, _: &Value, _: &Path, _: &Value) -> Result<()> {
        Ok(())
    }
    async fn finish(&mut self) -> Vec<String> {
        vec!["fixture cleanup failed".into()]
    }
}

#[tokio::test]
async fn cleanup_failure_has_nonzero_result_and_manifest() {
    let ws = Workspace::new();
    ws.flow(
        "leaf.yaml",
        json!({}),
        json!([{"setVar":{"name":"x","value":1}}]),
    );
    let path=ws.root(json!({"components":{"Api":{"action":{"go":{"flow":"leaf.yaml"}}}},"steps":{"1":"Api.action.go"}}));
    assert!(
        components::run_with_ui(&path, &ws.0.join("out"), false, &mut CleanupErrorUi)
            .await
            .is_err()
    );
    let report: Value =
        serde_json::from_slice(&std::fs::read(ws.0.join("out/run.json")).unwrap()).unwrap();
    assert_eq!(report["status"], "cleanup_failed");
    assert_eq!(report["cleanupErrors"][0], "fixture cleanup failed");
}

#[tokio::test]
async fn setup_failure_skips_main_and_runs_teardown() {
    let ws = Workspace::new();
    ws.flow(
        "fail.yaml",
        json!({}),
        json!([{"assertVar":{"name":"input.x","expected":true}}]),
    );
    ws.flow("tap.yaml", json!({}), json!([{"tap":"cleanup"}]));
    let path=ws.root(json!({
        "components":{"Any":{"input":{"x":false},"action":{"setup":{"flow":"fail.yaml"},"main":{"flow":"tap.yaml"},"cleanup":{"flow":"tap.yaml"}}}},
        "lifecycle":{"setup":{"1":"Any.action.setup"},"teardown":{"1":"Any.action.cleanup"}},"steps":{"1":"Any.action.main"}
    }));
    let mut ui = FakeUi::default();
    assert!(
        components::run_with_ui(&path, &ws.0.join("out"), false, &mut ui)
            .await
            .is_err()
    );
    assert_eq!(ui.calls, vec![json!({"tap":"cleanup"})]);
    let report: Value =
        serde_json::from_slice(&std::fs::read(ws.0.join("out/run.json")).unwrap()).unwrap();
    assert_eq!(report["invocations"][0]["phase"], "setup");
    assert_eq!(report["invocations"][1]["status"], "skipped");
    assert_eq!(report["invocations"][2]["phase"], "teardown");
}

#[test]
fn malformed_save_output_is_rejected_before_execution() {
    let ws = Workspace::new();
    ws.flow(
        "child.yaml",
        json!({}),
        json!([{"setVar":{"name":"x","value":1}}]),
    );
    ws.flow(
        "parent.yaml",
        json!({}),
        json!([{"runFlow":{"path":"child.yaml","saveOutput":"typo"}}]),
    );
    let path=ws.root(json!({"components":{"A":{"action":{"go":{"flow":"parent.yaml"}}}},"steps":{"1":"A.action.go"}}));
    let error = components::inspect(&path).unwrap_err();
    assert!(format!("{error:#}").contains("saveOutput must be a map"));
}
