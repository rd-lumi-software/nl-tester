# Lumi Tester flow authoring guide

## Contents

- Start here
- Testcase: data, components and runs
- Reusable child flows
- Discovering supported operations
- Complete local example: testcase plus two reusable flows

<!-- topic: overview -->
## Start here

Lumi executes declared UI operations and general protocol tools. Test authors
define system behavior and expected results; Rust does not contain App, Cloud,
HC, Device, rule, scene or schedule business logic.

Two different interfaces are involved:

| Interface | Purpose | Examples |
| --- | --- | --- |
| MCP tools | Discover, validate, inspect, execute and read evidence | `get_authoring_guide`, `schema`, `validate_yaml`, `list_tests`, `run_test`, `read_report`, `read_events` |
| YAML commands | Actual operations inside reusable flows | `request`, `connect`, `send`, `observe`, `delay`, `timer`, `assertValue`, `tap` |

Call `get_authoring_guide` with topic `testcase`, `flow`, `commands` or `examples`
for a focused section. Call `schema` to inspect the connected CLI's actual
supported YAML command inventory. This bundled guide documents the testcase
`runs` contract; an older CLI may not support it. Validate against the runtime
you will execute, rather than assuming any example is supported by every version.

Choose the file format from the task:

- A single UI/protocol flow uses canonical `header --- commands` YAML.
- A testcase coordinating reusable operations uses `data`, `components`,
  bindings with `flow` + `with`, and named `runs`.
- Child flows always use canonical `header --- commands`, even when the parent
  testcase uses `components/runs`. Do not turn a testcase root into a command list.

Authoring sequence:

1. Read the requirements, existing flows and available environment information.
   Identify the stimulus, target, observations and expected results.
2. Reuse technical flows where they exist; write missing flows using supported
   commands. Supply endpoint/auth/topic/payload/expectation explicitly.
3. Write the testcase and its input data. Use the `examples` topic as a complete,
   locally executable template.
4. Use `validate_yaml`, then `list_tests`, for the selected run/data. Correct
   authoring failures before runtime work.
5. Execute with `run_test` when execution is part of the user's request. For
   author-only requests, return files and validation evidence without execution.
6. Read `run.json` and, when enabled, `events.jsonl`; dataset manifests reference
   `record-N/run.json`. Distinguish errors in authoring, environment and behavior.

For UI execution, run `doctor` for the actual UI platform(s) and discover real
selectors. Protocol-only tests need no phone, UI doctor or snapshot. A component
testcase can include several UI/protocol targets: bind those in child headers and
inputs; do not force a global `platform`, device or snapshot onto the testcase.

Missing integration information is a question to resolve, not a license to invent
an HC API, broker topic, payload or authentication scheme. Feature manuals describe
behavior but do not establish internal protocols. Do not add Rust business logic
to make a new feature testable. MCP supplies guidance/execution; the AI host's
filesystem tools create files. This tool does not generate files or run tests.

<!-- topic: testcase -->
## Testcase: data, components and runs

```yaml
name: Verify a declared operation
data:
  target: example-01
components:
  Source:
    action:
      operate:
        flow: flows/operate.yaml
        with: {target: "${data.target}"}
  Observer:
    expect:
      correct:
        flow: flows/check.yaml
        with: {target: "${data.target}"}
runs:
  full:
    steps:
      1: Source.action.operate
      3: Observer.expect.correct
```

This section illustrates the shape; its two referenced flows must be supplied by
the author. The `examples` topic supplies a complete set of files.

- `data`: configurable values for the execution. Device fields and payload keys
  such as `power` are ordinary author-defined data, not built-in capabilities.
- `components`: author-defined role names. No role, including HC, implies an API,
  transport, UI driver or simulator. `action` and `expect` both call flows.
- A binding declares `flow` and optional `with` object. Paths are relative to the
  declaring testcase file. The child sees `with` values under `input`.
- `runs`: explicit execution choices. Each has `steps` and optional `cleanup`,
  containing short `Component.action.name` or `Component.expect.name` references.
- Step keys are positive YAML integers. Gaps such as `1, 3, 4` are allowed;
  execution sorts numerically. They do not refer to step numbers in other runs.
- Names begin with an ASCII letter or `_`, followed by letters, digits or `_`.
  Each binding reference is currently invoked at most once per run, including
  cleanup. Give separate bindings distinct names when reusing a flow repeatedly.
- Select with CLI `--run NAME` or MCP `run: "NAME"`. Execution auto-selects only
  when exactly one run exists. `validate/list` without selection inspect all runs.
- Each execution has independent drivers, protocol sessions, local state and
  outputs. Unscheduled components do not start drivers or resolve credentials.
  All referenced flow files still need to exist and have valid command shapes.
- Failure stops remaining steps. Cleanup runs after started execution, including
  on failure/cancellation. A failed cleanup does not stop later cleanup entries;
  the original failure is retained and cleanup failures are recorded separately.
  Validation errors before execution do not trigger cleanup.

`with` resolves parent `data` and earlier exported `outputs`. Whole-expression
substitution preserves objects, arrays, booleans and numbers. Do not interpolate
the contents of external data a second time. Flow children cannot read parent
`data`, `inputs` or `profile` directly. Missing inputs, unknown references and
forward/unscheduled output references fail offline where statically knowable.

For repeated independent devices, use JSON/CSV `--data` or MCP `data`. JSON accepts
an object or an array of objects; each record recursively overlays testcase data.
Arrays/scalars replace previous values. CSV cells remain strings; use JSON for
typed or nested values. All records are preflighted before the first execution;
values depending on runtime outputs are checked when those outputs exist.

Binding selection/overrides for real versus fake implementations are deferred.
Bindings are shared by all runs. Simulation is explicit ordinary flows calling
available tools or an external peer service. Omitting a component's checks does
not isolate it, stop it, or simulate its responses. A client WSS connection cannot
act as a Cloud server.

<!-- topic: flow -->
## Reusable child flows

```yaml
platform: protocol
input: {}
output:
  payload: "${input.payload}"
---
- delay: {ms: 1}
```

The testcase binding supplies `with: {payload: ...}`. The child reads
`${input.payload}` and explicitly exports `payload`. A later binding receives it
through `with: {actual: "${outputs.Source.action.operate.payload}"}`. Output paths
are `outputs.<component>.<action|expect>.<binding>.<export>` and are available only
after the producer succeeds. Prefer explicit arguments instead of coupling a
reusable flow to parent component names or data layout.

The `input` header contains optional default values, not a second component data
tree. Supplied arguments override defaults. `input: {}` means this flow has no
defaults; it can still receive arguments from `with`.

Nested reuse stays in the same component owner, but has its own input/local scope:

```yaml
platform: protocol
input: {}
output: {result: "${local.result}"}
---
- runFlow:
    path: child.yaml
    vars: {payload: "${input.payload}"}
    saveOutput: {result: payload}
```

Here `child.yaml` is the first flow above. `vars` supplies nested input;
`saveOutput` maps local variable names to the child's declared export names.
`${local.result}` stays private unless the parent exports it. Nested paths and
protocol file paths (for example CA files) resolve from the flow declaring them.

Flow implementation owns protocol details: HTTP method/URL/headers/body, MQTT
broker/topics/payload, WSS messages, ACK expectations and observation filters.
Environment-specific values can be passed through `with`; stable protocol
structure can stay in the flow. A flow should not depend on the parent's choice
of names such as `data.mqtt.controlTopic`.

Declare UI platform/target explicitly in UI flow headers, with values from inputs
where appropriate. Do not infer that a component named App is Android or that HC
has an HTTP server. UI accounts are established by authored login/setup operations.

Client sessions/observers persist across flows of the same component. Start and
confirm the observer/subscription is ready before the triggering action, read it
after the action, then stop/disconnect explicitly where appropriate. Another
component does not automatically share that session. Generic observe captures
traffic in the background; it is not a server/responder.

Canonical execution and component execution do not yet accept every identical
control-flow option. Component flows currently support nested `runFlow`, `match`
and boolean `when`; `forEach`, `repeat`, `retry`, `conditional`, soft assertions
and parallel branches remain unsupported there. Use dataset execution or separate
bindings for supported patterns; do not invent a new YAML field.

<!-- topic: commands -->
## Discovering supported operations

Call MCP `schema` for the connected CLI's command inventory and header/selector
schema. For detailed existing UI command signatures, the installed skill also
ships `references/commands.csv`, `headers.csv`, `selectors.csv` and
`command-catalog.md`. The schema deliberately leaves some command parameters
permissive; `validate_yaml` remains the executable authoring check.

General protocol tools currently available in canonical and component child flows:

| YAML command | Main arguments | Result / purpose |
| --- | --- | --- |
| `request` | `adapter: http`, `url`, `method`, optional `headers`, `body`, `tls`, `timeoutMs`, `expectedStatus`, `saveAs` | HTTP/HTTPS response with `status`, `headers`, `body`, `text`, `base64` |
| `connect` | `adapter: websocket` or `mqtt`, `session`, `url`, transport options | WSS/WS or MQTT/MQTTS client; MQTT subscriptions are explicit |
| `send` | `session`, one of `text`/`json`/`base64`; MQTT also `topic` and optional `qos`/`retain` | Send declared bytes/message; no business interpretation |
| `observe` | `operation: start/read/stop`, `name`; start uses `session`, read can use `match`, `withinMs`, `saveAs` | Background capture and explicit reads |
| `disconnect` | `session`, optional `timeoutMs` | Close the client's connection |
| `delay` | `ms` or numeric shorthand | Wait a duration in milliseconds |
| `timer` | `operation: start/read/stop`, `name`, optional `saveAs` | Monotonic elapsed-time measurement, not a calendar scheduler |
| `assertValue` | `actual`, comparison such as `equals`, `contains`, `regex`, `min`, `max` | Explicit pass/fail assertion |

Example flow commands (URL/method/headers/payload/expectedStatus come from inputs,
not an assumed HC API):

```yaml
- request:
    adapter: http
    url: "${input.url}"
    method: "${input.method}"
    headers: "${input.headers}"
    body: "${input.payload}"
    saveAs: response
- assertValue:
    actual: "${local.response.status}"
    equals: "${input.expectedStatus}"
```

`request` does not equate HTTP success with business success. Assert response
content and downstream behavior when the requirement calls for them. Never put
real credentials in examples/reports. Unknown endpoint/auth/topic/payload must be
obtained from an actual integration contract or existing flow.

Current adapters are clients. Server/responder tools, a full Cloud/Device emulator,
absolute/calendar waiting, shell execution and arbitrary external tool names are
not implied by this guide. Discover and validate actual capabilities before use.
For a missing protocol/general primitive, request that capability or use a service
with an interface supported by existing tools. No domain-specific Rust command is
needed just to change payloads, expectations or test ordering.

<!-- topic: examples -->
## Complete local example: testcase plus two reusable flows

These three files exercise inputs, typed outputs, two run choices and cleanup.
They perform local assertions only, with no device, broker or Cloud simulator.

File: `case.yaml`

```yaml
name: Pass a typed payload between flows
data:
  payload: {device: example-01, enabled: true, level: 80}
components:
  Source:
    action:
      produce:
        flow: flows/produce.yaml
        with: {payload: "${data.payload}"}
      finish:
        flow: flows/check.yaml
        with: {actual: true, expected: true}
  Observer:
    expect:
      same:
        flow: flows/check.yaml
        with:
          actual: "${outputs.Source.action.produce.payload}"
          expected: "${data.payload}"
runs:
  full:
    steps:
      1: Source.action.produce
      3: Observer.expect.same
    cleanup:
      1: Source.action.finish
  produce_only:
    steps:
      1: Source.action.produce
    cleanup:
      1: Source.action.finish
```

File: `flows/produce.yaml`

```yaml
platform: protocol
input: {}
output: {payload: "${input.payload}"}
---
- delay: {ms: 1}
```

File: `flows/check.yaml`

```yaml
platform: protocol
input: {}
---
- assertValue:
    actual: "${input.actual}"
    equals: "${input.expected}"
```

The cleanup entry is a local assertion demonstrating lifecycle, not a claim that
anything external was reset. Real cleanup calls a flow that restores/stops the
resources actually changed by the test.

MCP calls, in order:

```json
{"tool":"validate_yaml","arguments":{"path":"case.yaml","run":"full"}}
{"tool":"list_tests","arguments":{"path":"case.yaml","run":"full"}}
{"tool":"run_test","arguments":{"path":"case.yaml","run":"full","output":"output/demo"}}
{"tool":"read_report","arguments":{"outputDir":"output/demo","file":"run.json"}}
```

Each line describes a host MCP invocation, not a YAML command. Use filesystem
tools provided by the AI host to save files; `get_authoring_guide` does not write.

CLI equivalents:

```powershell
lumi-tester validate case.yaml --run full --json
lumi-tester list case.yaml --run full --json
lumi-tester run case.yaml --run full --events-jsonl --output output/demo
```

Optional file `records.json`:

```json
[{"payload":{"device":"example-01","enabled":true,"level":80}},
 {"payload":{"device":"example-02","enabled":false,"level":0}}]
```

Use `--data records.json` on CLI or `data: "records.json"` on MCP validate/list/run.
Dataset output includes a root summary and independent `record-1`, `record-2`
manifests/events. Protocol tests do not need `--snapshot` or a phone.

Installed helper equivalents:

```powershell
python scripts/lumi_agent.py agent-validate case.yaml --run full
python scripts/lumi_agent.py agent-list case.yaml --run full
python scripts/lumi_agent.py agent-run case.yaml --run full --data records.json
python scripts/lumi_agent.py agent-check case.yaml --run-name full --data records.json
python scripts/lumi_agent.py agent-check case.yaml --run-name full --data records.json --execute
```

`agent-check --run-name` selects a testcase run. `--execute` requests execution;
the older bare `agent-check --run` remains its execution alias. `agent-run --run
NAME` selects a named run. For canonical protocol flows use `--platform protocol`;
for canonical UI flows use the actual UI platform and normal doctor/artifact gates.

For canonical flows, `agent-check` validates/lists the flow structure; dataset
values are applied during execution. Testcase checks with `--run-name` also pass
the dataset through offline validation/listing for each record.
