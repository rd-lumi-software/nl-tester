use crate::scenario::result::{
    EvidenceItemResult, ExpectationResult, OperationResult, OperationStatus,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeOperation {
    pub id: String,
    pub requires: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseSpec {
    pub target_id: String,
    pub variant_id: String,
    pub cycle: u32,
    pub operations: Vec<RuntimeOperation>,
}

pub trait CaseAdapter {
    fn read_baseline(&mut self, target_id: &str) -> Result<BTreeMap<String, String>, String>;
    fn execute(
        &mut self,
        target_id: &str,
        operation: &RuntimeOperation,
        available_values: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String>;
    fn restore(
        &mut self,
        target_id: &str,
        baseline: &BTreeMap<String, String>,
    ) -> Result<(), String>;
    fn finalize(
        &mut self,
        _target_id: &str,
        _variant_id: &str,
        _cycle: u32,
    ) -> (Vec<ExpectationResult>, Vec<EvidenceItemResult>) {
        (Vec::new(), Vec::new())
    }
    fn is_cancelled(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseResult {
    pub target_id: String,
    pub variant_id: String,
    pub cycle: u32,
    pub baseline: OperationResult,
    pub baseline_values: BTreeMap<String, String>,
    pub operations: Vec<OperationResult>,
    pub cleanup: OperationResult,
    pub expectations: Vec<ExpectationResult>,
    pub evidence: Vec<EvidenceItemResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    pub run_id: String,
    pub cancelled: bool,
    pub cases: Vec<CaseResult>,
}

pub fn run_cases<A: CaseAdapter>(adapter: &mut A, cases: &[CaseSpec]) -> RunResult {
    let run_id = new_run_id();
    let mut cancelled = false;
    let mut results = Vec::with_capacity(cases.len());

    for case in cases {
        cancelled |= adapter.is_cancelled();
        let skip_case = cancelled || adapter.is_cancelled();
        let mut baseline_values = BTreeMap::new();
        let mut values = BTreeMap::new();
        let baseline = if skip_case {
            OperationResult {
                id: "capture-baseline".into(),
                status: OperationStatus::NotRun,
                reason: Some("run was cancelled before this case".into()),
            }
        } else {
            match adapter.read_baseline(&case.target_id) {
                Ok(captured) => {
                    baseline_values = captured;
                    values.extend(baseline_values.clone());
                    OperationResult {
                        id: "capture-baseline".into(),
                        status: OperationStatus::Completed,
                        reason: None,
                    }
                }
                Err(error) => OperationResult {
                    id: "capture-baseline".into(),
                    status: OperationStatus::Error,
                    reason: Some(error),
                },
            }
        };
        let has_baseline = baseline.status == OperationStatus::Completed;
        let mut operations = Vec::with_capacity(case.operations.len());
        let mut stop_case = skip_case;

        for operation in &case.operations {
            if stop_case || adapter.is_cancelled() {
                cancelled |= adapter.is_cancelled();
                stop_case = true;
                operations.push(not_run(operation, "run was cancelled before dispatch"));
                continue;
            }
            let missing = operation
                .requires
                .iter()
                .filter(|required| !values.contains_key(*required))
                .cloned()
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                operations.push(not_run(
                    operation,
                    &format!("missing prerequisite values: {}", missing.join(", ")),
                ));
                continue;
            }
            match adapter.execute(&case.target_id, operation, &values) {
                Ok(outputs) => {
                    values.extend(outputs);
                    operations.push(OperationResult {
                        id: operation.id.clone(),
                        status: OperationStatus::Completed,
                        reason: None,
                    });
                }
                Err(error) => operations.push(OperationResult {
                    id: operation.id.clone(),
                    status: OperationStatus::Error,
                    reason: Some(error),
                }),
            }
            cancelled |= adapter.is_cancelled();
        }

        let cleanup = if has_baseline {
            match adapter.restore(&case.target_id, &baseline_values) {
                Ok(()) => OperationResult {
                    id: "restore-baseline".into(),
                    status: OperationStatus::Completed,
                    reason: None,
                },
                Err(error) => OperationResult {
                    id: "restore-baseline".into(),
                    status: OperationStatus::Error,
                    reason: Some(error),
                },
            }
        } else {
            OperationResult {
                id: "restore-baseline".into(),
                status: OperationStatus::NotRun,
                reason: Some("no baseline was captured".into()),
            }
        };
        let (expectations, evidence) =
            adapter.finalize(&case.target_id, &case.variant_id, case.cycle);
        results.push(CaseResult {
            target_id: case.target_id.clone(),
            variant_id: case.variant_id.clone(),
            cycle: case.cycle,
            baseline,
            baseline_values,
            operations,
            cleanup,
            expectations,
            evidence,
        });
    }

    RunResult {
        run_id,
        cancelled,
        cases: results,
    }
}

fn not_run(operation: &RuntimeOperation, reason: &str) -> OperationResult {
    OperationResult {
        id: operation.id.clone(),
        status: OperationStatus::NotRun,
        reason: Some(reason.into()),
    }
}

fn new_run_id() -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("run-{timestamp}-{sequence}")
}
