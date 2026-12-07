//! Transport-independent, bounded observation buffer. No application decoding.
use anyhow::{bail, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use tokio::{sync::Notify, time::Instant};

#[derive(Clone)]
pub(super) struct SharedBuffer {
    inner: Arc<Mutex<Buffer>>,
    pub changed: Arc<Notify>,
    epoch: Instant,
}

struct Buffer {
    messages: VecDeque<(Instant, Value, usize)>,
    seq: u64,
    dropped: u64,
    bytes: usize,
    max_messages: usize,
    max_bytes: usize,
    failure: Option<(Instant, &'static str)>,
}

#[derive(Clone, Copy)]
pub(super) struct Cursor {
    pub seq: u64,
    pub at: Instant,
}

impl SharedBuffer {
    #[allow(dead_code)]
    pub fn new(max_messages: usize, max_bytes: usize) -> Self {
        Self::with_epoch(max_messages, max_bytes, Instant::now())
    }

    pub fn with_epoch(max_messages: usize, max_bytes: usize, epoch: Instant) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Buffer {
                messages: VecDeque::new(),
                seq: 0,
                dropped: 0,
                bytes: 0,
                max_messages,
                max_bytes,
                failure: None,
            })),
            changed: Arc::new(Notify::new()),
            epoch,
        }
    }

    pub fn record(&self, payload: Vec<u8>, metadata: Value) {
        let mut buffer = self.inner.lock().unwrap();
        let at = Instant::now();
        buffer.seq += 1;
        let seq = buffer.seq;
        if payload.len() > buffer.max_bytes {
            buffer.dropped = buffer.dropped.max(seq);
        } else {
            while buffer.messages.len() >= buffer.max_messages
                || buffer.bytes + payload.len() > buffer.max_bytes
            {
                if let Some((_, item, size)) = buffer.messages.pop_front() {
                    buffer.bytes -= size;
                    buffer.dropped = buffer.dropped.max(item["seq"].as_u64().unwrap());
                } else {
                    break;
                }
            }
            let text = std::str::from_utf8(&payload).ok();
            let parsed = text.and_then(|s| serde_json::from_str::<Value>(s).ok());
            let item = json!({"seq":seq,"receivedAtMs":at.duration_since(self.epoch).as_secs_f64()*1000.0,
                "base64":STANDARD.encode(&payload),"text":text,"json":parsed,"metadata":metadata});
            buffer.bytes += payload.len();
            buffer.messages.push_back((at, item, payload.len()));
        }
        drop(buffer);
        self.changed.notify_one();
    }

    pub fn fail(&self, reason: &'static str) {
        self.inner
            .lock()
            .unwrap()
            .failure
            .get_or_insert((Instant::now(), reason));
        self.changed.notify_one();
    }

    pub fn mark(&self) -> Result<Cursor> {
        let buffer = self.inner.lock().unwrap();
        if let Some((_, reason)) = buffer.failure {
            bail!("coverage_error: {reason}");
        }
        Ok(Cursor {
            seq: buffer.seq,
            at: Instant::now(),
        })
    }

    pub fn snapshot(&self, cursor: Cursor, until: Option<Instant>) -> Result<Vec<Value>> {
        let buffer = self.inner.lock().unwrap();
        if buffer.dropped > cursor.seq {
            bail!("coverage_error: observation buffer overflow");
        }
        if let Some((at, reason)) = buffer.failure {
            if until.map_or(true, |deadline| at <= deadline) {
                bail!("coverage_error: {reason}");
            }
        }
        Ok(buffer
            .messages
            .iter()
            .filter(|(at, item, _)| {
                item["seq"].as_u64().unwrap() > cursor.seq
                    && *at >= cursor.at
                    && until.map_or(true, |end| *at <= end)
            })
            .map(|(_, item, _)| item.clone())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_eviction_preserves_oversized_message_gap() {
        let buffer = SharedBuffer::new(1, 3);
        buffer.record(b"a".to_vec(), json!({}));
        let cursor = buffer.mark().unwrap();
        buffer.record(b"1234".to_vec(), json!({}));
        buffer.record(b"b".to_vec(), json!({}));
        let error = buffer.snapshot(cursor, None).unwrap_err();
        assert!(error.to_string().contains("coverage_error"));
    }

    #[test]
    fn captures_binary_and_reports_loss_without_consuming() {
        let buffer = SharedBuffer::new(1, 20);
        buffer.record(b"old".to_vec(), json!({}));
        let cursor = buffer.mark().unwrap();
        buffer.record(vec![255, 0], json!({"adapter":"other"}));
        let items = buffer.snapshot(cursor, None).unwrap();
        assert_eq!(items[0]["text"], Value::Null);
        assert_eq!(items[0]["base64"], "/wA=");
        assert_eq!(buffer.snapshot(cursor, None).unwrap(), items);
        buffer.record(b"new".to_vec(), json!({}));
        assert!(buffer
            .snapshot(cursor, None)
            .unwrap_err()
            .to_string()
            .contains("overflow"));
        assert!(buffer
            .snapshot(buffer.mark().unwrap(), None)
            .unwrap()
            .is_empty());
        buffer.fail("connection closed");
        assert!(buffer.mark().is_err());
    }
}
