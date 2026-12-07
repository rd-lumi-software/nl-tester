#[cfg(test)]
#[path = "mqtt_tests.rs"]
mod tests;

use super::buffer::SharedBuffer;
use anyhow::{anyhow, bail, Result};
use rumqttc::{
    AsyncClient, Event, MqttOptions, Outgoing, Packet, QoS, SubscribeFilter, SubscribeReasonCode,
};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{task::JoinHandle, time::timeout};

static NEXT_CLIENT: AtomicU64 = AtomicU64::new(1);

fn string<'a>(params: &'a Value, name: &str) -> Result<Option<&'a str>> {
    params
        .get(name)
        .map(|v| {
            v.as_str()
                .ok_or_else(|| anyhow!("MQTT {name} must be a string"))
        })
        .transpose()
}

fn qos(params: &Value, default: QoS) -> Result<QoS> {
    match params.get("qos") {
        None => Ok(default),
        Some(v) => match v.as_u64() {
            Some(0) => Ok(QoS::AtMostOnce),
            Some(1) => Ok(QoS::AtLeastOnce),
            Some(2) => Ok(QoS::ExactlyOnce),
            _ => bail!("MQTT qos must be 0, 1, or 2"),
        },
    }
}

fn valid_string(value: &str) -> bool {
    value.len() <= u16::MAX as usize && !value.contains('\0')
}

fn record(buffer: &SharedBuffer, publish: rumqttc::Publish) {
    buffer.record(
        publish.payload.to_vec(),
        json!({
            "adapter":"mqtt", "topic":publish.topic, "qos":publish.qos as u8,
            "retain":publish.retain, "dup":publish.dup
        }),
    );
}

pub(super) async fn connect(
    params: &Value,
    base: &Path,
    buffer: SharedBuffer,
) -> Result<Box<dyn super::Transport>> {
    let raw_url = string(params, "url")?.ok_or_else(|| anyhow!("MQTT url is required"))?;
    let url = reqwest::Url::parse(raw_url).map_err(|_| anyhow!("invalid MQTT url"))?;
    let secure = match url.scheme() {
        "mqtts" => true,
        "mqtt" => false,
        _ => bail!("MQTT url must use mqtts:// or explicit mqtt://"),
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
    {
        bail!("MQTT url must contain only scheme, host, and port; use explicit credential fields");
    }
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("MQTT url requires a host"))?
        .trim_start_matches('[')
        .trim_end_matches(']');
    let default_qos = qos(params, QoS::AtMostOnce)?;
    let subscriptions = match params.get("subscriptions") {
        None => Vec::new(),
        Some(value) => {
            let items = value
                .as_array()
                .ok_or_else(|| anyhow!("MQTT subscriptions must be an array"))?;
            let mut filters = Vec::with_capacity(items.len());
            for value in items {
                let filter = value
                    .as_str()
                    .ok_or_else(|| anyhow!("MQTT subscription must be a string"))?;
                if !valid_string(filter) || !rumqttc::valid_filter(filter) {
                    bail!("invalid MQTT subscription filter");
                }
                filters.push(SubscribeFilter::new(filter.to_owned(), default_qos));
            }
            filters
        }
    };
    let keep_alive = params
        .get("keepAliveSecs")
        .map(|v| {
            v.as_u64()
                .ok_or_else(|| anyhow!("MQTT keepAliveSecs must be an integer"))
        })
        .transpose()?
        .unwrap_or(30);
    if keep_alive > u16::MAX as u64 {
        bail!("MQTT keepAliveSecs must be between 0 and 65535");
    }
    let timeout_ms = super::millis(params, "timeoutMs", 10_000)?;
    let generated_id = format!(
        "lumi-{}-{}",
        std::process::id(),
        NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)
    );
    let client_id = string(params, "clientId")?.unwrap_or(&generated_id);
    if client_id.is_empty() || !valid_string(client_id) {
        bail!("invalid MQTT clientId");
    }
    let username = string(params, "username")?;
    let password = string(params, "password")?;
    if password.is_some() && username.is_none() {
        bail!("MQTT password requires username");
    }
    if username.is_some_and(|v| !valid_string(v)) || password.is_some_and(|v| !valid_string(v)) {
        bail!("invalid MQTT credentials");
    }
    let mut options = MqttOptions::new(
        client_id,
        host,
        url.port().unwrap_or(if secure { 8883 } else { 1883 }),
    );
    options.set_keep_alive(Duration::from_secs(keep_alive));
    // rumqttc defaults to 10 KiB, below the declared session buffer limit.
    // Leave room for the maximum topic, QoS packet identifier, and fixed header.
    let payload_limit = params["buffer"]["maxBytes"].as_u64().unwrap_or(8_388_608);
    if !(1..=268_435_456).contains(&payload_limit) {
        bail!("MQTT buffer maxBytes is out of range");
    }
    let packet_limit = payload_limit as usize + 65_544;
    options.set_max_packet_size(packet_limit, packet_limit);
    if let Some(username) = username {
        options.set_credentials(username, password.unwrap_or(""));
    }
    if secure {
        options.set_transport(rumqttc::Transport::tls_with_config(
            rumqttc::TlsConfiguration::Rustls(super::tls::rustls_config(params.get("tls"), base)?),
        ));
    } else if params.get("tls").is_some() {
        bail!("MQTT tls options require mqtts://");
    }
    let (client, mut eventloop) = AsyncClient::new(options, 32);
    let subscription_count = subscriptions.len();
    timeout(Duration::from_millis(timeout_ms), async {
        match eventloop
            .poll()
            .await
            .map_err(|_| anyhow!("MQTT connection failed"))?
        {
            Event::Incoming(Packet::ConnAck(ack))
                if ack.code == rumqttc::ConnectReturnCode::Success => {}
            _ => bail!("MQTT connection rejected"),
        }
        if subscription_count > 0 {
            client
                .subscribe_many(subscriptions)
                .await
                .map_err(|_| anyhow!("MQTT subscription enqueue failed"))?;
            let mut subscription_id = None;
            loop {
                match eventloop
                    .poll()
                    .await
                    .map_err(|_| anyhow!("MQTT connection failed during subscription"))?
                {
                    Event::Outgoing(Outgoing::Subscribe(id)) => subscription_id = Some(id),
                    Event::Incoming(Packet::SubAck(ack)) => {
                        if subscription_id != Some(ack.pkid)
                            || ack.return_codes.len() != subscription_count
                        {
                            bail!("invalid MQTT subscription acknowledgement");
                        }
                        if ack
                            .return_codes
                            .iter()
                            .any(|code| matches!(code, SubscribeReasonCode::Failure))
                        {
                            bail!("MQTT subscription rejected");
                        }
                        break;
                    }
                    Event::Incoming(Packet::Publish(publish)) => record(&buffer, publish),
                    Event::Incoming(Packet::Disconnect) => {
                        bail!("MQTT disconnected during subscription")
                    }
                    _ => {}
                }
            }
        }
        Ok::<(), anyhow::Error>(())
    })
    .await
    .map_err(|_| anyhow!("MQTT connect timed out"))??;
    let receive_buffer = buffer.clone();
    let task = tokio::spawn(async move {
        loop {
            match eventloop.poll().await {
                Ok(Event::Incoming(Packet::Publish(publish))) => record(&receive_buffer, publish),
                Ok(Event::Outgoing(Outgoing::Disconnect) | Event::Incoming(Packet::Disconnect)) => {
                    receive_buffer.fail("MQTT disconnected");
                    break;
                }
                Err(_) => {
                    // Stop on the first gap. Polling again would silently reconnect.
                    receive_buffer.fail("MQTT receive connection failed");
                    break;
                }
                _ => {}
            }
        }
    });
    Ok(Box::new(Mqtt {
        client,
        task: Some(task),
        buffer,
        default_qos,
    }))
}

struct Mqtt {
    client: AsyncClient,
    task: Option<JoinHandle<()>>,
    buffer: SharedBuffer,
    default_qos: QoS,
}

#[async_trait::async_trait]
impl super::Transport for Mqtt {
    async fn send(&self, params: &Value, timeout_ms: u64) -> Result<()> {
        if self.task.as_ref().map_or(true, JoinHandle::is_finished) {
            bail!("MQTT session is disconnected");
        }
        let topic = string(params, "topic")?.ok_or_else(|| anyhow!("MQTT send requires topic"))?;
        if topic.is_empty() || !valid_string(topic) || !rumqttc::valid_topic(topic) {
            bail!("invalid MQTT publish topic");
        }
        let qos = qos(params, self.default_qos)?;
        let retain = params
            .get("retain")
            .map(|v| {
                v.as_bool()
                    .ok_or_else(|| anyhow!("MQTT retain must be a boolean"))
            })
            .transpose()?
            .unwrap_or(false);
        let bytes = super::payload(params)?;
        // Success means accepted by the bounded client queue, not PUBACK/PUBCOMP,
        // subscriber delivery, or an application acknowledgement.
        timeout(
            Duration::from_millis(timeout_ms),
            self.client.publish(topic, qos, retain, bytes),
        )
        .await
        .map_err(|_| anyhow!("MQTT send timed out"))?
        .map_err(|_| anyhow!("MQTT publish enqueue failed"))
    }

    async fn close(&mut self) -> Result<()> {
        let Some(task) = self.task.as_mut() else {
            return Ok(());
        };
        let result = timeout(Duration::from_secs(1), async {
            if !task.is_finished() {
                self.client
                    .disconnect()
                    .await
                    .map_err(|_| anyhow!("MQTT disconnect enqueue failed"))?;
            }
            (&mut *task)
                .await
                .map_err(|_| anyhow!("MQTT receive task failed"))?;
            Ok(())
        })
        .await;
        self.buffer.fail("MQTT disconnected");
        if let Some(task) = self.task.take() {
            task.abort();
        }
        result.map_err(|_| anyhow!("MQTT disconnect timed out"))?
    }
}

impl Drop for Mqtt {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            self.buffer.fail("MQTT session dropped");
        }
    }
}
