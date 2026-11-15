# Reusable test authoring workflow

## Intake proportional to the task

For offline design, collect behavior, actors, scope, capability, meaningful
cases, expected outcomes and evidence sources. Reuse established session choices.
Ask focused business questions; IPs, credentials and live permission are not
prerequisites for designing a reusable feature.

Show provided, proposed and unresolved values. Preserve a known host even if
scheme/port/profile is missing. Keep unresolved run details alongside drafts;
they do not authorize discovery or control. An incomplete draft is not validated
configuration. For execution preparation use the full intake in
`safety-and-evidence.md`, without forcing that gate onto authoring.

## Inspect and reuse

Inspect business-template, scenario-config and environment-profile schemas,
types, loader constraints and CLI. Schema syntax, loader semantic validation and
runtime implementation are separate checks. Read the example README for exact
supported commands. Do not redo finished development phases to create a scenario.

Current 3.6 boundary: `reusable-test/v2alpha1` is validate/list-only in the CLI
and reports `runtimeSupported: false`. Simulated run uses a v1alpha1 scenario
with an inventory fixture. The `--live` route is a separate v1alpha1 HC-only
pilot requiring one explicit target and profile mapping; local transport tests
do not establish real-HC readiness or grant execution permission. App–HC live
identity/correlation remains unsupported pending its own evidence and scope.

Reuse core when only environment, target or timing changes. Version it when
business behavior, expectations or capability contract changes. Unsupported
semantic actions/sources become capability gaps and separate adapter work,
never improvised execution scripts.

## Template

Express the complete product flow with actors, semantic actions and explicit
step IDs/dependencies. Separate act, read and observe; group order is not
execution order. Distinguish ordering from required data so independent checks
continue after failure. Define baseline/restore supporting flows for hooks.

For each expectation record source, applicability, match criteria, deadline,
missing-source behavior and evidence refs. Preserve out-of-scope actors without
pretending they ran. Target/value/window matching may be ambiguous; a generated
operation ID is not device correlation or ACK evidence.

## Scenario

Select scope, template/version and profile; specify capability and entity
selection. Keep IDs as strings and allowlists in the scenario. Unknown target
stays unresolved in notes; an empty allowlist draft must not be reported runnable.

Specify sequences/variants/cycles, dispatch interval, request/observation
timeouts, failure policy, lifecycle, capture and output. Proposed values remain
proposed until selected for execution. Count cases and workload controls;
cleanup controls are additional. Never inherit old campaign permission.

Use PHASE-1-CONTRACT.md and PHASE-2-ON-OFF.md for supported field names and
policies. Do not copy legacy plan quarantine or overall verdict fields.

## Profile

Use `profiles.md` for environment boundaries and component identities.
Reference credentials through supported mechanisms; never inspect contents.
Keep workload, test entity selection and baseline out of the profile.

## Verification and presentation

For a complete supported bundle, use `lumi-tester-agent` to run:

```powershell
cargo run --manifest-path lumi-tester/Cargo.toml -- scenario validate <scenario.yaml> --json
cargo run --manifest-path lumi-tester/Cargo.toml -- scenario list <scenario.yaml> --json
```

Replace the path with the actual authored file. Reusable documents do not use
the legacy flow validator. Do not change simulated endpoints into live ones to
make offline checks look real. Simulation is optional when requested, with fake
refs and a local fixture; do not run one merely to design a template.

Return paths/versions, scope, workload count, expectation/source matrix,
assumptions/unresolved inputs, exact checks and capability gaps. Do not claim
live readiness from validation/list. Draft unsupported designs separately from
runnable configuration and identify what must be implemented.
