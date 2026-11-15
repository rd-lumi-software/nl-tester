use lumi_tester::scenario::{
    dispatch_sequence, run_cases, CaseAdapter, CaseSpec, DispatchAdapter, DispatchClock,
    EvidenceFrame, EvidenceItemResult, EvidenceStatus, ExpectationResult, ExpectationStatus,
    ObservationLedger, OperationAttribution, OperationExecution, OperationStatus, RuntimeOperation,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Default)]
struct VirtualClock(u64);

impl DispatchClock for VirtualClock {
    fn now_ms(&self) -> u64 {
        self.0
    }

    fn advance_to_ms(&mut self, at_ms: u64) {
        self.0 = self.0.max(at_ms);
    }
}

struct SlowAdapter {
    delays: VecDeque<u64>,
    calls: Vec<String>,
}

impl DispatchAdapter for SlowAdapter {
    fn dispatch(&mut self, operation_id: &str, _at_ms: u64) -> Result<u64, String> {
        self.calls.push(operation_id.to_owned());
        Ok(self.delays.pop_front().unwrap_or_default())
    }
}

#[test]
fn schedule_records_lateness_and_keeps_multiple_observations_pending() {
    let mut clock = VirtualClock::default();
    let mut adapter = SlowAdapter {
        delays: [350, 1200, 0, 0].into(),
        calls: Vec::new(),
    };
    let records = dispatch_sequence(
        &["a", "b", "c", "d"].map(str::to_owned),
        200,
        &mut clock,
        &mut adapter,
    );

    assert_eq!(
        records.iter().map(|r| r.planned_at_ms).collect::<Vec<_>>(),
        [0, 200, 400, 600]
    );
    assert_eq!(
        records
            .iter()
            .map(|r| r.dispatched_at_ms)
            .collect::<Vec<_>>(),
        [0, 350, 1550, 1750]
    );
    assert_eq!(
        records.iter().map(|r| r.lateness_ms).collect::<Vec<_>>(),
        [0, 150, 1150, 1150]
    );
    assert_eq!(adapter.calls, ["a", "b", "c", "d"]);

    let mut ledger = ObservationLedger::default();
    for record in &records {
        ledger.open(
            record.operation_id.clone(),
            "9007199254740993".into(),
            true,
            "hc-events".into(),
            record.dispatched_at_ms,
            record.dispatched_at_ms + 1500,
        );
    }
    let completed = ledger.close_due(clock.now_ms(), &BTreeSet::from(["hc-events".into()]));
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].status, ExpectationStatus::Failed);
    assert_eq!(ledger.pending_count(), 3);

    ledger.record(EvidenceFrame {
        target_id: "9007199254740993".into(),
        value: true,
        observed_at_ms: 1600,
        source: "hc-events".into(),
        raw_ref: "events/0004.json".into(),
    });
    assert_eq!(
        ledger.result("a").unwrap().status,
        ExpectationStatus::Failed
    );
    assert_eq!(
        ledger.frames().len(),
        1,
        "late data remains in raw evidence"
    );
}

#[test]
fn intermediate_and_late_frames_do_not_extend_or_reopen_a_deadline() {
    let mut ledger = ObservationLedger::default();
    ledger.open(
        "expect-1".into(),
        "entity-1".into(),
        true,
        "hc-events".into(),
        10,
        100,
    );
    ledger.record(EvidenceFrame {
        target_id: "entity-1".into(),
        value: false,
        observed_at_ms: 90,
        source: "hc-events".into(),
        raw_ref: "events/intermediate.json".into(),
    });
    assert!(ledger
        .close_due(99, &BTreeSet::from(["hc-events".into()]))
        .is_empty());
    let closed = ledger.close_due(100, &BTreeSet::from(["hc-events".into()]));
    assert_eq!(closed[0].status, ExpectationStatus::Failed);
    assert_eq!(closed[0].deadline_at_ms, 100);

    ledger.record(EvidenceFrame {
        target_id: "entity-1".into(),
        value: true,
        observed_at_ms: 101,
        source: "hc-events".into(),
        raw_ref: "events/late-match.json".into(),
    });
    assert_eq!(
        ledger.result("expect-1").unwrap().status,
        ExpectationStatus::Failed
    );
    assert_eq!(ledger.frames().len(), 2);

    let mut unavailable = ObservationLedger::default();
    unavailable.open(
        "missing-source".into(),
        "entity-1".into(),
        true,
        "ws-gap".into(),
        1,
        2,
    );
    let missing = unavailable.close_due(2, &BTreeSet::new());
    assert_eq!(missing[0].status, ExpectationStatus::Missing);
}

#[test]
fn missing_feedback_does_not_block_an_independent_hc_read_at_its_deadline() {
    let mut ledger = ObservationLedger::default();
    ledger.open(
        "device-feedback".into(),
        "entity-1".into(),
        true,
        "device-events".into(),
        10,
        50,
    );
    ledger.open(
        "hc-state-read".into(),
        "entity-1".into(),
        true,
        "hc-api".into(),
        20,
        100,
    );
    let feedback = ledger.close_due(50, &BTreeSet::from(["hc-api".into()]));
    assert_eq!(feedback.len(), 1);
    assert_eq!(feedback[0].id, "device-feedback");
    assert_eq!(feedback[0].status, ExpectationStatus::Missing);

    ledger.record(EvidenceFrame {
        target_id: "entity-1".into(),
        value: true,
        observed_at_ms: 100,
        source: "hc-api".into(),
        raw_ref: "api/deadline-read.json".into(),
    });
    let hc_read = ledger.close_due(100, &BTreeSet::from(["hc-api".into()]));
    assert_eq!(hc_read.len(), 1);
    assert_eq!(hc_read[0].id, "hc-state-read");
    assert_eq!(hc_read[0].status, ExpectationStatus::Passed);
    assert_eq!(hc_read[0].evidence_refs, ["api/deadline-read.json"]);
}

#[test]
fn one_frame_matching_overlapping_windows_is_reported_as_ambiguous() {
    let mut ledger = ObservationLedger::default();
    ledger.open(
        "expect-a".into(),
        "entity-1".into(),
        true,
        "hc-events".into(),
        0,
        100,
    );
    ledger.open(
        "expect-b".into(),
        "entity-1".into(),
        true,
        "hc-events".into(),
        50,
        150,
    );
    ledger.record(EvidenceFrame {
        target_id: "entity-1".into(),
        value: true,
        observed_at_ms: 75,
        source: "hc-events".into(),
        raw_ref: "events/shared.json".into(),
    });
    let results = ledger.close_due(150, &BTreeSet::from(["hc-events".into()]));
    assert_eq!(results.len(), 2);
    assert!(results
        .iter()
        .all(|result| result.status == ExpectationStatus::Missing));
    assert!(results
        .iter()
        .all(|result| result.reason.as_deref().unwrap().contains("ambiguous")));
}

#[derive(Default)]
struct FakeCaseAdapter {
    baseline_reads: usize,
    calls: Vec<String>,
    restore_calls: Vec<String>,
    restored_baselines: Vec<String>,
    fail_first_operation: Option<String>,
    fail_first_restore: bool,
    fail_baseline: bool,
    fail_final_state: bool,
    cancel_during_final_state: bool,
    cancelled: bool,
    cancel_after_first_operation: bool,
    lifecycle: Vec<String>,
}

#[async_trait::async_trait]
impl CaseAdapter for FakeCaseAdapter {
    async fn read_baseline(
        &mut self,
        _target_id: &str,
    ) -> Result<BTreeMap<String, String>, String> {
        self.lifecycle.push("baseline".into());
        self.baseline_reads += 1;
        if self.fail_baseline {
            self.fail_baseline = false;
            return Err("simulated baseline failure".into());
        }
        Ok(BTreeMap::from([(
            "baseline.power".into(),
            format!("baseline-{}", self.baseline_reads),
        )]))
    }

    async fn execute(
        &mut self,
        _target_id: &str,
        operation: &RuntimeOperation,
        _available_values: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String> {
        self.lifecycle.push(format!("execute:{}", operation.id));
        self.calls.push(operation.id.clone());
        if self.cancel_after_first_operation && self.calls.len() == 1 {
            self.cancelled = true;
        }
        if self.fail_first_operation.as_deref() == Some(&operation.id) {
            self.fail_first_operation = None;
            return Err("simulated operation failure".into());
        }
        Ok(BTreeMap::new())
    }

    async fn execute_with_evidence(
        &mut self,
        target_id: &str,
        operation: &RuntimeOperation,
        available_values: &BTreeMap<String, String>,
    ) -> Result<OperationExecution, String> {
        Ok(OperationExecution {
            outputs: self.execute(target_id, operation, available_values).await?,
            output_source: Some("mock.fake".into()),
            raw_refs: vec!["mock/dispatch.json".into()],
        })
    }

    async fn restore(
        &mut self,
        target_id: &str,
        baseline: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        self.lifecycle.push("restore".into());
        self.restore_calls.push(target_id.to_owned());
        self.restored_baselines
            .push(baseline["baseline.power"].clone());
        if self.fail_first_restore {
            self.fail_first_restore = false;
            Err("simulated restore failure".into())
        } else {
            Ok(())
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    async fn read_final_state(
        &mut self,
        _target_id: &str,
        _baseline: &BTreeMap<String, String>,
        _values: &BTreeMap<String, String>,
    ) -> Result<Option<OperationExecution>, String> {
        self.lifecycle.push("final-state".into());
        if self.fail_final_state {
            return Err("simulated final-state read failure".into());
        }
        if self.cancel_during_final_state {
            self.cancelled = true;
        }
        Ok(Some(OperationExecution {
            outputs: BTreeMap::from([("current.power".into(), "false".into())]),
            output_source: Some("mock.final-state".into()),
            raw_refs: vec!["mock/final-state.json".into()],
        }))
    }

    async fn finalize(
        &mut self,
        _target_id: &str,
        _variant_id: &str,
        _cycle: u32,
    ) -> (Vec<ExpectationResult>, Vec<EvidenceItemResult>) {
        self.lifecycle.push("finalize".into());
        (
            vec![ExpectationResult {
                id: "state".into(),
                status: ExpectationStatus::Passed,
                reason: None,
                evidence_refs: vec!["state/readback.json".into()],
                deadline_at_ms: 100,
            }],
            vec![EvidenceItemResult {
                id: "events".into(),
                status: EvidenceStatus::Error,
                source: Some("hc-events".into()),
                raw_refs: vec![],
                coverage_start_ms: Some(0),
                coverage_end_ms: Some(100),
                coverage_complete: false,
                error: Some("simulated capture write failure".into()),
            }],
        )
    }
}

fn case(target_id: &str, variant_id: &str, operations: &[(&str, &[&str])]) -> CaseSpec {
    CaseSpec {
        target_id: target_id.into(),
        variant_id: variant_id.into(),
        cycle: 1,
        operations: operations
            .iter()
            .map(|(id, requires)| RuntimeOperation {
                id: (*id).into(),
                requires: requires.iter().map(|value| (*value).into()).collect(),
                dispatch_at_ms: 0,
                expected_outputs: Vec::new(),
                attribution: None,
            })
            .collect(),
        core_id: None,
        core_version: None,
        matrix_values: BTreeMap::new(),
    }
}

#[test]
fn final_state_is_captured_before_restore_and_failure_does_not_skip_cleanup() {
    let mut adapter = FakeCaseAdapter {
        fail_final_state: true,
        ..Default::default()
    };
    let result = run_cases(&mut adapter, &[case("target-1", "v", &[("control", &[])])]);

    assert_eq!(
        adapter.lifecycle,
        [
            "baseline",
            "execute:control",
            "final-state",
            "restore",
            "finalize"
        ]
    );
    assert_eq!(result.cases[0].final_state.status, OperationStatus::Error);
    assert_eq!(result.cases[0].cleanup.status, OperationStatus::Completed);
    assert_eq!(adapter.restore_calls, ["target-1"]);
    assert_eq!(result.cases[0].evidence[0].status, EvidenceStatus::Error);
}

#[test]
fn cancellation_during_final_state_keeps_cleanup_and_stops_the_next_case() {
    let mut adapter = FakeCaseAdapter {
        cancel_during_final_state: true,
        ..Default::default()
    };
    let result = run_cases(
        &mut adapter,
        &[
            case("target-1", "first", &[("control", &[])]),
            case("target-1", "second", &[("control", &[])]),
        ],
    );

    assert!(result.cancelled);
    assert_eq!(result.cases[0].cleanup.status, OperationStatus::Completed);
    assert_eq!(result.cases[1].baseline.status, OperationStatus::NotRun);
    assert_eq!(adapter.calls, ["control"]);
    assert_eq!(adapter.restore_calls, ["target-1"]);
    assert_eq!(
        adapter.lifecycle.last().map(String::as_str),
        Some("finalize")
    );
}

#[test]
fn missing_expected_output_is_recorded_and_only_dependent_steps_are_not_run() {
    let mut planned = case(
        "target-1",
        "v",
        &[
            ("dispatch", &[]),
            ("needs-ack", &["accepted"]),
            ("independent", &[]),
        ],
    );
    planned.operations[0].expected_outputs = vec!["accepted".into()];
    let mut adapter = FakeCaseAdapter::default();
    let result = run_cases(&mut adapter, &[planned]);

    assert_eq!(
        result.cases[0].operations[0].status,
        OperationStatus::Missing
    );
    assert_eq!(
        result.cases[0].operations[1].status,
        OperationStatus::NotRun
    );
    assert_eq!(
        result.cases[0].operations[2].status,
        OperationStatus::Completed
    );
    assert_eq!(
        result.cases[0].operations[0].reason.as_deref(),
        Some("expected output 'accepted' is missing")
    );
}

#[test]
fn result_serializes_case_and_operation_trace_without_secret_inputs() {
    let mut planned = case("9007199254740993", "toggle", &[("dispatch", &[])]);
    planned.core_id = Some("switch-power".into());
    planned.core_version = Some("0.5.0-draft".into());
    planned
        .matrix_values
        .insert("screen".into(), serde_json::json!("main"));
    planned.operations[0].attribution = Some(OperationAttribution {
        core_step_id: "hc.dispatches-command".into(),
        implementation: "mock.hc.switch.set_power".into(),
        command_index: 0,
        resolved_inputs: BTreeMap::from([
            ("desiredState".into(), serde_json::json!(true)),
            ("apiToken".into(), serde_json::json!("must-not-appear")),
        ]),
    });
    let mut adapter = FakeCaseAdapter::default();
    let result = run_cases(&mut adapter, &[planned]);
    let json = serde_json::to_value(&result.cases[0]).unwrap();

    assert_eq!(json["coreId"], "switch-power");
    assert_eq!(json["coreVersion"], "0.5.0-draft");
    assert_eq!(json["matrixValues"]["screen"], "main");
    assert_eq!(
        json["operations"][0]["attribution"]["coreStepId"],
        "hc.dispatches-command"
    );
    assert_eq!(json["operations"][0]["attribution"]["commandIndex"], 0);
    assert_eq!(json["operations"][0]["outputSource"], "mock.fake");
    assert_eq!(json["operations"][0]["rawRefs"][0], "mock/dispatch.json");
    assert_eq!(
        json["operations"][0]["attribution"]["resolvedInputs"]["desiredState"],
        true
    );
    assert!(json.to_string().contains("must-not-appear") == false);
}

#[test]
fn failures_do_not_retry_or_stop_independent_operations_cases_or_cleanup() {
    let mut adapter = FakeCaseAdapter {
        fail_first_operation: Some("send".into()),
        fail_first_restore: true,
        ..Default::default()
    };
    let result = run_cases(
        &mut adapter,
        &[
            case(
                "target-1",
                "variant-a",
                &[
                    ("send", &["baseline.power"]),
                    ("independent", &[]),
                    ("needs-output", &["missing.value"]),
                ],
            ),
            case("target-1", "variant-b", &[("send", &["baseline.power"])]),
        ],
    );

    assert_eq!(result.cases[0].operations[0].status, OperationStatus::Error);
    assert_eq!(
        result.cases[0].operations[1].status,
        OperationStatus::Completed
    );
    assert_eq!(
        result.cases[0].operations[2].status,
        OperationStatus::NotRun
    );
    assert_eq!(result.cases[0].cleanup.status, OperationStatus::Error);
    assert_eq!(
        result.cases[1].operations[0].status,
        OperationStatus::Completed
    );
    assert_eq!(result.cases[1].cleanup.status, OperationStatus::Completed);
    assert_eq!(
        adapter
            .calls
            .iter()
            .filter(|id| id.as_str() == "send")
            .count(),
        2
    );
    assert_eq!(
        adapter.baseline_reads, 2,
        "each case captures a fresh baseline"
    );
    assert_eq!(adapter.restore_calls, ["target-1", "target-1"]);
    assert_eq!(adapter.restored_baselines, ["baseline-1", "baseline-2"]);
    assert_eq!(
        result.cases[0].expectations[0].status,
        ExpectationStatus::Passed
    );
    assert_eq!(result.cases[0].evidence[0].status, EvidenceStatus::Error);
}

#[test]
fn baseline_failure_skips_dependent_mutation_and_cleanup() {
    let mut adapter = FakeCaseAdapter {
        fail_baseline: true,
        ..Default::default()
    };
    let result = run_cases(
        &mut adapter,
        &[case("target-1", "v", &[("send", &["baseline.power"])])],
    );

    assert_eq!(result.cases[0].baseline.status, OperationStatus::Error);
    assert_eq!(
        result.cases[0].operations[0].status,
        OperationStatus::NotRun
    );
    assert_eq!(result.cases[0].cleanup.status, OperationStatus::NotRun);
    assert!(adapter.calls.is_empty());
    assert!(adapter.restore_calls.is_empty());
}

#[test]
fn cancellation_stops_new_dispatch_and_a_new_invocation_gets_a_new_run_and_baseline() {
    let mut cancelled_adapter = FakeCaseAdapter {
        cancel_after_first_operation: true,
        ..Default::default()
    };
    let first = run_cases(
        &mut cancelled_adapter,
        &[case("target-1", "v", &[("first", &[]), ("second", &[])])],
    );
    assert!(first.cancelled);
    assert_eq!(first.cases[0].operations[1].status, OperationStatus::NotRun);
    assert_eq!(first.cases[0].cleanup.status, OperationStatus::Completed);
    assert_eq!(
        first.cases[0].final_state.status,
        OperationStatus::Completed
    );
    assert_eq!(cancelled_adapter.calls, ["first"]);
    assert_eq!(
        cancelled_adapter.lifecycle,
        [
            "baseline",
            "execute:first",
            "final-state",
            "restore",
            "finalize"
        ]
    );

    cancelled_adapter.cancelled = false;
    cancelled_adapter.cancel_after_first_operation = false;
    let second = run_cases(
        &mut cancelled_adapter,
        &[case("target-1", "v", &[("first", &["baseline.power"])])],
    );
    assert_ne!(first.run_id, second.run_id);
    assert_eq!(
        second.cases[0].baseline_values["baseline.power"],
        "baseline-2"
    );
    assert_eq!(cancelled_adapter.baseline_reads, 2);
}
