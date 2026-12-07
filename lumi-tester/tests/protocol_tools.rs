use lumi_tester::protocols::{validate, Tools};
use serde_json::json;
use std::path::Path;

#[test]
fn canonical_parser_accepts_generic_tools() {
    let source = r#"platform: protocol
---
- timer: {operation: start, name: elapsed}
- delay: 1
- timer: {operation: read, name: elapsed, saveAs: measured}
- assertValue: {actual: 2, min: 1, max: 3}
- connect: {adapter: websocket, session: stream, url: 'wss://localhost:9443'}
- observe: {operation: start, name: capture, session: stream}
- send: {session: stream, json: {hello: world}}
- observe: {operation: read, name: capture, withinMs: 1000, saveAs: captured}
- observe: {operation: stop, name: capture}
- disconnect: {session: stream}
- request: {url: 'https://localhost:9443', method: GET, saveAs: response}
"#;
    let result = lumi_tester::parser::yaml::parse_yaml_content(source, Path::new("tools.yaml"));
    assert!(
        result.is_ok(),
        "generic tools must parse: {:?}",
        result.err()
    );
}

#[tokio::test]
async fn timers_are_scoped_and_assertions_are_explicit() {
    let mut tools = Tools::new();
    let base = Path::new(".");
    tools
        .execute(
            "A",
            "timer",
            &json!({"operation":"start","name":"clock"}),
            base,
        )
        .await
        .unwrap();
    assert!(tools
        .execute(
            "B",
            "timer",
            &json!({"operation":"read","name":"clock"}),
            base
        )
        .await
        .is_err());
    tools
        .execute("A", "delay", &json!({"ms":5}), base)
        .await
        .unwrap();
    let value = tools
        .execute(
            "A",
            "timer",
            &json!({"operation":"stop","name":"clock"}),
            base,
        )
        .await
        .unwrap()
        .unwrap();
    tools
        .execute(
            "A",
            "assertValue",
            &json!({"actual":value["elapsedMs"],"min":5}),
            base,
        )
        .await
        .unwrap();
    assert!(tools
        .execute(
            "A",
            "assertValue",
            &json!({"actual":false,"equals":true}),
            base
        )
        .await
        .is_err());
    assert!(tools
        .execute(
            "A",
            "timer",
            &json!({"operation":"read","name":"clock"}),
            base
        )
        .await
        .is_err());
    assert!(tools.close_all().await.is_empty());
}

#[test]
fn validation_rejects_misspelled_tools_and_options() {
    assert!(validate(
        "observe",
        &json!({"operation":"read","name":"watch","match":{"not-a-pointer":true}})
    )
    .is_err());
    assert!(validate(
        "connect",
        &json!({"adapter":"mqtt","session":"s","url":"mqtts://localhost","qos":3})
    )
    .is_err());
    assert!(validate(
        "request",
        &json!({"method":"GET","url":"https://localhost","tls":{"insecure":true}})
    )
    .is_err());
    assert!(validate("send", &json!({"session":"s","text":"one","json":{}})).is_err());
    assert!(validate("delay", &json!(-1)).is_err());
    assert!(validate("assertValue", &json!({"actual":1})).is_err());
    assert!(validate("timer", &json!({"operation":"typo","name":"t"})).is_err());
    assert!(validate(
        "assertValue",
        &json!({"actual":"${elapsed.elapsedMs}","min":"${input.minimum}"})
    )
    .is_ok());
    assert!(validate(
        "request",
        &json!({"method":"POST","url":"https://localhost","maxBytes":0})
    )
    .is_err());
}

#[test]
fn valid_empty_payloads_and_credentials_are_not_application_policy() {
    assert!(validate(
        "send",
        &json!({"session":"s","text":"","topic":"arbitrary","retain":true})
    )
    .is_ok());
    assert!(validate("send", &json!({"session":"s","base64":""})).is_ok());
    assert!(validate("connect",&json!({"adapter":"mqtt","session":"s","url":"mqtts://localhost","username":"","password":""})).is_ok());
}

#[tokio::test]
async fn websocket_observe_is_continuous_binary_safe_and_non_consuming() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        socket.next().await.unwrap().unwrap();
        socket
            .send(Message::Text(
                r#"{"event":"arbitrary","value":true}"#.into(),
            ))
            .await
            .unwrap();
        socket.send(Message::Binary(vec![255, 0])).await.unwrap();
        while let Some(Ok(message)) = socket.next().await {
            if message.is_close() {
                break;
            }
        }
    });
    let mut tools = Tools::new();
    let base = Path::new(".");
    tools
        .execute(
            "component",
            "connect",
            &json!({"adapter":"websocket","session":"s","url":format!("ws://{address}")}),
            base,
        )
        .await
        .unwrap();
    tools
        .execute(
            "component",
            "observe",
            &json!({"operation":"start","name":"watch","session":"s"}),
            base,
        )
        .await
        .unwrap();
    assert!(tools
        .execute(
            "other",
            "observe",
            &json!({"operation":"read","name":"watch"}),
            base
        )
        .await
        .is_err());
    tools
        .execute(
            "component",
            "send",
            &json!({"session":"s","text":"go"}),
            base,
        )
        .await
        .unwrap();
    tools
        .execute("component", "delay", &json!(20), base)
        .await
        .unwrap();
    let p = json!({"operation":"read","name":"watch","withinMs":1000,"match":{"/json/event":"arbitrary"}});
    let result = tools
        .execute("component", "observe", &p, base)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result["messages"][0]["json"]["value"], true);
    assert_eq!(
        tools
            .execute("component", "observe", &p, base)
            .await
            .unwrap()
            .unwrap(),
        result
    );
    tools
        .execute(
            "component",
            "observe",
            &json!({"operation":"read","name":"watch","withinMs":1000,"match":{"/base64":"/wA="}}),
            base,
        )
        .await
        .unwrap();
    let all = tools
        .execute(
            "component",
            "observe",
            &json!({"operation":"stop","name":"watch"}),
            base,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(all["count"], 2);
    assert_eq!(all["messages"][1]["base64"], "/wA=");
    assert!(all["messages"][0]["receivedAtMs"].is_number());
    assert!(tools.close_all().await.is_empty());
    server.await.unwrap();
}

#[tokio::test]
async fn request_exposes_status_without_business_verdict() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let app = axum::Router::new().route(
            "/",
            axum::routing::get(|| async {
                (
                    axum::http::StatusCode::NOT_FOUND,
                    axum::Json(json!({"found":false})),
                )
            }),
        );
        axum::serve(listener, app).await.unwrap();
    });
    let mut tools = Tools::new();
    let base = Path::new(".");
    let p = json!({"method":"GET","url":format!("http://{address}")});
    let response = tools
        .execute("A", "request", &p, base)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response["status"], 404);
    assert_eq!(response["body"]["found"], false);
    let mut p = p;
    p["expectedStatus"] = json!([200]);
    assert!(tools.execute("A", "request", &p, base).await.is_err());
    server.abort();
}

#[tokio::test]
async fn component_flows_execute_shared_timer_tools_without_ui() {
    let dir = std::env::temp_dir().join(format!("lumi-component-tools-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("root.yaml"),"components:\n  AnyName:\n    action:\n      run:\n        flow: run.yaml\nsteps:\n  1: AnyName.action.run\n").unwrap();
    std::fs::write(dir.join("run.yaml"),"---\n- timer: {operation: start, name: clock}\n- delay: 2\n- timer: {operation: stop, name: clock, saveAs: elapsed}\n- assertValue: {actual: '${local.elapsed.elapsedMs}', min: 2}\n").unwrap();
    let result = lumi_tester::components::run(&dir.join("root.yaml"), &dir.join("out"), true).await;
    assert!(
        result.is_ok(),
        "shared tools must run without a UI adapter: {result:?}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn runtime_timer_rejects_unresolved_operation_but_preserves_literal_values() {
    let mut tools = Tools::new();
    let base = Path::new(".");
    let unresolved = json!({"operation":"${UNRESOLVED}","name":"t"});
    assert!(
        validate("timer", &unresolved).is_ok(),
        "offline validation must allow interpolation"
    );
    tools
        .execute("A", "timer", &json!({"operation":"start","name":"t"}), base)
        .await
        .unwrap();
    let result = tools.execute("A", "timer", &unresolved, base).await;
    tools
        .execute(
            "A",
            "assertValue",
            &json!({"actual":"${LITERAL}","equals":"${LITERAL}"}),
            base,
        )
        .await
        .unwrap();
    tools
        .execute("A", "timer", &json!({"operation":"read","name":"t"}), base)
        .await
        .unwrap();
    assert!(tools.close_all().await.is_empty());
    assert!(
        result.is_err(),
        "runtime operation must be a concrete supported enum, got {result:?}"
    );
}

#[tokio::test]
async fn runtime_observe_rejects_unresolved_match_container_without_rejecting_literal_payloads() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        socket.next().await.unwrap().unwrap();
        socket
            .send(Message::Text(r#"{"event":"${LITERAL}"}"#.into()))
            .await
            .unwrap();
        while let Some(Ok(message)) = socket.next().await {
            if message.is_close() {
                break;
            }
        }
    });
    let mut tools = Tools::new();
    let base = Path::new(".");
    tools
        .execute(
            "A",
            "connect",
            &json!({"adapter":"websocket","session":"s","url":format!("ws://{address}")}),
            base,
        )
        .await
        .unwrap();
    tools
        .execute(
            "A",
            "observe",
            &json!({"operation":"start","name":"watch","session":"s"}),
            base,
        )
        .await
        .unwrap();
    tools
        .execute("A", "send", &json!({"session":"s","text":"go"}), base)
        .await
        .unwrap();
    let literal_match = json!({"operation":"read","name":"watch","withinMs":1000,"match":{"/json/event":"${LITERAL}"}});
    let capture = tools
        .execute("A", "observe", &literal_match, base)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(capture["count"], 1);
    let unresolved = json!({"operation":"read","name":"watch","match":"${MISSING}"});
    assert!(
        validate("observe", &unresolved).is_ok(),
        "offline validation must allow interpolation"
    );
    let result = tools.execute("A", "observe", &unresolved, base).await;
    assert!(tools.close_all().await.is_empty());
    server.await.unwrap();
    assert!(
        result.is_err(),
        "unresolved match container must not silently become an unfiltered read, got {result:?}"
    );
}
