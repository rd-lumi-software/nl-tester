# Reusable HC switch scenario: local pilot

## Current status — 2026-11-15

The YAML files below remain the `reusable-test/v1alpha1` simulated baseline.
Their fixtures and labels are unchanged. The separate
[`v2alpha1` test bundle](../../../lumi-tester/tests/fixtures/scenario-v2/)
is supported by static `scenario validate` and `scenario list`; its report says
`runtimeSupported: false`, targets are not bound, and `scenario run` rejects it.
The in-memory v2 implementation/runtime APIs have offline tests, but the CLI
does not execute a v2 bundle.

`scenario run --live` is implemented for the v1alpha1 HC-only pilot: profile
adapter `lumi-iot-v3`, one explicitly allowlisted entity, and an explicit
capability mapping are required. Its HTTP/WS/log seams have local injected
transport tests; no real HC or App was connected for this verification. This
directory's profile is `simulated` and must only be used with `--simulate`.
App–HC live identity/correlation remains outside this pilot and needs separate
scope/evidence work. See the [design](DESIGN.md) and
[runtime plan](../../superpowers/plans/2026-11-14-reusable-scenario-pilot.md).
The 3.6-A–F code/build/mock-test/documentation gate has passed offline; this
does not establish real-device readiness.

A fourth binding file, legacy flow file or generated executable YAML is not
required. The reusable implementation contract calls the existing Lumi command
bridge in memory.

## Baseline example

These files are executable by the Phase 3 schema and simulated CLI. They point
only to loopback endpoints and fake credential-reference files. They do not
connect to an HC, and simulated results are not evidence about real devices.

## Files

| File | Role |
| --- | --- |
| templates/switch-power.template.yaml | Reusable App/HC/Device feature flow and expectations |
| configs/hc-switch-independent.scenario.yaml | HC-only scope, variants, timing, lifecycle and capture policy |
| configs/hc-only.run.yaml | Alternate timing workload using the same template and profile |
| profiles/hc-lab.profile.yaml | Simulated endpoints and fake SSH file references |
| fixtures/discovery-response.json | Local response-shaped fixture with explicit entity and capability mapping |

The profile in this example must remain simulated. Credential paths are recorded
as references; the simulator does not open their contents.

## Validate, inspect, and run

From the repository root:

~~~powershell
cargo run --offline --manifest-path lumi-tester/Cargo.toml -- scenario validate docs/examples/hc-template-workflow/configs/hc-switch-independent.scenario.yaml --json
cargo run --offline --manifest-path lumi-tester/Cargo.toml -- scenario list docs/examples/hc-template-workflow/configs/hc-switch-independent.scenario.yaml --json
cargo run --offline --manifest-path lumi-tester/Cargo.toml -- scenario schema --kind template
cargo run --offline --manifest-path lumi-tester/Cargo.toml -- scenario run docs/examples/hc-template-workflow/configs/hc-switch-independent.scenario.yaml --simulate --inventory docs/examples/hc-template-workflow/fixtures/discovery-response.json --output ./output/hc-switch-simulated --json
~~~

scenario run requires --simulate and a local inventory fixture. It uses a
virtual clock, creates a fresh run ID, and writes a run-specific artifact folder.
The manifest records executionMode: simulated, the fixture path, and
realHcEvidence: false. Raw HTTP, WebSocket, readback, log, timeline, result,
and cleanup artifacts are labeled simulated or mock.

For the v2alpha1 static fixture, run `scenario validate` and `scenario list`
against `lumi-tester/tests/fixtures/scenario-v2/scenario.yaml`. Do not pass that
bundle to `scenario run`: runtime execution is not supported by the CLI yet.

The live CLI syntax is
`scenario run <v1alpha1-hc-only-scenario.yaml> --live [--output <dir>] [--json]`.
It does not accept `--inventory`; choose exactly one of `--simulate` or `--live`.
`--live` can send HC controls. Use only a prepared `lumi-iot-v3` profile with a
single explicit target allowlist and mapping under a separately approved HC
pilot. The simulated profile and fixture in this directory are not live inputs.

## Tracking and exit codes

- Each invocation gets a new `runId` and its own artifact directory.
- Run/result manifests use schema version `reusable-test/v1alpha1`.
- `run.json` and `test-results.json` include `executionMode: simulated`,
  `simulated: true`, `realHcEvidence: false`, and `cancelled`.
- `effective-inputs.json` records the scenario, template, profile, fixture,
  target count and credential file references. The simulator does not open
  credential files.
- `timeline.jsonl` links each operation to raw artifacts. `rawRefs` in the
  results point to files under that run directory; the CLI test verifies those
  references resolve.
- Exit code `0` means the simulation completed, even when an expectation is
  `FAILED` or `MISSING`. `1` means runtime/invocation could not complete, `2`
  means invalid input/configuration, and `130` means cancellation. Exit code is
  not a test-quality verdict.

## Reading the artifacts

- run.json identifies the mode, scope, fixture and run ID.
- effective-inputs.json records configuration and credential references, never file contents.
- discovery.json records the fixture entity, baseline and explicit mapping.
- timeline.jsonl contains virtual planned/actual timestamps and operation order.
- raw/http/, raw/ws/ and raw/logs/ contain generated mock evidence.
- test-results.json records each operation, expectation, evidence item and cleanup result.

All results from this example describe the simulator only. A real HC run and
review of real evidence are separate later work.
