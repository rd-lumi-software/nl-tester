# Reviewing HC device-control evidence

## Source and applicability

Read `docs/device-control-log-flow.md` from the repository root. It describes
the home-controller BLE Set pipeline and possible logger lines, not a complete
wire protocol or a verified success oracle. Keep it as the maintained source;
do not copy its entire log catalog into the review. Read the reusable pilot's
CAPABILITY-GAPS.md and PHASE-2-ON-OFF.md for selected expectations/source limits.

Confirm adapter, protocol, capability and HC implementation/version when known.
For non-BLE or an unknown implementation, identify the applicability limitation
instead of guessing opcodes, payload fields or missing hops. This does not
prevent review of available API/readback/restore under their own contracts.

## Stage evidence ladder

| Captured observation | Supports | Does not establish alone |
| --- | --- | --- |
| Control HTTP status/body | API acceptance for the exact request under its contract | Device receipt/execution |
| Runtime received cell input | Input reached runtime processing | Later processing/delivery; debug log may be disabled |
| Provider/task queueing | Observed progress through provider | Device-origin ACK: provider may route an internal StateUpdate with the same request ID immediately after enqueueing |
| Mesh Sending / encode log | Packet preparation/send attempt with verified target/payload mapping | Successful delivery |
| Serial TX | Frame reached serial send path | Device receipt, feedback or physical effect |
| Serial RX | Bytes returned from serial/gateway | Target/value/request identity without verified decode/mapping |
| Router decoded value / Command result | Response semantics supported by verified source, address/endpoint and opcode/value mapping | Unique command ACK or physical effect without sufficient association/proof |
| EventRouter output/error | Observed routing outcome for the matched context | Success from an absent error; many successes have no log |
| Runtime output / API readback | Reported state at a recorded time | Device-origin feedback, DB commit or physical actuation |
| Captured WS CellRuntimeData | HC publication to the captured subscriber | App receipt/rendering; WS omits CellV2Output::Error, so absent WS error does not prove success |
| Observer CellRequestData Completed / Timeout | Request-tracking outcome with matching metadata | Independent ACK; Completed may follow internal state updates and may appear only in log_transport |
| log_transport queue / HTTP batch | Actual enqueue/send/response fact captured | Server receipt/storage without captured evidence and supporting contract |
| Device ONLINE | Liveness | Completion of this command |
| Independent physical measurement | The measured effect within its own window/setup | Unmeasured effects or attribution to an ambiguous command |

Initial control HTTP response, WS state publication and HTTP CellRequestData
to log_transport are three independent channels. Control HTTP does not wait
for observer Completed. Observer completion does not establish log delivery;
WS state does not establish observer/server completion. Never inspect or print
X-API-KEY/token values while reviewing transport artifacts.

## Correlation matrix

For each operation/source retain: operation ID, target/desired value, raw
file and line/byte/frame offset, observed IDs/decoded fields, client/source
timestamps, deadline/window, candidate operations and association limits.

HTTP x-request-id, runtime metadata ID, runner operation ID, cell/entity ID,
device address and wire request ID are distinct namespaces. Establish mappings
from evidence or an explicit implementation contract. Reused metadata cannot
prove device origin. Do not invent a BLE request ID or infer input/state mapping
from names, list position or cell_idx. Preserve large IDs as strings.

For overlapping same-target/same-value operations, retain all supported
candidates. Temporal proximity is not unique correlation. One ambiguous RX/state
event is not a separately verified ACK for each command. Even one candidate
cannot turn a state-only source into device ACK.

Use client/monotonic timing for deadlines when available. Record source clock
uncertainty; do not calculate exact latency or causal order across unsynchronized
clocks. Asynchronous logger order is not necessarily processing order. A frame
arriving after deadline remains late evidence and cannot change the verdict.

## Coverage and interpretation

- Check log level, capture start/end, subscription readiness, gaps, rotation,
  truncation and collector errors. Unknown coverage stays unknown. Disabled
  debug/trace or absent success lines cannot establish a missing product stage.
  Complete stdout capture is not complete WS or log_transport capture.
- Read-before state determines transition/same-state applicability, not the
  previous requested value. Same-state may legitimately lack a new event.
- Unsupported source or inadequate coverage differs from a supported healthy
  source with no match by deadline. Preserve original statuses; put disagreements
  or evidence-support limits in separate review findings.
- Classify evidence of enqueue/encode, serial delivery, decode/routing, persist,
  observer timeout, WS send and log_transport errors separately. Nearby unrelated
  errors are candidates, not proven causes. Cite short relevant excerpts/offsets.
- HC-internal retained/retry queues and log_transport retries are product
  behavior, not proof that the Lumi executor retried the test. Check invocation
  metadata separately; these logs do not authorize a retry.
- Missing semantic TX/RX expectations remain recorded as missing until adapter
  support exists. Reviewer analysis cannot retroactively implement a matcher or
  rewrite original runner results.

## Baseline and restore

Trace fresh baseline, resolved workload, read-before state, dispatches, final
readback, cleanup control and restore verification using actual mapping/source
times. Compare against the captured case baseline, not historical inventory or
a hardcoded OFF state. Keep state expectation success separate from failed or
unverified restore. Exit 0, cleanup attempted or completed finalization alone
does not prove restoration; without physical evidence claim only reported state.

## Findings

Report the last supported hop and the gaps without claiming the first unobserved
hop is where the product failed. Separate observed facts, uncertainty and causal
hypotheses. Link each conclusion to raw evidence/coverage and retain the runner's
expectation status alongside the review finding. No overall reusable case/run
verdict, physical-success claim from HTTP/WS/Completed alone, or new-run permission.
