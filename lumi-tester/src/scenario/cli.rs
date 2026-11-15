use crate::scenario::{
    compile_contract_v2, compile_scope, load_scenario_bundle, load_scenario_bundle_v2,
    lumi_hc_v3_pilot_registry, scenario_schema_version,
    schema::{SchemaKind, SchemaVersion},
    DependencyResolution, CONTRACT_V2_SCHEMA_VERSION,
};
use anyhow::{Context, Result};
use serde_json::json;
use std::path::Path;

pub fn validate(path: &Path, as_json: bool) -> Result<()> {
    if scenario_schema_version(path)? == CONTRACT_V2_SCHEMA_VERSION {
        let bundle = load_scenario_bundle_v2(path)?;
        let plan = compile_contract_v2(&bundle)?;
        let report = json!({
            "valid": true,
            "schemaVersion": CONTRACT_V2_SCHEMA_VERSION,
            "scenario": bundle.scenario.id,
            "template": {"id": bundle.template.id, "version": bundle.template.version},
            "scope": plan.scope.as_str(),
            "capability": plan.capability,
            "staticContractCompiled": true,
            "runtimeSupported": false,
            "deviceConnectionOpened": false,
        });
        if as_json {
            println!("{}", serde_json::to_string_pretty(&report)?);
        } else {
            println!("v2alpha1 contract is valid for static inspection; runtime is not supported.");
        }
        return Ok(());
    }
    let result = load_scenario_bundle(path);
    match result {
        Ok(bundle) => {
            let report = json!({"valid": true, "scenario": bundle.scenario.id, "template": {"id": bundle.template.id, "version": bundle.template.version}, "profile": bundle.profile_path});
            if as_json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Scenario '{}' is structurally valid (no device connection opened).",
                    bundle.scenario.id
                );
            }
            Ok(())
        }
        Err(error) => {
            let report = json!({"valid": false, "error": error.to_string()});
            if as_json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            }
            Err(error.into())
        }
    }
}

pub fn list(path: &Path, as_json: bool) -> Result<()> {
    if scenario_schema_version(path)? == CONTRACT_V2_SCHEMA_VERSION {
        let bundle = load_scenario_bundle_v2(path)?;
        let plan = compile_contract_v2(&bundle)?;
        let bindings = plan
            .bindings
            .iter()
            .map(|binding| {
                json!({
                    "actor": binding.key.actor.as_str(),
                    "execution": binding.key.execution.as_str(),
                    "action": binding.key.action,
                    "coreStepIds": binding.core_step_ids,
                    "prerequisites": binding.prerequisites,
                    "commandCount": binding.command_count,
                    "helperCalls": binding.helper_calls,
                    "observationSources": binding.observation_sources,
                })
            })
            .collect::<Vec<_>>();
        let scope = &plan.scope;
        let core_steps = bundle
            .template
            .flow
            .iter()
            .flat_map(|(actor, steps)| {
                steps.iter().map(move |step| {
                    let in_scope = match scope {
                        crate::scenario::Scope::FullProduct => true,
                        crate::scenario::Scope::HcOnly => actor == &crate::scenario::Actor::Hc,
                        crate::scenario::Scope::AppOnly => actor == &crate::scenario::Actor::App,
                    };
                    json!({
                        "id": step.id,
                        "actor": actor.as_str(),
                        "execution": step.execution.as_str(),
                        "action": step.action,
                        "status": if in_scope { "in_scope" } else { "outside_scope" },
                        "after": step.after,
                        "requires": step.requires,
                        "inputs": step.inputs,
                        "outputs": step.outputs,
                        "when": step.when,
                        "forEach": step.for_each,
                    })
                })
            })
            .collect::<Vec<_>>();
        let report = json!({
            "scenario": bundle.scenario.id,
            "schemaVersion": CONTRACT_V2_SCHEMA_VERSION,
            "template": {"id": bundle.template.id, "version": bundle.template.version},
            "scope": plan.scope.as_str(),
            "capability": plan.capability,
            "targetsBound": false,
            "targetBinding": {
                "status": "not_bound",
                "allowlist": bundle.scenario.targets.allowlist,
                "requiresFreshDiscovery": true,
            },
            "casePlan": {
                "matrixCombinationCount": plan.matrix_combination_count,
                "variantCount": plan.variant_count,
                "cycles": plan.cycles,
                "casesPerTarget": plan.cases_per_target,
                "totalCaseCount": plan.total_case_count,
                "workloadControlUpperBoundPerCase": plan.workload_control_upper_bound_per_case,
                "workloadControlUpperBoundPerTarget": plan.workload_control_upper_bound_per_target,
                "cleanupControlCountPerTarget": plan.cleanup_control_count_per_target,
            },
            "unsupportedCapabilities": plan.unsupported_capabilities,
            "executionPlan": {
                "runtimeSupported": plan.runtime_supported,
                "entrypoint": {
                    "scope": plan.entrypoint.scope.as_str(),
                    "capability": plan.entrypoint.capability,
                    "actor": plan.entrypoint.actor.as_str(),
                    "execution": plan.entrypoint.execution.as_str(),
                    "action": plan.entrypoint.action,
                },
                "bindings": bindings,
                "coreSteps": core_steps,
                "outsideScopeStepIds": plan.outside_scope_step_ids,
            },
            "note": "case counts and bindings are planned offline; targets remain unbound and runtime execution is unsupported"
        });
        println!("{}", serde_json::to_string_pretty(&report)?);
        let _ = as_json;
        return Ok(());
    }
    let bundle = load_scenario_bundle(path)?;
    let plan = compile_scope(
        &bundle.template,
        &bundle.scenario,
        &lumi_hc_v3_pilot_registry(),
    )?;
    let cases_per_target: u64 = bundle
        .scenario
        .workload
        .variants
        .iter()
        .map(|variant| u64::from(variant.cycles))
        .sum();
    let workload_ops_per_target: u64 = bundle
        .scenario
        .workload
        .variants
        .iter()
        .map(|variant| variant.sequence.len() as u64 * u64::from(variant.cycles))
        .sum();
    let variants = bundle.scenario.workload.variants.iter().map(|variant| json!({
        "id": variant.id, "cycles": variant.cycles, "operationsPerCycle": variant.sequence.len(),
        "intervalMs": variant.interval_ms,
    })).collect::<Vec<_>>();
    let compiled_steps = plan.steps.iter().map(|step| json!({
        "id": step.step.id,
        "actor": step.actor.as_str(),
        "execution": step.step.execution.as_str(),
        "action": step.step.action,
        "source": step.source,
        "status": step.status.as_str(),
        "dependencies": step.dependency_resolutions.iter().map(dependency_json).collect::<Vec<_>>(),
    })).collect::<Vec<_>>();
    let expectations = plan
        .expectations
        .iter()
        .map(|item| {
            json!({
                "actor": item.actor.as_str(),
                "expectation": item.spec,
                "status": item.status.as_str(),
                "source": item.source,
            })
        })
        .collect::<Vec<_>>();
    let evidence_points = plan
        .evidence_points
        .iter()
        .map(|item| {
            json!({
                "actor": item.actor.as_str(),
                "evidencePoint": item.spec,
                "status": item.status.as_str(),
                "source": item.source,
            })
        })
        .collect::<Vec<_>>();
    let lifecycle_hooks = plan.lifecycle_hooks.iter().map(|hook| json!({
        "name": hook.name,
        "steps": hook.steps.iter().map(|step| json!({
            "id": step.step.id,
            "actor": step.actor.as_str(),
            "execution": step.step.execution.as_str(),
            "action": step.step.action,
            "source": step.source,
            "status": step.status.as_str(),
            "dependencies": step.dependency_resolutions.iter().map(dependency_json).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })).collect::<Vec<_>>();
    let report = json!({
        "scenario": bundle.scenario.id,
        "template": {"id": bundle.template.id, "version": bundle.template.version},
        "scope": bundle.scenario.scope.as_str(),
        "targetSelector": {"source": bundle.scenario.targets.source.as_str(), "capability": bundle.scenario.targets.capability, "selection": bundle.scenario.targets.selection},
        "targetsBound": false,
        "casesPerTarget": cases_per_target,
        "plannedWorkloadOperationsPerTarget": workload_ops_per_target,
        "variants": variants,
        "executionPlan": {
            "canExecute": plan.can_execute,
            "runtimeImplemented": false,
            "entrypoint": plan.entrypoint,
            "steps": compiled_steps,
            "outsideScopeStepIds": plan.outside_scope_step_ids,
            "expectations": expectations,
            "evidencePoints": evidence_points,
            "lifecycleHooks": lifecycle_hooks,
            "diagnostics": plan.diagnostics,
        },
        "note": "validate/list do not contact a device; targets will be bound from a fresh API discovery during a future run command"
    });
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("{}", serde_json::to_string_pretty(&report)?);
    }
    Ok(())
}

fn dependency_json(dependency: &DependencyResolution) -> serde_json::Value {
    match dependency {
        DependencyResolution::InScopeStep { step_id } => {
            json!({"stepId": step_id, "resolution": "in_scope_step"})
        }
        DependencyResolution::ScopeEntrypoint { step_id } => {
            json!({"stepId": step_id, "resolution": "scope_entrypoint"})
        }
        DependencyResolution::ExternalObservation { step_id, source } => {
            json!({"stepId": step_id, "resolution": "external_observation", "source": source})
        }
        DependencyResolution::MissingSource { step_id, reason } => {
            json!({"stepId": step_id, "resolution": "missing_source", "reason": reason})
        }
    }
}

pub fn print_schema(kind: &str) -> Result<()> {
    let kind = SchemaKind::parse(kind)?;
    println!("{}", serde_json::to_string_pretty(&kind.json()?)?);
    Ok(())
}

pub fn print_schema_for_version(kind: &str, version: &str) -> Result<()> {
    let kind = SchemaKind::parse(kind)?;
    let version = SchemaVersion::parse(version)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&kind.json_for_version(version)?)?
    );
    Ok(())
}

pub fn validate_schema_files() -> Result<()> {
    for kind in ["template", "scenario", "profile"] {
        let kind = SchemaKind::parse(kind)?;
        for version in [SchemaVersion::V1Alpha1, SchemaVersion::V2Alpha1] {
            kind.json_for_version(version)
                .with_context(|| format!("loading {kind:?} {version:?} schema"))?;
        }
    }
    Ok(())
}
