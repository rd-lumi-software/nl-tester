use crate::scenario::result::{
    EvidenceItemResult, ExpectationResult, OperationAttribution, OperationResult, OperationStatus,
};
use async_trait::async_trait;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeOperation {
    pub id: String,
    pub requires: Vec<String>,
    pub dispatch_at_ms: u64,
    pub expected_outputs: Vec<String>,
    pub attribution: Option<OperationAttribution>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseSpec {
    pub target_id: String,
    pub variant_id: String,
    pub cycle: u32,
    pub core_id: Option<String>,
    pub core_version: Option<String>,
    pub matrix_values: BTreeMap<String, serde_json::Value>,
    pub operations: Vec<RuntimeOperation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OperationExecution {
    pub outputs: BTreeMap<String, String>,
    pub output_source: Option<String>,
    pub raw_refs: Vec<String>,
}

#[async_trait]
pub trait CaseAdapter: Send {
    async fn read_baseline(&mut self, target_id: &str) -> Result<BTreeMap<String, String>, String>;
    async fn execute(
        &mut self,
        target_id: &str,
        operation: &RuntimeOperation,
        available_values: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String>;
    async fn execute_with_evidence(
        &mut self,
        target_id: &str,
        operation: &RuntimeOperation,
        available_values: &BTreeMap<String, String>,
    ) -> Result<OperationExecution, String> {
        Ok(OperationExecution {
            outputs: self.execute(target_id, operation, available_values).await?,
            ..OperationExecution::default()
        })
    }
    async fn read_final_state(
        &mut self,
        _target_id: &str,
        _baseline: &BTreeMap<String, String>,
        _values: &BTreeMap<String, String>,
    ) -> Result<Option<OperationExecution>, String> {
        Ok(None)
    }
    fn expected_final_state_outputs(&self) -> Vec<String> {
        Vec::new()
    }
    async fn restore(
        &mut self,
        target_id: &str,
        baseline: &BTreeMap<String, String>,
    ) -> Result<(), String>;
    async fn finalize(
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
    pub core_id: Option<String>,
    pub core_version: Option<String>,
    pub matrix_values: BTreeMap<String, serde_json::Value>,
    pub baseline: OperationResult,
    pub baseline_values: BTreeMap<String, String>,
    pub operations: Vec<OperationResult>,
    pub final_state: OperationResult,
    pub final_state_values: BTreeMap<String, String>,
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
    futures::executor::block_on(run_cases_async(adapter, cases))
}

pub async fn run_cases_async<A: CaseAdapter>(adapter: &mut A, cases: &[CaseSpec]) -> RunResult {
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
                attribution: None,
                outputs: BTreeMap::new(),
                output_source: None,
                raw_refs: Vec::new(),
            }
        } else {
            match adapter.read_baseline(&case.target_id).await {
                Ok(captured) => {
                    baseline_values = captured.clone();
                    values.extend(captured.clone());
                    OperationResult {
                        id: "capture-baseline".into(),
                        status: OperationStatus::Completed,
                        reason: None,
                        attribution: None,
                        outputs: captured,
                        output_source: None,
                        raw_refs: Vec::new(),
                    }
                }
                Err(error) => {
                    simple_result("capture-baseline", OperationStatus::Error, Some(error))
                }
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
            match adapter
                .execute_with_evidence(&case.target_id, operation, &values)
                .await
            {
                Ok(execution) => {
                    let missing_outputs = operation
                        .expected_outputs
                        .iter()
                        .filter(|expected| !execution.outputs.contains_key(*expected))
                        .cloned()
                        .collect::<Vec<_>>();
                    values.extend(execution.outputs.clone());
                    operations.push(OperationResult {
                        id: operation.id.clone(),
                        status: if missing_outputs.is_empty() {
                            OperationStatus::Completed
                        } else {
                            OperationStatus::Missing
                        },
                        reason: missing_outputs
                            .first()
                            .map(|name| format!("expected output '{name}' is missing")),
                        attribution: safe_attribution(operation.attribution.clone()),
                        outputs: execution.outputs,
                        output_source: execution.output_source,
                        raw_refs: execution.raw_refs,
                    });
                }
                Err(error) => operations.push(OperationResult {
                    id: operation.id.clone(),
                    status: OperationStatus::Error,
                    reason: Some(error),
                    attribution: safe_attribution(operation.attribution.clone()),
                    outputs: BTreeMap::new(),
                    output_source: None,
                    raw_refs: Vec::new(),
                }),
            }
            cancelled |= adapter.is_cancelled();
        }

        let (final_state, final_state_values) = if has_baseline {
            let expected_outputs = adapter.expected_final_state_outputs();
            match adapter
                .read_final_state(&case.target_id, &baseline_values, &values)
                .await
            {
                Ok(Some(captured)) => {
                    let missing_outputs = expected_outputs
                        .iter()
                        .filter(|expected| !captured.outputs.contains_key(*expected))
                        .cloned()
                        .collect::<Vec<_>>();
                    let status = if missing_outputs.is_empty() {
                        OperationStatus::Completed
                    } else {
                        OperationStatus::Missing
                    };
                    let reason = missing_outputs
                        .first()
                        .map(|name| format!("final-state output '{name}' is missing"));
                    (
                        OperationResult {
                            id: "capture-final-state".into(),
                            status,
                            reason,
                            outputs: captured.outputs.clone(),
                            attribution: None,
                            output_source: captured.output_source,
                            raw_refs: captured.raw_refs,
                        },
                        captured.outputs,
                    )
                }
                Ok(None) => (
                    simple_result(
                        "capture-final-state",
                        OperationStatus::NotRun,
                        Some("adapter does not provide a separate final-state read".into()),
                    ),
                    BTreeMap::new(),
                ),
                Err(error) => (
                    simple_result("capture-final-state", OperationStatus::Error, Some(error)),
                    BTreeMap::new(),
                ),
            }
        } else {
            (
                simple_result(
                    "capture-final-state",
                    OperationStatus::NotRun,
                    Some("no baseline was captured".into()),
                ),
                BTreeMap::new(),
            )
        };
        cancelled |= adapter.is_cancelled();

        let cleanup = if has_baseline {
            match adapter.restore(&case.target_id, &baseline_values).await {
                Ok(()) => simple_result("restore-baseline", OperationStatus::Completed, None),
                Err(error) => {
                    simple_result("restore-baseline", OperationStatus::Error, Some(error))
                }
            }
        } else {
            simple_result(
                "restore-baseline",
                OperationStatus::NotRun,
                Some("no baseline was captured".into()),
            )
        };
        cancelled |= adapter.is_cancelled();
        let (expectations, evidence) = adapter
            .finalize(&case.target_id, &case.variant_id, case.cycle)
            .await;
        cancelled |= adapter.is_cancelled();
        results.push(CaseResult {
            target_id: case.target_id.clone(),
            variant_id: case.variant_id.clone(),
            cycle: case.cycle,
            core_id: case.core_id.clone(),
            core_version: case.core_version.clone(),
            matrix_values: case.matrix_values.clone(),
            baseline,
            baseline_values,
            operations,
            final_state,
            final_state_values,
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
        attribution: safe_attribution(operation.attribution.clone()),
        outputs: BTreeMap::new(),
        output_source: None,
        raw_refs: Vec::new(),
    }
}

fn simple_result(id: &str, status: OperationStatus, reason: Option<String>) -> OperationResult {
    OperationResult {
        id: id.into(),
        status,
        reason,
        attribution: None,
        outputs: BTreeMap::new(),
        output_source: None,
        raw_refs: Vec::new(),
    }
}

fn safe_attribution(attribution: Option<OperationAttribution>) -> Option<OperationAttribution> {
    attribution.map(|mut attribution| {
        attribution.resolved_inputs.retain(|name, _| {
            let normalized = name.to_ascii_lowercase().replace(['-', '_'], "");
            ![
                "password",
                "passphrase",
                "secret",
                "token",
                "credential",
                "authorization",
                "cookie",
                "privatekey",
                "devkey",
                "nwkkey",
                "appkey",
            ]
            .iter()
            .any(|sensitive| normalized.contains(sensitive))
        });
        attribution
    })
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
