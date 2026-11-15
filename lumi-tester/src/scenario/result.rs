use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExpectationStatus {
    Passed,
    Failed,
    Missing,
    NotRun,
    OutsideScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EvidenceStatus {
    Captured,
    Missing,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationStatus {
    Completed,
    Error,
    Missing,
    NotRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationAttribution {
    pub core_step_id: String,
    pub implementation: String,
    pub command_index: usize,
    pub resolved_inputs: std::collections::BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationResult {
    pub id: String,
    pub status: OperationStatus,
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attribution: Option<OperationAttribution>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub outputs: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_source: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub raw_refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceItemResult {
    pub id: String,
    pub status: EvidenceStatus,
    pub source: Option<String>,
    pub raw_refs: Vec<String>,
    pub coverage_start_ms: Option<u64>,
    pub coverage_end_ms: Option<u64>,
    pub coverage_complete: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectationResult {
    pub id: String,
    pub status: ExpectationStatus,
    pub reason: Option<String>,
    pub evidence_refs: Vec<String>,
    pub deadline_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceFrame {
    pub target_id: String,
    pub value: bool,
    pub observed_at_ms: u64,
    pub source: String,
    pub raw_ref: String,
}

#[derive(Debug, Clone, Default)]
pub struct ObservationLedger {
    windows: Vec<ExpectationWindow>,
    frames: Vec<EvidenceFrame>,
}

#[derive(Debug, Clone)]
struct ExpectationWindow {
    id: String,
    target_id: String,
    expected_value: bool,
    source: String,
    dispatched_at_ms: u64,
    deadline_at_ms: u64,
    result: Option<ExpectationResult>,
}

impl ObservationLedger {
    pub fn open(
        &mut self,
        id: String,
        target_id: String,
        expected_value: bool,
        source: String,
        dispatched_at_ms: u64,
        deadline_at_ms: u64,
    ) {
        self.windows.push(ExpectationWindow {
            id,
            target_id,
            expected_value,
            source,
            dispatched_at_ms,
            deadline_at_ms,
            result: None,
        });
    }

    pub fn record(&mut self, frame: EvidenceFrame) {
        self.frames.push(frame);
    }

    pub fn close_due(
        &mut self,
        now_ms: u64,
        healthy_sources: &std::collections::BTreeSet<String>,
    ) -> Vec<ExpectationResult> {
        let candidates = self
            .windows
            .iter()
            .map(|window| {
                self.frames
                    .iter()
                    .enumerate()
                    .filter_map(|(frame_index, frame)| {
                        (frame.source == window.source
                            && frame.target_id == window.target_id
                            && frame.value == window.expected_value
                            && frame.observed_at_ms >= window.dispatched_at_ms
                            && frame.observed_at_ms <= window.deadline_at_ms)
                            .then_some(frame_index)
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let mut frame_window_matches = vec![0usize; self.frames.len()];
        for window_matches in &candidates {
            for frame_index in window_matches {
                frame_window_matches[*frame_index] += 1;
            }
        }

        let mut closed = Vec::new();
        for (index, window) in self.windows.iter_mut().enumerate() {
            if window.result.is_some() || window.deadline_at_ms > now_ms {
                continue;
            }
            let matched = &candidates[index];
            let ambiguous = matched.len() > 1
                || matched
                    .iter()
                    .any(|frame_index| frame_window_matches[*frame_index] > 1);
            let (status, reason, evidence_refs) = if ambiguous {
                (
                    ExpectationStatus::Missing,
                    Some("ambiguous matching frames or overlapping expectation windows".into()),
                    matched
                        .iter()
                        .map(|frame_index| self.frames[*frame_index].raw_ref.clone())
                        .collect(),
                )
            } else if let Some(frame_index) = matched.first() {
                (
                    ExpectationStatus::Passed,
                    None,
                    vec![self.frames[*frame_index].raw_ref.clone()],
                )
            } else if healthy_sources.contains(&window.source) {
                (
                    ExpectationStatus::Failed,
                    Some("no matching observation before deadline".into()),
                    Vec::new(),
                )
            } else {
                (
                    ExpectationStatus::Missing,
                    Some("observation source was unavailable or had a coverage gap".into()),
                    Vec::new(),
                )
            };
            let result = ExpectationResult {
                id: window.id.clone(),
                status,
                reason,
                evidence_refs,
                deadline_at_ms: window.deadline_at_ms,
            };
            window.result = Some(result.clone());
            closed.push(result);
        }
        closed
    }

    pub fn pending_count(&self) -> usize {
        self.windows
            .iter()
            .filter(|window| window.result.is_none())
            .count()
    }

    pub fn result(&self, id: &str) -> Option<&ExpectationResult> {
        self.windows
            .iter()
            .find(|window| window.id == id)
            .and_then(|window| window.result.as_ref())
    }

    pub fn frames(&self) -> &[EvidenceFrame] {
        &self.frames
    }
}
