# Reusable HC switch scenario: local pilot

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

The profile adapter must remain simulated for this pilot. Credential paths
are recorded as references; the simulator does not open their contents.

## Validate, inspect, and run

From the repository root:

~~~powershell
cargo run --manifest-path lumi-tester/Cargo.toml -- scenario validate docs/examples/hc-template-workflow/configs/hc-switch-independent.scenario.yaml --json
cargo run --manifest-path lumi-tester/Cargo.toml -- scenario list docs/examples/hc-template-workflow/configs/hc-switch-independent.scenario.yaml --json
cargo run --manifest-path lumi-tester/Cargo.toml -- scenario schema --kind template
cargo run --manifest-path lumi-tester/Cargo.toml -- scenario run docs/examples/hc-template-workflow/configs/hc-switch-independent.scenario.yaml --simulate --inventory docs/examples/hc-template-workflow/fixtures/discovery-response.json --output ./output/hc-switch-simulated --json
~~~

scenario run requires --simulate and a local inventory fixture. It uses a
virtual clock, creates a fresh run ID, and writes a run-specific artifact folder.
The manifest records executionMode: simulated, the fixture path, and
realHcEvidence: false. Raw HTTP, WebSocket, readback, log, timeline, result,
and cleanup artifacts are labeled simulated or mock.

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
