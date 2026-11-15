# Execution intake and evidence contract

## Authoring is separate from live execution

Offline drafts can retain unresolved environment/target values in notes.
Do not trigger network discovery or control. Read-only preflight is a separate
scoped task; neither old campaigns nor an existing profile grant permission.

Before mutation show provided, proposed and unresolved values for:

- Scope and participating real/mock components.
- HTTP scheme/host/port, WS endpoint, profile and required SSH/log settings.
- Real-device permission, exact target selection and capability.
- Fresh discovery/mapping provenance and baseline capture.
- Variants/cycles and repeat scope, dispatch interval/additional delay,
  execution mode and batch limit if relevant.
- Request/observation timeout and supported failure/retry policies.
- Restore policy, lifecycle boundary, attempts and verification.
- Evidence sources/windows, latency measurements and output.

Reuse confirmed session choices; preserve supplied hosts in partial endpoints.
Proposed defaults remain unapproved. Unspecified controllable devices is not
an all-entity/capability selection.

Exception already selected by the user: new HC lab profiles use explicit
`hostKeyPolicy: lab-accept-presented-key` without `knownHostsFile`. Treat that
choice as provided, not unresolved or awaiting approval. Do not ask for strict,
known_hosts or fingerprint information unless the user explicitly changes the
policy. All other execution scope and real-device permissions still apply.

Verify CLI supports the mode before scheduling live work. Unsupported runtime
needs separate development. Execution does not include dependency installation,
trust changes, helper scripts or environment repair.

## Current reusable policy

Retry 0, no quarantine, continue independent steps/cases including the same
target; restore/verify once when configured. Missing baseline/mapping blocks only
dependent controls and retains preparation errors/unexecuted intent. Do not
import legacy plan defaults, overall verdicts or rerun-by-command-index.
On cancellation stop new dispatch and finalize when possible; no guarantee of
cleanup after hard kill. Never reuse a previous run's baseline/checkpoint.

## Evidence levels

| Source | Can establish | Does not establish alone |
| --- | --- | --- |
| HTTP status/body | API acceptance per contract | HC TX, device ACK, physical effect |
| API readback | Reported state at a time with verified mapping | Persistence or command causality |
| WS state | HC publication in target/value/window | Device-origin ACK or App rendering |
| Raw HC log | Actual bytes/source and collection coverage | TX/RX semantics without verified matcher |
| Restore readback | Final reported state versus fresh baseline | Physical restoration |

Preserve raw evidence and coverage/error metadata; do not silently truncate,
redact or synthesize frames. Do not copy credential contents. Unsupported sources
stay MISSING; healthy supported source with no match at deadline is FAILED.
Capture errors do not erase independent expectation results. Same-state event
checks follow template applicability.

Label simulated/mock/real/mixed provenance honestly. HC-only is not full
App/Cloud/Device E2E evidence. Keep expectation verdicts, evidence capture states
and execution lifecycle separate. Exit 0 means invocation completion, not test
quality. Review grants no rerun permission.
