use lumi_tester::scenario::{
    compile_scope, lumi_hc_v3_pilot_registry, Actor, DependencyResolution, RequirementStatus, Scope,
};
use std::path::Path;

fn bundle() -> lumi_tester::scenario::ScenarioBundle {
    let scenario =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scenario/scenario.yaml");
    lumi_tester::scenario::load_scenario_bundle(&scenario).unwrap()
}

#[test]
fn hc_only_compiles_the_hc_entrypoint_and_resolves_cross_scope_dependencies() {
    let bundle = bundle();
    let registry = lumi_hc_v3_pilot_registry();
    let plan = compile_scope(&bundle.template, &bundle.scenario, &registry).unwrap();

    assert!(plan.can_execute);
    assert_eq!(plan.scope, Scope::HcOnly);
    let entrypoint = plan.entrypoint.as_ref().unwrap();
    assert_eq!(entrypoint.actor, Actor::Hc);
    assert_eq!(entrypoint.trigger_step_id, "app.request-power");
    assert_eq!(entrypoint.action, "switch.set_power");

    assert!(plan
        .outside_scope_step_ids
        .contains(&"app.request-power".to_owned()));
    assert!(plan
        .outside_scope_step_ids
        .contains(&"device.reports-power".to_owned()));
    assert!(!plan
        .steps
        .iter()
        .any(|step| step.step.id == "app.request-power"));
    assert!(plan.steps.iter().any(|step| step.dependency_resolutions.iter().any(
        |dependency| matches!(dependency, DependencyResolution::ScopeEntrypoint { step_id } if step_id == "app.request-power")
    )));
    assert!(plan.steps.iter().any(|step| step.dependency_resolutions.iter().any(
        |dependency| matches!(dependency, DependencyResolution::ExternalObservation { step_id, .. } if step_id == "device.reports-power")
    )));

    assert!(plan.expectations.iter().any(|item| {
        item.actor == Actor::Hc
            && item.spec.id == "hc-state"
            && item.status == RequirementStatus::Ready
    }));
    assert!(plan.expectations.iter().any(|item| {
        item.actor == Actor::App
            && item.spec.id == "app-state"
            && item.status == RequirementStatus::OutsideScope
    }));
}

#[test]
fn app_only_keeps_ui_readback_independent_of_an_excluded_hc_observation() {
    let mut bundle = bundle();
    bundle.scenario.scope = Scope::AppOnly;
    let registry = lumi_hc_v3_pilot_registry();
    let plan = compile_scope(&bundle.template, &bundle.scenario, &registry).unwrap();

    assert!(
        !plan.can_execute,
        "unsupported App-only scope must fail preflight"
    );
    assert!(plan.entrypoint.is_none());
    assert!(!plan
        .steps
        .iter()
        .any(|step| step.step.id == "hc.publishes-state"));
    let ui_readback = plan
        .steps
        .iter()
        .find(|step| step.step.id == "app.read-display")
        .unwrap();
    assert!(ui_readback
        .dependency_resolutions
        .iter()
        .all(|dependency| { matches!(dependency, DependencyResolution::InScopeStep { .. }) }));
    let app_observation = plan
        .steps
        .iter()
        .find(|step| step.step.id == "app.receives-state")
        .unwrap();
    assert!(app_observation.dependency_resolutions.iter().any(|dependency| {
        matches!(dependency, DependencyResolution::ExternalObservation { step_id, .. } if step_id == "hc.publishes-state")
    }));
    assert!(plan
        .outside_scope_step_ids
        .contains(&"hc.publishes-state".to_owned()));
}

#[test]
fn unavailable_feedback_source_preserves_expectation_without_inference() {
    let bundle = bundle();
    let registry = lumi_hc_v3_pilot_registry().disable_source("hc-events");
    let plan = compile_scope(&bundle.template, &bundle.scenario, &registry).unwrap();

    let feedback = plan
        .expectations
        .iter()
        .find(|item| item.spec.id == "hc-feedback")
        .unwrap();
    assert_eq!(feedback.status, RequirementStatus::MissingSource);
    assert_eq!(feedback.spec.assertion, "control.device_feedback_matches");

    let state = plan
        .expectations
        .iter()
        .find(|item| item.spec.id == "hc-state")
        .unwrap();
    assert_eq!(state.status, RequirementStatus::Ready);
    assert_eq!(state.spec.assertion, "state.power_equals");
}
