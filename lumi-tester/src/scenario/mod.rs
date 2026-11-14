pub mod adapter;
pub mod cli;
pub mod collector;
pub mod compiler;
pub mod hc_adapter;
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
    compile_scope, CompileError, CompiledEvidencePoint, CompiledExpectation, CompiledHook,
    CompiledStep, CompiledSupportingStep, DependencyResolution, ExecutionPlan, RequirementStatus,
};
pub use hc_adapter::{
    capture_hc_ws_window, dispatch_target, host_key_policy_accepts, prepare_target,
    CapabilityMapping, CapabilityValueType, DispatchTargetError, HcCapabilityRegistry,
    HcGetLogSnapshot, HcGetLogTransport, HcLogCollector, HcWsRawCapture, HcWsRawCaptureError,
    PreparedTarget, Ssh2HcGetLogTransport, TargetPreparationStatus, TargetPrepareError,
};
pub use loader::{
    load_scenario_bundle, load_scenario_bundle_with_expected_version, parse_scenario,
    parse_workload_value, ScenarioBundle, ScenarioLoadError,
};
pub use result::{
    EvidenceFrame, EvidenceItemResult, EvidenceStatus, ExpectationResult, ExpectationStatus,
    ObservationLedger, OperationResult, OperationStatus,
};
pub use runtime::{run_cases, CaseAdapter, CaseResult, CaseSpec, RunResult, RuntimeOperation};
pub use scheduler::{dispatch_sequence, DispatchAdapter, DispatchClock, DispatchRecord};
pub use types::*;
