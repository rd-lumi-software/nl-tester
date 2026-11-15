use crate::parser::types::TestCommand;
use crate::parser::yaml::parse_command_value;
use crate::scenario::contract_v2::*;
use crate::scenario::loader::ScenarioLoadError;
use crate::scenario::{
    Actor, AdapterRegistry, EntrypointBinding, EvidencePointSpec, ExecutionKind, ExpectationSpec,
    ScenarioDocument, Scope, SupportingStep, TemplateDocument, TemplateStep,
};
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CompileError {
    #[error("template contains no flow steps")]
    EmptyFlow,
}

/// Maximum number of expanded v2alpha1 cases accepted by the core planner.
/// The case count is checked before any adapter is invoked.
pub const MAX_CONTRACT_V2_CASES: usize = 10_000;
pub const MAX_CORE_ITERATIONS_V2: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequirementStatus {
    Ready,
    MissingSource,
    OutsideScope,
}

impl RequirementStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::MissingSource => "missing_source",
            Self::OutsideScope => "outside_scope",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DependencyResolution {
    InScopeStep { step_id: String },
    ScopeEntrypoint { step_id: String },
    ExternalObservation { step_id: String, source: String },
    MissingSource { step_id: String, reason: String },
}

#[derive(Debug, Clone)]
pub struct CompiledStep {
    pub actor: Actor,
    pub step: TemplateStep,
    pub status: RequirementStatus,
    pub source: Option<String>,
    pub dependency_resolutions: Vec<DependencyResolution>,
}

#[derive(Debug, Clone)]
pub struct CompiledSupportingStep {
    pub actor: Actor,
    pub step: SupportingStep,
    pub status: RequirementStatus,
    pub source: Option<String>,
    pub dependency_resolutions: Vec<DependencyResolution>,
}

#[derive(Debug, Clone)]
pub struct CompiledHook {
    pub name: String,
    pub steps: Vec<CompiledSupportingStep>,
}

#[derive(Debug, Clone)]
pub struct CompiledExpectation {
    pub actor: Actor,
    pub spec: ExpectationSpec,
    pub status: RequirementStatus,
    pub source: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CompiledEvidencePoint {
    pub actor: Actor,
    pub spec: EvidencePointSpec,
    pub status: RequirementStatus,
    pub source: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ExecutionPlan {
    pub scope: Scope,
    pub capability: String,
    pub can_execute: bool,
    pub entrypoint: Option<EntrypointBinding>,
    pub steps: Vec<CompiledStep>,
    pub outside_scope_step_ids: Vec<String>,
    pub expectations: Vec<CompiledExpectation>,
    pub evidence_points: Vec<CompiledEvidencePoint>,
    pub lifecycle_hooks: Vec<CompiledHook>,
    pub diagnostics: Vec<String>,
}

pub fn compile_scope(
    template: &TemplateDocument,
    scenario: &ScenarioDocument,
    registry: &AdapterRegistry,
) -> Result<ExecutionPlan, CompileError> {
    if template.flow.values().all(Vec::is_empty) {
        return Err(CompileError::EmptyFlow);
    }
    let all_steps = template
        .flow
        .iter()
        .flat_map(|(actor, steps)| {
            steps
                .iter()
                .map(|step| (step.id.clone(), (actor.clone(), step.action.clone())))
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut all_steps = all_steps;
    for steps in template.supporting_flows.values() {
        all_steps.extend(
            steps
                .iter()
                .map(|step| (step.id.clone(), (step.actor.clone(), step.action.clone()))),
        );
    }
    let entrypoint = registry
        .entrypoint(&scenario.scope, &scenario.targets.capability)
        .cloned();
    let mut diagnostics = Vec::new();
    if entrypoint.is_none() {
        diagnostics.push(format!(
            "no registered {:?} entrypoint for capability '{}'",
            scenario.scope, scenario.targets.capability
        ));
    }
    let mut steps = Vec::new();
    let mut outside_scope_step_ids = Vec::new();
    let mut executable_actions_ready = entrypoint
        .as_ref()
        .is_some_and(|binding| registry.source_available(&binding.source));

    for (actor, actor_steps) in &template.flow {
        for step in actor_steps {
            if !actor_in_scope(&scenario.scope, actor) {
                outside_scope_step_ids.push(step.id.clone());
                continue;
            }
            let (status, source) = action_status(
                registry,
                actor,
                &step.execution,
                &step.action,
                step.source.as_deref(),
            );
            if matches!(step.execution, ExecutionKind::Act | ExecutionKind::Read)
                && status != RequirementStatus::Ready
            {
                executable_actions_ready = false;
            }
            let dependency_resolutions = step
                .after
                .iter()
                .map(|dependency| {
                    resolve_dependency(
                        dependency,
                        &scenario.scope,
                        entrypoint.as_ref(),
                        &all_steps,
                        registry,
                    )
                })
                .collect();
            steps.push(CompiledStep {
                actor: actor.clone(),
                step: step.clone(),
                status,
                source,
                dependency_resolutions,
            });
        }
    }

    let expectations = template
        .expect
        .iter()
        .flat_map(|(actor, specs)| {
            specs
                .iter()
                .map(|spec| compile_expectation(actor, spec, &scenario.scope, template, registry))
        })
        .collect();
    let evidence_points = template
        .evidence_points
        .iter()
        .flat_map(|(actor, specs)| {
            specs
                .iter()
                .map(|spec| compile_evidence(actor, spec, &scenario.scope, registry))
        })
        .collect();
    let lifecycle_hooks = [
        &scenario.lifecycle.before_case.hook,
        &scenario.lifecycle.after_case.hook,
    ]
    .iter()
    .map(|name| {
        let hook_steps = template
            .supporting_flows
            .get(*name)
            .into_iter()
            .flatten()
            .map(|step| {
                compile_supporting_step(
                    step,
                    &scenario.scope,
                    entrypoint.as_ref(),
                    &all_steps,
                    registry,
                )
            })
            .collect();
        CompiledHook {
            name: (*name).clone(),
            steps: hook_steps,
        }
    })
    .collect::<Vec<_>>();

    if lifecycle_hooks
        .iter()
        .flat_map(|hook| &hook.steps)
        .any(|step| {
            matches!(
                step.step.execution,
                ExecutionKind::Act | ExecutionKind::Read
            ) && step.status != RequirementStatus::Ready
        })
    {
        executable_actions_ready = false;
    }
    Ok(ExecutionPlan {
        scope: scenario.scope.clone(),
        capability: scenario.targets.capability.clone(),
        can_execute: executable_actions_ready,
        entrypoint,
        steps,
        outside_scope_step_ids,
        expectations,
        evidence_points,
        lifecycle_hooks,
        diagnostics,
    })
}

fn compile_expectation(
    actor: &Actor,
    spec: &ExpectationSpec,
    scope: &Scope,
    template: &TemplateDocument,
    registry: &AdapterRegistry,
) -> CompiledExpectation {
    if !actor_in_scope(scope, actor) {
        return CompiledExpectation {
            actor: actor.clone(),
            spec: spec.clone(),
            status: RequirementStatus::OutsideScope,
            source: None,
        };
    }
    let declared = registry.assertion_source(&spec.assertion);
    let requested_matches = spec
        .source
        .as_deref()
        .is_none_or(|source| Some(source) == declared);
    let observation_source = spec.observation.as_deref().and_then(|id| {
        template
            .flow
            .values()
            .flatten()
            .find(|step| step.id == id)
            .and_then(|step| {
                registry.action_source(&actor_of_step(template, id), &step.execution, &step.action)
            })
    });
    let observation_resolved = spec.observation.is_none()
        || observation_source
            .is_some_and(|observed| Some(observed) == registry.assertion_source(&spec.assertion));
    let source = declared.map(str::to_owned);
    let status = if declared.is_some_and(|source| registry.source_available(source))
        && requested_matches
        && observation_resolved
    {
        RequirementStatus::Ready
    } else {
        RequirementStatus::MissingSource
    };
    CompiledExpectation {
        actor: actor.clone(),
        spec: spec.clone(),
        status,
        source,
    }
}

fn actor_of_step(template: &TemplateDocument, id: &str) -> Actor {
    template
        .flow
        .iter()
        .find_map(|(actor, steps)| {
            steps
                .iter()
                .any(|step| step.id == id)
                .then(|| actor.clone())
        })
        .unwrap_or(Actor::Hc)
}

fn compile_evidence(
    actor: &Actor,
    spec: &EvidencePointSpec,
    scope: &Scope,
    registry: &AdapterRegistry,
) -> CompiledEvidencePoint {
    if !actor_in_scope(scope, actor) {
        return CompiledEvidencePoint {
            actor: actor.clone(),
            spec: spec.clone(),
            status: RequirementStatus::OutsideScope,
            source: None,
        };
    }
    let source = registry
        .evidence_source(&spec.subject, &spec.kind)
        .map(str::to_owned);
    let status = if source
        .as_deref()
        .is_some_and(|source| registry.source_available(source))
    {
        RequirementStatus::Ready
    } else {
        RequirementStatus::MissingSource
    };
    CompiledEvidencePoint {
        actor: actor.clone(),
        spec: spec.clone(),
        status,
        source,
    }
}

fn compile_supporting_step(
    step: &SupportingStep,
    scope: &Scope,
    entrypoint: Option<&EntrypointBinding>,
    all_steps: &std::collections::BTreeMap<String, (Actor, String)>,
    registry: &AdapterRegistry,
) -> CompiledSupportingStep {
    let (status, source) = if actor_in_scope(scope, &step.actor) {
        action_status(
            registry,
            &step.actor,
            &step.execution,
            &step.action,
            step.source.as_deref(),
        )
    } else {
        (RequirementStatus::OutsideScope, None)
    };
    let dependency_resolutions = step
        .after
        .iter()
        .map(|dependency| resolve_dependency(dependency, scope, entrypoint, all_steps, registry))
        .collect();
    CompiledSupportingStep {
        actor: step.actor.clone(),
        step: step.clone(),
        status,
        source,
        dependency_resolutions,
    }
}

fn action_status(
    registry: &AdapterRegistry,
    actor: &Actor,
    execution: &ExecutionKind,
    action: &str,
    declared_source: Option<&str>,
) -> (RequirementStatus, Option<String>) {
    let source = registry.action_source(actor, execution, action);
    let matches = declared_source.is_none_or(|declared| Some(declared) == source);
    let ready = source.is_some_and(|source| registry.source_available(source)) && matches;
    (
        if ready {
            RequirementStatus::Ready
        } else {
            RequirementStatus::MissingSource
        },
        source.map(str::to_owned),
    )
}

fn resolve_dependency(
    dependency: &str,
    scope: &Scope,
    entrypoint: Option<&EntrypointBinding>,
    all_steps: &std::collections::BTreeMap<String, (Actor, String)>,
    registry: &AdapterRegistry,
) -> DependencyResolution {
    if let Some(entrypoint) = entrypoint.filter(|binding| binding.trigger_step_id == dependency) {
        return DependencyResolution::ScopeEntrypoint {
            step_id: entrypoint.trigger_step_id.clone(),
        };
    }
    let Some((actor, action)) = all_steps.get(dependency) else {
        return DependencyResolution::MissingSource {
            step_id: dependency.into(),
            reason: "dependency is absent from the compiled template".into(),
        };
    };
    if actor_in_scope(scope, actor) {
        return DependencyResolution::InScopeStep {
            step_id: dependency.into(),
        };
    }
    match registry.observation_source(actor, action) {
        Some(source) if registry.source_available(source) => {
            DependencyResolution::ExternalObservation {
                step_id: dependency.into(),
                source: source.into(),
            }
        }
        _ => DependencyResolution::MissingSource {
            step_id: dependency.into(),
            reason: format!("no registered observation source for {action}"),
        },
    }
}

fn actor_in_scope(scope: &Scope, actor: &Actor) -> bool {
    matches!(scope, Scope::FullProduct)
        || matches!(
            (scope, actor),
            (Scope::HcOnly, Actor::Hc) | (Scope::AppOnly, Actor::App)
        )
}

/// Resolve and validate a v2alpha1 contract without executing implementation
/// commands. This is a compile-time contract check, not a runtime plan.
pub fn compile_contract_v2(bundle: &ContractBundleV2) -> Result<ContractPlanV2, ScenarioLoadError> {
    validate_v2_scenario_parameters(bundle)?;
    validate_v2_profile_definitions(&bundle.profile)?;
    validate_v2_core_graph(&bundle.template)?;
    validate_v2_core_bindings(&bundle.template, &bundle.profile, &bundle.scenario.scope)?;
    validate_v2_expectations(bundle)?;

    let scenario = &bundle.scenario;
    let matrix_combination_count = scenario.matrix.values().try_fold(1usize, |count, values| {
        count.checked_mul(values.len())
    }).ok_or_else(|| ScenarioLoadError::InvalidField {
        field: "scenario.matrix".into(),
        reason: "matrix combination count overflow".into(),
    })?;
    let variant_count = scenario.workload.variants.len().max(1);
    let cases_per_target = matrix_combination_count
        .checked_mul(variant_count)
        .and_then(|count| count.checked_mul(scenario.workload.cycles as usize))
        .ok_or_else(|| ScenarioLoadError::InvalidField {
            field: "scenario".into(),
            reason: "expanded per-target case count overflow".into(),
        })?;
    let total_case_count = if scenario.targets.allowlist.is_empty() {
        None
    } else {
        Some(
            cases_per_target
                .checked_mul(scenario.targets.allowlist.len())
                .ok_or_else(|| ScenarioLoadError::InvalidField {
                    field: "scenario.targets.allowlist".into(),
                    reason: "expanded case count overflow".into(),
                })?,
        )
    };
    let workload_control_upper_bound_per_case = bundle
        .template
        .flow
        .iter()
        .filter(|(actor, _)| actor_in_scope(&scenario.scope, actor))
        .flat_map(|(_, steps)| steps)
        .filter(|step| step.execution == ExecutionKind::Act)
        .try_fold(0usize, |count, step| {
            count.checked_add(
                step.for_each
                    .as_ref()
                    .map(|repeat| repeat.max_iterations)
                    .unwrap_or(1),
            )
        })
        .ok_or_else(|| ScenarioLoadError::InvalidField {
            field: "template.flow".into(),
            reason: "workload control count overflow".into(),
        })?;
    let workload_control_upper_bound_per_target = cases_per_target
        .checked_mul(workload_control_upper_bound_per_case)
        .ok_or_else(|| ScenarioLoadError::InvalidField {
            field: "scenario".into(),
            reason: "workload control count overflow".into(),
        })?;
    let matches = bundle
        .profile
        .scope_entrypoints
        .iter()
        .filter(|entrypoint| {
            entrypoint.scope == scenario.scope
                && entrypoint.capability == scenario.targets.capability
        })
        .collect::<Vec<_>>();
    let entrypoint = match matches.as_slice() {
        [] => {
            return contract_invalid(
                "profile.scopeEntrypoints",
                format!(
                    "no scope entrypoint for scope '{}' and capability '{}'",
                    scenario.scope.as_str(),
                    scenario.targets.capability
                ),
            )
        }
        [entrypoint] => (*entrypoint).clone(),
        _ => {
            return contract_invalid(
                "profile.scopeEntrypoints",
                format!(
                    "ambiguous scope entrypoint for scope '{}' and capability '{}'",
                    scenario.scope.as_str(),
                    scenario.targets.capability
                ),
            )
        }
    };
    if !actor_in_scope(&scenario.scope, &entrypoint.actor) {
        return contract_invalid(
            "profile.scopeEntrypoints",
            "entrypoint actor is outside the selected scope",
        );
    }
    let entrypoint_key = ImplementationKeyV2 {
        actor: entrypoint.actor.clone(),
        execution: entrypoint.execution.clone(),
        action: entrypoint.action.clone(),
    };
    if entrypoint.execution != ExecutionKind::Act {
        return contract_invalid(
            "profile.scopeEntrypoints",
            "scope entrypoint must use execution: act",
        );
    }
    if !bundle
        .profile
        .implementations
        .iter()
        .any(|implementation| implementation.key() == entrypoint_key)
    {
        return contract_invalid(
            "profile.scopeEntrypoints",
            "entrypoint has no matching implementation",
        );
    }
    let entrypoint_steps = bundle
        .template
        .flow
        .iter()
        .filter(|(actor, _)| *actor == &entrypoint.actor)
        .flat_map(|(_, steps)| steps)
        .filter(|step| step.execution == entrypoint.execution && step.action == entrypoint.action)
        .count();
    if entrypoint_steps != 1 {
        return contract_invalid(
            "profile.scopeEntrypoints",
            format!("entrypoint must resolve to exactly one core step; found {entrypoint_steps}"),
        );
    }

    let mut grouped = BTreeMap::<ImplementationKeyV2, ResolvedImplementationV2>::new();
    let mut outside_scope_step_ids = Vec::new();
    for (actor, steps) in &bundle.template.flow {
        for step in steps {
            if !actor_in_scope(&scenario.scope, actor) {
                outside_scope_step_ids.push(step.id.clone());
                continue;
            }
            let key = ImplementationKeyV2 {
                actor: actor.clone(),
                execution: step.execution.clone(),
                action: step.action.clone(),
            };
            let implementation = bundle
                .profile
                .implementations
                .iter()
                .find(|implementation| implementation.key() == key)
                .expect("in-scope implementation checked in binding validation");
            let resolved = grouped
                .entry(key.clone())
                .or_insert_with(|| ResolvedImplementationV2 {
                    key,
                    core_step_ids: Vec::new(),
                    prerequisites: Vec::new(),
                    command_count: implementation
                        .steps
                        .iter()
                        .filter(|step| matches!(step, ImplementationItemV2::Command { .. }))
                        .count(),
                    helper_calls: implementation
                        .steps
                        .iter()
                        .filter_map(|step| match step {
                            ImplementationItemV2::Call { call } => Some(call.helper.clone()),
                            ImplementationItemV2::Command { .. } => None,
                        })
                        .collect(),
                    observation_sources: implementation.observation_sources.clone(),
                });
            resolved.core_step_ids.push(step.id.clone());
            resolved.prerequisites.push(CorePrerequisiteV2 {
                step_id: step.id.clone(),
                after: step.after.clone(),
                requires: step.requires.clone(),
            });
        }
    }
    let mut bindings = grouped.into_values().collect::<Vec<_>>();
    bindings.sort_by(|left, right| left.key.cmp(&right.key));
    outside_scope_step_ids.sort();

    Ok(ContractPlanV2 {
        scope: scenario.scope.clone(),
        capability: scenario.targets.capability.clone(),
        entrypoint,
        bindings,
        outside_scope_step_ids,
        matrix_combination_count,
        variant_count,
        cycles: scenario.workload.cycles,
        cases_per_target,
        total_case_count,
        workload_control_upper_bound_per_case,
        workload_control_upper_bound_per_target,
        cleanup_control_count_per_target: 0,
        unsupported_capabilities: vec![UnsupportedCapabilityV2 {
            capability: "runtime-execution".into(),
            reason: "v2alpha1 execution remains gated on runtime integration".into(),
        }],
        runtime_supported: false,
    })
}

fn validate_v2_scenario_parameters(bundle: &ContractBundleV2) -> Result<(), ScenarioLoadError> {
    let scenario = &bundle.scenario;
    let mut allowlist = BTreeSet::new();
    for target in &scenario.targets.allowlist {
        if target.trim().is_empty() || !allowlist.insert(target.as_str()) {
            return contract_invalid(
                "scenario.targets.allowlist",
                "target IDs must be non-empty unique strings",
            );
        }
    }
    if scenario.workload.cycles == 0 {
        return contract_invalid("scenario.workload.cycles", "must be greater than zero");
    }
    for (name, value) in &scenario.parameters {
        let Some(expected) = bundle.template.parameters.get(name) else {
            return contract_invalid(
                format!("scenario.parameters.{name}"),
                format!("unknown template parameter '{name}'"),
            );
        };
        if !type_accepts_value(expected, value) {
            return contract_invalid(
                format!("scenario.parameters.{name}"),
                "type mismatch for scenario parameter",
            );
        }
    }
    for (name, values) in &scenario.matrix {
        let Some(expected) = bundle.template.parameters.get(name) else {
            return contract_invalid(
                format!("scenario.matrix.{name}"),
                format!("unknown template parameter '{name}'"),
            );
        };
        if values.is_empty() {
            return contract_invalid(
                format!("scenario.matrix.{name}"),
                "matrix axis must not be empty",
            );
        }
        for (index, value) in values.iter().enumerate() {
            if !type_accepts_value(expected, value) {
                return contract_invalid(
                    format!("scenario.matrix.{name}[{index}]"),
                    "type mismatch for matrix value",
                );
            }
        }
    }
    let mut variant_ids = BTreeSet::new();
    let variants = if scenario.workload.variants.is_empty() {
        vec![ScenarioVariantV2 {
            id: "default".into(),
            parameters: BTreeMap::new(),
        }]
    } else {
        scenario.workload.variants.clone()
    };
    for (index, variant) in variants.iter().enumerate() {
        if variant.id.trim().is_empty() || !variant_ids.insert(variant.id.as_str()) {
            return contract_invalid(
                format!("scenario.workload.variants[{index}].id"),
                "variant IDs must be non-empty and unique",
            );
        }
        for (name, value) in &variant.parameters {
            let Some(expected) = bundle.template.parameters.get(name) else {
                return contract_invalid(
                    format!("scenario.workload.variants[{index}].parameters.{name}"),
                    format!("unknown template parameter '{name}'"),
                );
            };
            if !type_accepts_value(expected, value) {
                return contract_invalid(
                    format!("scenario.workload.variants[{index}].parameters.{name}"),
                    "type mismatch for workload parameter",
                );
            }
        }
        for name in bundle.template.parameters.keys() {
            if !scenario.parameters.contains_key(name)
                && !scenario.matrix.contains_key(name)
                && !variant.parameters.contains_key(name)
            {
                return contract_invalid(
                    format!("scenario.parameters.{name}"),
                    "parameter is not supplied by scenario parameters, matrix, or every workload variant",
                );
            }
        }
    }
    for (actor, steps) in &bundle.template.flow {
        for step in steps {
            let Some(repeat) = &step.for_each else {
                continue;
            };
            let repeat_field = format!("template.flow.{}.{}.forEach", actor.as_str(), step.id);
            if repeat.max_iterations == 0 {
                return contract_invalid(&repeat_field, "maxIterations must be greater than zero");
            }
            if repeat.max_iterations > MAX_CORE_ITERATIONS_V2 {
                return contract_invalid(
                    &repeat_field,
                    format!("maxIterations exceeds configured limit {MAX_CORE_ITERATIONS_V2}"),
                );
            }
            let ValueBindingV2::Parameter { name } = &repeat.values else {
                continue;
            };
            for variant in &variants {
                let candidates = if let Some(value) = variant.parameters.get(name) {
                    vec![value]
                } else if let Some(values) = scenario.matrix.get(name) {
                    values.iter().collect::<Vec<_>>()
                } else {
                    scenario.parameters.get(name).into_iter().collect::<Vec<_>>()
                };
                for value in candidates {
                    if let Some(values) = value.as_sequence() {
                        if values.len() > repeat.max_iterations {
                            return contract_invalid(
                                &repeat_field,
                                format!(
                                    "input parameter '{name}' has {} values, exceeding maxIterations {}",
                                    values.len(),
                                    repeat.max_iterations
                                ),
                            );
                        }
                    }
                }
            }
        }
    }
    let matrix_count = scenario.matrix.values().try_fold(1usize, |count, values| {
        count.checked_mul(values.len())
    });
    let expanded = matrix_count
        .and_then(|count| count.checked_mul(variants.len()))
        .and_then(|count| count.checked_mul(scenario.workload.cycles as usize))
        .ok_or_else(|| ScenarioLoadError::InvalidField {
            field: "scenario".into(),
            reason: "expanded per-target case count overflow".into(),
        })?;
    if expanded > MAX_CONTRACT_V2_CASES {
        return contract_invalid(
            "scenario",
            format!(
                "case count {expanded} per target exceeds configured limit {MAX_CONTRACT_V2_CASES}"
            ),
        );
    }
    Ok(())
}

/// Expand fresh discovered target IDs, typed matrix axes, workload variants,
/// and cycles into deterministic case plans. No adapter or transport is opened.
pub fn plan_contract_v2_cases(
    bundle: &ContractBundleV2,
    discovered_target_ids: &[String],
    max_cases: usize,
) -> Result<Vec<ScenarioCasePlanV2>, ScenarioLoadError> {
    let scenario = &bundle.scenario;
    if scenario.workload.cycles == 0 {
        return contract_invalid("scenario.workload.cycles", "must be greater than zero");
    }

    let mut discovered = BTreeSet::new();
    for target in discovered_target_ids {
        if target.trim().is_empty() || !discovered.insert(target.as_str()) {
            return contract_invalid(
                "discoveredTargetIds",
                "target IDs must be non-empty and unique strings",
            );
        }
    }
    let targets = if scenario.targets.allowlist.is_empty() {
        discovered_target_ids.to_vec()
    } else {
        let mut allowlist_seen = BTreeSet::new();
        for target in &scenario.targets.allowlist {
            if target.trim().is_empty() || !allowlist_seen.insert(target.as_str()) {
                return contract_invalid(
                    "scenario.targets.allowlist",
                    "target IDs must be non-empty and unique strings",
                );
            }
            if !discovered.contains(target.as_str()) {
                return contract_invalid(
                    "scenario.targets.allowlist",
                    format!("allowlisted target '{target}' is absent from fresh discovery"),
                );
            }
        }
        scenario.targets.allowlist.clone()
    };
    if targets.is_empty() {
        return contract_invalid(
            "discoveredTargetIds",
            "fresh discovery yielded no selected targets",
        );
    }

    let mut matrix_axes = Vec::<(String, Vec<Value>)>::new();
    for (name, values) in &scenario.matrix {
        let Some(expected) = bundle.template.parameters.get(name) else {
            return contract_invalid(
                format!("scenario.matrix.{name}"),
                format!("unknown template parameter '{name}'"),
            );
        };
        if values.is_empty() {
            return contract_invalid(
                format!("scenario.matrix.{name}"),
                format!("matrix axis '{name}' must not be empty"),
            );
        }
        for (index, value) in values.iter().enumerate() {
            if !type_accepts_value(expected, value) {
                return contract_invalid(
                    format!("scenario.matrix.{name}[{index}]"),
                    "type mismatch for matrix value",
                );
            }
        }
        matrix_axes.push((name.clone(), values.clone()));
    }
    for (name, value) in &scenario.parameters {
        let Some(expected) = bundle.template.parameters.get(name) else {
            return contract_invalid(
                format!("scenario.parameters.{name}"),
                format!("unknown template parameter '{name}'"),
            );
        };
        if !type_accepts_value(expected, value) {
            return contract_invalid(
                format!("scenario.parameters.{name}"),
                "type mismatch for scenario parameter",
            );
        }
    }

    let variants = if scenario.workload.variants.is_empty() {
        vec![ScenarioVariantV2 {
            id: "default".into(),
            parameters: BTreeMap::new(),
        }]
    } else {
        scenario.workload.variants.clone()
    };
    let mut variant_ids = BTreeSet::new();
    for (index, variant) in variants.iter().enumerate() {
        if variant.id.trim().is_empty() || !variant_ids.insert(variant.id.as_str()) {
            return contract_invalid(
                format!("scenario.workload.variants[{index}].id"),
                "variant IDs must be non-empty and unique",
            );
        }
        for (name, value) in &variant.parameters {
            let Some(expected) = bundle.template.parameters.get(name) else {
                return contract_invalid(
                    format!("scenario.workload.variants[{index}].parameters.{name}"),
                    format!("unknown template parameter '{name}'"),
                );
            };
            if !type_accepts_value(expected, value) {
                return contract_invalid(
                    format!("scenario.workload.variants[{index}].parameters.{name}"),
                    "type mismatch for workload parameter",
                );
            }
        }
    }

    let matrix_count = matrix_axes.iter().try_fold(1usize, |count, (_, values)| {
        count.checked_mul(values.len())
    });
    let matrix_count = matrix_count.ok_or_else(|| ScenarioLoadError::InvalidField {
        field: "scenario.matrix".into(),
        reason: "matrix combination count overflow".into(),
    })?;
    let case_count = targets
        .len()
        .checked_mul(matrix_count)
        .and_then(|count| count.checked_mul(variants.len()))
        .and_then(|count| count.checked_mul(scenario.workload.cycles as usize))
        .ok_or_else(|| ScenarioLoadError::InvalidField {
            field: "scenario".into(),
            reason: "expanded case count overflow".into(),
        })?;
    if case_count > max_cases {
        return contract_invalid(
            "scenario",
            format!("case count {case_count} exceeds configured limit {max_cases}"),
        );
    }

    let mut combinations = vec![BTreeMap::new()];
    for (name, values) in matrix_axes {
        let mut expanded = Vec::with_capacity(combinations.len() * values.len());
        for combination in &combinations {
            for value in &values {
                let mut next = combination.clone();
                next.insert(name.clone(), value.clone());
                expanded.push(next);
            }
        }
        combinations = expanded;
    }

    let mut cases = Vec::with_capacity(case_count);
    for target_id in targets {
        for matrix_values in &combinations {
            for variant in &variants {
                let mut parameters = scenario.parameters.clone();
                parameters.extend(matrix_values.clone());
                parameters.extend(variant.parameters.clone());
                for name in bundle.template.parameters.keys() {
                    if !parameters.contains_key(name) {
                        return contract_invalid(
                            format!("scenario.parameters.{name}"),
                            "runtime parameter is not supplied by scenario parameters, matrix, or workload variant",
                        );
                    }
                }
                validate_case_repeat_limits(bundle, &parameters)?;
                for cycle in 0..scenario.workload.cycles {
                    cases.push(ScenarioCasePlanV2 {
                        target_id: target_id.clone(),
                        matrix_values: matrix_values.clone(),
                        parameters: parameters.clone(),
                        variant_id: variant.id.clone(),
                        cycle,
                    });
                }
            }
        }
    }
    Ok(cases)
}

fn validate_case_repeat_limits(
    bundle: &ContractBundleV2,
    parameters: &BTreeMap<String, Value>,
) -> Result<(), ScenarioLoadError> {
    for (actor, steps) in &bundle.template.flow {
        for step in steps {
            let Some(repeat) = &step.for_each else {
                continue;
            };
            let ValueBindingV2::Parameter { name } = &repeat.values else {
                continue;
            };
            if let Some(values) = parameters.get(name).and_then(Value::as_sequence) {
                if values.len() > repeat.max_iterations {
                    return contract_invalid(
                        format!("template.flow.{}.{}.forEach", actor.as_str(), step.id),
                        format!(
                            "input parameter '{name}' has {} values, exceeding maxIterations {}",
                            values.len(),
                            repeat.max_iterations
                        ),
                    );
                }
            }
        }
    }
    Ok(())
}

/// Resolve one business-core step against a case's typed inputs and outputs.
/// Conditions and bounded list expansion happen before returning invocations,
/// so a list over its declared bound cannot partially dispatch this step.
pub fn resolve_core_step_invocations_v2(
    actor: &Actor,
    step: &CoreStepV2,
    parameters: &BTreeMap<String, Value>,
    outputs: &BTreeMap<String, BTreeMap<String, Value>>,
) -> Result<Vec<CoreStepInvocationV2>, String> {
    if let Some(condition) = &step.when {
        let actual = resolve_core_binding_v2(&condition.value, parameters, outputs, None)?;
        let expected = condition
            .expected
            .as_ref()
            .map(|binding| resolve_core_binding_v2(binding, parameters, outputs, None))
            .transpose()?;
        if !crate::scenario::implementation::evaluate_contract_predicate_v2(
            &condition.operator,
            &actual,
            expected.as_ref(),
        )? {
            return Ok(Vec::new());
        }
    }

    let iterations = if let Some(repeat) = &step.for_each {
        if repeat.max_iterations == 0 {
            return Err(format!(
                "core step '{}' maxIterations must be greater than zero",
                step.id
            ));
        }
        let values = resolve_core_binding_v2(&repeat.values, parameters, outputs, None)?;
        let values = values.as_sequence().ok_or_else(|| {
            format!("core step '{}' forEach input must resolve to a list", step.id)
        })?;
        if values.len() > repeat.max_iterations {
            return Err(format!(
                "core step '{}' forEach input has {} values, exceeding maxIterations {}",
                step.id,
                values.len(),
                repeat.max_iterations
            ));
        }
        values
            .iter()
            .enumerate()
            .map(|(index, value)| {
                (
                    Some(index),
                    Some((repeat.item.clone(), value.clone())),
                )
            })
            .collect::<Vec<_>>()
    } else {
        vec![(None, None)]
    };

    iterations
        .into_iter()
        .map(|(iteration_index, item)| {
            let inputs = step
                .inputs
                .iter()
                .map(|(name, binding)| {
                    let item = item
                        .as_ref()
                        .map(|(item_name, value)| (item_name.as_str(), value));
                    resolve_core_binding_v2(binding, parameters, outputs, item)
                        .map(|value| (name.clone(), value))
                })
                .collect::<Result<BTreeMap<_, _>, _>>()?;
            let step_id = iteration_index.map_or_else(
                || step.id.clone(),
                |index| namespace_core_iteration_v2(&step.id, index),
            );
            Ok(CoreStepInvocationV2 {
                step_id,
                actor: actor.clone(),
                execution: step.execution.clone(),
                action: step.action.clone(),
                inputs,
                iteration_index,
            })
        })
        .collect()
}

pub fn namespace_core_iteration_v2(step_id: &str, iteration_index: usize) -> String {
    format!("{step_id}[{iteration_index}]")
}

pub fn namespace_core_result_v2(step_id: &str, result_kind: &str, result_id: &str) -> String {
    format!("{step_id}/{result_kind}/{result_id}")
}

fn resolve_core_binding_v2(
    binding: &ValueBindingV2,
    parameters: &BTreeMap<String, Value>,
    outputs: &BTreeMap<String, BTreeMap<String, Value>>,
    item: Option<(&str, &Value)>,
) -> Result<Value, String> {
    match binding {
        ValueBindingV2::Literal { value } => Ok(value.clone()),
        ValueBindingV2::Parameter { name } => parameters
            .get(name)
            .cloned()
            .ok_or_else(|| format!("core parameter '{name}' was not supplied")),
        ValueBindingV2::Output { step, name } => outputs
            .get(step)
            .and_then(|values| values.get(name))
            .cloned()
            .ok_or_else(|| format!("core output '{step}.{name}' is unavailable")),
        ValueBindingV2::Item { name } => match item {
            Some((item_name, value)) if item_name == name => Ok(value.clone()),
            Some((item_name, _)) => Err(format!(
                "core forEach item '{name}' is unavailable in iteration '{item_name}'"
            )),
            None => Err(format!("core forEach item '{name}' is outside its iteration scope")),
        },
    }
}

fn validate_v2_profile_definitions(
    profile: &EnvironmentProfileContractV2,
) -> Result<(), ScenarioLoadError> {
    let mut implementation_keys = BTreeSet::new();
    for (index, implementation) in profile.implementations.iter().enumerate() {
        let field = format!("profile.implementations[{index}]");
        if implementation.action.trim().is_empty() {
            return contract_invalid(format!("{field}.action"), "must not be empty");
        }
        if !implementation_keys.insert(implementation.key()) {
            return contract_invalid(
                format!("{field}.action"),
                format!(
                    "ambiguous implementation for ({}, {}, {})",
                    implementation.actor.as_str(),
                    implementation.execution.as_str(),
                    implementation.action
                ),
            );
        }
        validate_signature(&implementation.inputs, &format!("{field}.inputs"))?;
        validate_signature(&implementation.outputs, &format!("{field}.outputs"))?;
        if implementation.execution == ExecutionKind::Observe {
            if !implementation.steps.is_empty() {
                return contract_invalid(
                    format!("{field}.steps"),
                    "observe implementations consume collectors and cannot issue commands",
                );
            }
            if implementation.observation_sources.is_empty() {
                return contract_invalid(
                    format!("{field}.observationSources"),
                    "observe implementation must declare at least one observation source",
                );
            }
            for (output_name, output_type) in &implementation.outputs {
                let source_field = profile
                    .observation_sources
                    .values()
                    .filter(|source| source.actor == implementation.actor)
                    .filter_map(|source| source.fields.get(output_name))
                    .find(|source_type| type_accepts_type(output_type, source_type));
                if source_field.is_none() {
                    return contract_invalid(
                        format!("{field}.outputs.{output_name}"),
                        "observe output has no matching typed field in its declared observation sources",
                    );
                }
            }
        } else if implementation.steps.is_empty() {
            return contract_invalid(
                format!("{field}.steps"),
                "act/read implementation must contain at least one command or helper call",
            );
        } else if !implementation.observation_sources.is_empty() {
            return contract_invalid(
                format!("{field}.observationSources"),
                "observation sources may only be attached to observe implementations",
            );
        }
        if implementation.execution != ExecutionKind::Observe {
            validate_sequence(
                &implementation.steps,
                &implementation.inputs,
                &implementation.outputs,
                &profile.helpers,
                &format!("{field}.steps"),
            )?;
        }
        for source in &implementation.observation_sources {
            let Some(definition) = profile.observation_sources.get(source) else {
                return contract_invalid(
                    format!("{field}.observationSources"),
                    format!("unknown observation source '{source}'"),
                );
            };
            if definition.actor != implementation.actor {
                return contract_invalid(
                    format!("{field}.observationSources"),
                    format!("source '{source}' belongs to a different actor"),
                );
            }
        }
    }

    for (name, helper) in &profile.helpers {
        if name.trim().is_empty() {
            return contract_invalid("profile.helpers", "helper names must not be empty");
        }
        validate_signature(&helper.inputs, &format!("profile.helpers.{name}.inputs"))?;
        validate_signature(&helper.outputs, &format!("profile.helpers.{name}.outputs"))?;
        validate_sequence(
            &helper.steps,
            &helper.inputs,
            &helper.outputs,
            &profile.helpers,
            &format!("profile.helpers.{name}.steps"),
        )?;
    }
    validate_helper_cycles(profile)?;
    for (source_id, source) in &profile.observation_sources {
        if source_id.trim().is_empty() || source.fields.is_empty() {
            return contract_invalid(
                format!("profile.observationSources.{source_id}"),
                "source ID and at least one typed field are required",
            );
        }
        validate_signature(
            &source.fields,
            &format!("profile.observationSources.{source_id}.fields"),
        )?;
    }
    Ok(())
}

fn validate_sequence(
    sequence: &[ImplementationItemV2],
    inputs: &BTreeMap<String, TypeSpecV2>,
    outputs: &BTreeMap<String, TypeSpecV2>,
    helpers: &BTreeMap<String, HelperV2>,
    field: &str,
) -> Result<(), ScenarioLoadError> {
    let mut produced = BTreeSet::new();
    for (index, item) in sequence.iter().enumerate() {
        let item_field = format!("{field}[{index}]");
        match item {
            ImplementationItemV2::Command { command, capture } => {
                let bound_command = bind_command_inputs(command, inputs, &item_field)?;
                let parsed = parse_command_value(&bound_command).map_err(|error| {
                    ScenarioLoadError::InvalidField {
                        field: item_field.clone(),
                        reason: format!(
                            "unsupported Lumi command or invalid command body: {error}"
                        ),
                    }
                })?;
                let Some(parsed) = parsed else {
                    return contract_invalid(
                        item_field,
                        "unsupported Lumi command or invalid command body",
                    );
                };
                if matches!(
                    parsed,
                    TestCommand::RunScript(_)
                        | TestCommand::RunPython(_)
                        | TestCommand::EvalScript(_)
                        | TestCommand::RunFlow(_)
                ) {
                    return contract_invalid(
                        item_field,
                        "unsupported Lumi command: scripts, expressions, and flow-file calls are not implementation commands",
                    );
                }
                for (output_name, source) in capture {
                    validate_output_capture(
                        output_name,
                        source,
                        outputs,
                        &format!("{item_field}.capture.{output_name}"),
                    )?;
                    if !produced.insert(output_name.clone()) {
                        return contract_invalid(
                            format!("{item_field}.capture.{output_name}"),
                            "implementation output has more than one producer",
                        );
                    }
                }
            }
            ImplementationItemV2::Call { call } => {
                validate_helper_call(call, inputs, outputs, helpers, &item_field)?;
                for output_name in call.outputs.keys() {
                    if !produced.insert(output_name.clone()) {
                        return contract_invalid(
                            format!("{item_field}.call.outputs.{output_name}"),
                            "implementation output has more than one producer",
                        );
                    }
                }
            }
        }
    }
    for output_name in outputs.keys() {
        if !produced.contains(output_name) {
            return contract_invalid(
                format!("{field}.outputs.{output_name}"),
                "declared output has no command capture or helper output binding",
            );
        }
    }
    Ok(())
}

fn validate_output_capture(
    output_name: &str,
    source: &CommandOutputSourceV2,
    outputs: &BTreeMap<String, TypeSpecV2>,
    field: &str,
) -> Result<(), ScenarioLoadError> {
    let Some(output_type) = outputs.get(output_name) else {
        return contract_invalid(field, format!("unknown declared output '{output_name}'"));
    };
    match source {
        CommandOutputSourceV2::Command { pointer } => {
            if !pointer.is_empty() && !pointer.starts_with('/') {
                return contract_invalid(
                    field,
                    "command output pointer must be an RFC 6901 JSON Pointer",
                );
            }
        }
        CommandOutputSourceV2::Ui { selector, field: ui_field } => {
            let selector = serde_yaml::from_value::<crate::parser::types::TapParamsInput>(
                selector.clone(),
            )
            .map_err(|_| ScenarioLoadError::InvalidField {
                field: field.into(),
                reason: "UI output selector must use the existing Lumi tap selector shape".into(),
            })?;
            let _ = selector;
            let expected = match ui_field {
                UiObservationFieldV2::Text => TypeSpecV2::Primitive(PrimitiveTypeV2::String),
                UiObservationFieldV2::Visible => TypeSpecV2::Primitive(PrimitiveTypeV2::Boolean),
            };
            if !type_accepts_type(output_type, &expected) {
                return contract_invalid(field, "UI output field type does not match declaration");
            }
        }
    }
    Ok(())
}

fn bind_command_inputs(
    command: &Value,
    inputs: &BTreeMap<String, TypeSpecV2>,
    field: &str,
) -> Result<Value, ScenarioLoadError> {
    match command {
        Value::Sequence(sequence) => sequence
            .iter()
            .enumerate()
            .map(|(index, value)| bind_command_inputs(value, inputs, &format!("{field}[{index}]")))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Sequence),
        Value::Mapping(mapping) => {
            let from_key = Value::String("from".into());
            if mapping.get(&from_key).and_then(Value::as_str) == Some("input") {
                if mapping.len() != 2 || !mapping.contains_key(&Value::String("name".into())) {
                    return contract_invalid(
                        field,
                        "input reference only accepts 'from' and 'name'",
                    );
                }
                let name = mapping
                    .get(&Value::String("name".into()))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ScenarioLoadError::InvalidField {
                        field: field.into(),
                        reason: "typed command input reference requires a string name".into(),
                    })?;
                let value_type =
                    inputs
                        .get(name)
                        .ok_or_else(|| ScenarioLoadError::InvalidField {
                            field: field.into(),
                            reason: format!("unknown implementation input reference '{name}'"),
                        })?;
                Ok(sample_value(value_type))
            } else {
                let mut bound = serde_yaml::Mapping::new();
                for (key, value) in mapping {
                    bound.insert(key.clone(), bind_command_inputs(value, inputs, field)?);
                }
                Ok(Value::Mapping(bound))
            }
        }
        _ => Ok(command.clone()),
    }
}

fn sample_value(value_type: &TypeSpecV2) -> Value {
    match value_type {
        TypeSpecV2::Primitive(PrimitiveTypeV2::Boolean) => Value::Bool(false),
        // A parser-safe representative keeps static parsing from rejecting
        // string positions with semantic formats (for example an HC decimal
        // ID). The runtime preflight parses commands again with real inputs.
        TypeSpecV2::Primitive(PrimitiveTypeV2::String) => Value::String("1".into()),
        TypeSpecV2::Primitive(PrimitiveTypeV2::DecimalId) => Value::String("1".into()),
        TypeSpecV2::Primitive(PrimitiveTypeV2::Number) => {
            Value::Number(serde_yaml::Number::from(0))
        }
        TypeSpecV2::Compound(CompoundTypeV2::Enum { values }) => {
            values.first().cloned().unwrap_or(Value::Null)
        }
        TypeSpecV2::Compound(CompoundTypeV2::List { .. }) => Value::Sequence(Vec::new()),
        TypeSpecV2::Compound(CompoundTypeV2::Object {
            properties,
            required,
        }) => {
            let mut value = serde_yaml::Mapping::new();
            for name in required {
                if let Some(field_type) = properties.get(name) {
                    value.insert(Value::String(name.clone()), sample_value(field_type));
                }
            }
            Value::Mapping(value)
        }
    }
}

fn validate_helper_call(
    call: &HelperCallV2,
    available_inputs: &BTreeMap<String, TypeSpecV2>,
    available_outputs: &BTreeMap<String, TypeSpecV2>,
    helpers: &BTreeMap<String, HelperV2>,
    field: &str,
) -> Result<(), ScenarioLoadError> {
    let Some(helper) = helpers.get(&call.helper) else {
        return contract_invalid(
            format!("{field}.call.helper"),
            format!("unknown helper '{}'", call.helper),
        );
    };
    if call.inputs.len() != helper.inputs.len()
        || helper
            .inputs
            .keys()
            .any(|name| !call.inputs.contains_key(name))
    {
        return contract_invalid(
            format!("{field}.call.inputs"),
            format!(
                "helper '{}' input names do not match its signature",
                call.helper
            ),
        );
    }
    for (name, expected) in &helper.inputs {
        let binding = &call.inputs[name];
        match binding {
            HelperInputBindingV2::Literal { value } => {
                if !type_accepts_value(expected, value) {
                    return contract_invalid(
                        format!("{field}.call.inputs.{name}"),
                        "type mismatch for helper input literal",
                    );
                }
            }
            HelperInputBindingV2::Input { name: source_name } => {
                let Some(actual) = available_inputs.get(source_name) else {
                    return contract_invalid(
                        format!("{field}.call.inputs.{name}"),
                        format!("unknown implementation input '{source_name}'"),
                    );
                };
                if !type_accepts_type(expected, actual) {
                    return contract_invalid(
                        format!("{field}.call.inputs.{name}"),
                        "type mismatch for helper input reference",
                    );
                }
            }
        }
    }
    for (caller_output, helper_output) in &call.outputs {
        let Some(caller_type) = available_outputs.get(caller_output) else {
            return contract_invalid(
                format!("{field}.call.outputs.{caller_output}"),
                format!("unknown caller output '{caller_output}'"),
            );
        };
        let Some(helper_type) = helper.outputs.get(helper_output) else {
            return contract_invalid(
                format!("{field}.call.outputs.{caller_output}"),
                format!("unknown helper output '{helper_output}'"),
            );
        };
        if !type_accepts_type(caller_type, helper_type) {
            return contract_invalid(
                format!("{field}.call.outputs.{caller_output}"),
                "type mismatch for helper output binding",
            );
        }
    }
    Ok(())
}

fn validate_helper_cycles(profile: &EnvironmentProfileContractV2) -> Result<(), ScenarioLoadError> {
    let mut graph = BTreeMap::<String, Vec<String>>::new();
    for (name, helper) in &profile.helpers {
        let edges = helper
            .steps
            .iter()
            .filter_map(|step| match step {
                ImplementationItemV2::Call { call } => Some(call.helper.clone()),
                ImplementationItemV2::Command { .. } => None,
            })
            .collect();
        graph.insert(name.clone(), edges);
    }
    let mut visiting = BTreeSet::new();
    let mut done = BTreeSet::new();
    for name in graph.keys() {
        visit_helper(name, &graph, &mut visiting, &mut done)?;
    }
    Ok(())
}

fn visit_helper(
    name: &str,
    graph: &BTreeMap<String, Vec<String>>,
    visiting: &mut BTreeSet<String>,
    done: &mut BTreeSet<String>,
) -> Result<(), ScenarioLoadError> {
    if done.contains(name) {
        return Ok(());
    }
    if !visiting.insert(name.to_owned()) {
        return contract_invalid("profile.helpers", format!("helper cycle includes '{name}'"));
    }
    for child in graph.get(name).into_iter().flatten() {
        if !graph.contains_key(child) {
            return contract_invalid("profile.helpers", format!("unknown helper '{child}'"));
        }
        visit_helper(child, graph, visiting, done)?;
    }
    visiting.remove(name);
    done.insert(name.to_owned());
    Ok(())
}

fn validate_v2_core_graph(template: &TemplateContractV2) -> Result<(), ScenarioLoadError> {
    for (name, value_type) in &template.parameters {
        if name.trim().is_empty() {
            return contract_invalid("template.parameters", "parameter names must not be empty");
        }
        validate_type_spec(value_type, &format!("template.parameters.{name}"))?;
    }
    let mut ids = BTreeSet::new();
    let mut graph = BTreeMap::<String, Vec<String>>::new();
    let mut steps = Vec::<(&Actor, &CoreStepV2)>::new();
    for (actor, actor_steps) in &template.flow {
        for step in actor_steps {
            if step.id.trim().is_empty() || !ids.insert(step.id.clone()) {
                return contract_invalid(
                    "template.flow",
                    format!("duplicate or empty step ID '{}'", step.id),
                );
            }
            if step.action.trim().is_empty() {
                return contract_invalid(
                    format!("template.flow.{}.{}.action", actor.as_str(), step.id),
                    "must not be empty",
                );
            }
            for (name, value_type) in &step.outputs {
                validate_type_spec(
                    value_type,
                    &format!(
                        "template.flow.{}.{}.outputs.{name}",
                        actor.as_str(),
                        step.id
                    ),
                )?;
            }
            if let Some(repeat) = &step.for_each {
                let field = format!("template.flow.{}.{}.forEach", actor.as_str(), step.id);
                if repeat.item.trim().is_empty() {
                    return contract_invalid(&field, "item name must not be empty");
                }
                if repeat.max_iterations == 0 {
                    return contract_invalid(&field, "maxIterations must be greater than zero");
                }
                if repeat.max_iterations > MAX_CORE_ITERATIONS_V2 {
                    return contract_invalid(
                        &field,
                        format!("maxIterations exceeds configured limit {MAX_CORE_ITERATIONS_V2}"),
                    );
                }
            }
            let dependencies = step.after.iter().chain(&step.requires).cloned().collect();
            graph.insert(step.id.clone(), dependencies);
            steps.push((actor, step));
        }
    }
    if steps.is_empty() {
        return contract_invalid("template.flow", "must contain at least one core step");
    }
    for (flow_name, flow_steps) in &template.supporting_flows {
        for step in flow_steps {
            if step.id.trim().is_empty() || !ids.insert(step.id.clone()) {
                return contract_invalid(
                    format!("template.supportingFlows.{flow_name}"),
                    format!("duplicate or empty step ID '{}'", step.id),
                );
            }
            if step.action.trim().is_empty() {
                return contract_invalid(
                    format!("template.supportingFlows.{flow_name}.{}.action", step.id),
                    "must not be empty",
                );
            }
            for (name, value_type) in &step.outputs {
                validate_type_spec(
                    value_type,
                    &format!(
                        "template.supportingFlows.{flow_name}.{}.outputs.{name}",
                        step.id
                    ),
                )?;
            }
            let dependencies = step.after.iter().chain(&step.requires).cloned().collect();
            graph.insert(step.id.clone(), dependencies);
        }
    }
    for (id, dependencies) in &graph {
        for dependency in dependencies {
            if !graph.contains_key(dependency) {
                return contract_invalid(
                    format!("template.flow.{id}.after"),
                    format!("unknown dependency '{dependency}'"),
                );
            }
        }
    }
    for (actor, step) in &steps {
        for dependency in &step.requires {
            if !graph.contains_key(dependency) {
                return contract_invalid(
                    format!("template.flow.{}.{}.requires", actor.as_str(), step.id),
                    format!("unknown required step '{dependency}'"),
                );
            }
        }
    }
    let mut visiting = BTreeSet::new();
    let mut done = BTreeSet::new();
    for id in graph.keys() {
        visit_core_step(id, &graph, &mut visiting, &mut done)?;
    }
    Ok(())
}

fn visit_core_step(
    id: &str,
    graph: &BTreeMap<String, Vec<String>>,
    visiting: &mut BTreeSet<String>,
    done: &mut BTreeSet<String>,
) -> Result<(), ScenarioLoadError> {
    if done.contains(id) {
        return Ok(());
    }
    if !visiting.insert(id.to_owned()) {
        return contract_invalid("template.flow", format!("dependency cycle includes '{id}'"));
    }
    for dependency in graph.get(id).into_iter().flatten() {
        visit_core_step(dependency, graph, visiting, done)?;
    }
    visiting.remove(id);
    done.insert(id.to_owned());
    Ok(())
}

fn validate_v2_core_bindings(
    template: &TemplateContractV2,
    profile: &EnvironmentProfileContractV2,
    scope: &Scope,
) -> Result<(), ScenarioLoadError> {
    let mut output_types = BTreeMap::<(String, String), TypeSpecV2>::new();
    let mut actors_by_step = BTreeMap::<String, Actor>::new();
    for (actor, steps) in &template.flow {
        for step in steps {
            actors_by_step.insert(step.id.clone(), actor.clone());
            for (name, value_type) in &step.outputs {
                output_types.insert((step.id.clone(), name.clone()), value_type.clone());
            }
        }
    }
    for steps in template.supporting_flows.values() {
        for step in steps {
            actors_by_step.insert(step.id.clone(), step.actor.clone());
            for (name, value_type) in &step.outputs {
                output_types.insert((step.id.clone(), name.clone()), value_type.clone());
            }
        }
    }
    for (actor, steps) in &template.flow {
        for step in steps {
            let field = format!("template.flow.{}.{}", actor.as_str(), step.id);
            let loop_item_type = step
                .for_each
                .as_ref()
                .map(|repeat| {
                    let repeat_field = format!("{field}.forEach");
                    let source_type = declared_binding_type(
                        template,
                        &output_types,
                        &repeat.values,
                        &step.requires,
                        &format!("{repeat_field}.in"),
                    )?;
                    let TypeSpecV2::Compound(CompoundTypeV2::List { items }) = source_type else {
                        return contract_invalid(
                            format!("{repeat_field}.in"),
                            "forEach input must have a declared list type",
                        );
                    };
                    Ok::<_, ScenarioLoadError>((repeat.item.clone(), *items))
                })
                .transpose()?;
            validate_value_bindings(
                template,
                &output_types,
                &step.inputs,
                &step.requires,
                &format!("{field}.inputs"),
                loop_item_type
                    .as_ref()
                    .map(|(name, item_type)| (name.as_str(), item_type)),
            )?;
            if let Some(condition) = &step.when {
                let condition_field = format!("{field}.when");
                let actual_type = declared_binding_type(
                    template,
                    &output_types,
                    &condition.value,
                    &step.requires,
                    &format!("{condition_field}.value"),
                )?;
                validate_predicate_parts(
                    template,
                    &output_types,
                    &condition.operator,
                    condition.expected.as_ref(),
                    &actual_type,
                    &step.requires,
                    &condition_field,
                    &format!("{condition_field}.value"),
                    "condition",
                )?;
            }
            if !actor_in_scope(scope, actor) {
                continue;
            }
            validate_scope_dependencies(
                &step.id,
                actor,
                step.after.iter().chain(&step.requires),
                &actors_by_step,
                scope,
                &field,
            )?;
            if !profile.environments.contains_key(actor) {
                return contract_invalid(
                    "profile.environments",
                    format!("missing environment for in-scope actor {}", actor.as_str()),
                );
            }
            let key = ImplementationKeyV2 {
                actor: actor.clone(),
                execution: step.execution.clone(),
                action: step.action.clone(),
            };
            let matches = profile
                .implementations
                .iter()
                .filter(|implementation| implementation.key() == key)
                .collect::<Vec<_>>();
            let implementation = match matches.as_slice() {
                [] => {
                    return contract_invalid(
                        &field,
                        format!(
                            "no implementation for ({}, {}, {})",
                            actor.as_str(),
                            step.execution.as_str(),
                            step.action
                        ),
                    )
                }
                [implementation] => *implementation,
                _ => {
                    return contract_invalid(
                        &field,
                        format!(
                            "ambiguous implementation for ({}, {}, {})",
                            actor.as_str(),
                            step.execution.as_str(),
                            step.action
                        ),
                    )
                }
            };
            if step.inputs.len() != implementation.inputs.len()
                || step
                    .inputs
                    .keys()
                    .any(|name| !implementation.inputs.contains_key(name))
            {
                return contract_invalid(
                    format!("{field}.inputs"),
                    "input names do not match selected implementation signature",
                );
            }
            for (name, expected_type) in &implementation.inputs {
                let value = &step.inputs[name];
                validate_binding_type(
                    template,
                    &output_types,
                    value,
                    expected_type,
                    &step.requires,
                    &format!("{field}.inputs.{name}"),
                    loop_item_type
                        .as_ref()
                        .map(|(item_name, item_type)| (item_name.as_str(), item_type)),
                )?;
            }
            if step.outputs != implementation.outputs {
                return contract_invalid(
                    format!("{field}.outputs"),
                    "core output contract does not exactly match implementation outputs",
                );
            }
            if step.execution == ExecutionKind::Observe
                && implementation.observation_sources.is_empty()
            {
                return contract_invalid(
                    format!("{field}.action"),
                    "observe step has no declared observation source",
                );
            }
        }
    }
    for (flow_name, steps) in &template.supporting_flows {
        for step in steps {
            let field = format!("template.supportingFlows.{flow_name}.{}", step.id);
            validate_value_bindings(
                template,
                &output_types,
                &step.inputs,
                &step.requires,
                &format!("{field}.inputs"),
                None,
            )?;
            if !actor_in_scope(scope, &step.actor) {
                continue;
            }
            validate_scope_dependencies(
                &step.id,
                &step.actor,
                step.after.iter().chain(&step.requires),
                &actors_by_step,
                scope,
                &field,
            )?;
            if !profile.environments.contains_key(&step.actor) {
                return contract_invalid(
                    "profile.environments",
                    format!(
                        "missing environment for in-scope actor {}",
                        step.actor.as_str()
                    ),
                );
            }
            let key = ImplementationKeyV2 {
                actor: step.actor.clone(),
                execution: step.execution.clone(),
                action: step.action.clone(),
            };
            let Some(implementation) = profile
                .implementations
                .iter()
                .find(|implementation| implementation.key() == key)
            else {
                return contract_invalid(
                    &field,
                    format!(
                        "no implementation for ({}, {}, {})",
                        step.actor.as_str(),
                        step.execution.as_str(),
                        step.action
                    ),
                );
            };
            if step.inputs.len() != implementation.inputs.len()
                || step
                    .inputs
                    .keys()
                    .any(|name| !implementation.inputs.contains_key(name))
            {
                return contract_invalid(
                    format!("{field}.inputs"),
                    "input names do not match selected implementation signature",
                );
            }
            for (name, expected_type) in &implementation.inputs {
                validate_binding_type(
                    template,
                    &output_types,
                    &step.inputs[name],
                    expected_type,
                    &step.requires,
                    &format!("{field}.inputs.{name}"),
                    None,
                )?;
            }
            if step.outputs != implementation.outputs {
                return contract_invalid(
                    format!("{field}.outputs"),
                    "core output contract does not exactly match implementation outputs",
                );
            }
        }
    }
    Ok(())
}

fn validate_scope_dependencies<'a>(
    step_id: &str,
    actor: &Actor,
    dependencies: impl Iterator<Item = &'a String>,
    actors_by_step: &BTreeMap<String, Actor>,
    scope: &Scope,
    field: &str,
) -> Result<(), ScenarioLoadError> {
    if !actor_in_scope(scope, actor) {
        return Ok(());
    }
    for dependency in dependencies {
        let dependency_actor = actors_by_step
            .get(dependency)
            .expect("dependency existence checked by core graph validation");
        if !actor_in_scope(scope, dependency_actor) {
            return contract_invalid(
                field,
                format!("step '{step_id}' depends on out-of-scope step '{dependency}'"),
            );
        }
    }
    Ok(())
}

fn validate_value_bindings(
    template: &TemplateContractV2,
    output_types: &BTreeMap<(String, String), TypeSpecV2>,
    inputs: &BTreeMap<String, ValueBindingV2>,
    requires: &[String],
    field: &str,
    loop_item: Option<(&str, &TypeSpecV2)>,
) -> Result<(), ScenarioLoadError> {
    for (name, binding) in inputs {
        match binding {
            ValueBindingV2::Literal { value } => {
                if !well_formed_literal(value) {
                    return contract_invalid(
                        format!("{field}.{name}"),
                        "literal value must be a scalar, list, or string-keyed object",
                    );
                }
            }
            ValueBindingV2::Parameter { name: parameter } => {
                if !template.parameters.contains_key(parameter) {
                    return contract_invalid(
                        format!("{field}.{name}"),
                        format!("unknown parameter reference '{parameter}'"),
                    );
                }
            }
            ValueBindingV2::Output { step, name: output } => {
                if !requires.contains(step) {
                    return contract_invalid(
                        format!("{field}.{name}"),
                        format!("output reference '{step}.{output}' must be declared in requires"),
                    );
                }
                if !output_types.contains_key(&(step.clone(), output.clone())) {
                    return contract_invalid(
                        format!("{field}.{name}"),
                        format!("unknown output reference '{step}.{output}'"),
                    );
                }
            }
            ValueBindingV2::Item { name: item } => match loop_item {
                Some((expected, _)) if item == expected => {}
                Some((expected, _)) => {
                    return contract_invalid(
                        format!("{field}.{name}"),
                        format!("unknown forEach item '{item}', expected '{expected}'"),
                    )
                }
                None => {
                    return contract_invalid(
                        format!("{field}.{name}"),
                        "forEach item reference requires a bounded forEach step",
                    )
                }
            },
        }
    }
    Ok(())
}

fn declared_binding_type(
    template: &TemplateContractV2,
    output_types: &BTreeMap<(String, String), TypeSpecV2>,
    binding: &ValueBindingV2,
    requires: &[String],
    field: &str,
) -> Result<TypeSpecV2, ScenarioLoadError> {
    match binding {
        ValueBindingV2::Parameter { name } => template
            .parameters
            .get(name)
            .cloned()
            .ok_or_else(|| ScenarioLoadError::InvalidField {
                field: field.into(),
                reason: format!("unknown parameter reference '{name}'"),
            }),
        ValueBindingV2::Output { step, name } => {
            if !requires.contains(step) {
                return contract_invalid(
                    field,
                    format!("output reference '{step}.{name}' must be declared in requires"),
                );
            }
            output_types
                .get(&(step.clone(), name.clone()))
                .cloned()
                .ok_or_else(|| ScenarioLoadError::InvalidField {
                    field: field.into(),
                    reason: format!("unknown output reference '{step}.{name}'"),
                })
        }
        ValueBindingV2::Literal { .. } => contract_invalid(
            field,
            "control bindings must reference a declared parameter or output",
        ),
        ValueBindingV2::Item { .. } => contract_invalid(
            field,
            "control bindings cannot reference an item outside its forEach input binding",
        ),
    }
}

fn validate_binding_type(
    template: &TemplateContractV2,
    output_types: &BTreeMap<(String, String), TypeSpecV2>,
    binding: &ValueBindingV2,
    expected: &TypeSpecV2,
    requires: &[String],
    field: &str,
    loop_item: Option<(&str, &TypeSpecV2)>,
) -> Result<(), ScenarioLoadError> {
    let is_compatible = match binding {
        ValueBindingV2::Literal { value } => type_accepts_value(expected, value),
        ValueBindingV2::Parameter { name } => template
            .parameters
            .get(name)
            .is_some_and(|actual| type_accepts_type(expected, actual)),
        ValueBindingV2::Output { step, name } => {
            if !requires.contains(step) {
                return contract_invalid(
                    field,
                    format!("output reference '{step}.{name}' must be declared in requires"),
                );
            }
            output_types
                .get(&(step.clone(), name.clone()))
                .is_some_and(|actual| type_accepts_type(expected, actual))
        }
        ValueBindingV2::Item { name } => loop_item.is_some_and(|(item, actual)| {
            item == name && type_accepts_type(expected, actual)
        }),
    };
    if !is_compatible {
        return contract_invalid(field, "type mismatch for input binding");
    }
    Ok(())
}

fn validate_v2_expectations(bundle: &ContractBundleV2) -> Result<(), ScenarioLoadError> {
    let template = &bundle.template;
    let profile = &bundle.profile;
    let mut outputs = BTreeMap::<(String, String), TypeSpecV2>::new();
    for steps in template.flow.values() {
        for step in steps {
            for (name, value_type) in &step.outputs {
                outputs.insert((step.id.clone(), name.clone()), value_type.clone());
            }
        }
    }
    for steps in template.supporting_flows.values() {
        for step in steps {
            for (name, value_type) in &step.outputs {
                outputs.insert((step.id.clone(), name.clone()), value_type.clone());
            }
        }
    }
    let mut expectation_ids = BTreeSet::new();
    for (actor, expectations) in &template.expect {
        for expectation in expectations {
            let field = format!("template.expect.{}.{}", actor.as_str(), expectation.id);
            if expectation.id.trim().is_empty() || !expectation_ids.insert(expectation.id.clone()) {
                return contract_invalid(
                    format!("template.expect.{}", actor.as_str()),
                    format!("duplicate or empty expectation ID '{}'", expectation.id),
                );
            }
            if expectation.assertion.trim().is_empty() {
                return contract_invalid(format!("{field}.assertion"), "must not be empty");
            }
            for required_step in &expectation.requires {
                if !outputs.keys().any(|(step, _)| step == required_step) {
                    return contract_invalid(
                        format!("{field}.requires"),
                        format!("unknown required step '{required_step}'"),
                    );
                }
            }
            let Some(source) = profile
                .observation_sources
                .get(&expectation.observation.source)
            else {
                return contract_invalid(
                    format!("{field}.observation.source"),
                    format!(
                        "unknown observation source '{}'",
                        expectation.observation.source
                    ),
                );
            };
            let Some(actual_type) = source.fields.get(&expectation.observation.field) else {
                return contract_invalid(
                    format!("{field}.observation.field"),
                    format!("unknown field '{}'", expectation.observation.field),
                );
            };
            validate_predicate(template, &outputs, expectation, actual_type, &field)?;
        }
    }
    Ok(())
}

fn validate_predicate(
    template: &TemplateContractV2,
    outputs: &BTreeMap<(String, String), TypeSpecV2>,
    expectation: &ExpectationContractV2,
    actual_type: &TypeSpecV2,
    field: &str,
) -> Result<(), ScenarioLoadError> {
    validate_predicate_parts(
        template,
        outputs,
        &expectation.predicate.operator,
        expectation.predicate.expected.as_ref(),
        actual_type,
        &expectation.requires,
        &format!("{field}.predicate"),
        &format!("{field}.observation.field"),
        "observation predicate",
    )
}

fn validate_predicate_parts(
    template: &TemplateContractV2,
    outputs: &BTreeMap<(String, String), TypeSpecV2>,
    operator: &str,
    expected: Option<&ValueBindingV2>,
    actual_type: &TypeSpecV2,
    requires: &[String],
    predicate_field: &str,
    actual_field: &str,
    predicate_label: &str,
) -> Result<(), ScenarioLoadError> {
    let requires_value = matches!(
        operator,
        "equals"
            | "not-equals"
            | "greater-than"
            | "greater-than-or-equal"
            | "less-than"
            | "less-than-or-equal"
            | "contains"
    );
    if !requires_value && !matches!(operator, "is-true" | "is-false") {
        return contract_invalid(
            format!("{predicate_field}.operator"),
            format!("unsupported {predicate_label} '{operator}'"),
        );
    }
    if requires_value != expected.is_some() {
        return contract_invalid(
            format!("{predicate_field}.expected"),
            "predicate requires an expected binding exactly when its operator compares values",
        );
    }
    if matches!(operator, "is-true" | "is-false") {
        if !is_boolean_type(actual_type) {
            return contract_invalid(
                actual_field,
                format!("predicate '{operator}' requires a boolean observation"),
            );
        }
        return Ok(());
    }
    let expected = expected.expect("presence checked above");
    let expected_type = match expected {
        ValueBindingV2::Literal { value } => {
            if !type_accepts_value(actual_type, value) && operator != "contains" {
                return contract_invalid(
                    format!("{predicate_field}.expected"),
                    "type mismatch between observation and predicate literal",
                );
            }
            if type_accepts_value(actual_type, value) {
                Some(actual_type.clone())
            } else {
                inferred_type(value)
            }
        }
        ValueBindingV2::Parameter { name } => template.parameters.get(name).cloned(),
        ValueBindingV2::Output { step, name } => {
            if !requires.contains(step) {
                return contract_invalid(
                    format!("{predicate_field}.expected"),
                    format!("output reference '{step}.{name}' must be declared in requires"),
                );
            }
            outputs.get(&(step.clone(), name.clone())).cloned()
        }
        ValueBindingV2::Item { name } => {
            return contract_invalid(
                format!("{predicate_field}.expected"),
                format!("forEach item '{name}' cannot be used as a condition expectation"),
            )
        }
    };
    let Some(expected_type) = expected_type else {
        return contract_invalid(
            format!("{predicate_field}.expected"),
            "unknown parameter or output reference",
        );
    };
    let type_ok = match operator {
        "equals" | "not-equals" => {
            type_accepts_type(actual_type, &expected_type)
                || type_accepts_type(&expected_type, actual_type)
        }
        "greater-than" | "greater-than-or-equal" | "less-than" | "less-than-or-equal" => {
            is_number_type(actual_type) && is_number_type(&expected_type)
        }
        "contains" => match actual_type {
            TypeSpecV2::Primitive(PrimitiveTypeV2::String) => is_string_type(&expected_type),
            TypeSpecV2::Compound(CompoundTypeV2::List { items }) => {
                type_accepts_type(items, &expected_type) || type_accepts_type(&expected_type, items)
            }
            _ => false,
        },
        _ => false,
    };
    if !type_ok {
        return contract_invalid(
            predicate_field,
            "type mismatch between observation and predicate expected value",
        );
    }
    Ok(())
}

fn validate_signature(
    signature: &BTreeMap<String, TypeSpecV2>,
    field: &str,
) -> Result<(), ScenarioLoadError> {
    for (name, value_type) in signature {
        if name.trim().is_empty() {
            return contract_invalid(field, "input/output names must not be empty");
        }
        validate_type_spec(value_type, &format!("{field}.{name}"))?;
    }
    Ok(())
}

fn validate_type_spec(value_type: &TypeSpecV2, field: &str) -> Result<(), ScenarioLoadError> {
    match value_type {
        TypeSpecV2::Primitive(_) => Ok(()),
        TypeSpecV2::Compound(CompoundTypeV2::Enum { values }) => {
            if values.is_empty() {
                return contract_invalid(field, "enum must contain at least one value");
            }
            let first_type = inferred_type(&values[0]);
            if !matches!(first_type, Some(TypeSpecV2::Primitive(_)))
                || values
                    .iter()
                    .any(|value| inferred_type(value) != first_type)
                || values
                    .iter()
                    .enumerate()
                    .any(|(index, value)| values[..index].iter().any(|earlier| earlier == value))
            {
                return contract_invalid(
                    field,
                    "enum values must be unique and have one boolean/string/number type",
                );
            }
            Ok(())
        }
        TypeSpecV2::Compound(CompoundTypeV2::List { items }) => {
            validate_type_spec(items, &format!("{field}.items"))
        }
        TypeSpecV2::Compound(CompoundTypeV2::Object {
            properties,
            required,
        }) => {
            if required.iter().collect::<BTreeSet<_>>().len() != required.len() {
                return contract_invalid(field, "required object fields must be unique");
            }
            for required_name in required {
                if !properties.contains_key(required_name) {
                    return contract_invalid(
                        field,
                        format!("required object field '{required_name}' is not declared"),
                    );
                }
            }
            validate_signature(properties, &format!("{field}.properties"))
        }
    }
}

fn inferred_type(value: &Value) -> Option<TypeSpecV2> {
    match value {
        Value::Bool(_) => Some(TypeSpecV2::Primitive(PrimitiveTypeV2::Boolean)),
        Value::Number(_) => Some(TypeSpecV2::Primitive(PrimitiveTypeV2::Number)),
        Value::String(_) => Some(TypeSpecV2::Primitive(PrimitiveTypeV2::String)),
        Value::Sequence(values) => {
            let first = values.first().and_then(inferred_type)?;
            if values.iter().all(|value| {
                inferred_type(value)
                    .as_ref()
                    .is_some_and(|kind| type_accepts_type(&first, kind))
            }) {
                Some(TypeSpecV2::Compound(CompoundTypeV2::List {
                    items: Box::new(first),
                }))
            } else {
                None
            }
        }
        Value::Mapping(values) => {
            let mut properties = BTreeMap::new();
            for (key, value) in values {
                let Value::String(key) = key else {
                    return None;
                };
                properties.insert(key.clone(), inferred_type(value)?);
            }
            let required = properties.keys().cloned().collect();
            Some(TypeSpecV2::Compound(CompoundTypeV2::Object {
                properties,
                required,
            }))
        }
        _ => None,
    }
}

fn well_formed_literal(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Sequence(values) => values.iter().all(well_formed_literal),
        Value::Mapping(values) => values
            .iter()
            .all(|(key, value)| matches!(key, Value::String(_)) && well_formed_literal(value)),
        Value::Tagged(value) => well_formed_literal(&value.value),
        _ => true,
    }
}

fn type_accepts_value(expected: &TypeSpecV2, value: &Value) -> bool {
    match expected {
        TypeSpecV2::Primitive(PrimitiveTypeV2::Boolean) => matches!(value, Value::Bool(_)),
        TypeSpecV2::Primitive(PrimitiveTypeV2::String) => matches!(value, Value::String(_)),
        TypeSpecV2::Primitive(PrimitiveTypeV2::DecimalId) => value
            .as_str()
            .is_some_and(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())),
        TypeSpecV2::Primitive(PrimitiveTypeV2::Number) => matches!(value, Value::Number(_)),
        TypeSpecV2::Compound(CompoundTypeV2::Enum { values }) => values.contains(value),
        TypeSpecV2::Compound(CompoundTypeV2::List { items }) => match value {
            Value::Sequence(values) => values.iter().all(|value| type_accepts_value(items, value)),
            _ => false,
        },
        TypeSpecV2::Compound(CompoundTypeV2::Object {
            properties,
            required,
        }) => {
            let Value::Mapping(values) = value else {
                return false;
            };
            if required
                .iter()
                .any(|name| !values.contains_key(&Value::String(name.clone())))
            {
                return false;
            }
            values.iter().all(|(key, value)| {
                let Value::String(name) = key else {
                    return false;
                };
                properties
                    .get(name)
                    .is_some_and(|field_type| type_accepts_value(field_type, value))
            })
        }
    }
}

/// Public runtime-side check used before typed v2 inputs and captured outputs
/// cross the command bridge.
pub fn contract_v2_value_matches(expected: &TypeSpecV2, value: &Value) -> bool {
    type_accepts_value(expected, value)
}

fn type_accepts_type(expected: &TypeSpecV2, actual: &TypeSpecV2) -> bool {
    match (expected, actual) {
        (
            TypeSpecV2::Primitive(PrimitiveTypeV2::String),
            TypeSpecV2::Primitive(PrimitiveTypeV2::DecimalId),
        ) => true,
        (TypeSpecV2::Primitive(left), TypeSpecV2::Primitive(right)) => left == right,
        (TypeSpecV2::Primitive(primitive), TypeSpecV2::Compound(CompoundTypeV2::Enum { values })) => {
            values
                .first()
                .and_then(inferred_type)
                .is_some_and(|value_type| {
                    matches!(value_type, TypeSpecV2::Primitive(actual) if actual == *primitive)
                })
        }
        (TypeSpecV2::Compound(CompoundTypeV2::Enum { values }), TypeSpecV2::Primitive(primitive)) => {
            values.iter().all(|value| {
                matches!(inferred_type(value), Some(TypeSpecV2::Primitive(actual)) if actual == *primitive)
            })
        }
        (
            TypeSpecV2::Compound(CompoundTypeV2::Enum { values: left }),
            TypeSpecV2::Compound(CompoundTypeV2::Enum { values: right }),
        ) => left == right,
        (
            TypeSpecV2::Compound(CompoundTypeV2::List { items: left }),
            TypeSpecV2::Compound(CompoundTypeV2::List { items: right }),
        ) => type_accepts_type(left, right),
        (
            TypeSpecV2::Compound(CompoundTypeV2::Object {
                properties: left,
                required: left_required,
            }),
            TypeSpecV2::Compound(CompoundTypeV2::Object {
                properties: right,
                required: right_required,
            }),
        ) => {
            left == right && left_required == right_required
        }
        _ => false,
    }
}

fn is_boolean_type(value_type: &TypeSpecV2) -> bool {
    type_accepts_type(&TypeSpecV2::Primitive(PrimitiveTypeV2::Boolean), value_type)
}

fn is_number_type(value_type: &TypeSpecV2) -> bool {
    type_accepts_type(&TypeSpecV2::Primitive(PrimitiveTypeV2::Number), value_type)
}

fn is_string_type(value_type: &TypeSpecV2) -> bool {
    type_accepts_type(&TypeSpecV2::Primitive(PrimitiveTypeV2::String), value_type)
}

fn contract_invalid<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, ScenarioLoadError> {
    Err(ScenarioLoadError::InvalidField {
        field: field.into(),
        reason: reason.into(),
    })
}
