//! Generic execution tools. Adapters know transports; files own application contracts.
mod buffer;
mod mqtt;
mod tls;
mod websocket;

use anyhow::{bail, ensure, Context, Result};
use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD, Engine};
use buffer::{Cursor, SharedBuffer};
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path};
use tokio::time::{timeout, timeout_at, Duration, Instant};

pub const COMMANDS: &[&str] = &[
    "request",
    "connect",
    "disconnect",
    "send",
    "observe",
    "delay",
    "timer",
    "assertValue",
];
pub fn is_command(name: &str) -> bool {
    COMMANDS.contains(&name)
}

#[async_trait]
pub(super) trait Transport: Send + Sync {
    async fn send(&self, params: &Value, timeout_ms: u64) -> Result<()>;
    async fn close(&mut self) -> Result<()>;
}

struct Connection {
    transport: Box<dyn Transport>,
    buffer: SharedBuffer,
}
struct Observation {
    session: String,
    buffer: SharedBuffer,
    cursor: Cursor,
}
type Key = (String, String);

pub struct Tools {
    connections: HashMap<Key, Connection>,
    observers: HashMap<Key, Observation>,
    timers: HashMap<Key, Instant>,
    epoch: Instant,
}

impl Default for Tools {
    fn default() -> Self {
        Self::new()
    }
}
impl Tools {
    pub fn new() -> Self {
        Self {
            connections: HashMap::new(),
            observers: HashMap::new(),
            timers: HashMap::new(),
            epoch: Instant::now(),
        }
    }

    pub async fn execute(
        &mut self,
        owner: &str,
        command: &str,
        params: &Value,
        base: &Path,
    ) -> Result<Option<Value>> {
        validate(command, params)?;
        // Offline validation accepts templates; execution requires concrete tool
        // configuration. Values inside payloads/match predicates remain literal data.
        for key in ["headers", "tls", "buffer", "match"] {
            if let Some(value) = params.get(key) {
                ensure!(value.is_object(), "{key} must resolve to a map");
            }
        }
        for key in ["subscriptions", "expectedStatus"] {
            if let Some(value) = params.get(key) {
                ensure!(value.is_array(), "{key} must resolve to an array");
            }
        }
        if ["timer", "observe"].contains(&command) {
            ensure!(
                ["start", "read", "stop"].contains(&text(params, "operation")?),
                "invalid tool operation"
            );
        }
        if command == "request" && params.get("adapter").is_some() {
            ensure!(
                params["adapter"] == "http",
                "request adapter must resolve to http"
            );
        }
        let duration = millis(params, "timeoutMs", 10_000)?;
        match command {
            "request" => Ok(Some(
                timeout(Duration::from_millis(duration), request(params, base))
                    .await
                    .map_err(|_| anyhow::anyhow!("transport_error: HTTP timeout"))??,
            )),
            "delay" => {
                let ms = params
                    .as_u64()
                    .or_else(|| params["ms"].as_u64())
                    .context("delay requires integer milliseconds")?;
                ensure!(ms <= 86_400_000, "delay exceeds one day");
                tokio::time::sleep(Duration::from_millis(ms)).await;
                Ok(None)
            }
            "connect" => {
                let session = text(params, "session")?;
                let key = (owner.into(), session.into());
                ensure!(
                    !self.connections.contains_key(&key),
                    "transport_error: session already open"
                );
                let buffer = SharedBuffer::with_epoch(
                    limit(&params["buffer"], "maxMessages", 4096, 1_000_000)?,
                    limit(&params["buffer"], "maxBytes", 8_388_608, 268_435_456)?,
                    self.epoch,
                );
                let adapter = text(params, "adapter")?;
                let transport = match adapter {
                    "websocket" => websocket::connect(params, base, buffer.clone()).await?,
                    "mqtt" => mqtt::connect(params, base, buffer.clone()).await?,
                    _ => bail!("unsupported transport adapter"),
                };
                self.connections
                    .insert(key, Connection { transport, buffer });
                Ok(Some(
                    json!({"session":session,"adapter":adapter,"ready":true}),
                ))
            }
            "send" => {
                let connection = self
                    .connections
                    .get(&(owner.into(), text(params, "session")?.into()))
                    .context("transport_error: session is not open")?;
                // A failed connection must not silently accept a queued send.
                connection.buffer.mark()?;
                connection.transport.send(params, duration).await?;
                Ok(None)
            }
            "disconnect" => {
                let session = text(params, "session")?;
                let mut connection = self
                    .connections
                    .remove(&(owner.into(), session.into()))
                    .context("transport_error: session is not open")?;
                connection.buffer.fail("session disconnected");
                self.observers
                    .retain(|(o, _), v| o != owner || v.session != session);
                timeout(
                    Duration::from_millis(duration),
                    connection.transport.close(),
                )
                .await
                .map_err(|_| anyhow::anyhow!("transport_error: disconnect timeout"))??;
                Ok(None)
            }
            "observe" => self.observe(owner, params).await.map(Some),
            "timer" => {
                let key = (owner.into(), text(params, "name")?.into());
                match text(params, "operation")? {
                    "start" => {
                        ensure!(!self.timers.contains_key(&key), "timer already running");
                        self.timers.insert(key, Instant::now());
                        Ok(Some(json!({"elapsedMs":0.0})))
                    }
                    operation => {
                        let started = *self.timers.get(&key).context("timer is not running")?;
                        let value = json!({"elapsedMs":started.elapsed().as_secs_f64()*1000.0});
                        if operation == "stop" {
                            self.timers.remove(&key);
                        }
                        Ok(Some(value))
                    }
                }
            }
            "assertValue" => {
                assert_value(params)?;
                Ok(None)
            }
            _ => bail!("unknown protocol tool"),
        }
    }

    async fn observe(&mut self, owner: &str, params: &Value) -> Result<Value> {
        let key = (owner.into(), text(params, "name")?.into());
        match text(params, "operation")? {
            "start" => {
                ensure!(
                    !self.observers.contains_key(&key),
                    "observer already running"
                );
                let session = text(params, "session")?;
                let connection = self
                    .connections
                    .get(&(owner.into(), session.into()))
                    .context("transport_error: session is not open")?;
                let cursor = connection.buffer.mark()?;
                self.observers.insert(
                    key,
                    Observation {
                        session: session.into(),
                        buffer: connection.buffer.clone(),
                        cursor,
                    },
                );
                Ok(json!({"ready":true}))
            }
            "stop" => {
                let observation = self
                    .observers
                    .remove(&key)
                    .context("observer is not running")?;
                let items = observation.buffer.snapshot(observation.cursor, None)?;
                Ok(json!({"count":items.len(),"messages":items}))
            }
            _ => {
                let observation = self
                    .observers
                    .get(&key)
                    .context("observer is not running")?;
                let deadline = params
                    .get("withinMs")
                    .map(|_| millis(params, "withinMs", 10_000))
                    .transpose()?
                    .map(|ms| observation.cursor.at + Duration::from_millis(ms));
                loop {
                    let notified = observation.buffer.changed.notified();
                    let items: Vec<_> = observation
                        .buffer
                        .snapshot(observation.cursor, deadline)?
                        .into_iter()
                        .filter(|message| {
                            params.get("match").and_then(Value::as_object).map_or(
                                true,
                                |expected| {
                                    expected.iter().all(|(pointer, value)| {
                                        message.pointer(pointer) == Some(value)
                                    })
                                },
                            )
                        })
                        .collect();
                    if !items.is_empty() || deadline.is_none() {
                        return Ok(json!({"count":items.len(),"messages":items}));
                    }
                    let deadline = deadline.unwrap();
                    ensure!(
                        Instant::now() < deadline,
                        "observation_timeout: no matching message within window"
                    );
                    let _ = timeout_at(deadline, notified).await;
                }
            }
        }
    }

    pub async fn close_all(&mut self) -> Vec<String> {
        self.observers.clear();
        self.timers.clear();
        let mut errors = vec![];
        for (_, mut connection) in self.connections.drain() {
            match timeout(Duration::from_secs(2), connection.transport.close()).await {
                Ok(Ok(())) => {}
                _ => errors.push("transport_error: connection cleanup failed".into()),
            }
        }
        errors
    }
}

fn templated(value: &Value) -> bool {
    value.as_str().is_some_and(|s| s.contains("${"))
}

/// Validation is also used offline, before interpolation or opening connections.
pub fn validate(command: &str, params: &Value) -> Result<()> {
    ensure!(is_command(command), "unknown protocol tool");
    if command == "delay" && (params.is_u64() || templated(params)) {
        if let Some(ms) = params.as_u64() {
            ensure!(ms <= 86_400_000, "delay exceeds one day");
        }
        return Ok(());
    }
    let object = params
        .as_object()
        .context("tool parameters must be a map")?;
    let (allowed, required): (&[&str], &[&str]) = match command {
        "request" => (
            &[
                "adapter",
                "url",
                "method",
                "headers",
                "body",
                "tls",
                "timeoutMs",
                "saveAs",
                "expectedStatus",
                "maxBytes",
            ],
            &["url", "method"],
        ),
        "connect" => (
            &[
                "adapter",
                "session",
                "url",
                "headers",
                "tls",
                "timeoutMs",
                "buffer",
                "clientId",
                "username",
                "password",
                "subscriptions",
                "qos",
                "keepAliveSecs",
                "saveAs",
            ],
            &["adapter", "session", "url"],
        ),
        "disconnect" => (&["session", "timeoutMs"], &["session"]),
        "send" => (
            &[
                "session",
                "text",
                "json",
                "base64",
                "topic",
                "qos",
                "retain",
                "timeoutMs",
            ],
            &["session"],
        ),
        "observe" => (
            &[
                "operation",
                "name",
                "session",
                "withinMs",
                "match",
                "saveAs",
            ],
            &["operation", "name"],
        ),
        "timer" => (&["operation", "name", "saveAs"], &["operation", "name"]),
        "delay" => (&["ms"], &["ms"]),
        _ => (
            &["actual", "equals", "contains", "regex", "min", "max"],
            &["actual"],
        ),
    };
    for key in object.keys() {
        ensure!(
            allowed.contains(&key.as_str()),
            "unknown {command} field: {key}"
        );
    }
    for key in required {
        ensure!(object.contains_key(*key), "missing {command}.{key}");
    }
    for key in [
        "session",
        "name",
        "url",
        "method",
        "adapter",
        "operation",
        "clientId",
        "topic",
        "saveAs",
    ] {
        if let Some(v) = object.get(key) {
            ensure!(
                v.as_str().is_some_and(|s| !s.is_empty()),
                "{key} must be a nonempty string"
            );
        }
    }
    for key in ["username", "password", "text", "base64"] {
        if let Some(v) = object.get(key) {
            ensure!(v.is_string(), "{key} must be a string");
        }
    }
    for key in ["timeoutMs", "withinMs"] {
        if let Some(v) = object.get(key) {
            if !templated(v) {
                millis(params, key, 10_000)?;
            }
        }
    }
    for key in ["qos"] {
        if let Some(v) = object.get(key) {
            ensure!(
                templated(v) || v.as_u64().is_some_and(|n| n <= 2),
                "qos must be 0, 1 or 2"
            );
        }
    }
    if let Some(v) = object.get("retain") {
        ensure!(templated(v) || v.is_boolean(), "retain must be boolean");
    }
    if let Some(v) = object.get("headers") {
        ensure!(
            templated(v)
                || v.as_object()
                    .is_some_and(|o| o.values().all(Value::is_string)),
            "headers must map strings to strings"
        );
    }
    if !params.get("tls").is_some_and(templated) {
        tls::validate(params.get("tls"))?;
    }
    if let Some(v) = object.get("buffer") {
        let buffer = v.as_object().context("buffer must be map")?;
        for key in buffer.keys() {
            ensure!(
                ["maxMessages", "maxBytes"].contains(&key.as_str()),
                "unknown buffer field"
            );
        }
        for (key, max) in [("maxMessages", 1_000_000), ("maxBytes", 268_435_456)] {
            if !v.get(key).is_some_and(templated) {
                limit(v, key, 1, max)?;
            }
        }
    }
    match command {
        "request" => {
            if !params.get("maxBytes").is_some_and(templated) {
                limit(params, "maxBytes", 16_777_216, 268_435_456)?;
            }
            if let Some(adapter) = params.get("adapter") {
                ensure!(
                    templated(adapter) || adapter == "http",
                    "request adapter must be http"
                );
            }
            if let Some(v) = params.get("expectedStatus") {
                ensure!(
                    templated(v)
                        || v.as_array().is_some_and(|a| !a.is_empty()
                            && a.iter()
                                .all(|n| n.as_u64().is_some_and(|n| (100..600).contains(&n)))),
                    "expectedStatus must be a nonempty status list"
                );
            }
        }
        "connect" => {
            if !templated(&params["adapter"]) {
                let adapter = text(params, "adapter")?;
                ensure!(
                    ["websocket", "mqtt"].contains(&adapter),
                    "unsupported transport adapter"
                );
                let incompatible: &[&str] = if adapter == "websocket" {
                    &[
                        "clientId",
                        "username",
                        "password",
                        "subscriptions",
                        "qos",
                        "keepAliveSecs",
                    ]
                } else {
                    &["headers"]
                };
                ensure!(
                    !incompatible.iter().any(|k| object.contains_key(*k)),
                    "option is unavailable for selected adapter"
                );
            }
            if let Some(v) = params.get("subscriptions") {
                ensure!(
                    templated(v) || v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
                    "subscriptions must be a string list"
                );
            }
        }
        "send" => {
            ensure!(
                ["text", "json", "base64"]
                    .iter()
                    .filter(|k| object.contains_key(**k))
                    .count()
                    == 1,
                "send needs exactly one of text/json/base64"
            );
        }
        "observe" | "timer" => {
            if !templated(&params["operation"]) {
                let operation = text(params, "operation")?;
                let valid = ["start", "read", "stop"].contains(&operation);
                ensure!(valid, "invalid tool operation");
                if command == "observe" && operation == "start" {
                    text(params, "session")?;
                }
                if command == "observe" && operation != "start" {
                    ensure!(
                        !object.contains_key("session"),
                        "session is selected by observe start"
                    );
                }
                if command == "observe" && operation != "read" {
                    ensure!(
                        !object.contains_key("withinMs") && !object.contains_key("match"),
                        "match/withinMs require observe read"
                    );
                }
            }
            if let Some(v) = params.get("match") {
                ensure!(
                    templated(v)
                        || v.as_object()
                            .is_some_and(|o| o.keys().all(|k| k.is_empty() || k.starts_with('/'))),
                    "match must map JSON pointers to values"
                );
            }
        }
        "delay" => {
            ensure!(
                templated(&params["ms"])
                    || params["ms"].as_u64().is_some_and(|ms| ms <= 86_400_000),
                "delay requires milliseconds within one day"
            );
        }
        "assertValue" => {
            ensure!(
                ["equals", "contains", "regex", "min", "max"]
                    .iter()
                    .any(|k| object.contains_key(*k)),
                "assertValue needs an explicit comparison"
            );
            for key in ["min", "max"] {
                if let Some(v) = params.get(key) {
                    ensure!(
                        templated(v) || v.as_f64().is_some(),
                        "comparison bound must be numeric"
                    );
                }
            }
            if let Some(v) = params.get("regex") {
                let pattern = v.as_str().context("regex must be string")?;
                if !templated(v) {
                    regex::Regex::new(pattern).context("invalid comparison regex")?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .with_context(|| format!("{key} must be a string"))
}
pub(super) fn millis(value: &Value, key: &str, default: u64) -> Result<u64> {
    let n = value
        .get(key)
        .map(|v| v.as_u64().context("timeout must be integer"))
        .transpose()?
        .unwrap_or(default);
    ensure!(
        (1..=86_400_000).contains(&n),
        "timeout must be between 1 and 86400000 milliseconds"
    );
    Ok(n)
}
fn limit(value: &Value, key: &str, default: usize, max: usize) -> Result<usize> {
    let n = value
        .get(key)
        .map(|v| v.as_u64().context("limit must be integer"))
        .transpose()?
        .unwrap_or(default as u64);
    ensure!(
        n > 0 && n <= max as u64,
        "buffer/body limit is out of range"
    );
    Ok(n as usize)
}
pub(super) fn payload(params: &Value) -> Result<Vec<u8>> {
    ensure!(
        ["text", "json", "base64"]
            .iter()
            .filter(|k| params.get(**k).is_some())
            .count()
            == 1,
        "exactly one payload encoding required"
    );
    if let Some(v) = params.get("json") {
        return Ok(serde_json::to_vec(v)?);
    }
    if let Some(v) = params.get("text") {
        return Ok(v
            .as_str()
            .context("text must be string")?
            .as_bytes()
            .to_vec());
    }
    STANDARD
        .decode(text(params, "base64")?)
        .map_err(|_| anyhow::anyhow!("invalid base64 payload"))
}

async fn request(params: &Value, base: &Path) -> Result<Value> {
    let max = limit(params, "maxBytes", 16_777_216, 268_435_456)?;
    let url = reqwest::Url::parse(text(params, "url")?)
        .map_err(|_| anyhow::anyhow!("invalid HTTP URL"))?;
    ensure!(
        ["http", "https"].contains(&url.scheme()),
        "request requires HTTP or HTTPS"
    );
    ensure!(
        url.scheme() == "https" || params.get("tls").is_none(),
        "TLS settings require HTTPS"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "use headers for HTTP authentication"
    );
    let client = tls::http_client(params.get("tls"), base)?;
    let method = text(params, "method")?
        .parse::<reqwest::Method>()
        .context("invalid HTTP method")?;
    let mut request = client.request(method, url);
    if let Some(headers) = params.get("headers").and_then(Value::as_object) {
        for (key, value) in headers {
            request = request.header(key, text_value(value)?);
        }
    }
    if let Some(body) = params.get("body") {
        request = if let Some(s) = body.as_str() {
            request.body(s.to_owned())
        } else {
            request.json(body)
        };
    }
    let mut response = request
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("transport_error: HTTP request failed"))?;
    let status = response.status().as_u16();
    if let Some(expected) = params.get("expectedStatus") {
        ensure!(
            expected
                .as_array()
                .context("expectedStatus must be array")?
                .iter()
                .any(|n| n.as_u64() == Some(status as u64)),
            "assertion_failed: unexpected HTTP status {status}"
        );
    }
    let headers: serde_json::Map<String, Value> = response
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), json!(v.to_str().unwrap_or(""))))
        .collect();
    ensure!(
        response.content_length().map_or(true, |n| n <= max as u64),
        "HTTP response exceeds maxBytes"
    );
    let mut bytes = vec![];
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("transport_error: HTTP body read failed"))?
    {
        ensure!(
            bytes.len() + chunk.len() <= max,
            "HTTP response exceeds maxBytes"
        );
        bytes.extend_from_slice(&chunk);
    }
    let text = std::str::from_utf8(&bytes).ok();
    let body = serde_json::from_slice::<Value>(&bytes)
        .unwrap_or_else(|_| text.map(|s| json!(s)).unwrap_or(Value::Null));
    Ok(
        json!({"status":status,"headers":headers,"body":body,"text":text,"base64":STANDARD.encode(&bytes)}),
    )
}
fn text_value(value: &Value) -> Result<&str> {
    value.as_str().context("header value must be string")
}

fn assert_value(params: &Value) -> Result<()> {
    let actual = &params["actual"];
    if let Some(expected) = params.get("equals") {
        ensure!(actual == expected, "assertion_failed: values are not equal");
    }
    if let Some(expected) = params.get("contains") {
        let matched = match (actual, expected) {
            (Value::String(a), Value::String(b)) => a.contains(b),
            (Value::Array(a), b) => a.contains(b),
            _ => false,
        };
        ensure!(
            matched,
            "assertion_failed: value does not contain expected item"
        );
    }
    if let Some(pattern) = params.get("regex") {
        ensure!(
            regex::Regex::new(text_value(pattern)?)?
                .is_match(actual.as_str().context("regex actual must be string")?),
            "assertion_failed: regex does not match"
        );
    }
    for key in ["min", "max"] {
        if let Some(bound) = params.get(key) {
            let a = actual.as_f64().context("range actual must be numeric")?;
            let b = bound.as_f64().context("comparison bound must be numeric")?;
            ensure!(
                if key == "min" { a >= b } else { a <= b },
                "assertion_failed: value outside declared range"
            );
        }
    }
    Ok(())
}
