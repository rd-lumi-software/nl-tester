//! Static contract for reusable-test/v2alpha1.
//!
//! This module deliberately describes bindings and command bodies without an
//! execution bridge. Runtime support for the version is a later phase.

use crate::scenario::{Actor, ExecutionKind, Scope};
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const CONTRACT_V2_SCHEMA_VERSION: &str = "reusable-test/v2alpha1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScenarioContractV2 {
    pub schema_version: String,
    pub kind: crate::scenario::DocumentKind,
    pub id: String,
    pub template: PathBuf,
    pub template_version: String,
    pub profile: PathBuf,
    pub scope: Scope,
    pub targets: ContractTargetV2,
    #[serde(default)]
    pub parameters: BTreeMap<String, Value>,
    #[serde(default)]
    pub matrix: BTreeMap<String, Vec<Value>>,
    #[serde(default)]
    pub workload: ScenarioWorkloadV2,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ContractTargetV2 {
    pub capability: String,
    #[serde(default)]
    pub allowlist: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScenarioWorkloadV2 {
    #[serde(default = "default_scenario_cycles")]
    pub cycles: u32,
    #[serde(default)]
    pub variants: Vec<ScenarioVariantV2>,
}

impl Default for ScenarioWorkloadV2 {
    fn default() -> Self {
        Self {
            cycles: default_scenario_cycles(),
            variants: Vec::new(),
        }
    }
}

fn default_scenario_cycles() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScenarioVariantV2 {
    pub id: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioCasePlanV2 {
    pub target_id: String,
    pub matrix_values: BTreeMap<String, Value>,
    pub parameters: BTreeMap<String, Value>,
    pub variant_id: String,
    pub cycle: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TemplateContractV2 {
    pub schema_version: String,
    pub kind: crate::scenario::DocumentKind,
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    pub parameters: BTreeMap<String, TypeSpecV2>,
    pub flow: BTreeMap<Actor, Vec<CoreStepV2>>,
    pub expect: BTreeMap<Actor, Vec<ExpectationContractV2>>,
    pub evidence_points: BTreeMap<Actor, Vec<crate::scenario::EvidencePointSpec>>,
    pub supporting_flows: BTreeMap<String, Vec<SupportingStepV2>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CoreStepV2 {
    pub id: String,
    pub execution: ExecutionKind,
    pub action: String,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub when: Option<CoreConditionV2>,
    #[serde(default, rename = "forEach")]
    pub for_each: Option<CoreRepeatV2>,
    pub inputs: BTreeMap<String, ValueBindingV2>,
    pub outputs: BTreeMap<String, TypeSpecV2>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SupportingStepV2 {
    pub id: String,
    pub actor: Actor,
    pub execution: ExecutionKind,
    pub action: String,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    pub inputs: BTreeMap<String, ValueBindingV2>,
    pub outputs: BTreeMap<String, TypeSpecV2>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "from", rename_all = "camelCase", deny_unknown_fields)]
pub enum ValueBindingV2 {
    Literal { value: Value },
    Parameter { name: String },
    Output { step: String, name: String },
    Item { name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CoreConditionV2 {
    pub value: ValueBindingV2,
    pub operator: String,
    #[serde(default)]
    pub expected: Option<ValueBindingV2>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CoreRepeatV2 {
    pub item: String,
    #[serde(rename = "in")]
    pub values: ValueBindingV2,
    pub max_iterations: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CoreStepInvocationV2 {
    pub step_id: String,
    pub actor: Actor,
    pub execution: ExecutionKind,
    pub action: String,
    pub inputs: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iteration_index: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExpectationContractV2 {
    pub id: String,
    /// A human-readable label; evaluation is defined by observation + predicate.
    pub assertion: String,
    pub observation: ObservationSelectorV2,
    pub predicate: PredicateContractV2,
    #[serde(default)]
    pub requires: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ObservationSelectorV2 {
    pub source: String,
    pub field: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PredicateContractV2 {
    pub operator: String,
    #[serde(default)]
    pub expected: Option<ValueBindingV2>,
}

/// Primitive types use their short YAML spelling (`boolean`, `string`, `number`).
/// Compound types use a tagged object (`{kind: list, items: string}`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum TypeSpecV2 {
    Primitive(PrimitiveTypeV2),
    Compound(CompoundTypeV2),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PrimitiveTypeV2 {
    Boolean,
    String,
    /// Decimal entity identifier accepted by the current HC V3 command API.
    #[serde(rename = "decimal-id")]
    DecimalId,
    Number,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum CompoundTypeV2 {
    Enum {
        values: Vec<Value>,
    },
    List {
        items: Box<TypeSpecV2>,
    },
    Object {
        properties: BTreeMap<String, TypeSpecV2>,
        #[serde(default)]
        required: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EnvironmentProfileContractV2 {
    pub schema_version: String,
    pub kind: crate::scenario::DocumentKind,
    pub environments: BTreeMap<Actor, ActorEnvironmentV2>,
    pub implementations: Vec<ImplementationV2>,
    #[serde(default)]
    pub helpers: BTreeMap<String, HelperV2>,
    #[serde(default, rename = "observationSources")]
    pub observation_sources: BTreeMap<String, ObservationSourceV2>,
    #[serde(default, rename = "scopeEntrypoints")]
    pub scope_entrypoints: Vec<ScopeEntrypointV2>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ActorEnvironmentV2 {
    pub adapter: String,
    #[serde(default, rename = "credentialRefs")]
    pub credential_refs: BTreeMap<String, PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ImplementationV2 {
    pub actor: Actor,
    pub execution: ExecutionKind,
    pub action: String,
    pub inputs: BTreeMap<String, TypeSpecV2>,
    pub outputs: BTreeMap<String, TypeSpecV2>,
    #[serde(default)]
    pub steps: Vec<ImplementationItemV2>,
    #[serde(default, rename = "observationSources")]
    pub observation_sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum ImplementationItemV2 {
    Command {
        #[serde(deserialize_with = "deserialize_command_value")]
        command: Value,
        #[serde(default)]
        capture: BTreeMap<String, CommandOutputSourceV2>,
    },
    Call {
        call: HelperCallV2,
    },
}

fn deserialize_command_value<'de, D>(deserializer: D) -> Result<Value, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HelperCallV2 {
    pub helper: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, HelperInputBindingV2>,
    /// Maps output names in the caller signature to output names returned by
    /// this helper invocation.
    #[serde(default)]
    pub outputs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "from", rename_all = "kebab-case", deny_unknown_fields)]
pub enum CommandOutputSourceV2 {
    /// A JSON Pointer into the normalized result returned by the existing
    /// command adapter. Empty pointer selects the full normalized value.
    Command { pointer: String },
    /// Read a typed UI field after the command using the existing platform
    /// driver. Supported fields are deliberately narrow and explicit.
    Ui {
        selector: Value,
        field: UiObservationFieldV2,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UiObservationFieldV2 {
    Text,
    Visible,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "from", rename_all = "camelCase", deny_unknown_fields)]
pub enum HelperInputBindingV2 {
    Literal { value: Value },
    Input { name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HelperV2 {
    pub inputs: BTreeMap<String, TypeSpecV2>,
    pub outputs: BTreeMap<String, TypeSpecV2>,
    pub steps: Vec<ImplementationItemV2>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ObservationSourceV2 {
    pub actor: Actor,
    pub fields: BTreeMap<String, TypeSpecV2>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScopeEntrypointV2 {
    pub scope: Scope,
    pub capability: String,
    pub actor: Actor,
    pub execution: ExecutionKind,
    pub action: String,
}

#[derive(Debug, Clone)]
pub struct ContractBundleV2 {
    pub scenario_path: PathBuf,
    pub template_path: PathBuf,
    pub profile_path: PathBuf,
    pub scenario: ScenarioContractV2,
    pub template: TemplateContractV2,
    pub profile: EnvironmentProfileContractV2,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub struct ImplementationKeyV2 {
    pub actor: Actor,
    pub execution: ExecutionKind,
    pub action: String,
}

impl ImplementationV2 {
    pub fn key(&self) -> ImplementationKeyV2 {
        ImplementationKeyV2 {
            actor: self.actor.clone(),
            execution: self.execution.clone(),
            action: self.action.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedImplementationV2 {
    pub key: ImplementationKeyV2,
    pub core_step_ids: Vec<String>,
    pub prerequisites: Vec<CorePrerequisiteV2>,
    pub command_count: usize,
    pub helper_calls: Vec<String>,
    pub observation_sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorePrerequisiteV2 {
    pub step_id: String,
    pub after: Vec<String>,
    pub requires: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ContractPlanV2 {
    pub scope: Scope,
    pub capability: String,
    pub entrypoint: ScopeEntrypointV2,
    pub bindings: Vec<ResolvedImplementationV2>,
    pub outside_scope_step_ids: Vec<String>,
    pub matrix_combination_count: usize,
    pub variant_count: usize,
    pub cycles: u32,
    pub cases_per_target: usize,
    pub total_case_count: Option<usize>,
    pub workload_control_upper_bound_per_case: usize,
    pub workload_control_upper_bound_per_target: usize,
    pub cleanup_control_count_per_target: usize,
    pub unsupported_capabilities: Vec<UnsupportedCapabilityV2>,
    /// `false` is intentional until the command bridge and runtime phases land.
    pub runtime_supported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UnsupportedCapabilityV2 {
    pub capability: String,
    pub reason: String,
}
