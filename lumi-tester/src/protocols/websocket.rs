use super::{buffer::SharedBuffer, millis, payload, text, tls, Transport};
use anyhow::{ensure, Result};
use async_trait::async_trait;
use futures_util::{stream::SplitSink, SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc};
use tokio::{
    net::TcpStream,
    sync::Mutex,
    task::JoinHandle,
    time::{timeout, Duration},
};
use tokio_tungstenite::{
    connect_async_tls_with_config,
    tungstenite::{
        client::IntoClientRequest,
        http::{HeaderName, HeaderValue},
        Message,
    },
    Connector, MaybeTlsStream, WebSocketStream,
};

type Writer = SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>;
struct WebSocket {
    writer: Arc<Mutex<Writer>>,
    reader: JoinHandle<()>,
    buffer: SharedBuffer,
}
impl Drop for WebSocket {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

pub(super) async fn connect(
    params: &Value,
    base: &Path,
    buffer: SharedBuffer,
) -> Result<Box<dyn Transport>> {
    let url = reqwest::Url::parse(text(params, "url")?)
        .map_err(|_| anyhow::anyhow!("invalid WebSocket URL"))?;
    ensure!(
        ["ws", "wss"].contains(&url.scheme()),
        "WebSocket adapter requires WS or WSS"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "use headers for WebSocket authentication"
    );
    let connector = if url.scheme() == "wss" {
        Some(Connector::Rustls(tls::rustls_config(
            params.get("tls"),
            base,
        )?))
    } else {
        ensure!(params.get("tls").is_none(), "TLS settings require WSS");
        None
    };
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| anyhow::anyhow!("invalid WebSocket request"))?;
    if let Some(headers) = params.get("headers").and_then(Value::as_object) {
        for (key, value) in headers {
            let key = HeaderName::from_bytes(key.as_bytes())
                .map_err(|_| anyhow::anyhow!("invalid header name"))?;
            let value = HeaderValue::from_str(value.as_str().unwrap())
                .map_err(|_| anyhow::anyhow!("invalid header value"))?;
            request.headers_mut().insert(key, value);
        }
    }
    let max = params["buffer"]["maxBytes"].as_u64().unwrap_or(8_388_608) as usize;
    let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig {
        max_message_size: Some(max),
        max_frame_size: Some(max),
        ..Default::default()
    };
    let (stream, _) = timeout(
        Duration::from_millis(millis(params, "timeoutMs", 10_000)?),
        connect_async_tls_with_config(request, Some(config), false, connector),
    )
    .await
    .map_err(|_| anyhow::anyhow!("transport_error: WebSocket connect timeout"))?
    .map_err(|_| anyhow::anyhow!("transport_error: WebSocket connect failed"))?;
    let (writer, mut incoming) = stream.split();
    let writer = Arc::new(Mutex::new(writer));
    let reader_buffer = buffer.clone();
    let reader_writer = writer.clone();
    let reader = tokio::spawn(async move {
        loop {
            match incoming.next().await {
                Some(Ok(Message::Text(text))) => reader_buffer.record(
                    text.into_bytes(),
                    json!({"adapter":"websocket","kind":"text"}),
                ),
                Some(Ok(Message::Binary(bytes))) => {
                    reader_buffer.record(bytes, json!({"adapter":"websocket","kind":"binary"}))
                }
                Some(Ok(Message::Ping(_))) => {
                    // Flush tungstenite's queued Pong even while the test is doing other work.
                    if !matches!(
                        timeout(Duration::from_secs(2), async {
                            reader_writer.lock().await.flush().await
                        })
                        .await,
                        Ok(Ok(()))
                    ) {
                        reader_buffer.fail("WebSocket pong failed");
                        break;
                    }
                }
                Some(Ok(Message::Pong(_) | Message::Frame(_))) => {}
                Some(Ok(Message::Close(_))) => {
                    reader_buffer.fail("WebSocket closed");
                    let _ = timeout(Duration::from_secs(1), async {
                        reader_writer.lock().await.flush().await
                    })
                    .await;
                    break;
                }
                _ => {
                    reader_buffer.fail("WebSocket connection failed");
                    break;
                }
            }
        }
    });
    Ok(Box::new(WebSocket {
        writer,
        reader,
        buffer,
    }))
}

#[async_trait]
impl Transport for WebSocket {
    async fn send(&self, params: &Value, timeout_ms: u64) -> Result<()> {
        ensure!(
            params.get("topic").is_none()
                && params.get("qos").is_none()
                && params.get("retain").is_none(),
            "topic/qos/retain require MQTT"
        );
        let bytes = payload(params)?;
        let message = if params.get("base64").is_some() {
            Message::Binary(bytes)
        } else {
            Message::Text(
                String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("invalid text payload"))?,
            )
        };
        timeout(Duration::from_millis(timeout_ms), async {
            self.writer.lock().await.send(message).await
        })
        .await
        .map_err(|_| anyhow::anyhow!("transport_error: WebSocket send timeout"))?
        .map_err(|_| anyhow::anyhow!("transport_error: WebSocket send failed"))?;
        Ok(())
    }
    async fn close(&mut self) -> Result<()> {
        self.reader.abort();
        let _ = (&mut self.reader).await;
        self.buffer.fail("WebSocket disconnected");
        self.writer
            .lock()
            .await
            .close()
            .await
            .map_err(|_| anyhow::anyhow!("transport_error: WebSocket close failed"))
    }
}
