use crate::scenario::contract_v2::*;
use crate::scenario::types::*;
use serde::de::DeserializeOwned;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ScenarioLoadError {
    #[error("failed to read {kind} document '{path}': {source}")]
    ReadDocument {
        kind: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid {kind} document '{path}': {source}")]
    ParseDocument {
        kind: &'static str,
        path: PathBuf,
        #[source]
        source: serde_yaml::Error,
    },
    #[error("{kind} document '{path}' must use schemaVersion '{expected}'")]
    SchemaVersion {
        kind: &'static str,
        path: PathBuf,
        expected: &'static str,
    },
    #[error("{kind} document '{path}' has the wrong kind")]
    DocumentKind { kind: &'static str, path: PathBuf },
    #[error(
        "referenced template version '{actual}' does not match requested version '{expected}'"
    )]
    TemplateVersionMismatch { expected: String, actual: String },
    #[error("invalid workload value: expected boolean, 'baseline', or 'opposite-baseline'")]
    InvalidWorkloadValue(String),
    #[error("invalid {field}: {reason}")]
    InvalidField { field: String, reason: String },
    #[error("invalid template dependency graph: {0}")]
    InvalidGraph(String),
}

#[derive(Debug, Clone)]
pub struct ScenarioBundle {
    pub scenario_path: PathBuf,
    pub template_path: PathBuf,
    pub profile_path: PathBuf,
    pub template: TemplateDocument,
    pub scenario: ScenarioDocument,
    pub profile: EnvironmentProfile,
}

pub fn load_scenario_bundle_v2(path: &Path) -> Result<ContractBundleV2, ScenarioLoadError> {
    let scenario_path = absolute_from_cwd(path);
    let scenario: ScenarioContractV2 = read_yaml(&scenario_path, "scenario")?;
    validate_contract_v2_header(
        &scenario.schema_version,
        &scenario.kind,
        "scenario",
        &scenario_path,
        DocumentKind::ScenarioConfig,
    )?;
    require_text("scenario.id", &scenario.id)?;
    require_text("scenario.templateVersion", &scenario.template_version)?;
    require_text("scenario.targets.capability", &scenario.targets.capability)?;

    let template_path = resolve_ref(&scenario_path, &scenario.template);
    let profile_path = resolve_ref(&scenario_path, &scenario.profile);
    let template: TemplateContractV2 = read_yaml(&template_path, "template")?;
    validate_contract_v2_header(
        &template.schema_version,
        &template.kind,
        "template",
        &template_path,
        DocumentKind::BusinessTemplate,
    )?;
    require_text("template.id", &template.id)?;
    require_text("template.version", &template.version)?;
    if template.version != scenario.template_version {
        return Err(ScenarioLoadError::TemplateVersionMismatch {
            expected: scenario.template_version,
            actual: template.version,
        });
    }

    let mut profile: EnvironmentProfileContractV2 = read_yaml(&profile_path, "profile")?;
    validate_contract_v2_header(
        &profile.schema_version,
        &profile.kind,
        "profile",
        &profile_path,
        DocumentKind::EnvironmentProfile,
    )?;
    validate_contract_v2_profile(&mut profile, &profile_path)?;

    Ok(ContractBundleV2 {
        scenario_path,
        template_path,
        profile_path,
        scenario,
        template,
        profile,
    })
}

pub fn scenario_schema_version(path: &Path) -> Result<String, ScenarioLoadError> {
    read_schema_version(&absolute_from_cwd(path), "scenario")
}

pub fn load_scenario_bundle(path: &Path) -> Result<ScenarioBundle, ScenarioLoadError> {
    load_scenario_bundle_with_expected_version(path, None)
}

pub fn load_scenario_bundle_with_expected_version(
    path: &Path,
    expected_version: Option<&str>,
) -> Result<ScenarioBundle, ScenarioLoadError> {
    let scenario_path = absolute_from_cwd(path);
    let declared_version = read_schema_version(&scenario_path, "scenario")?;
    if declared_version != SCHEMA_VERSION {
        return invalid(
            "scenario.schemaVersion",
            "only reusable-test/v1alpha1 is executable; v2alpha1 supports static validate/list only and is not supported by scenario run",
        );
    }
    let scenario: ScenarioDocument = read_yaml(&scenario_path, "scenario")?;
    validate_header(
        &scenario.schema_version,
        &scenario.kind,
        "scenario",
        &scenario_path,
        DocumentKind::ScenarioConfig,
    )?;
    validate_scenario(&scenario)?;

    let template_path = resolve_ref(&scenario_path, &scenario.template);
    let profile_path = resolve_ref(&scenario_path, &scenario.profile);
    let template: TemplateDocument = read_yaml(&template_path, "template")?;
    validate_header(
        &template.schema_version,
        &template.kind,
        "template",
        &template_path,
        DocumentKind::BusinessTemplate,
    )?;
    validate_template(&template)?;

    let expected = expected_version.unwrap_or(&scenario.template_version);
    if template.version != expected {
        return Err(ScenarioLoadError::TemplateVersionMismatch {
            expected: expected.to_string(),
            actual: template.version,
        });
    }

    let mut profile: EnvironmentProfile = read_yaml(&profile_path, "profile")?;
    validate_header(
        &profile.schema_version,
        &profile.kind,
        "profile",
        &profile_path,
        DocumentKind::EnvironmentProfile,
    )?;
    resolve_profile_paths(&mut profile, &profile_path);
    validate_profile(&profile, &profile_path)?;
    validate_hooks(&scenario, &template)?;

    Ok(ScenarioBundle {
        scenario_path,
        template_path,
        profile_path,
        template,
        scenario,
        profile,
    })
}

fn validate_contract_v2_header(
    actual_version: &str,
    actual_kind: &DocumentKind,
    label: &'static str,
    path: &Path,
    expected_kind: DocumentKind,
) -> Result<(), ScenarioLoadError> {
    if actual_version != CONTRACT_V2_SCHEMA_VERSION {
        return Err(ScenarioLoadError::SchemaVersion {
            kind: label,
            path: path.to_path_buf(),
            expected: CONTRACT_V2_SCHEMA_VERSION,
        });
    }
    if *actual_kind != expected_kind {
        return Err(ScenarioLoadError::DocumentKind {
            kind: label,
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

fn read_schema_version(path: &Path, kind: &'static str) -> Result<String, ScenarioLoadError> {
    let source = fs::read_to_string(path).map_err(|source| ScenarioLoadError::ReadDocument {
        kind,
        path: path.to_path_buf(),
        source,
    })?;
    let value: Value =
        serde_yaml::from_str(&source).map_err(|source| ScenarioLoadError::ParseDocument {
            kind,
            path: path.to_path_buf(),
            source,
        })?;
    value
        .get("schemaVersion")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ScenarioLoadError::InvalidField {
            field: "scenario.schemaVersion".into(),
            reason: "must be a string version identifier".into(),
        })
}

fn validate_contract_v2_profile(
    profile: &mut EnvironmentProfileContractV2,
    path: &Path,
) -> Result<(), ScenarioLoadError> {
    if profile.environments.is_empty() {
        return invalid(
            "profile.environments",
            "must define at least one actor environment",
        );
    }
    for (actor, environment) in &mut profile.environments {
        require_text(
            &format!("profile.environments.{}.adapter", actor.as_str()),
            &environment.adapter,
        )?;
        for (name, reference) in &mut environment.credential_refs {
            require_text(
                &format!("profile.environments.{}.credentialRefs key", actor.as_str()),
                name,
            )?;
            if reference.as_os_str().is_empty() {
                return invalid(
                    &format!(
                        "profile.environments.{}.credentialRefs.{name}",
                        actor.as_str()
                    ),
                    "reference path must not be empty",
                );
            }
            if !reference.is_absolute() {
                *reference = path.parent().unwrap_or(Path::new(".")).join(&*reference);
            }
            if !reference.is_file() {
                return invalid(
                    &format!(
                        "profile.environments.{}.credentialRefs.{name}",
                        actor.as_str()
                    ),
                    "referenced file does not exist",
                );
            }
        }
    }
    Ok(())
}

pub fn parse_scenario(source: &str, path: &Path) -> Result<ScenarioDocument, ScenarioLoadError> {
    let scenario: ScenarioDocument = parse_yaml(source, "scenario", path)?;
    validate_header(
        &scenario.schema_version,
        &scenario.kind,
        "scenario",
        path,
        DocumentKind::ScenarioConfig,
    )?;
    validate_scenario(&scenario)?;
    Ok(scenario)
}

pub fn parse_workload_value(source: &str) -> Result<WorkloadValue, ScenarioLoadError> {
    let value: Value = serde_yaml::from_str(source)
        .map_err(|error| ScenarioLoadError::InvalidWorkloadValue(error.to_string()))?;
    match value {
        Value::Bool(boolean) => Ok(WorkloadValue::Boolean(boolean)),
        Value::String(text) => match text.as_str() {
            "baseline" => Ok(WorkloadValue::Symbolic(SymbolicWorkloadValue::Baseline)),
            "opposite-baseline" => Ok(WorkloadValue::Symbolic(
                SymbolicWorkloadValue::OppositeBaseline,
            )),
            _ => Err(ScenarioLoadError::InvalidWorkloadValue(text)),
        },
        _ => Err(ScenarioLoadError::InvalidWorkloadValue(format!(
            "{value:?}"
        ))),
    }
}

fn read_yaml<T: DeserializeOwned>(path: &Path, kind: &'static str) -> Result<T, ScenarioLoadError> {
    let source = fs::read_to_string(path).map_err(|source| ScenarioLoadError::ReadDocument {
        kind,
        path: path.to_path_buf(),
        source,
    })?;
    parse_yaml(&source, kind, path)
}

fn parse_yaml<T: DeserializeOwned>(
    source: &str,
    kind: &'static str,
    path: &Path,
) -> Result<T, ScenarioLoadError> {
    serde_yaml::from_str(source).map_err(|source| ScenarioLoadError::ParseDocument {
        kind,
        path: path.to_path_buf(),
        source,
    })
}

fn validate_header(
    actual_version: &str,
    actual_kind: &DocumentKind,
    label: &'static str,
    path: &Path,
    expected_kind: DocumentKind,
) -> Result<(), ScenarioLoadError> {
    if actual_version != SCHEMA_VERSION {
        return Err(ScenarioLoadError::SchemaVersion {
            kind: label,
            path: path.to_path_buf(),
            expected: SCHEMA_VERSION,
        });
    }
    if *actual_kind != expected_kind {
        return Err(ScenarioLoadError::DocumentKind {
            kind: label,
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

fn validate_scenario(scenario: &ScenarioDocument) -> Result<(), ScenarioLoadError> {
    require_text("scenario.id", &scenario.id)?;
    require_text("scenario.templateVersion", &scenario.template_version)?;
    if scenario.targets.capability != "switch.power" {
        return invalid("targets.capability", "pilot supports only switch.power");
    }
    match scenario.targets.selection {
        SelectionMode::AllMatching if !scenario.targets.allowlist.is_empty() => {
            return invalid(
                "targets.allowlist",
                "must be empty for all-matching selection",
            )
        }
        SelectionMode::Allowlist if scenario.targets.allowlist.is_empty() => {
            return invalid(
                "targets.allowlist",
                "must contain at least one string entity ID",
            )
        }
        _ => {}
    }
    let mut unique_targets = BTreeSet::new();
    for target in &scenario.targets.allowlist {
        if target.is_empty() || !unique_targets.insert(target) {
            return invalid(
                "targets.allowlist",
                "entity IDs must be non-empty unique strings",
            );
        }
    }
    if scenario.workload.variants.is_empty() {
        return invalid("workload.variants", "must not be empty");
    }
    let mut variant_ids = BTreeSet::new();
    for variant in &scenario.workload.variants {
        if variant.id.trim().is_empty() || !variant_ids.insert(&variant.id) {
            return invalid("workload.variants.id", "IDs must be non-empty and unique");
        }
        if variant.sequence.is_empty() || variant.cycles == 0 || variant.interval_ms == 0 {
            return invalid(
                "workload.variants",
                "sequence, cycles, and intervalMs must be greater than zero",
            );
        }
    }
    if scenario.timeouts.request_ms == 0 || scenario.timeouts.observe_ms == 0 {
        return invalid(
            "timeouts",
            "requestMs and observeMs must be greater than zero",
        );
    }
    if scenario.failure_policy.retry_count != 0
        || scenario.failure_policy.quarantine
        || scenario.failure_policy.block_next_case
        || !scenario.failure_policy.continue_next_case
    {
        return invalid(
            "failurePolicy",
            "pilot requires retry=0, no quarantine/block, and continueNextCase=true",
        );
    }
    if scenario.lifecycle.after_case.attempts != 1 {
        return invalid(
            "lifecycle.afterCase.attempts",
            "pilot allows exactly one restore attempt",
        );
    }
    if !scenario.lifecycle.after_case.verify {
        return invalid(
            "lifecycle.afterCase.verify",
            "restore verification is required",
        );
    }
    if !scenario.capture.raw || scenario.capture.redact || scenario.capture.truncate {
        return invalid(
            "capture",
            "pilot requires raw=true, redact=false, truncate=false",
        );
    }
    if !scenario.output.new_run_every_invocation || scenario.output.resume {
        return invalid(
            "output",
            "each invocation must create a new run and resume must be false",
        );
    }
    Ok(())
}

fn validate_template(template: &TemplateDocument) -> Result<(), ScenarioLoadError> {
    require_text("template.id", &template.id)?;
    require_text("template.version", &template.version)?;
    let mut all_ids = BTreeSet::new();
    let mut flow_ids = BTreeSet::new();
    let mut step_ids = Vec::new();
    for steps in template.flow.values() {
        for step in steps {
            if step.id.trim().is_empty() || !all_ids.insert(&step.id) {
                return Err(ScenarioLoadError::InvalidGraph(format!(
                    "duplicate or empty step id '{}'",
                    step.id
                )));
            }
            flow_ids.insert(step.id.clone());
            step_ids.push((&step.id, &step.after));
        }
    }
    if flow_ids.is_empty() {
        return Err(ScenarioLoadError::InvalidGraph(
            "flow must contain steps".into(),
        ));
    }
    let mut outputs = BTreeSet::new();
    for flows in template.supporting_flows.values() {
        for step in flows {
            if step.id.trim().is_empty() || !all_ids.insert(&step.id) {
                return Err(ScenarioLoadError::InvalidGraph(format!(
                    "duplicate or empty supporting step id '{}'",
                    step.id
                )));
            }
            step_ids.push((&step.id, &step.after));
            if let Some(name) = &step.save_as {
                outputs.insert(name.as_str());
            }
        }
    }
    for (id, deps) in &step_ids {
        for dep in deps.iter() {
            if !all_ids.contains(dep) {
                return Err(ScenarioLoadError::InvalidGraph(format!(
                    "step '{id}' references unknown dependency '{dep}'"
                )));
            }
        }
    }
    for steps in template.flow.values() {
        for step in steps {
            for requirement in &step.requires {
                if !outputs.contains(requirement.as_str()) && requirement != "target" {
                    return Err(ScenarioLoadError::InvalidGraph(format!(
                        "step '{}' requires undefined output '{requirement}'",
                        step.id
                    )));
                }
            }
        }
    }
    let deps: BTreeMap<&str, Vec<&str>> = step_ids
        .iter()
        .map(|(id, deps)| (id.as_str(), deps.iter().map(String::as_str).collect()))
        .collect();
    let mut visiting = BTreeSet::new();
    let mut done = BTreeSet::new();
    for id in deps.keys() {
        visit(id, &deps, &mut visiting, &mut done)?;
    }
    Ok(())
}

fn visit<'a>(
    id: &'a str,
    deps: &BTreeMap<&'a str, Vec<&'a str>>,
    visiting: &mut BTreeSet<&'a str>,
    done: &mut BTreeSet<&'a str>,
) -> Result<(), ScenarioLoadError> {
    if done.contains(id) {
        return Ok(());
    }
    if !visiting.insert(id) {
        return Err(ScenarioLoadError::InvalidGraph(format!(
            "dependency cycle includes '{id}'"
        )));
    }
    for dep in deps.get(id).into_iter().flatten() {
        visit(dep, deps, visiting, done)?;
    }
    visiting.remove(id);
    done.insert(id);
    Ok(())
}

fn validate_profile(profile: &EnvironmentProfile, path: &Path) -> Result<(), ScenarioLoadError> {
    require_text("profile.hc.adapter", &profile.hc.adapter)?;
    require_text("profile.hc.http.baseUrl", &profile.hc.http.base_url)?;
    require_text("profile.hc.websocket.url", &profile.hc.websocket.url)?;
    if !profile.hc.http.base_url.starts_with("http://")
        && !profile.hc.http.base_url.starts_with("https://")
    {
        return invalid("profile.hc.http.baseUrl", "must use http or https");
    }
    if !profile.hc.websocket.url.starts_with("ws://")
        && !profile.hc.websocket.url.starts_with("wss://")
    {
        return invalid("profile.hc.websocket.url", "must use ws or wss");
    }
    let ssh = &profile.hc.ssh;
    match profile.hc.adapter.as_str() {
        "simulated" => {}
        "lumi-iot-v3" => {
            if profile.hc.capability_mappings.is_empty() {
                return invalid(
                    "profile.hc.capabilityMappings",
                    "live adapter requires an explicit protocol/model capability mapping",
                );
            }
        }
        _ => {
            return invalid(
                "profile.hc.adapter",
                "supported values are simulated and lumi-iot-v3",
            )
        }
    }
    for mapping in &profile.hc.capability_mappings {
        if mapping.capability.trim().is_empty()
            || mapping.protocol.trim().is_empty()
            || mapping.source.trim().is_empty()
            || mapping.cell_model_id.parse::<u64>().is_err()
            || mapping.allowed_values.is_empty()
            || mapping
                .allowed_values
                .iter()
                .any(|value| !value.is_boolean())
        {
            return invalid(
                "profile.hc.capabilityMappings",
                "mapping needs an explicit capability, decimal model ID, source, and boolean domain",
            );
        }
    }
    require_text("profile.hc.ssh.host", &ssh.host)?;
    require_text("profile.hc.ssh.user", &ssh.user)?;
    if ssh.port == 0 {
        return invalid("profile.hc.ssh.port", "must be in 1..=65535");
    }
    if matches!(ssh.host_key_policy, HostKeyPolicy::Strict) && ssh.known_hosts_file.is_none() {
        return invalid(
            "profile.hc.ssh.knownHostsFile",
            "is required for strict host key policy",
        );
    }
    let profile_dir = path.parent().unwrap_or(Path::new("."));
    for (field, reference) in [
        ("profile.hc.ssh.privateKeyFile", &ssh.private_key_file),
        ("profile.hc.ssh.passphraseFile", &ssh.passphrase_file),
    ] {
        let resolved = if reference.is_absolute() {
            reference.clone()
        } else {
            profile_dir.join(reference)
        };
        if !resolved.is_file() {
            return invalid(field, "referenced file does not exist");
        }
    }
    if let Some(known_hosts) = &ssh.known_hosts_file {
        let resolved = if known_hosts.is_absolute() {
            known_hosts.clone()
        } else {
            profile_dir.join(known_hosts)
        };
        if !resolved.is_file() {
            return invalid(
                "profile.hc.ssh.knownHostsFile",
                "referenced file does not exist",
            );
        }
    }
    if profile
        .hc
        .logs
        .values()
        .any(|path| !path.to_string_lossy().starts_with('/'))
    {
        return invalid("profile.hc.logs", "remote log paths must be absolute");
    }
    Ok(())
}

fn resolve_profile_paths(profile: &mut EnvironmentProfile, path: &Path) {
    let base = path.parent().unwrap_or(Path::new("."));
    for reference in [
        &mut profile.hc.ssh.private_key_file,
        &mut profile.hc.ssh.passphrase_file,
    ] {
        if !reference.is_absolute() {
            *reference = base.join(&*reference);
        }
    }
    if let Some(reference) = &mut profile.hc.ssh.known_hosts_file {
        if !reference.is_absolute() {
            *reference = base.join(&*reference);
        }
    }
}

fn validate_hooks(
    scenario: &ScenarioDocument,
    template: &TemplateDocument,
) -> Result<(), ScenarioLoadError> {
    for name in [
        &scenario.lifecycle.before_case.hook,
        &scenario.lifecycle.after_case.hook,
    ] {
        if !template.supporting_flows.contains_key(name) {
            return invalid(
                "lifecycle",
                &format!("hook '{name}' is not defined in template.supportingFlows"),
            );
        }
    }
    Ok(())
}

fn require_text(field: &str, value: &str) -> Result<(), ScenarioLoadError> {
    if value.trim().is_empty() {
        invalid(field, "must not be empty")
    } else {
        Ok(())
    }
}
fn invalid<T>(field: &str, reason: &str) -> Result<T, ScenarioLoadError> {
    Err(ScenarioLoadError::InvalidField {
        field: field.into(),
        reason: reason.into(),
    })
}
fn resolve_ref(owner: &Path, reference: &Path) -> PathBuf {
    if reference.is_absolute() {
        reference.to_path_buf()
    } else {
        owner.parent().unwrap_or(Path::new(".")).join(reference)
    }
}

#[cfg(test)]
mod tests {
    use super::{validate_template, ScenarioLoadError};
    use crate::scenario::TemplateDocument;

    fn template_with_flow(flow: &str) -> TemplateDocument {
        let source = format!(
            "schemaVersion: reusable-test/v1alpha1\nkind: business-template\nid: test\nversion: '1'\nparameters: {{}}\nflow:\n{flow}\nexpect: {{}}\nevidencePoints: {{}}\nsupportingFlows: {{}}\n"
        );
        serde_yaml::from_str(&source).unwrap()
    }

    fn read_step(id: &str, after: &str) -> String {
        format!(
            "    - id: {id}\n      execution: read\n      action: state.get\n      after: {after}\n"
        )
    }

    #[test]
    fn rejects_duplicate_step_ids_and_unknown_dependencies() {
        let duplicate = format!(
            "  HC:\n{}{}",
            read_step("same", "[]"),
            read_step("same", "[]")
        );
        assert!(matches!(
            validate_template(&template_with_flow(&duplicate)),
            Err(ScenarioLoadError::InvalidGraph(_))
        ));

        let unknown = format!("  HC:\n{}", read_step("one", "[missing]"));
        assert!(matches!(
            validate_template(&template_with_flow(&unknown)),
            Err(ScenarioLoadError::InvalidGraph(_))
        ));
    }

    #[test]
    fn rejects_dependency_cycles() {
        let cycle = format!(
            "  HC:\n{}{}",
            read_step("one", "[two]"),
            read_step("two", "[one]")
        );
        assert!(matches!(
            validate_template(&template_with_flow(&cycle)),
            Err(ScenarioLoadError::InvalidGraph(_))
        ));
    }
}
fn absolute_from_cwd(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    }
}
