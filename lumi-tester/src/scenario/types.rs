use serde::de::Error as DeError;
use serde::Deserializer;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const SCHEMA_VERSION: &str = "reusable-test/v1alpha1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DocumentKind {
    BusinessTemplate,
    ScenarioConfig,
    EnvironmentProfile,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Scope {
    HcOnly,
    AppOnly,
    FullProduct,
}

impl Scope {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::HcOnly => "hc-only",
            Self::AppOnly => "app-only",
            Self::FullProduct => "full-product",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Actor {
    #[serde(rename = "App", alias = "app")]
    App,
    #[serde(rename = "HC", alias = "hc")]
    Hc,
    #[serde(rename = "Device", alias = "device")]
    Device,
}

impl Actor {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::App => "App",
            Self::Hc => "HC",
            Self::Device => "Device",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum ExecutionKind {
    Act,
    Read,
    Observe,
}

impl ExecutionKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Act => "act",
            Self::Read => "read",
            Self::Observe => "observe",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TemplateDocument {
    pub schema_version: String,
    pub kind: DocumentKind,
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    pub parameters: BTreeMap<String, ParameterSpec>,
    pub flow: BTreeMap<Actor, Vec<TemplateStep>>,
    pub expect: BTreeMap<Actor, Vec<ExpectationSpec>>,
    pub evidence_points: BTreeMap<Actor, Vec<EvidencePointSpec>>,
    pub supporting_flows: BTreeMap<String, Vec<SupportingStep>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ParameterSpec {
    #[serde(rename = "type")]
    pub value_type: String,
    #[serde(default)]
    pub capability: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TemplateStep {
    pub id: String,
    #[serde(default)]
    pub description: Option<String>,
    pub execution: ExecutionKind,
    pub action: String,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub target: Option<Value>,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub save_as: Option<String>,
    #[serde(default)]
    pub expect_value: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExpectationSpec {
    pub id: String,
    pub assertion: String,
    #[serde(default)]
    pub observation: Option<String>,
    #[serde(default)]
    pub evidence_ref: Option<String>,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub applies_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EvidencePointSpec {
    pub id: String,
    pub kind: String,
    pub subject: Actor,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SupportingStep {
    pub id: String,
    pub actor: Actor,
    pub execution: ExecutionKind,
    pub action: String,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub target: Option<Value>,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub save_as: Option<String>,
    #[serde(default)]
    pub expect_value: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScenarioDocument {
    pub schema_version: String,
    pub kind: DocumentKind,
    pub id: String,
    pub template: PathBuf,
    pub template_version: String,
    pub profile: PathBuf,
    pub scope: Scope,
    pub targets: TargetSelection,
    pub workload: WorkloadSpec,
    pub timeouts: TimeoutSpec,
    pub failure_policy: FailurePolicy,
    pub lifecycle: LifecycleSpec,
    pub capture: CaptureSpec,
    pub output: OutputSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TargetSelection {
    pub source: TargetSource,
    pub capability: String,
    pub selection: SelectionMode,
    #[serde(default, deserialize_with = "deserialize_string_ids")]
    pub allowlist: Vec<String>,
    pub execution: TargetExecution,
}

fn deserialize_string_ids<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let values = Vec::<Value>::deserialize(deserializer)?;
    values
        .into_iter()
        .enumerate()
        .map(|(index, value)| match value {
            Value::String(value) => Ok(value),
            _ => Err(D::Error::custom(format!(
                "allowlist[{index}] must be a string entity ID"
            ))),
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TargetSource {
    HcApi,
}

impl TargetSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::HcApi => "hc-api",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SelectionMode {
    AllMatching,
    Allowlist,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TargetExecution {
    Sequential,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WorkloadSpec {
    pub variants: Vec<WorkloadVariant>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WorkloadVariant {
    pub id: String,
    pub sequence: Vec<WorkloadValue>,
    pub cycles: u32,
    pub interval_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum WorkloadValue {
    Boolean(bool),
    Symbolic(SymbolicWorkloadValue),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SymbolicWorkloadValue {
    Baseline,
    OppositeBaseline,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TimeoutSpec {
    pub request_ms: u64,
    pub observe_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FailurePolicy {
    pub retry_count: u32,
    pub quarantine: bool,
    pub block_next_case: bool,
    pub continue_next_case: bool,
    pub on_step_failure: StepFailureMode,
    pub on_unsatisfied_dependency: UnsatisfiedDependencyMode,
    pub on_missing_prerequisite: MissingPrerequisiteMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum StepFailureMode {
    ContinueIndependentSteps,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum UnsatisfiedDependencyMode {
    RecordNotRun,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum MissingPrerequisiteMode {
    RecordFailedCheckAndSkipDependentActions,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LifecycleSpec {
    pub before_case: HookSpec,
    pub after_case: AfterHookSpec,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HookSpec {
    pub hook: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AfterHookSpec {
    pub hook: String,
    pub attempts: u32,
    pub verify: bool,
    pub on_failure: RestoreFailureMode,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RestoreFailureMode {
    ContinueIncludingSameTarget,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CaptureSpec {
    pub start: CaptureStart,
    pub close_after: CaptureEnd,
    pub raw: bool,
    pub redact: bool,
    pub truncate: bool,
    pub log_snapshots: Vec<LogSnapshotPoint>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CaptureStart {
    BeforeFirstDispatch,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CaptureEnd {
    AllDeadlinesAndCleanupFinished,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum LogSnapshotPoint {
    BeforeCase,
    AfterCleanup,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OutputSpec {
    pub root: PathBuf,
    pub new_run_every_invocation: bool,
    pub resume: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EnvironmentProfile {
    pub schema_version: String,
    pub kind: DocumentKind,
    pub hc: HcEnvironment,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HcEnvironment {
    pub adapter: String,
    pub http: HttpEndpoint,
    pub websocket: WebSocketEndpoint,
    pub ssh: SshProfile,
    pub logs: BTreeMap<String, PathBuf>,
    #[serde(default)]
    pub capability_mappings: Vec<CapabilityMapping>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CapabilityMapping {
    pub capability: String,
    pub protocol: String,
    pub cell_model_id: String,
    pub input_idx: u64,
    pub state_vector_index: u64,
    pub value_type: CapabilityValueType,
    pub allowed_values: Vec<serde_json::Value>,
    pub source: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CapabilityValueType {
    Boolean,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HttpEndpoint {
    pub base_url: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WebSocketEndpoint {
    pub url: String,
}
pub use crate::hc::backends::v3::runtime::ssh::{HostKeyPolicy, SshProfile};
