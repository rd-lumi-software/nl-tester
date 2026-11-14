use crate::scenario::{Actor, ExecutionKind, Scope};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntrypointBinding {
    pub actor: Actor,
    pub trigger_step_id: String,
    pub action: String,
    pub source: String,
    pub capability: String,
}

/// Code-owned adapter vocabulary. Scenario files select capabilities and sources;
/// they cannot define transport actions or invent implementation bindings.
#[derive(Debug, Clone, Default)]
pub struct AdapterRegistry {
    entrypoints: BTreeMap<(String, String), EntrypointBinding>,
    actions: BTreeMap<(String, String, String), String>,
    observations: BTreeMap<(String, String), String>,
    assertions: BTreeMap<String, String>,
    evidence: BTreeMap<(String, String), String>,
    sources: BTreeSet<String>,
}

impl AdapterRegistry {
    pub fn register_source(&mut self, source: impl Into<String>) {
        self.sources.insert(source.into());
    }

    pub fn disable_source(mut self, source: &str) -> Self {
        self.sources.remove(source);
        self
    }

    pub fn register_entrypoint(
        &mut self,
        scope: Scope,
        capability: impl Into<String>,
        binding: EntrypointBinding,
    ) {
        self.entrypoints
            .insert((scope_key(&scope), capability.into()), binding);
    }

    pub fn register_action(
        &mut self,
        actor: Actor,
        execution: ExecutionKind,
        action: impl Into<String>,
        source: impl Into<String>,
    ) {
        self.actions.insert(
            (actor_key(&actor), execution_key(&execution), action.into()),
            source.into(),
        );
    }

    pub fn register_observation(
        &mut self,
        actor: Actor,
        action: impl Into<String>,
        source: impl Into<String>,
    ) {
        self.observations
            .insert((actor_key(&actor), action.into()), source.into());
    }

    pub fn register_assertion(&mut self, assertion: impl Into<String>, source: impl Into<String>) {
        self.assertions.insert(assertion.into(), source.into());
    }

    pub fn register_evidence(
        &mut self,
        actor: Actor,
        kind: impl Into<String>,
        source: impl Into<String>,
    ) {
        self.evidence
            .insert((actor_key(&actor), kind.into()), source.into());
    }

    pub(crate) fn entrypoint(&self, scope: &Scope, capability: &str) -> Option<&EntrypointBinding> {
        self.entrypoints
            .get(&(scope_key(scope), capability.to_owned()))
    }

    pub(crate) fn action_source(
        &self,
        actor: &Actor,
        execution: &ExecutionKind,
        action: &str,
    ) -> Option<&str> {
        self.actions
            .get(&(
                actor_key(actor),
                execution_key(execution),
                action.to_owned(),
            ))
            .map(String::as_str)
    }

    pub(crate) fn observation_source(&self, actor: &Actor, action: &str) -> Option<&str> {
        self.observations
            .get(&(actor_key(actor), action.to_owned()))
            .map(String::as_str)
    }

    pub(crate) fn assertion_source(&self, assertion: &str) -> Option<&str> {
        self.assertions.get(assertion).map(String::as_str)
    }

    pub(crate) fn evidence_source(&self, actor: &Actor, kind: &str) -> Option<&str> {
        self.evidence
            .get(&(actor_key(actor), kind.to_owned()))
            .map(String::as_str)
    }

    pub(crate) fn source_available(&self, source: &str) -> bool {
        self.sources.contains(source)
    }
}

pub fn lumi_hc_v3_pilot_registry() -> AdapterRegistry {
    let mut registry = AdapterRegistry::default();
    for source in ["hc-http", "hc-events", "live-api", "hc-log"] {
        registry.register_source(source);
    }
    registry.register_entrypoint(
        Scope::HcOnly,
        "switch.power",
        EntrypointBinding {
            actor: Actor::Hc,
            trigger_step_id: "app.request-power".into(),
            action: "switch.set_power".into(),
            source: "hc-http".into(),
            capability: "switch.power".into(),
        },
    );

    registry.register_action(
        Actor::Hc,
        ExecutionKind::Read,
        "switch.read_power",
        "live-api",
    );
    registry.register_action(
        Actor::Hc,
        ExecutionKind::Act,
        "switch.request_power",
        "hc-http",
    );
    for (action, source) in [
        ("control.receive_request", "hc-http"),
        ("control.dispatch_to_device", "hc-events"),
        ("control.receive_device_feedback", "hc-events"),
        ("state.publish_power", "hc-events"),
    ] {
        registry.register_action(Actor::Hc, ExecutionKind::Observe, action, source);
    }
    registry.register_observation(Actor::Device, "feedback.report_power", "hc-events");
    registry.register_observation(Actor::Hc, "state.publish_power", "hc-events");

    for (assertion, source) in [
        ("state.power_equals", "live-api"),
        ("control.device_feedback_matches", "hc-events"),
        ("control.accepted", "hc-http"),
        ("control.dispatched", "hc-events"),
        ("state.power_published", "hc-events"),
        ("ui.power_equals", "app-ui"),
        ("feedback.power_equals", "device-feedback"),
    ] {
        registry.register_assertion(assertion, source);
    }
    for (actor, kind, source) in [
        (Actor::Hc, "api-state", "live-api"),
        (Actor::Hc, "raw-event-stream", "hc-events"),
        (Actor::Hc, "raw-log", "hc-log"),
        (Actor::App, "ui-observation", "app-ui"),
        (Actor::Device, "raw-feedback", "device-feedback"),
    ] {
        registry.register_evidence(actor, kind, source);
    }
    registry
}

fn scope_key(scope: &Scope) -> String {
    match scope {
        Scope::HcOnly => "hc-only",
        Scope::AppOnly => "app-only",
        Scope::FullProduct => "full-product",
    }
    .into()
}

fn actor_key(actor: &Actor) -> String {
    match actor {
        Actor::App => "App",
        Actor::Hc => "HC",
        Actor::Device => "Device",
    }
    .into()
}

fn execution_key(execution: &ExecutionKind) -> String {
    match execution {
        ExecutionKind::Act => "act",
        ExecutionKind::Read => "read",
        ExecutionKind::Observe => "observe",
    }
    .into()
}
