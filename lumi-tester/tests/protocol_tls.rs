use futures_util::{SinkExt, StreamExt};
use lumi_tester::protocols::Tools;
use rcgen::{BasicConstraints, Certificate, CertificateParams, IsCa};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};
use tokio_rustls::{rustls, TlsAcceptor};

#[path = "../src/protocols/tls.rs"]
mod tls;

struct Fixture {
    base: PathBuf,
    address: std::net::SocketAddr,
    task: JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

async fn fixture(websocket: bool, mutual: bool) -> Fixture {
    fixture_with_names(websocket, mutual, &["127.0.0.1"]).await
}

async fn fixture_with_names(websocket: bool, mutual: bool, names: &[&str]) -> Fixture {
    let base = std::env::temp_dir().join(format!("lumi-protocol-tls-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&base).unwrap();
    let mut ca_params = CertificateParams::default();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca = Certificate::from_params(ca_params).unwrap();
    std::fs::write(base.join("ca.pem"), ca.serialize_pem().unwrap()).unwrap();
    let wrong_ca = Certificate::from_params(CertificateParams::default()).unwrap();
    std::fs::write(base.join("wrong-ca.pem"), wrong_ca.serialize_pem().unwrap()).unwrap();
    let leaf = Certificate::from_params(CertificateParams::new(
        names.iter().map(|name| (*name).into()).collect::<Vec<String>>(),
    ))
    .unwrap();
    let cert = leaf.serialize_der_with_signer(&ca).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(leaf.serialize_private_key_der().into());
    let builder = rustls::ServerConfig::builder();
    let config = if mutual {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(ca.serialize_der().unwrap().into()).unwrap();
        let verifier = rustls::server::WebPkiClientVerifier::builder(Arc::new(roots))
            .build()
            .unwrap();
        builder.with_client_cert_verifier(verifier)
    } else {
        builder.with_no_client_auth()
    }
    .with_single_cert(vec![cert.into()], key)
    .unwrap();
    let client =
        Certificate::from_params(CertificateParams::new(vec!["test-client".into()])).unwrap();
    std::fs::write(
        base.join("client.pem"),
        client.serialize_pem_with_signer(&ca).unwrap(),
    )
    .unwrap();
    std::fs::write(
        base.join("client-key.pem"),
        client.serialize_private_key_pem(),
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let task = tokio::spawn(async move {
        // One connection per fixture; every network wait is bounded.
        let _ = tokio::time::timeout(Duration::from_secs(5), async move {
            let (stream, _) = listener.accept().await.unwrap();
            let Ok(mut stream) = acceptor.accept(stream).await else { return; };
            if websocket {
                let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else { return; };
                if let Some(Ok(message)) = socket.next().await {
                    let _ = socket.send(message).await;
                }
                while let Some(Ok(message)) = socket.next().await {
                    if message.is_close() { break; }
                }
            } else {
                let mut request = Vec::new();
                loop {
                    let mut bytes = [0; 512];
                    let count = stream.read(&mut bytes).await.unwrap_or(0);
                    if count == 0 { return; }
                    request.extend_from_slice(&bytes[..count]);
                    if request.windows(4).any(|part| part == b"\r\n\r\n") { break; }
                    if request.len() > 16 * 1024 { return; }
                }
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}").await;
                let _ = stream.shutdown().await;
            }
        }).await;
    });
    Fixture {
        base,
        address,
        task,
    }
}

async fn request(server: &Fixture, options: Option<Value>) -> anyhow::Result<Option<Value>> {
    let mut params = json!({"url": format!("https://127.0.0.1:{}/", server.address.port()), "method":"GET", "timeoutMs":2000});
    if let Some(options) = options {
        params["tls"] = options;
    }
    Tools::new()
        .execute("test", "request", &params, &server.base)
        .await
}

#[tokio::test]
async fn https_trusts_relative_ca_file() {
    let server = fixture(false, false).await;
    let result = request(&server, Some(json!({"caFile":"ca.pem"})))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result["status"], 200);
    assert_eq!(result["body"], json!({"ok":true}));
}

#[tokio::test]
async fn https_rejects_untrusted_server_by_default() {
    let server = fixture(false, false).await;
    assert!(request(&server, None).await.is_err());
}

#[tokio::test]
async fn https_rejects_wrong_ca() {
    let server = fixture(false, false).await;
    assert!(request(&server, Some(json!({"caFile":"wrong-ca.pem"})))
        .await
        .is_err());
}

#[tokio::test]
async fn https_verifies_hostname_with_custom_ca() {
    let server = fixture_with_names(false, false, &["localhost"]).await;
    let result = Tools::new().execute("test", "request", &json!({"url":format!("https://127.0.0.1:{}/", server.address.port()), "method":"GET", "tls":{"caFile":"ca.pem"}, "timeoutMs":2000}), &server.base).await;
    assert_eq!(
        result.unwrap_err().to_string(),
        "transport_error: HTTP request failed"
    );
}

#[tokio::test]
async fn https_sends_configured_client_identity() {
    let server = fixture(false, true).await;
    let result = request(
        &server,
        Some(json!({"caFile":"ca.pem", "certFile":"client.pem", "keyFile":"client-key.pem"})),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(result["status"], 200);
}

#[tokio::test]
async fn wss_trusts_ca_and_observes_echo() {
    assert_wss_echo(false).await;
}

#[tokio::test]
async fn wss_sends_configured_client_identity() {
    assert_wss_echo(true).await;
}

async fn assert_wss_echo(mutual: bool) {
    let server = fixture(true, mutual).await;
    let options = if mutual {
        json!({"caFile":"ca.pem", "certFile":"client.pem", "keyFile":"client-key.pem"})
    } else {
        json!({"caFile":"ca.pem"})
    };
    let mut tools = Tools::new();
    tools.execute("test", "connect", &json!({"adapter":"websocket", "session":"secure", "url":format!("wss://127.0.0.1:{}/",server.address.port()), "tls":options, "timeoutMs":2000}), &server.base).await.unwrap();
    tools
        .execute(
            "test",
            "observe",
            &json!({"operation":"start", "name":"echo", "session":"secure"}),
            &server.base,
        )
        .await
        .unwrap();
    tools
        .execute(
            "test",
            "send",
            &json!({"session":"secure", "json":{"ready":true}}),
            &server.base,
        )
        .await
        .unwrap();
    let result = tools
        .execute(
            "test",
            "observe",
            &json!({"operation":"read", "name":"echo", "withinMs":2000, "match":{"/json/ready":true}}),
            &server.base,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result["count"], 1);
    assert_eq!(result["messages"][0]["json"], json!({"ready":true}));
    tools.close_all().await;
}

#[tokio::test]
async fn wss_rejects_untrusted_server_by_default() {
    let server = fixture(true, false).await;
    let mut tools = Tools::new();
    assert!(tools.execute("test", "connect", &json!({"adapter":"websocket", "session":"secure", "url":format!("wss://127.0.0.1:{}/",server.address.port()), "timeoutMs":2000}), &server.base).await.is_err());
    tools.close_all().await;
}

#[tokio::test]
async fn wss_rejects_wrong_ca() {
    let server = fixture(true, false).await;
    let mut tools = Tools::new();
    assert!(tools.execute("test", "connect", &json!({"adapter":"websocket", "session":"secure", "url":format!("wss://127.0.0.1:{}/",server.address.port()), "tls":{"caFile":"wrong-ca.pem"}, "timeoutMs":2000}), &server.base).await.is_err());
    tools.close_all().await;
}

#[test]
fn tls_requires_paired_nonempty_paths_and_rejects_unknown_options() {
    for options in [
        json!({"certFile":"client.pem"}),
        json!({"keyFile":"client.pem"}),
        json!({"caFile":""}),
        json!({"caFile":false}),
        json!({"insecure":true}),
        json!(false),
    ] {
        assert!(tls::validate(Some(&options)).is_err(), "{options}");
    }
    assert!(tls::validate(None).is_ok());
    assert!(tls::validate(Some(&json!({}))).is_ok());
}

#[test]
fn tls_file_errors_do_not_expose_paths_or_private_material() {
    let options = json!({"caFile":"secret-sensitive-path.pem"});
    let native = tls::rustls_config(Some(&options), Path::new("."))
        .err()
        .unwrap()
        .to_string();
    let http = tls::http_client(Some(&options), Path::new("."))
        .err()
        .unwrap()
        .to_string();
    for error in [native, http] {
        assert!(!error.contains("secret-sensitive-path"));
        assert!(error.contains("TLS"));
    }
}
