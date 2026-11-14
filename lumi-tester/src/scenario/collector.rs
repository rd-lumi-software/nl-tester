use crate::hc::backends::v3::runtime::evidence::EvidenceWriter;
use serde::Serialize;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::time::Instant;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RawCollectorError {
    #[error("raw evidence path is invalid")]
    InvalidPath,
    #[error("raw evidence serialization failed: {0}")]
    Serialization(String),
    #[error("raw evidence write failed for '{path}': {reason}")]
    Write { path: String, reason: String },
}

pub trait RawArtifactStore {
    fn write_raw(&mut self, relative_path: &str, bytes: &[u8]) -> Result<(), String>;
    fn append_index(&mut self, relative_path: &str, bytes: &[u8]) -> Result<(), String>;
    fn write_metadata(&mut self, relative_path: &str, bytes: &[u8]) -> Result<(), String>;
}

/// Raw artifact store backed by the HC runtime's traversal-resistant evidence writer.
pub struct EvidenceRawArtifactStore {
    writer: EvidenceWriter,
    prefix: String,
    index: File,
}

impl EvidenceRawArtifactStore {
    pub fn new(
        writer: EvidenceWriter,
        prefix: impl Into<String>,
    ) -> Result<Self, RawCollectorError> {
        let prefix = prefix.into();
        validate_prefix(&prefix)?;
        let index_path = format!("{prefix}/index.jsonl");
        let index =
            writer
                .create_raw_file(&index_path)
                .map_err(|error| RawCollectorError::Write {
                    path: index_path,
                    reason: error.to_string(),
                })?;
        Ok(Self {
            writer,
            prefix,
            index,
        })
    }
}

impl RawArtifactStore for EvidenceRawArtifactStore {
    fn write_raw(&mut self, relative_path: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.frame_path(relative_path);
        let mut file = self
            .writer
            .create_raw_file(&path)
            .map_err(|error| error.to_string())?;
        file.write_all(bytes).map_err(|error| error.to_string())?;
        file.flush().map_err(|error| error.to_string())
    }

    fn append_index(&mut self, _relative_path: &str, bytes: &[u8]) -> Result<(), String> {
        self.index
            .write_all(bytes)
            .and_then(|_| self.index.flush())
            .map_err(|error| error.to_string())
    }

    fn write_metadata(&mut self, relative_path: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.frame_path(relative_path);
        let mut file = self
            .writer
            .create_raw_file(&path)
            .map_err(|error| error.to_string())?;
        file.write_all(bytes)
            .and_then(|_| file.flush())
            .map_err(|error| error.to_string())
    }
}

impl EvidenceRawArtifactStore {
    fn frame_path(&self, relative_path: &str) -> String {
        format!("{}/{}", self.prefix, relative_path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFrameRecord {
    pub sequence: u64,
    pub raw_ref: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RawCollectionSummary {
    pub source: String,
    pub frame_count: u64,
    pub started_at_utc: String,
    pub ended_at_utc: String,
    pub elapsed_ms: u64,
    pub end_reason: String,
    pub coverage_complete: bool,
    pub truncated: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RawFrameIndex<'a> {
    sequence: u64,
    source: &'a str,
    received_at_utc: &'a str,
    monotonic_ms: u64,
    raw_ref: &'a str,
    bytes: usize,
    representation: &'static str,
}

pub struct RawStreamCollector<S: RawArtifactStore> {
    store: S,
    prefix: String,
    source: String,
    started_at_utc: String,
    started: Instant,
    frame_count: u64,
}

impl<S: RawArtifactStore> RawStreamCollector<S> {
    pub fn new(
        store: S,
        prefix: impl Into<String>,
        source: impl Into<String>,
    ) -> Result<Self, RawCollectorError> {
        let prefix = prefix.into();
        validate_prefix(&prefix)?;
        let source = source.into();
        if source.trim().is_empty() {
            return Err(RawCollectorError::InvalidPath);
        }
        Ok(Self {
            store,
            prefix,
            source,
            started_at_utc: utc_now(),
            started: Instant::now(),
            frame_count: 0,
        })
    }

    pub fn record_frame(
        &mut self,
        payload: &[u8],
        received_at_utc: &str,
        monotonic_ms: u64,
    ) -> Result<RawFrameRecord, RawCollectorError> {
        let sequence = self.frame_count + 1;
        let raw_ref = format!("{}/frames/{sequence:06}.bin", self.prefix);
        self.store
            .write_raw(&format!("frames/{sequence:06}.bin"), payload)
            .map_err(|reason| RawCollectorError::Write {
                path: raw_ref.clone(),
                reason,
            })?;
        let index = RawFrameIndex {
            sequence,
            source: &self.source,
            received_at_utc,
            monotonic_ms,
            raw_ref: &raw_ref,
            bytes: payload.len(),
            representation: "application-text-frame-bytes",
        };
        let mut line = serde_json::to_vec(&index)
            .map_err(|error| RawCollectorError::Serialization(error.to_string()))?;
        line.push(b'\n');
        self.store
            .append_index("index.jsonl", &line)
            .map_err(|reason| RawCollectorError::Write {
                path: format!("{}/index.jsonl", self.prefix),
                reason,
            })?;
        self.frame_count = sequence;
        Ok(RawFrameRecord {
            sequence,
            raw_ref,
            bytes: payload.len(),
        })
    }

    pub fn finish(
        &mut self,
        end_reason: impl Into<String>,
        coverage_complete: bool,
    ) -> Result<RawCollectionSummary, RawCollectorError> {
        let summary = RawCollectionSummary {
            source: self.source.clone(),
            frame_count: self.frame_count,
            started_at_utc: self.started_at_utc.clone(),
            ended_at_utc: utc_now(),
            elapsed_ms: self.started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            end_reason: end_reason.into(),
            coverage_complete,
            truncated: false,
        };
        let bytes = serde_json::to_vec_pretty(&summary)
            .map_err(|error| RawCollectorError::Serialization(error.to_string()))?;
        self.store
            .write_metadata("metadata.json", &bytes)
            .map_err(|reason| RawCollectorError::Write {
                path: format!("{}/metadata.json", self.prefix),
                reason,
            })?;
        Ok(summary)
    }

    pub fn into_store(self) -> S {
        self.store
    }
}

fn validate_prefix(prefix: &str) -> Result<(), RawCollectorError> {
    let path = Path::new(prefix);
    if prefix.trim().is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err(RawCollectorError::InvalidPath);
    }
    Ok(())
}

fn utc_now() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct MemoryStore {
        raw: BTreeMap<String, Vec<u8>>,
        index: Vec<Vec<u8>>,
        metadata: Option<Vec<u8>>,
        fail_index: bool,
    }

    impl RawArtifactStore for MemoryStore {
        fn write_raw(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
            self.raw.insert(path.into(), bytes.into());
            Ok(())
        }

        fn append_index(&mut self, _path: &str, bytes: &[u8]) -> Result<(), String> {
            if self.fail_index {
                return Err("simulated disk-full error".into());
            }
            self.index.push(bytes.into());
            Ok(())
        }

        fn write_metadata(&mut self, _path: &str, bytes: &[u8]) -> Result<(), String> {
            self.metadata = Some(bytes.into());
            Ok(())
        }
    }

    #[test]
    fn writes_every_frame_raw_with_a_separate_index_and_coverage_metadata() {
        let mut collector =
            RawStreamCollector::new(MemoryStore::default(), "ws/events", "hc.websocket.text")
                .unwrap();
        let first = collector.record_frame(b"{\"n\":1}", "t1", 10).unwrap();
        let second = collector.record_frame(b"{\"n\":2}\nraw", "t2", 20).unwrap();
        let third = collector.record_frame(b"{\"n\":3}", "t3", 30).unwrap();
        let summary = collector.finish("stream_closed", false).unwrap();
        let store = collector.into_store();

        assert_eq!(first.sequence, 1);
        assert_eq!(second.sequence, 2);
        assert_eq!(third.sequence, 3);
        assert_eq!(summary.frame_count, 3);
        assert!(!summary.truncated);
        assert!(!summary.coverage_complete);
        assert_eq!(store.raw["frames/000002.bin"], b"{\"n\":2}\nraw");
        assert_eq!(store.index.len(), 3);
        let index: serde_json::Value = serde_json::from_slice(&store.index[1]).unwrap();
        assert_eq!(index["rawRef"], "ws/events/frames/000002.bin");
        assert_eq!(index["monotonicMs"], 20);
        assert!(store.metadata.is_some());
    }

    #[test]
    fn write_errors_are_returned_without_silently_truncating_the_capture() {
        let mut collector = RawStreamCollector::new(
            MemoryStore {
                fail_index: true,
                ..Default::default()
            },
            "ws/events",
            "hc.websocket.text",
        )
        .unwrap();
        assert!(matches!(
            collector.record_frame(b"raw", "t1", 1),
            Err(RawCollectorError::Write { .. })
        ));
    }

    #[test]
    fn rejects_parent_traversal_in_capture_prefix() {
        assert!(matches!(
            RawStreamCollector::new(MemoryStore::default(), "../outside", "hc.websocket.text"),
            Err(RawCollectorError::InvalidPath)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn evidence_writer_persists_raw_frame_files_and_index_under_raw_root() {
        use crate::hc::backends::v3::runtime::evidence::{EvidenceRoot, FlowRootAuthority};

        let root_path = std::env::temp_dir().join(format!("scenario-raw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root_path);
        std::fs::create_dir_all(&root_path).unwrap();
        let authority = FlowRootAuthority::establish(&root_path).unwrap();
        let evidence_root = EvidenceRoot::new(authority, Vec::new(), root_path.clone());
        let writer = evidence_root.open_writer().unwrap();
        let store = EvidenceRawArtifactStore::new(writer, "ws/events").unwrap();
        let mut collector =
            RawStreamCollector::new(store, "ws/events", "hc.websocket.text").unwrap();
        collector.record_frame(b"frame-one", "t1", 1).unwrap();
        collector.record_frame(b"frame-two", "t2", 2).unwrap();
        collector.finish("window_elapsed", true).unwrap();

        assert_eq!(
            std::fs::read(root_path.join("raw/ws/events/frames/000001.bin")).unwrap(),
            b"frame-one"
        );
        let index = std::fs::read_to_string(root_path.join("raw/ws/events/index.jsonl")).unwrap();
        assert_eq!(index.lines().count(), 2);
        assert!(root_path.join("raw/ws/events/metadata.json").is_file());
        let _ = std::fs::remove_dir_all(root_path);
    }
}
