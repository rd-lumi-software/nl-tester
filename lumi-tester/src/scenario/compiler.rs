use crate::scenario::{
    Actor, AdapterRegistry, EntrypointBinding, EvidencePointSpec, ExecutionKind, ExpectationSpec,
    ScenarioDocument, Scope, SupportingStep, TemplateDocument, TemplateStep,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CompileError {
    #[error("template contains no flow steps")]
    EmptyFlow,
}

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
