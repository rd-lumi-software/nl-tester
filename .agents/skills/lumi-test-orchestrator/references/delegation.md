# Prepared execution and offline review handoff

## Role boundary

Design role prepares template, scenario, profile and expectation/evidence matrix.
Use `lumi-tester-agent` for Lumi syntax and verification. Separate processes are
optional; do not spawn agents or change models unless requested or required by
the chosen workflow.

For Phase 4, execution role consumes fixed files/commands, validates/lists and
runs once. It records returned status/artifact paths and hands off. It does not
review evidence, redesign YAML, create scripts, retry, repair the environment or
modify adapters. Report invocation failure; do not fabricate a run or evidence.

## Execution packet

Provide actual values in a handoff, without a fourth mandatory runtime file:

- Real/simulated designation, template path/version, scenario and profile paths.
- Approved scope/target selection, fresh discovery/mapping requirements.
- Case/control counts, timing, lifecycle, failure policy and output root.
- Exact supported validate/list/run commands and cwd.
- Known evidence gaps and credential references only.
- Return requirements: run ID, exit code, artifact paths, invocation errors,
  preparation/execution duration, CLI call count and manual interventions.

Currently there is no live reusable-scenario run path. For live requests report
the development gap and do not schedule an execution agent. For a requested
simulation use the README's scenario run --simulate --inventory syntax and retain
simulated labels. Never invent a live flag or substitute handcrafted HC flows.

Validate/list do not bind live targets. Read metadata needed for handoff;
interpreting raw evidence belongs to the reviewer. Every invocation is a fresh
run; review never grants permission to retry.

## Review packet

Supply the same input refs/versions and execution handoff, plus actual run.json,
effective-inputs.json, discovery.json, timeline.jsonl, test-results.json and
referenced raw HTTP/WS/readback/log/cleanup artifacts. Follow the implemented
README layout rather than manufacturing planned files.

Review offline. Link findings to operations, expectations and raw sources.
Check fresh baseline, final state, restore verification, dispatch/deadline
timing and collector coverage. Separate product observations from adapter,
transport, invocation, environment and capture failures. Missing data and
hypotheses remain explicit.

Do not overwrite results, turn API/state into device ACK or physical proof, add
an overall case/run verdict, or change an expired result using late evidence.
Recommendations for development or another run are not execution authorization.
