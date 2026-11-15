use lumi_tester::scenario::{
    compile_contract_v2, load_scenario_bundle_v2, plan_contract_v2_cases,
    resolve_core_step_invocations_v2, Actor, CoreConditionV2, CoreRepeatV2, ExecutionKind,
    ScenarioVariantV2, Scope, ScenarioWorkloadV2, ValueBindingV2,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scenario-v2/scenario.yaml")
}

fn valid_bundle() -> lumi_tester::scenario::ContractBundleV2 {
    load_scenario_bundle_v2(&fixture()).unwrap()
}

#[test]
fn resolves_versioned_typed_bindings_and_scope_entrypoint_without_execution() {
    let bundle = valid_bundle();
    let plan = compile_contract_v2(&bundle).unwrap();

    assert_eq!(bundle.scenario.schema_version, "reusable-test/v2alpha1");
    assert_eq!(plan.scope, Scope::HcOnly);
    assert_eq!(plan.capability, "switch.power");
    assert_eq!(plan.entrypoint.actor, Actor::Hc);
    assert_eq!(plan.entrypoint.execution, ExecutionKind::Act);
    assert_eq!(plan.entrypoint.action, "power.set");
    assert_eq!(plan.bindings.len(), 3);
    assert_eq!(plan.outside_scope_step_ids, vec!["app.set-power"]);
    assert!(!plan.runtime_supported);
}

#[test]
fn rejects_missing_and_ambiguous_implementation_keys() {
    let mut missing = valid_bundle();
    missing.profile.implementations.retain(|implementation| {
        !(implementation.actor == Actor::Hc
            && implementation.execution == ExecutionKind::Read
            && implementation.action == "power.read")
    });
    assert!(compile_contract_v2(&missing)
        .unwrap_err()
        .to_string()
        .contains("no implementation"));

    let mut ambiguous = valid_bundle();
    let duplicate = ambiguous
        .profile
        .implementations
        .iter()
        .find(|implementation| {
            implementation.actor == Actor::Hc && implementation.action == "power.read"
        })
        .unwrap()
        .clone();
    ambiguous.profile.implementations.push(duplicate);
    assert!(compile_contract_v2(&ambiguous)
        .unwrap_err()
        .to_string()
        .contains("ambiguous implementation"));
}

#[test]
fn core_flow_can_reuse_an_existing_action_and_unknown_actions_are_reported() {
    let mut extended = valid_bundle();
    let steps = extended.template.flow.get_mut(&Actor::Hc).unwrap();
    let mut extra_read = steps[0].clone();
    extra_read.id = "hc.read-power-secondary".into();
    extra_read.after = vec!["hc.set-power".into()];
    steps.push(extra_read);
    let profile_implementations = extended.profile.implementations.clone();

    let plan = compile_contract_v2(&extended).unwrap();
    let read_binding = plan
        .bindings
        .iter()
        .find(|binding| {
            binding.key.actor == Actor::Hc
                && binding.key.execution == ExecutionKind::Read
                && binding.key.action == "power.read"
        })
        .unwrap();
    assert!(read_binding
        .core_step_ids
        .contains(&"hc.read-power-secondary".into()));
    assert_eq!(extended.profile.implementations, profile_implementations);

    let mut unknown = valid_bundle();
    let steps = unknown.template.flow.get_mut(&Actor::Hc).unwrap();
    let mut unsupported = steps[0].clone();
    unsupported.id = "hc.read-unsupported".into();
    unsupported.action = "power.unsupported".into();
    steps.push(unsupported);
    assert!(compile_contract_v2(&unknown)
        .unwrap_err()
        .to_string()
        .contains("no implementation for (HC, read, power.unsupported)"));
}

#[test]
fn rejects_incompatible_types_and_unknown_output_references() {
    let mut wrong_type = valid_bundle();
    wrong_type.template.flow.get_mut(&Actor::Hc).unwrap()[1]
        .inputs
        .insert(
            "desired".into(),
            lumi_tester::scenario::ValueBindingV2::Parameter {
                name: "targetName".into(),
            },
        );
    assert!(compile_contract_v2(&wrong_type)
        .unwrap_err()
        .to_string()
        .contains("type mismatch"));

    let mut missing_output = valid_bundle();
    missing_output.template.flow.get_mut(&Actor::Hc).unwrap()[1]
        .inputs
        .insert(
            "previous".into(),
            lumi_tester::scenario::ValueBindingV2::Output {
                step: "hc.read-power".into(),
                name: "missing".into(),
            },
        );
    assert!(compile_contract_v2(&missing_output)
        .unwrap_err()
        .to_string()
        .contains("output reference"));
}

#[test]
fn rejects_recursive_helpers_and_unsupported_commands() {
    let mut recursive = valid_bundle();
    let helper = recursive.profile.helpers.get_mut("focus-target").unwrap();
    helper
        .steps
        .push(lumi_tester::scenario::ImplementationItemV2::Call {
            call: lumi_tester::scenario::HelperCallV2 {
                helper: "loop-back".into(),
                inputs: BTreeMap::from([(
                    "target".into(),
                    lumi_tester::scenario::HelperInputBindingV2::Input {
                        name: "target".into(),
                    },
                )]),
                outputs: BTreeMap::new(),
            },
        });
    recursive.profile.helpers.insert(
        "loop-back".into(),
        lumi_tester::scenario::HelperV2 {
            inputs: BTreeMap::from([(
                "target".into(),
                lumi_tester::scenario::TypeSpecV2::Primitive(
                    lumi_tester::scenario::PrimitiveTypeV2::String,
                ),
            )]),
            outputs: Default::default(),
            steps: vec![lumi_tester::scenario::ImplementationItemV2::Call {
                call: lumi_tester::scenario::HelperCallV2 {
                    helper: "focus-target".into(),
                    inputs: BTreeMap::from([(
                        "target".into(),
                        lumi_tester::scenario::HelperInputBindingV2::Input {
                            name: "target".into(),
                        },
                    )]),
                        outputs: BTreeMap::new(),
                },
            }],
        },
    );
    let recursive_error = compile_contract_v2(&recursive).unwrap_err().to_string();
    assert!(
        recursive_error.contains("helper cycle"),
        "unexpected helper validation error: {recursive_error}"
    );

    let mut unsupported = valid_bundle();
    unsupported.profile.implementations[0].steps[0] =
        lumi_tester::scenario::ImplementationItemV2::Command {
            command: serde_yaml::from_str("unknownLumiCommand: true").unwrap(),
            capture: BTreeMap::new(),
        };
    assert!(compile_contract_v2(&unsupported)
        .unwrap_err()
        .to_string()
        .contains("unsupported Lumi command"));
}

#[test]
fn rejects_command_references_outside_the_implementation_input_scope() {
    let mut bundle = valid_bundle();
    bundle.profile.implementations[0].steps[0] =
        lumi_tester::scenario::ImplementationItemV2::Command {
            command: serde_yaml::from_str("tap: {text: {from: input, name: not_declared}}")
                .unwrap(),
            capture: BTreeMap::new(),
        };
    assert!(compile_contract_v2(&bundle)
        .unwrap_err()
        .to_string()
        .contains("unknown implementation input reference"));
}

#[test]
fn rejects_extra_fields_in_typed_command_input_references() {
    let mut bundle = valid_bundle();
    bundle.profile.implementations[0].steps[0] =
        lumi_tester::scenario::ImplementationItemV2::Command {
            command: serde_yaml::from_str(
                "tap: {text: {from: input, name: target, extra: ignored}}",
            )
            .unwrap(),
            capture: BTreeMap::new(),
        };
    assert!(compile_contract_v2(&bundle)
        .unwrap_err()
        .to_string()
        .contains("input reference only accepts 'from' and 'name'"));
}

#[test]
fn rejects_duplicate_required_object_fields_and_missing_contract_fields() {
    let duplicate_required: lumi_tester::scenario::TypeSpecV2 = serde_yaml::from_str(
        "kind: object\nproperties: {enabled: boolean}\nrequired: [enabled, enabled]",
    )
    .unwrap();
    let mut bundle = valid_bundle();
    bundle
        .template
        .parameters
        .insert("badObject".into(), duplicate_required);
    bundle.scenario.parameters.insert(
        "badObject".into(),
        serde_yaml::from_str("{enabled: true}").unwrap(),
    );
    assert!(compile_contract_v2(&bundle)
        .unwrap_err()
        .to_string()
        .contains("required object fields must be unique"));

    assert!(serde_yaml::from_str::<lumi_tester::scenario::CoreStepV2>(
        "id: incomplete\nexecution: act\naction: do"
    )
    .is_err());
    assert!(
        serde_yaml::from_str::<lumi_tester::scenario::HelperV2>("inputs: {}\noutputs: {}").is_err()
    );
}

#[test]
fn rejects_script_and_expression_commands_in_profile_implementations() {
    let mut bundle = valid_bundle();
    bundle.profile.implementations[0].steps[0] =
        lumi_tester::scenario::ImplementationItemV2::Command {
            command: serde_yaml::from_str("evalScript: 'true'").unwrap(),
            capture: BTreeMap::new(),
        };
    assert!(compile_contract_v2(&bundle)
        .unwrap_err()
        .to_string()
        .contains("scripts, expressions, and flow-file calls"));
}

#[test]
fn rejects_missing_scope_entrypoint_and_unknown_predicate() {
    let mut no_entrypoint = valid_bundle();
    no_entrypoint.profile.scope_entrypoints.clear();
    assert!(compile_contract_v2(&no_entrypoint)
        .unwrap_err()
        .to_string()
        .contains("scope entrypoint"));

    let mut unknown_predicate = valid_bundle();
    unknown_predicate
        .template
        .expect
        .get_mut(&Actor::Hc)
        .unwrap()[0]
        .predicate
        .operator = "run-expression".into();
    assert!(compile_contract_v2(&unknown_predicate)
        .unwrap_err()
        .to_string()
        .contains("unsupported observation predicate"));

    let mut type_mismatch = valid_bundle();
    type_mismatch.template.expect.get_mut(&Actor::Hc).unwrap()[0]
        .predicate
        .expected = Some(lumi_tester::scenario::ValueBindingV2::Literal {
        value: serde_yaml::from_str("7").unwrap(),
    });
    assert!(compile_contract_v2(&type_mismatch)
        .unwrap_err()
        .to_string()
        .contains("type mismatch between observation and predicate literal"));
}

#[test]
fn rejects_in_scope_steps_that_depend_on_out_of_scope_actors() {
    let mut bundle = valid_bundle();
    bundle.template.flow.get_mut(&Actor::Hc).unwrap()[1]
        .after
        .push("app.set-power".into());
    assert!(compile_contract_v2(&bundle)
        .unwrap_err()
        .to_string()
        .contains("depends on out-of-scope step 'app.set-power'"));
}

#[test]
fn expands_targets_matrix_variants_and_cycles_in_stable_order() {
    let mut bundle = valid_bundle();
    bundle.template.parameters.insert(
        "screen".into(),
        lumi_tester::scenario::TypeSpecV2::Primitive(
            lumi_tester::scenario::PrimitiveTypeV2::String,
        ),
    );
    bundle.scenario.parameters.insert(
        "targetName".into(),
        serde_yaml::Value::String("switch-one".into()),
    );
    bundle.scenario.parameters.insert(
        "targetId".into(),
        serde_yaml::Value::String("1001".into()),
    );
    bundle.scenario.parameters.insert(
        "mode".into(),
        serde_yaml::Value::String("on".into()),
    );
    bundle.scenario.parameters.insert(
        "targetNames".into(),
        serde_yaml::Value::Sequence(vec![serde_yaml::Value::String("switch-one".into())]),
    );
    bundle.scenario.parameters.insert(
        "options".into(),
        serde_yaml::from_str("{retries: 2, enabled: true}").unwrap(),
    );
    bundle.scenario.matrix.insert(
        "screen".into(),
        ["overview", "rooms", "groups", "devices"]
            .into_iter()
            .map(|value| serde_yaml::Value::String(value.into()))
            .collect(),
    );
    bundle.scenario.workload = ScenarioWorkloadV2 {
        cycles: 1,
        variants: vec![
            ScenarioVariantV2 {
                id: "on".into(),
                parameters: BTreeMap::from([(
                    "desiredState".into(),
                    serde_yaml::Value::Bool(true),
                )]),
            },
            ScenarioVariantV2 {
                id: "off".into(),
                parameters: BTreeMap::from([(
                    "desiredState".into(),
                    serde_yaml::Value::Bool(false),
                )]),
            },
        ],
    };

    let cases = plan_contract_v2_cases(&bundle, &["target-1".into()], 16).unwrap();
    assert_eq!(cases.len(), 8);
    assert_eq!(cases[0].matrix_values["screen"], serde_yaml::Value::String("overview".into()));
    assert_eq!(cases[0].variant_id, "on");
    assert_eq!(cases[1].variant_id, "off");
    assert_eq!(cases[7].matrix_values["screen"], serde_yaml::Value::String("devices".into()));
    assert_eq!(cases[7].variant_id, "off");
    assert_eq!(cases[0].parameters["desiredState"], serde_yaml::Value::Bool(true));
}

#[test]
fn resolves_typed_core_condition_and_bounded_foreach_with_iteration_namespaces() {
    let mut bundle = valid_bundle();
    let screens: lumi_tester::scenario::TypeSpecV2 =
        serde_yaml::from_str("{kind: list, items: string}").unwrap();
    bundle.template.parameters.insert("screens".into(), screens);
    bundle.scenario.parameters.insert(
        "screens".into(),
        serde_yaml::from_str("[overview, rooms, groups, devices]").unwrap(),
    );

    {
        let steps = bundle.template.flow.get_mut(&Actor::Hc).unwrap();
        steps[1].when = Some(CoreConditionV2 {
            value: ValueBindingV2::Output {
                step: "hc.read-power".into(),
                name: "state".into(),
            },
            operator: "is-true".into(),
            expected: None,
        });
        let observe = &mut steps[2];
        observe.inputs.insert(
            "target".into(),
            ValueBindingV2::Item {
                name: "screen".into(),
            },
        );
        observe.for_each = Some(CoreRepeatV2 {
            item: "screen".into(),
            values: ValueBindingV2::Parameter {
                name: "screens".into(),
            },
            max_iterations: 4,
        });
    }

    compile_contract_v2(&bundle).unwrap();

    let steps = bundle.template.flow.get(&Actor::Hc).unwrap();
    let set_power = &steps[1];
    let skipped = resolve_core_step_invocations_v2(
        &Actor::Hc,
        set_power,
        &bundle.scenario.parameters,
        &BTreeMap::from([(
            "hc.read-power".into(),
            BTreeMap::from([("state".into(), serde_yaml::Value::Bool(false))]),
        )]),
    )
    .unwrap();
    assert!(skipped.is_empty());

    let observe = &steps[2];
    let invocations = resolve_core_step_invocations_v2(
        &Actor::Hc,
        observe,
        &bundle.scenario.parameters,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(invocations.len(), 4);
    assert_eq!(invocations[0].step_id, "hc.observe-power[0]");
    assert_eq!(invocations[3].step_id, "hc.observe-power[3]");
    assert_eq!(
        invocations[0].inputs["target"],
        serde_yaml::Value::String("overview".into())
    );
    assert_eq!(
        lumi_tester::scenario::namespace_core_result_v2(
            &invocations[0].step_id,
            "expectation",
            "state-matches-request"
        ),
        "hc.observe-power[0]/expectation/state-matches-request"
    );
    assert_eq!(
        lumi_tester::scenario::namespace_core_result_v2(
            &invocations[0].step_id,
            "evidence",
            "hc-events"
        ),
        "hc.observe-power[0]/evidence/hc-events"
    );
}

#[test]
fn rejects_zero_iteration_limit_and_runtime_lists_over_their_bound() {
    let mut bundle = valid_bundle();
    let screens: lumi_tester::scenario::TypeSpecV2 =
        serde_yaml::from_str("{kind: list, items: string}").unwrap();
    bundle.template.parameters.insert("screens".into(), screens);
    bundle.scenario.parameters.insert(
        "screens".into(),
        serde_yaml::from_str("[overview, rooms]").unwrap(),
    );
    {
        let observe = &mut bundle.template.flow.get_mut(&Actor::Hc).unwrap()[2];
        observe.inputs.insert(
            "target".into(),
            ValueBindingV2::Item {
                name: "screen".into(),
            },
        );
        observe.for_each = Some(CoreRepeatV2 {
            item: "screen".into(),
            values: ValueBindingV2::Parameter {
                name: "screens".into(),
            },
            max_iterations: 0,
        });
    }
    assert!(compile_contract_v2(&bundle)
        .unwrap_err()
        .to_string()
        .contains("maxIterations must be greater than zero"));

    let observe = {
        let observe = &mut bundle.template.flow.get_mut(&Actor::Hc).unwrap()[2];
        observe.for_each.as_mut().unwrap().max_iterations = 1;
        observe.clone()
    };
    assert!(plan_contract_v2_cases(&bundle, &["target-1".into()], 10)
        .unwrap_err()
        .to_string()
        .contains("exceeding maxIterations 1"));
    let invocations = resolve_core_step_invocations_v2(
        &Actor::Hc,
        &observe,
        &bundle.scenario.parameters,
        &BTreeMap::new(),
    );
    assert!(invocations
        .unwrap_err()
        .contains("has 2 values, exceeding maxIterations 1"));
}

#[test]
fn rejects_empty_bad_typed_and_over_limit_case_matrices_before_execution() {
    let mut empty_axis = valid_bundle();
    empty_axis.scenario.matrix.insert("targetName".into(), Vec::new());
    assert!(plan_contract_v2_cases(&empty_axis, &["target-1".into()], 100)
        .unwrap_err()
        .to_string()
        .contains("matrix axis 'targetName' must not be empty"));

    let mut wrong_type = valid_bundle();
    wrong_type.scenario.matrix.insert(
        "desiredState".into(),
        vec![serde_yaml::Value::String("on".into())],
    );
    assert!(plan_contract_v2_cases(&wrong_type, &["target-1".into()], 100)
        .unwrap_err()
        .to_string()
        .contains("type mismatch"));

    let mut too_many = valid_bundle();
    too_many.scenario.matrix.insert(
        "targetName".into(),
        (0..5)
            .map(|index| serde_yaml::Value::String(format!("target-{index}")))
            .collect(),
    );
    too_many.scenario.workload = ScenarioWorkloadV2 {
        cycles: 3,
        variants: (0..2)
            .map(|index| ScenarioVariantV2 {
                id: format!("v{index}"),
                parameters: BTreeMap::new(),
            })
            .collect(),
    };
    assert!(plan_contract_v2_cases(&too_many, &["target-1".into()], 10)
        .unwrap_err()
        .to_string()
        .contains("case count 30 exceeds configured limit 10"));
}

#[test]
fn matrix_planning_counts_controls_separately_and_leaves_core_reusable() {
    let mut bundle = valid_bundle();
    let list_type: lumi_tester::scenario::TypeSpecV2 =
        serde_yaml::from_str("{kind: list, items: string}").unwrap();
    bundle.template.parameters.insert("screens".into(), list_type);
    bundle.scenario.parameters.insert(
        "screens".into(),
        serde_yaml::from_str("[overview, rooms, groups, devices]").unwrap(),
    );
    bundle.scenario.parameters.remove("screen");
    bundle.scenario.matrix.insert(
        "screen".into(),
        ["overview", "rooms", "groups", "devices"]
            .into_iter()
            .map(|screen| serde_yaml::Value::String(screen.into()))
            .collect(),
    );
    bundle.scenario.workload = ScenarioWorkloadV2 {
        cycles: 1,
        variants: vec![
            ScenarioVariantV2 {
                id: "on".into(),
                parameters: BTreeMap::from([(
                    "desiredState".into(),
                    serde_yaml::Value::Bool(true),
                )]),
            },
            ScenarioVariantV2 {
                id: "off".into(),
                parameters: BTreeMap::from([(
                    "desiredState".into(),
                    serde_yaml::Value::Bool(false),
                )]),
            },
        ],
    };

    let hc_steps = bundle.template.flow.get_mut(&Actor::Hc).unwrap();
    let mut second_control = hc_steps[1].clone();
    second_control.id = "hc.set-power-secondary".into();
    second_control.action = "power.set-secondary".into();
    second_control.after = vec!["hc.set-power".into()];
    hc_steps.push(second_control);
    let observe = hc_steps
        .iter_mut()
        .find(|step| step.id == "hc.observe-power")
        .unwrap();
    observe.inputs.insert(
        "target".into(),
        ValueBindingV2::Item {
            name: "screen".into(),
        },
    );
    observe.for_each = Some(CoreRepeatV2 {
        item: "screen".into(),
        values: ValueBindingV2::Parameter {
            name: "screens".into(),
        },
        max_iterations: 5,
    });
    let secondary_implementation = {
        let mut implementation = bundle
            .profile
            .implementations
            .iter()
            .find(|implementation| {
                implementation.actor == Actor::Hc
                    && implementation.execution == ExecutionKind::Act
                    && implementation.action == "power.set"
            })
            .unwrap()
            .clone();
        implementation.action = "power.set-secondary".into();
        implementation
    };
    bundle
        .profile
        .implementations
        .push(secondary_implementation);

    let original_core = bundle.template.clone();
    let plan = compile_contract_v2(&bundle).unwrap();
    let cases = plan_contract_v2_cases(&bundle, &["target-1".into()], 20).unwrap();
    assert_eq!(cases.len(), 8);
    assert_eq!(plan.matrix_combination_count, 4);
    assert_eq!(plan.cases_per_target, 8);
    assert_eq!(plan.workload_control_upper_bound_per_case, 2);
    assert_eq!(plan.workload_control_upper_bound_per_target, 16);
    assert_eq!(plan.cleanup_control_count_per_target, 0);
    assert_eq!(bundle.template, original_core);

    bundle
        .scenario
        .matrix
        .get_mut("screen")
        .unwrap()
        .push(serde_yaml::Value::String("favorites".into()));
    bundle
        .scenario
        .parameters
        .get_mut("screens")
        .unwrap()
        .as_sequence_mut()
        .unwrap()
        .push(serde_yaml::Value::String("favorites".into()));
    let expanded = compile_contract_v2(&bundle).unwrap();
    assert_eq!(bundle.template, original_core);
    assert_eq!(expanded.matrix_combination_count, 5);
    assert_eq!(expanded.cases_per_target, 10);
    assert_eq!(expanded.workload_control_upper_bound_per_target, 20);
}

#[test]
fn rejects_invalid_scenario_values_and_outputs_without_waiting_for_runtime() {
    let mut invalid_parameter = valid_bundle();
    invalid_parameter.scenario.parameters.insert(
        "targetId".into(),
        serde_yaml::Value::String("not-a-decimal-id".into()),
    );
    assert!(compile_contract_v2(&invalid_parameter)
        .unwrap_err()
        .to_string()
        .contains("type mismatch for scenario parameter"));

    let mut missing_capture = valid_bundle();
    let set_power = missing_capture
        .profile
        .implementations
        .iter_mut()
        .find(|implementation| implementation.actor == Actor::Hc && implementation.action == "power.set")
        .unwrap();
    let lumi_tester::scenario::ImplementationItemV2::Command { capture, .. } = &mut set_power.steps[0] else {
        panic!("fixture must use a Lumi command")
    };
    capture.clear();
    assert!(compile_contract_v2(&missing_capture)
        .unwrap_err()
        .to_string()
        .contains("declared output has no command capture"));
}

#[test]
fn v2_validate_and_list_report_static_only_support() {
    let binary = env!("CARGO_BIN_EXE_lumi-tester");
    let validate = Command::new(binary)
        .args(["scenario", "validate"])
        .arg(fixture())
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        validate.status.success(),
        "{}",
        String::from_utf8_lossy(&validate.stderr)
    );
    let validate: serde_json::Value = serde_json::from_slice(&validate.stdout).unwrap();
    assert_eq!(validate["valid"], true);
    assert_eq!(validate["runtimeSupported"], false);

    let list = Command::new(binary)
        .args(["scenario", "list"])
        .arg(fixture())
        .arg("--json")
        .output()
        .unwrap();
    assert!(list.status.success());
    let list: serde_json::Value = serde_json::from_slice(&list.stdout).unwrap();
    assert_eq!(list["executionPlan"]["runtimeSupported"], false);
    assert_eq!(list["targetsBound"], false);
    assert_eq!(list["targetBinding"]["status"], "not_bound");
    assert_eq!(list["targetBinding"]["requiresFreshDiscovery"], true);
    assert_eq!(list["casePlan"]["matrixCombinationCount"], 1);
    assert_eq!(list["casePlan"]["casesPerTarget"], 1);
    assert_eq!(list["casePlan"]["totalCaseCount"], serde_json::Value::Null);
    assert_eq!(list["casePlan"]["workloadControlUpperBoundPerTarget"], 1);
    assert_eq!(list["casePlan"]["cleanupControlCountPerTarget"], 0);
    let bindings = list["executionPlan"]["bindings"].as_array().unwrap();
    let set_binding = bindings
        .iter()
        .find(|binding| binding["coreStepIds"][0] == "hc.set-power")
        .unwrap();
    assert_eq!(set_binding["prerequisites"][0]["requires"][0], "hc.read-power");
    let core_steps = list["executionPlan"]["coreSteps"].as_array().unwrap();
    let core_set = core_steps
        .iter()
        .find(|step| step["id"] == "hc.set-power")
        .unwrap();
    assert_eq!(core_set["status"], "in_scope");
    assert_eq!(core_set["requires"][0], "hc.read-power");
    let observe_binding = bindings
        .iter()
        .find(|binding| binding["coreStepIds"][0] == "hc.observe-power")
        .unwrap();
    assert_eq!(observe_binding["observationSources"][0], "hc-state");
    assert_eq!(
        list["unsupportedCapabilities"][0]["capability"],
        "runtime-execution"
    );

    let run = Command::new(binary)
        .args(["scenario", "run"])
        .arg(fixture())
        .args(["--simulate", "--inventory", "missing-inventory.json"])
        .output()
        .unwrap();
    assert!(!run.status.success());
    let run_error = String::from_utf8_lossy(&run.stderr);
    assert!(run_error.contains("static validate/list only"));
    assert!(run_error.contains("not supported by scenario run"));

    let schema = Command::new(binary)
        .args([
            "scenario",
            "schema",
            "--kind",
            "template",
            "--version",
            "v2alpha1",
        ])
        .output()
        .unwrap();
    assert!(schema.status.success());
    let schema: serde_json::Value = serde_json::from_slice(&schema.stdout).unwrap();
    assert_eq!(
        schema["$id"],
        "https://nlt-corp.github.io/lumi-tester/schema/business-template-v2alpha1.schema.json"
    );
    assert_eq!(
        schema["$defs"]["step"]["properties"]["forEach"]["$ref"],
        "#/$defs/coreRepeat"
    );
    assert_eq!(
        schema["$defs"]["coreRepeat"]["properties"]["maxIterations"]["maximum"],
        1000
    );
    assert_eq!(
        schema["$defs"]["coreCondition"]["properties"]["operator"]["enum"][0],
        "is-true"
    );
}
