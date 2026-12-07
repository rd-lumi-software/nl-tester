use super::*;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::{timeout, Duration};

async fn packet<S: tokio::io::AsyncRead + Unpin>(stream: &mut S) -> (u8, Vec<u8>) {
    let header = stream.read_u8().await.unwrap();
    let mut len = 0usize;
    let mut multiplier = 1;
    loop {
        let byte = stream.read_u8().await.unwrap();
        len += usize::from(byte & 127) * multiplier;
        if byte & 128 == 0 {
            break;
        }
        multiplier *= 128;
    }
    let mut body = vec![0; len];
    stream.read_exact(&mut body).await.unwrap();
    (header, body)
}

#[tokio::test]
async fn receives_binary_metadata_and_marks_disconnect_as_coverage_gap() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (go, ready) = tokio::sync::oneshot::channel();
    let (close, closed) = tokio::sync::oneshot::channel();
    let broker = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        packet(&mut stream).await;
        stream.write_all(&[0x20, 2, 0, 0]).await.unwrap();
        ready.await.unwrap();
        stream
            .write_all(b"\x31\x10\0\x0cfixture/data\0\xff")
            .await
            .unwrap();
        closed.await.unwrap();
    });
    let buffer = buffer();
    let cursor = buffer.mark().unwrap();
    let mut transport = connect(
        &json!({"url":format!("mqtt://{address}")}),
        std::path::Path::new("."),
        buffer.clone(),
    )
    .await
    .unwrap();
    go.send(()).unwrap();
    let messages = timeout(Duration::from_secs(2), async {
        loop {
            let items = buffer.snapshot(cursor, None).unwrap();
            if !items.is_empty() {
                break items;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(messages[0]["base64"], "AP8=");
    assert_eq!(
        messages[0]["metadata"],
        json!({"adapter":"mqtt","topic":"fixture/data","qos":0,"retain":true,"dup":false})
    );
    close.send(()).unwrap();
    broker.await.unwrap();
    timeout(Duration::from_secs(2), async {
        while buffer.snapshot(cursor, None).is_ok() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(transport
        .send(&json!({"topic":"fixture/data","text":"x"}), 1000)
        .await
        .is_err());
    transport.close().await.unwrap();
}

#[tokio::test]
async fn drop_closes_owned_background_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let broker = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        packet(&mut stream).await;
        stream.write_all(&[0x20, 2, 0, 0]).await.unwrap();
        let mut byte = [0];
        assert_eq!(
            timeout(Duration::from_secs(2), stream.read(&mut byte))
                .await
                .unwrap()
                .unwrap(),
            0
        );
    });
    let transport = connect(
        &json!({"url":format!("mqtt://{address}")}),
        std::path::Path::new("."),
        buffer(),
    )
    .await
    .unwrap();
    drop(transport);
    broker.await.unwrap();
}

fn buffer() -> super::super::buffer::SharedBuffer {
    super::super::buffer::SharedBuffer::new(100, 1_000_000)
}

#[tokio::test]
async fn configured_buffer_accepts_publish_larger_than_rumqtt_default_packet_limit() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let broker = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        packet(&mut stream).await;
        stream.write_all(&[0x20, 2, 0, 0]).await.unwrap();
        let (header, body) = packet(&mut stream).await;
        assert_eq!(header, 0x30);
        assert_eq!(body.len(), 20_014);
        assert!(body[14..].iter().all(|b| *b == b'x'));
        stream.write_all(&[0x30, 0xae, 0x9c, 0x01]).await.unwrap();
        stream.write_all(&body).await.unwrap();
        assert_eq!(packet(&mut stream).await.0, 0xe0);
    });
    let buffer = buffer();
    let cursor = buffer.mark().unwrap();
    let mut transport = connect(
        &json!({"url":format!("mqtt://{address}"),"buffer":{"maxBytes":65536}}),
        std::path::Path::new("."),
        buffer.clone(),
    )
    .await
    .unwrap();
    transport
        .send(
            &json!({"topic":"fixture/data","text":"x".repeat(20_000)}),
            1000,
        )
        .await
        .unwrap();
    let messages = timeout(Duration::from_secs(2), async {
        loop {
            let messages = buffer.snapshot(cursor, None).unwrap();
            if !messages.is_empty() {
                break messages;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(messages[0]["text"].as_str().unwrap().len(), 20_000);
    transport.close().await.unwrap();
    broker.await.unwrap();
}

#[tokio::test]
async fn loopback_connect_waits_for_suback_and_publishes_exact_bytes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let broker = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let (header, connect) = packet(&mut stream).await;
        assert_eq!(header, 0x10);
        assert_eq!(&connect[8..10], &[0, 0]);
        stream.write_all(&[0x20, 2, 0, 0]).await.unwrap();
        let (header, subscription) = packet(&mut stream).await;
        assert_eq!(header, 0x82);
        tokio::time::sleep(Duration::from_millis(40)).await;
        stream
            .write_all(&[0x90, 3, subscription[0], subscription[1], 0])
            .await
            .unwrap();
        let (header, publish) = packet(&mut stream).await;
        assert_eq!(header, 0x31); // retain, QoS 0
        assert_eq!(&publish, b"\0\x0cfixture/data\0\xff\x10");
        assert_eq!(packet(&mut stream).await.0, 0xe0);
    });
    let params = json!({"url":format!("mqtt://{address}"),"subscriptions":["fixture/+"],"keepAliveSecs":0,"timeoutMs":2000});
    let start = std::time::Instant::now();
    let mut transport = connect(&params, std::path::Path::new("."), buffer())
        .await
        .unwrap();
    assert!(start.elapsed() >= Duration::from_millis(40));
    transport
        .send(
            &json!({"topic":"fixture/data","base64":"AP8Q","retain":true}),
            1000,
        )
        .await
        .unwrap();
    transport.close().await.unwrap();
    timeout(Duration::from_secs(2), broker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn rejected_suback_and_missing_suback_fail_connect() {
    for reject in [true, false] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let broker = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            packet(&mut stream).await;
            stream.write_all(&[0x20, 2, 0, 0]).await.unwrap();
            let (_, subscription) = packet(&mut stream).await;
            if reject {
                stream
                    .write_all(&[0x90, 3, subscription[0], subscription[1], 128])
                    .await
                    .unwrap();
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        });
        let params = json!({"url":format!("mqtt://{address}"),"subscriptions":["fixture/#"],"timeoutMs":150});
        let result = connect(&params, std::path::Path::new("."), buffer()).await;
        assert!(result.is_err());
        let error = result.err().unwrap().to_string();
        assert!(
            error.contains(if reject {
                "subscription rejected"
            } else {
                "timed out"
            }),
            "{error}"
        );
        broker.abort();
    }
}

#[tokio::test]
async fn invalid_mqtt_options_fail_before_network_connection() {
    for (extra, expected) in [
        (json!({"qos":3}), "qos must"),
        (
            json!({"subscriptions":["bad/#/filter"]}),
            "subscription filter",
        ),
        (json!({"subscriptions":[""]}), "subscription filter"),
        (json!({"keepAliveSecs":70000}), "keepAliveSecs must"),
    ] {
        let mut params = json!({"url":"mqtt://127.0.0.1:1"});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let error = connect(&params, std::path::Path::new("."), buffer())
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[tokio::test]
async fn mqtts_accepts_fixture_ca_and_rejects_untrusted_ca_without_leaking_credentials() {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use std::sync::Arc;
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(certificate.serialize_der().unwrap())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                certificate.serialize_private_key_der(),
            )),
        )
        .unwrap();
    let ca_file = std::env::temp_dir().join(format!(
        "lumi-mqtt-ca-{}-{}.pem",
        std::process::id(),
        super::NEXT_CLIENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&ca_file, certificate.serialize_pem().unwrap()).unwrap();
    for trusted in [true, false] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config.clone()));
        let broker = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let accepted = acceptor.accept(stream).await;
            if !trusted {
                assert!(accepted.is_err());
                return;
            }
            let mut stream = accepted.unwrap();
            assert_eq!(packet(&mut stream).await.0, 0x10);
            stream.write_all(&[0x20, 2, 0, 0]).await.unwrap();
            assert_eq!(packet(&mut stream).await.0, 0xe0);
        });
        let mut params = json!({"url":format!("mqtts://localhost:{}",address.port()),"username":"private-user","password":"private-password","timeoutMs":3000});
        if trusted {
            params["tls"] = json!({"caFile":ca_file.to_str().unwrap()});
        }
        let result = connect(&params, std::path::Path::new("."), buffer()).await;
        if trusted {
            result.unwrap().close().await.unwrap();
        } else {
            let error = result
                .err()
                .expect("untrusted TLS certificate must fail")
                .to_string();
            assert!(!error.contains("private-user") && !error.contains("private-password"));
        }
        timeout(Duration::from_secs(5), broker)
            .await
            .unwrap()
            .unwrap();
    }
    std::fs::remove_file(ca_file).unwrap();
}
