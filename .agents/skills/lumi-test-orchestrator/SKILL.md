---
name: lumi-test-orchestrator
description: Use when designing or updating reusable Lumi business test templates, scenario workloads, environment profiles and target configurations, or preparing their execution and evidence handoff across App, HC, Cloud and Device scopes.
---

# Lumi Test Orchestrator

Translate product behavior into a reusable **template + scenario + environment
profile**, then prepare bounded execution and a separate evidence review.
Keep the existing skill name so earlier invocations continue to work.

## Choose the requested mode

| Mode | Deliverable | Unresolved inputs allowed |
| --- | --- | --- |
| Design / author (default for create, plan, prepare) | Three document drafts, expectation matrix and capability gaps | Live endpoints, targets, credential references, execution approval |
| Prepare execution | Concrete config refs, scoped intake and validation/list evidence | None needed by the intended run |
| Execute | Approved Lumi invocation and factual handoff | Never infer permission from a profile, draft or previous campaign |
| Review | Offline findings linked to evidence | Missing evidence remains explicit; review grants no rerun permission |

Do useful offline design before asking for live details. Distinguish supplied,
proposed and unresolved values. A missing target does not authorize discovery,
a fabricated ID or selection of all devices. Live preflight is a separate task.

## Ownership

| Asset | Owns | Excludes |
| --- | --- | --- |
| Template | Versioned product flow, actors, semantic act/read/observe steps, dependencies, expectations, evidence points, supporting lifecycle flows | Endpoints, entity IDs, protocol payloads, workload timing, credentials |
| Scenario | Template/version and profile refs, scope, entity selection, variants/cycles, timing, policies, lifecycle, capture, output | Duplicated business flow, adapter bindings or wire format |
| Environment profile | Environment connection and implementation choices, component connection identities, credential refs, logs and trust settings | Test entity allowlist, case baseline, workload, assertions, execution permission |

The orchestrator designs and may author all three documents using the actual
schema. Use `lumi-tester-agent` for Lumi syntax, validation/list/run and artifact
collection. This skill boundary does not require a separate agent process.
The execution role consumes prepared files; it does not redesign them mid-run.

## Authoring workflow

Read [workflow.md](references/workflow.md) for authoring and acceptance, and
[profiles.md](references/profiles.md) for shared profiles and target configuration.

For new HC lab profiles, the user-selected SSH default is
`hostKeyPolicy: lab-accept-presented-key`. Write it explicitly, omit
`knownHostsFile`, and do not ask for strict/known_hosts or reconfirm this choice.
Preserve an existing explicit policy or a later user override; this preference
does not authorize a live connection or change the runtime's global defaults.

1. Establish product behavior, actors, scope and sources of expectations.
   Reuse an existing template when only environment, target or timing changes.
2. Inspect repository instructions, schema, loader and CLI before choosing
   fields or commands. In this repository consult
   `docs/examples/hc-template-workflow/`: `DESIGN.md`,
   `PHASE-1-CONTRACT.md`, `PHASE-2-ON-OFF.md`, `CAPABILITY-GAPS.md`,
   and `README.md`. Current source outranks stale historical status text;
   report discrepancies.
3. Draft the three assets and expectation/source matrix. Keep unresolved values
   in accompanying notes; do not invent schema fields or present placeholders
   as valid runtime configuration.
4. Validate/list complete supported bundles offline through Lumi. Distinguish
   design readiness, structural validity, simulation and live readiness.
   Report tool/dependency failures without repairing the environment unless asked.
5. Present paths/versions, planned case/control counts, assumptions, evidence
   limitations, checks actually performed and the next missing decisions.

## Current executable boundary

Recheck this boundary against source when capabilities change.

- `reusable-test/v1alpha1` uses three single-document YAML files, distinct from
  legacy `header --- commands` flows.
- Implemented pilot contract: HC-only `switch.power`, sequential targets,
  boolean/baseline-relative workloads and supported fixed policies.
- Current template actor vocabulary is App/HC/Device. Cloud behavior can be
  designed conceptually but needs schema/compiler/adapter support before adding
  a Cloud actor to executable YAML.
- Profile loader accepts only `hc` with HTTP/WS/SSH/log settings; unknown
  `app`, `cloud` or `components` keys are rejected.
- A shared App + HC + Cloud profile is a design direction, not executable
  v1alpha1 syntax. Record required schema/loader/adapter work separately.
- `scenario validate/list` are offline and do not bind live targets.
- `reusable-test/v2alpha1` supports static `scenario validate/list`; it reports
  `runtimeSupported: false`, and `scenario run` rejects it.
- v1alpha1 simulation requires `--simulate`, a local inventory fixture and
  `adapter: simulated`. The separate `--live` route supports only the v1alpha1
  HC-only `lumi-iot-v3` pilot with one explicit entity allowlist and capability
  mapping. It can send controls; a prepared profile does not grant permission.
- Follow the README's current mode syntax. Do not remove mode flags, change the
  adapter or invoke legacy HC commands to bypass a scenario limitation. Local
  injected-transport tests do not prove readiness on a real HC.
- Pin the actual chosen template version; current example is `0.5.0-draft`.

## Execution and review

Read [safety-and-evidence.md](references/safety-and-evidence.md) before live work
and [delegation.md](references/delegation.md) for role handoffs.
Never call HC APIs directly, create helper scripts, read credential contents or
print/copy secrets. Use supported credential references; only the authorized
runner opens their contents when needed.

For reusable scenarios:

- Case = target × variant × cycle. Count workload controls separately from cleanup.
- Follow configured dispatch intervals/deadlines; do not add retries or sleeps.
- Current contract: retry 0, no quarantine, continue independent steps/cases
  including the same target. Missing prerequisites prevent dependent actions.
  Restore once and verify when configured; never assume failed restore succeeded.
- Report expectation `PASS/FAILED/MISSING/NOT_RUN/OUTSIDE_SCOPE`, evidence
  `CAPTURED/MISSING/ERROR` and lifecycle separately. No case/run overall verdict.
- API acceptance, API/WS reported state, device ACK, DB persistence and physical
  effect are different claims. Unsupported TX/RX sources stay MISSING.
- Empty inventory is discovery data, not proof of requested target coverage.
  Retain unexecuted intent and reasons without fabricated targets or success.
- Every invocation is a new run/baseline; no resume or inherited campaign permission.

## Legacy compatibility

Only for explicit work on the older `plan` CLI / canonical-flow workflow read
[test-plan-contract.md](references/test-plan-contract.md) and
[hc-orchestration.md](references/hc-orchestration.md).
Their plan fields, quarantine and aggregation do not apply to reusable scenarios.
Do not create a fourth required binding/plan file or invoke `plan aggregate`
merely to run the three-document workflow.
