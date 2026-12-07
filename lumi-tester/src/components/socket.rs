//! Run-owned WebSocket sessions. Payloads and connection credentials never enter errors.
use anyhow::{anyhow, bail, Result};
use futures_util::{stream::SplitSink, SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex},
};
use tokio::{
    net::TcpStream,
    sync::{oneshot, Notify},
    task::JoinHandle,
    time::{timeout, timeout_at, Duration, Instant},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        client::IntoClientRequest,
        http::{HeaderName, HeaderValue},
        Message,
    },
    MaybeTlsStream, WebSocketStream,
};
use uuid::Uuid;

type Owner = (String, String);
type Writer = SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>;

#[derive(Clone)]
struct Cursor {
    owner: Owner,
    generation: Uuid,
    seq: u64,
    at: Instant,
}

#[derive(Clone)]
struct Frame {
    seq: u64,
    at: Instant,
    text: String,
    json: Value,
}

struct Gap {
    seq: u64,
    at: Instant,
}

#[derive(Default)]
struct Buffer {
    frames: VecDeque<Frame>,
    bytes: usize,
    seq: u64,
    gap: Option<Gap>,
}

impl Buffer {
    fn gap(&mut self, seq: u64, at: Instant) {
        if self.gap.as_ref().map_or(true, |gap| seq < gap.seq) {
            self.gap = Some(Gap { seq, at });
        }
    }
}

struct Session {
    generation: Uuid,
    writer: Writer,
    buffer: Arc<Mutex<Buffer>>,
    changed: Arc<Notify>,
    reader: JoinHandle<()>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

#[derive(Default)]
pub struct Sessions {
    sessions: HashMap<Owner, Session>,
    cursors: HashMap<String, Cursor>,
}

impl Sessions {
    pub fn new() -> Self {
        Self::default()
    }

    fn issue(&mut self, owner: Owner, generation: Uuid, seq: u64, at: Instant) -> String {
        let token = Uuid::new_v4().to_string();
        self.cursors.insert(
            token.clone(),
            Cursor {
                owner,
                generation,
                seq,
                at,
            },
        );
        token
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn connect(
        &mut self,
        component: &str,
        name: &str,
        url: &str,
        headers: &BTreeMap<String, String>,
        timeout_ms: u64,
        max_messages: usize,
        max_bytes: usize,
    ) -> Result<String> {
        let owner = (component.to_owned(), name.to_owned());
        if self.sessions.contains_key(&owner) {
            bail!("transport_error: session already open");
        }
        if max_messages == 0 || max_bytes == 0 {
            bail!("transport_error: buffer limits must be positive");
        }
        let mut request = url
            .into_client_request()
            .map_err(|_| anyhow!("transport_error: invalid WebSocket URL"))?;
        for (name, value) in headers {
            let name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| anyhow!("transport_error: invalid header name"))?;
            let value = HeaderValue::from_str(value)
                .map_err(|_| anyhow!("transport_error: invalid header value"))?;
            request.headers_mut().insert(name, value);
        }
        let (stream, _) = timeout(Duration::from_millis(timeout_ms), connect_async(request))
            .await
            .map_err(|_| anyhow!("transport_error: connection timed out"))?
            .map_err(|_| anyhow!("transport_error: connection failed"))?;
        let (writer, mut incoming) = stream.split();
        let buffer = Arc::new(Mutex::new(Buffer::default()));
        let changed = Arc::new(Notify::new());
        let reader_buffer = buffer.clone();
        let reader_changed = changed.clone();
        let generation = Uuid::new_v4();
        let at = Instant::now();
        let (started, ready) = oneshot::channel();
        let reader = tokio::spawn(async move {
            let _ = started.send(());
            loop {
                let message = incoming.next().await;
                let at = Instant::now();
                let mut buffer = reader_buffer.lock().unwrap();
                let terminal = match message {
                    Some(Ok(Message::Text(text))) => {
                        buffer.seq += 1;
                        let seq = buffer.seq;
                        if text.len() > max_bytes {
                            buffer.gap(seq, at);
                        } else {
                            while buffer.frames.len() >= max_messages
                                || buffer.bytes > max_bytes - text.len()
                            {
                                if let Some(frame) = buffer.frames.pop_front() {
                                    buffer.bytes -= frame.text.len();
                                    buffer.gap(frame.seq, frame.at);
                                }
                            }
                            buffer.bytes += text.len();
                            let parsed = serde_json::from_str(&text).unwrap_or(Value::Null);
                            buffer.frames.push_back(Frame {
                                seq,
                                at,
                                text,
                                json: parsed,
                            });
                        }
                        false
                    }
                    Some(Ok(Message::Binary(_))) => {
                        buffer.seq += 1;
                        let seq = buffer.seq;
                        buffer.gap(seq, at);
                        false
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => false,
                    Some(Ok(Message::Close(_))) => {
                        let seq = buffer.seq + 1;
                        buffer.gap(seq, at);
                        // The next read flushes tungstenite's queued close reply.
                        // Publish the coverage gap now, then drive that handshake.
                        false
                    }
                    _ => {
                        let seq = buffer.seq + 1;
                        buffer.gap(seq, at);
                        true
                    }
                };
                drop(buffer);
                reader_changed.notify_one();
                if terminal {
                    break;
                }
            }
        });
        let session = Session {
            generation,
            writer,
            buffer,
            changed,
            reader,
        };
        // Owning the task before awaiting also makes cancellation abort the reader.
        ready
            .await
            .map_err(|_| anyhow!("transport_error: reader did not start"))?;
        self.sessions.insert(owner.clone(), session);
        Ok(self.issue(owner, generation, 0, at))
    }

    pub async fn mark(&mut self, component: &str, name: &str) -> Result<String> {
        let owner = (component.to_owned(), name.to_owned());
        let session = self
            .sessions
            .get(&owner)
            .ok_or_else(|| anyhow!("transport_error: session is not open"))?;
        // Share the reader's lock so sequence and time describe one boundary.
        let buffer = session.buffer.lock().unwrap();
        let (generation, seq, at) = (session.generation, buffer.seq, Instant::now());
        drop(buffer);
        Ok(self.issue(owner, generation, seq, at))
    }

    pub async fn send(
        &mut self,
        component: &str,
        name: &str,
        text: String,
        timeout_ms: u64,
    ) -> Result<()> {
        let session = self
            .sessions
            .get_mut(&(component.to_owned(), name.to_owned()))
            .ok_or_else(|| anyhow!("transport_error: session is not open"))?;
        if timeout(
            Duration::from_millis(timeout_ms),
            session.writer.send(Message::Text(text)),
        )
        .await
        .map_or(true, |result| result.is_err())
        {
            let mut buffer = session.buffer.lock().unwrap();
            let seq = buffer.seq + 1;
            buffer.gap(seq, Instant::now());
            session.changed.notify_one();
            bail!("transport_error: send failed or timed out");
        }
        Ok(())
    }

    pub async fn receive(
        &mut self,
        component: &str,
        name: &str,
        after: &str,
        within_ms: u64,
        expected: &BTreeMap<String, Value>,
    ) -> Result<Value> {
        let owner = (component.to_owned(), name.to_owned());
        let cursor = self
            .cursors
            .get(after)
            .filter(|cursor| cursor.owner == owner)
            .cloned()
            .ok_or_else(|| anyhow!("coverage_error: invalid or out-of-scope cursor"))?;
        let session = self
            .sessions
            .get(&owner)
            .filter(|session| session.generation == cursor.generation)
            .ok_or_else(|| anyhow!("coverage_error: stale cursor or closed session"))?;
        let buffer = session.buffer.clone();
        let changed = session.changed.clone();
        let deadline = cursor
            .at
            .checked_add(Duration::from_millis(within_ms))
            .ok_or_else(|| anyhow!("assertion_failed: invalid receive window"))?;
        loop {
            // notify_one retains a permit when the reader races this snapshot.
            let notified = changed.notified();
            let found = {
                let buffer = buffer.lock().unwrap();
                let found = buffer.frames.iter().find(|frame| {
                    if frame.seq <= cursor.seq || frame.at < cursor.at || frame.at > deadline {
                        return false;
                    }
                    let envelope = json!({"text": frame.text, "json": frame.json});
                    expected
                        .iter()
                        .all(|(path, value)| envelope.pointer(path) == Some(value))
                });
                if let Some(gap) = &buffer.gap {
                    // A later close cannot invalidate a complete earlier match.
                    if gap.at <= deadline && found.map_or(true, |frame| gap.seq <= frame.seq) {
                        bail!("coverage_error: WebSocket observation has a gap");
                    }
                }
                found.cloned()
            };
            if let Some(frame) = found {
                let next = self.issue(owner, cursor.generation, frame.seq, frame.at);
                return Ok(
                    json!({"text": frame.text, "json": frame.json, "seq": frame.seq, "cursor": next}),
                );
            }
            if Instant::now() >= deadline {
                bail!("assertion_failed: no matching WebSocket message within window");
            }
            // Recheck the buffer after a timeout: a frame at the boundary may
            // already have arrived while this task was waiting to be scheduled.
            let _ = timeout_at(deadline, notified).await;
        }
    }

    pub async fn close(&mut self, component: &str, name: &str) -> Result<()> {
        let owner = (component.to_owned(), name.to_owned());
        let session = self
            .sessions
            .remove(&owner)
            .ok_or_else(|| anyhow!("transport_error: session is not open"))?;
        self.cursors.retain(|_, cursor| cursor.owner != owner);
        Self::shutdown(session).await
    }

    async fn shutdown(mut session: Session) -> Result<()> {
        let result = timeout(Duration::from_millis(250), session.writer.close()).await;
        session.reader.abort();
        let _ = (&mut session.reader).await;
        match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(
                tokio_tungstenite::tungstenite::Error::ConnectionClosed
                | tokio_tungstenite::tungstenite::Error::AlreadyClosed,
            )) => Ok(()),
            _ => bail!("transport_error: session cleanup failed or timed out"),
        }
    }

    pub async fn close_all(&mut self) -> Vec<String> {
        let sessions = std::mem::take(&mut self.sessions);
        self.cursors.clear();
        futures_util::future::join_all(sessions.into_values().map(Self::shutdown))
            .await
            .into_iter()
            .filter_map(|result| result.err().map(|error| error.to_string()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio::{
        net::TcpListener,
        sync::mpsc,
        time::{sleep, Duration},
    };
    use tokio_tungstenite::{accept_async, tungstenite::Message};

    async fn server() -> (String, mpsc::Sender<Message>, mpsc::Receiver<Message>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (tx, mut outgoing) = mpsc::channel::<Message>(32);
        let (incoming, rx) = mpsc::channel(32);
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (mut writer, mut reader) = accept_async(stream).await.unwrap().split();
            loop {
                tokio::select! {
                    message = outgoing.recv() => match message {
                        Some(message) => { if writer.send(message).await.is_err() { break; } }
                        None => break,
                    },
                    message = reader.next() => match message {
                        Some(Ok(message)) => { if incoming.send(message).await.is_err() { break; } }
                        _ => break,
                    }
                }
            }
        });
        (url, tx, rx)
    }

    async fn open(sessions: &mut Sessions, url: &str, messages: usize, bytes: usize) -> String {
        sessions
            .connect(
                "component",
                "events",
                url,
                &BTreeMap::new(),
                1000,
                messages,
                bytes,
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn captures_during_unrelated_wait_and_returns_non_consuming_typed_envelope() {
        let (url, tx, mut rx) = server().await;
        let mut sessions = Sessions::new();
        let cursor = open(&mut sessions, &url, 20, 4096).await;
        sessions
            .send("component", "events", "subscribe".into(), 1000)
            .await
            .unwrap();
        assert_eq!(rx.recv().await.unwrap(), Message::Text("subscribe".into()));
        tx.send(Message::Text(r#"{"ready":true,"count":3}"#.into()))
            .await
            .unwrap();
        sleep(Duration::from_millis(60)).await;
        let expected = BTreeMap::from([
            ("/json/ready".into(), json!(true)),
            ("/json/count".into(), json!(3)),
        ]);
        let event = sessions
            .receive("component", "events", &cursor, 1000, &expected)
            .await
            .unwrap();
        assert_eq!(event["seq"], 1);
        assert_eq!(event["json"]["ready"], true);
        assert_eq!(
            sessions
                .receive("component", "events", &cursor, 1000, &expected)
                .await
                .unwrap()["seq"],
            1
        );
        for expected in [
            BTreeMap::from([("/json/count".into(), json!("3"))]),
            BTreeMap::from([("/json/missing".into(), Value::Null)]),
        ] {
            assert!(sessions
                .receive("component", "events", &cursor, 100, &expected)
                .await
                .unwrap_err()
                .to_string()
                .contains("assertion_failed"));
        }
        let next = event["cursor"].as_str().unwrap();
        assert!(sessions
            .receive("component", "events", next, 0, &expected)
            .await
            .unwrap_err()
            .to_string()
            .contains("assertion_failed"));
        assert!(sessions.close_all().await.is_empty());
    }

    #[tokio::test]
    async fn rejects_unissued_cross_scope_and_stale_cursors_and_duplicate_opens() {
        let (url, _tx, _rx) = server().await;
        let mut sessions = Sessions::new();
        let cursor = open(&mut sessions, &url, 20, 4096).await;
        assert!(sessions
            .connect("component", "events", &url, &BTreeMap::new(), 100, 20, 4096)
            .await
            .is_err());
        for (component, name, token) in [
            ("component", "events", "{\"seq\":0}"),
            ("other", "events", cursor.as_str()),
            ("component", "other", cursor.as_str()),
        ] {
            assert!(sessions
                .receive(component, name, token, 0, &BTreeMap::new())
                .await
                .is_err());
        }
        sessions.close("component", "events").await.unwrap();
        let (url, _tx2, _rx2) = server().await;
        open(&mut sessions, &url, 20, 4096).await;
        assert!(sessions
            .receive("component", "events", &cursor, 0, &BTreeMap::new())
            .await
            .is_err());
        assert!(sessions.close_all().await.is_empty());
    }

    #[tokio::test]
    async fn mark_uses_absolute_deadline_and_only_accepts_frames_inside_window() {
        let (url, tx, _rx) = server().await;
        let mut sessions = Sessions::new();
        open(&mut sessions, &url, 20, 4096).await;
        tx.send(Message::Text("before".into())).await.unwrap();
        sleep(Duration::from_millis(30)).await;
        let cursor = sessions.mark("component", "events").await.unwrap();
        tx.send(Message::Text("inside".into())).await.unwrap();
        sleep(Duration::from_millis(100)).await;
        let expected = BTreeMap::from([("/text".into(), json!("inside"))]);
        assert_eq!(
            sessions
                .receive("component", "events", &cursor, 80, &expected)
                .await
                .unwrap()["text"],
            "inside"
        );
        tx.send(Message::Text("late".into())).await.unwrap();
        sleep(Duration::from_millis(20)).await;
        for text in ["before", "late"] {
            let expected = BTreeMap::from([("/text".into(), json!(text))]);
            assert!(sessions
                .receive("component", "events", &cursor, 80, &expected)
                .await
                .unwrap_err()
                .to_string()
                .contains("assertion_failed"));
        }
        sessions.close_all().await;
    }

    #[tokio::test]
    async fn overflow_and_binary_are_sticky_coverage_gaps() {
        for (limit, byte_limit, frames) in [
            (
                1,
                4096,
                vec![Message::Text("one".into()), Message::Text("two".into())],
            ),
            (20, 2, vec![Message::Text("long".into())]),
            (
                20,
                4096,
                vec![Message::Binary(vec![1]), Message::Text("two".into())],
            ),
        ] {
            let (url, tx, _rx) = server().await;
            let mut sessions = Sessions::new();
            let cursor = open(&mut sessions, &url, limit, byte_limit).await;
            for frame in frames {
                tx.send(frame).await.unwrap();
            }
            sleep(Duration::from_millis(40)).await;
            let expected = BTreeMap::from([("/text".into(), json!("two"))]);
            assert!(sessions
                .receive("component", "events", &cursor, 1000, &expected)
                .await
                .unwrap_err()
                .to_string()
                .contains("coverage_error"));
            let marked = sessions.mark("component", "events").await.unwrap();
            assert!(sessions
                .receive("component", "events", &marked, 0, &BTreeMap::new())
                .await
                .unwrap_err()
                .to_string()
                .contains("coverage_error"));
            sessions.close_all().await;
        }
    }

    #[tokio::test]
    async fn disconnect_after_match_does_not_invalidate_prior_frame() {
        let (url, tx, _rx) = server().await;
        let mut sessions = Sessions::new();
        let cursor = open(&mut sessions, &url, 20, 4096).await;
        tx.send(Message::Text("ok".into())).await.unwrap();
        tx.send(Message::Close(None)).await.unwrap();
        sleep(Duration::from_millis(40)).await;
        let expected = BTreeMap::from([("/text".into(), json!("ok"))]);
        let event = sessions
            .receive("component", "events", &cursor, 1000, &expected)
            .await
            .unwrap();
        assert!(sessions
            .receive(
                "component",
                "events",
                event["cursor"].as_str().unwrap(),
                1000,
                &BTreeMap::new()
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("coverage_error"));
        sessions.close_all().await;
    }

    #[tokio::test]
    async fn receive_rejects_frame_timestamped_before_mark_even_if_enqueued_after_it() {
        let (url, _tx, _rx) = server().await;
        let mut sessions = Sessions::new();
        open(&mut sessions, &url, 20, 4096).await;
        let cursor = sessions.mark("component", "events").await.unwrap();
        let before_mark = sessions.cursors[&cursor].at - Duration::from_millis(1);
        {
            // Model a reader that timestamps a frame, loses the mutex to mark,
            // and only then acquires the mutex and publishes its sequence.
            let session = &sessions.sessions[&("component".into(), "events".into())];
            let mut buffer = session.buffer.lock().unwrap();
            buffer.seq = 1;
            buffer.bytes = 5;
            buffer.frames.push_back(Frame {
                seq: 1,
                at: before_mark,
                text: "early".into(),
                json: Value::Null,
            });
        }
        let expected = BTreeMap::from([("/text".into(), json!("early"))]);
        assert!(sessions
            .receive("component", "events", &cursor, 0, &expected)
            .await
            .unwrap_err()
            .to_string()
            .contains("assertion_failed"));
        sessions.close_all().await;
    }

    #[tokio::test]
    async fn idle_reader_flushes_protocol_pong_without_a_caller_send() {
        let (url, tx, mut rx) = server().await;
        let mut sessions = Sessions::new();
        open(&mut sessions, &url, 20, 4096).await;
        tx.send(Message::Ping(vec![1, 2, 3])).await.unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), rx.recv())
                .await
                .unwrap(),
            Some(Message::Pong(vec![1, 2, 3]))
        );
        sessions.close_all().await;
    }

    #[tokio::test]
    async fn idle_reader_flushes_close_reply_without_explicit_cleanup() {
        let (url, tx, mut rx) = server().await;
        let mut sessions = Sessions::new();
        open(&mut sessions, &url, 20, 4096).await;
        tx.send(Message::Close(None)).await.unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_millis(300), rx.recv())
                .await
                .unwrap(),
            Some(Message::Close(None))
        );
        sessions.close_all().await;
    }

    #[tokio::test]
    async fn live_component_scopes_are_isolated_and_drop_releases_connection() {
        let (first_url, first_tx, mut first_rx) = server().await;
        let (second_url, second_tx, mut second_rx) = server().await;
        let mut sessions = Sessions::new();
        let first = open(&mut sessions, &first_url, 20, 4096).await;
        let second = sessions
            .connect(
                "other",
                "events",
                &second_url,
                &BTreeMap::new(),
                1000,
                20,
                4096,
            )
            .await
            .unwrap();
        first_tx.send(Message::Text("first".into())).await.unwrap();
        second_tx
            .send(Message::Text("second".into()))
            .await
            .unwrap();
        let expected = BTreeMap::from([("/text".into(), json!("first"))]);
        assert_eq!(
            sessions
                .receive("component", "events", &first, 1000, &expected)
                .await
                .unwrap()["text"],
            "first"
        );
        let expected = BTreeMap::from([("/text".into(), json!("second"))]);
        assert_eq!(
            sessions
                .receive("other", "events", &second, 1000, &expected)
                .await
                .unwrap()["text"],
            "second"
        );
        drop(sessions);
        assert!(
            tokio::time::timeout(Duration::from_secs(1), first_rx.recv())
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            tokio::time::timeout(Duration::from_secs(1), second_rx.recv())
                .await
                .unwrap()
                .is_none()
        );
    }
}
