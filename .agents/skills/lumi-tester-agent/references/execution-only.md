# Execution-only mode

Consume the prepared inputs, invoke Lumi within the approved scope, and return
execution facts. Design belongs to the orchestrator; evidence interpretation
belongs to the reviewer. Missing input or a failure is a handoff, not a new task.
The existing authoring/debugging workflow is inactive in this mode. Stay in this
mode after failure until the user explicitly requests a different task.

## Required execution packet

Use information already supplied in the session; no special new YAML handoff
format is required. The packet needs:

- Prepared flow/scenario paths and working directory; reusable scenario resolves
  its pinned template and profile references through Lumi.
- Document family (canonical flow or reusable scenario), intended real/simulated
  mode, target selection/platform/device identity as applicable.
- The permitted CLI/tool and concrete validate/list/run steps, output root and
  any explicitly requested preflight. If the packet omits validate/list, add only
  these required offline gates for the known family; do not expand preflight.
- Run scope/authorization, fixed workload/timing/cleanup policy in prepared
  inputs, and credential references through the supported mechanism.
- Ordered invocation list if more than one config is approved. Each entry is
  invoked once; repetition inside the scenario belongs to the runner.

An explicit user request can serve as the packet. Do not demand duplicate
approval or another manifest. If a required detail is missing, identify it
concisely for the user/orchestrator; do not guess or fill it by discovery. Known
scope, target or endpoint values remain known. Do not display credential contents.

## Bounded workflow

1. Check only the supplied input paths/refs and minimal metadata required for
   execution. Do not search old campaigns, scan the repository, inspect source,
   enumerate devices or probe endpoints. Use the designated CLI; if unavailable,
   report its error. No installation, alternate binary, wrapper or API fallback.
2. Use the correct validate and list commands for the document family. If the
   packet already supplies fresh successful results for these exact unchanged
   inputs in this task, reuse them and record their provenance; otherwise run
   each gate once. Validation/list failure means no run for that entry.
   A valid/listed document is not proof of live readiness or target eligibility.
3. Invoke the approved run once per runnable entry. Keep its platform, device,
   scope, target, mode, input paths, output and workload unchanged. Do not add
   unrelated flags or substitute a larger folder/suite. Polling the same running
   process for completion is allowed and is not another invocation.
4. Let Lumi execute its configured cases, observations and lifecycle cleanup.
   A failed expectation does not instruct the agent to interfere with the
   process. On completion/invocation failure, collect only handoff metadata.
5. Continue to the next explicitly approved independent entry when the packet
   permits it, preserving the previous error. Do not retry a failed entry or
   extend the list. On user cancellation stop new invocations; if a shared
   prerequisite or target state is explicitly unresolved, do not assume later
   entries are independent. Report remaining entries as not run with the reason.
6. Return the factual handoff and end. Do not offer speculative root causes,
   interpret raw evidence, make code changes or launch a follow-up run.

## Route the document family

| Prepared input | Offline gates | Run behavior |
| --- | --- | --- |
| Canonical `header --- commands` flow | `validate <flow> --json`, `list <flow> --json` | Supplied `run` command with its approved platform/device/output and report settings |
| `reusable-test/v1alpha1` scenario with template/profile refs | `scenario validate <scenario> --json`, `scenario list <scenario> --json` | Supplied supported `scenario run` command; simulation needs `--simulate --inventory <fixture>`, live is only the HC-only `lumi-iot-v3` pilot; do not use the flow runner or `--command-index` |
| `reusable-test/v2alpha1` bundle | `scenario validate <scenario> --json`, `scenario list <scenario> --json` | Static inspection only; reports `runtimeSupported: false` and `scenario run` rejects it |

Use the exact command prefix/cwd from the packet (repo-local cargo, prepared
binary or configured tool). A fixed existing helper is usable only when explicitly
included and applicable to that family; do not create a script or assume the
legacy helper parses reusable documents. Do not add `agent-check --run` as an
extra self-test; it can cause a second execution. Do not run doctor, health,
discovery, Inspector, one-off commands or direct adb/HTTP/WS/SSH outside supplied
preflight steps. For HC, doctor is not a substitute for an approved health flow.

Count executions inside supplied helpers as run invocations too. If a packet
contains both a run-bearing helper (such as `agent-check --run`) and a separate
run for the same once-only entry, the packet is inconsistent. Ask which launcher
is intended before invoking either; do not execute both or silently rewrite the
command list. A supplied command does not override the packet's once-only limit.

Current reusable CLI boundary: `--simulate` requires a v1alpha1 scenario,
`--inventory <local-fixture>` and profile adapter `simulated`. The separate
`--live` mode is implemented only for v1alpha1 HC-only bundles with profile
adapter `lumi-iot-v3`, one explicit entity allowlist and an explicit capability
mapping; it can send control commands and requires explicit live authorization
in the prepared packet. Never run the simulated example profile with `--live`.
For v2alpha1, validate/list are static and CLI run is unsupported; report
`not_run` / unsupported runtime instead of changing bundle version or falling
back to v1. Do not remove `--simulate`, invent flags, switch profile adapters or
use legacy control commands as a substitute. Follow the exact mode in the packet;
injected-transport tests are development evidence, not permission to contact HC.

## No repair or scope expansion

- Do not edit template, scenario, profile, selectors, assertions, timing, retries,
  targets or adapter code, even for an apparently trivial typo.
- Do not install dependencies, export new environment values, alter PATH/trust,
  change HC/app/device settings, restart services or reset devices.
- Do not read key, token, passphrase, dotenv or other credential file contents.
  Required references are consumed by the authorized runner. Existence/metadata
  checks are enough for the agent; never print/copy credentials into artifacts.
- Do not retry, rerun by command index, repeat a full flow, resume an old run or
  run a second check to confirm failure. Each invocation creates its own run.
- Do not manually send restore controls after failure/cancellation. Cleanup and
  verification belong to the configured runner lifecycle; do not assume they
  happened. A hard kill may leave cleanup incomplete; hand off that limitation.
- Do not inspect screenshots/UI XML, parse WS/log payloads or review assertions.
  Reading minimal run manifest fields for run ID/lifecycle/artifact paths is
  allowed; dumping complete reports or raw evidence is not part of execution.
- Do not inherit campaign permission, broaden an allowlist or infer real-device
  control permission from file presence. Missing permission means no live run.

## Factual handoff

Return a compact table or record per requested entry, using tool-returned facts:

- Input path and real/simulated designation.
- Validate/list outcome and exact CLI commands actually attempted.
- Run attempted yes/no; invocation lifecycle/error and exact exit code when known.
- Run ID and actual artifact directory/manifest/result paths when produced;
  otherwise `not produced` or `unknown`, never a fabricated expected path.
- Preparation duration separate from execution duration, CLI call count
  (validate/list/preflight/run) and any manual interventions/deviations.

Use runner stdout or minimal manifest fields to obtain these values. If timing
was not measured, report unknown. Do not create a measurement/helper script.
An invocation that failed before a manifest exists is still reportable. For a
prepared list, retain an entry for each unexecuted item and its reason.

For reusable scenarios, exit 0 means invocation completion, not overall PASS.
Do not invent a case/run verdict or reclassify expectation results. State that
evidence and restore verification are handed off for review; do not claim restore
success from exit status or finalization alone. Preserve simulated labels.
