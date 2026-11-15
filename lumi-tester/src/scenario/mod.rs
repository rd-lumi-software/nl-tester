pub mod adapter;
pub mod cli;
pub mod collector;
pub mod compiler;
pub mod contract_v2;
pub mod hc_adapter;
pub mod implementation;
pub mod live;
pub mod loader;
pub mod result;
pub mod runtime;
pub mod scheduler;
pub mod schema;
pub mod simulation;
pub mod types;

pub use adapter::{lumi_hc_v3_pilot_registry, AdapterRegistry, EntrypointBinding};
pub use collector::{
    EvidenceRawArtifactStore, RawArtifactStore, RawCollectionSummary, RawCollectorError,
    RawFrameRecord, RawStreamCollector,
};
pub use compiler::{
    compile_contract_v2, compile_scope, namespace_core_iteration_v2, namespace_core_result_v2,
    plan_contract_v2_cases, resolve_core_step_invocations_v2, CompileError,
    CompiledEvidencePoint, CompiledExpectation,
    CompiledHook, CompiledStep, CompiledSupportingStep, DependencyResolution, ExecutionPlan,
    RequirementStatus, MAX_CONTRACT_V2_CASES, MAX_CORE_ITERATIONS_V2,
};
pub use contract_v2::*;
pub use hc_adapter::{
    capture_hc_ws_window, dispatch_target, host_key_policy_accepts, prepare_target,
    CapabilityMapping, CapabilityValueType, DispatchTargetError, HcCapabilityRegistry,
    HcGetLogSnapshot, HcGetLogTransport, HcLogCollector, HcWsRawCapture, HcWsRawCaptureError,
    PreparedTarget, Ssh2HcGetLogTransport, TargetPreparationStatus, TargetPrepareError,
};
pub use implementation::{
    evaluate_contract_predicate_v2, run_implementation_v2, CommandResultV2,
    ExistingCommandBridgeV2, ImplementationRunResultV2, InvocationIdentityV2,
    ScenarioCommandBridgeV2, TypedObservationV2,
};
pub use loader::{
    load_scenario_bundle, load_scenario_bundle_v2, load_scenario_bundle_with_expected_version,
    parse_scenario, parse_workload_value, scenario_schema_version, ScenarioBundle,
    ScenarioLoadError,
};
pub use result::{
    EvidenceFrame, EvidenceItemResult, EvidenceStatus, ExpectationResult, ExpectationStatus,
    ObservationLedger, OperationAttribution, OperationResult, OperationStatus,
};
pub use runtime::{
    run_cases, run_cases_async, CaseAdapter, CaseResult, CaseSpec, OperationExecution, RunResult,
    RuntimeOperation,
};
pub use scheduler::{dispatch_sequence, DispatchAdapter, DispatchClock, DispatchRecord};
pub use types::*;
