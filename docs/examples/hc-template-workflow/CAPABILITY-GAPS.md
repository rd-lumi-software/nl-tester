# Phase 1 — Đối chiếu khả năng hiện tại và phần thiếu

## Trạng thái đã xác minh 2026-11-15 — 3.6-A–F

Baseline 3.1–3.5 và ví dụ v1alpha1 vẫn local/mock. 3.6-A–F có code/docs, `cargo
check --offline` và các regression tests đã đạt; lệnh chi tiết nằm trong
[runtime plan](../../superpowers/plans/2026-11-14-reusable-scenario-pilot.md).
Cargo offline hiện không bị chặn bởi cache `ssh2`. Bảng lịch sử phía dưới ghi
thiếu hụt ban đầu ngày 2026-11-14, không phải danh sách yêu cầu làm lại.

Giới hạn hiện tại: v2alpha1 validate/list tĩnh, report `runtimeSupported: false`
và CLI run từ chối v2; runtime implementation API có test riêng nhưng chưa được
nối vào CLI v2. `scenario run --live` chỉ nhận pilot v1alpha1 HC-only với adapter
`lumi-iot-v3`, một allowlisted entity và mapping capability tường minh. Transport
HTTP/WS/log của pilot được test bằng seam local; không có HC thật được kết nối.
App–HC live identity/correlation, device ACK và tác động vật lý chưa được chứng minh.

| Khả năng cho thiết kế mới | Tái sử dụng | Phần cần phát triển ở 3.6 |
| --- | --- | --- |
| Implementation command YAML trong profile | Parser/PlatformDriver và backend HC hiện có | A static compile typed inputs/outputs, binding `(actor, execution, action)`, helpers; B có bridge in-memory và typed output; generic runtime API có tests, nhưng CLI không chạy bundle v2 |
| Nhiều màn App | Command UI, selector, `waitUntilVisible`, modifier `when` | Profile có thể xếp lệnh hiện hữu để đọc state trước và tap có điều kiện; fake driver test transition/repeat/missing state. Chưa kiểm chứng App thật; UI reader typed chỉ có `text`/`visible` |
| Parameters/ma trận chung | Types/refs, bounded expansion, deterministic plan/count trong compiler | Runtime API C–D có tests cho typed values, dependencies, result attribution; CLI v2 chỉ validate/list, không chạy workload v2 |
| Scope App–HC và nhiều nguồn | Fake App/HC implementation bridge, common scheduler/result, HC-only projection | Offline fake test kiểm tra actor-specific implementations và observe không phát control; live pilot hiện HC-only. App–HC live identity/evidence correlation chưa xác minh, bundle scope này bị chặn |
| Timing HC command | Dispatch-only HTTP primitive, bounded readback, scheduler/lifecycle | HC live pilot gửi một control cho mỗi workload operation, đọc API final độc lập rồi restore/verify; request/deadline/cleanup ghi timeline. Không có retry; test transport local, chưa đo thiết bị thật |
| Trace để review | Result/collector/raw artifact contract | Core step → implementation → command → output/source/raw ref trong generic tests; live v1 ghi raw HTTP/WS/log refs, timestamps, source, coverage/error. Mock ghi `simulated=true`, `realHcEvidence=false` |

Chi tiết semantics và giới hạn tại [DESIGN.md](DESIGN.md); task/file/test tại
bước 3.6-A–F trong runtime plan. Thêm màn hoặc tổ hợp từ command đã hỗ trợ có thể
chỉ đổi profile YAML và phải validate/test theo runtime phù hợp. Thêm transport,
parser, command hoặc assertion chưa hỗ trợ vẫn cần phát triển code. Không coi
`validate/list` của v2 là runtime pass hay HTTP acceptance là device ACK.

## Đối chiếu baseline lịch sử — 2026-11-14

Đọc source cục bộ ngày 2026-11-14; không gọi HC. Đường dẫn trong bảng tính từ root
repo. Đây là đối chiếu tĩnh, không khẳng định mọi nhánh runtime đã được chạy.

| Yêu cầu | Hiện tại và bằng chứng source | Việc Phase 3 cần làm |
| --- | --- | --- |
| Flow App + runFlow | `src/parser/types.rs` (TestFlow, RunFlowParams), `src/runner/executor.rs` (RunFlow) dưới lumi-tester; flow con chạy tuần tự và truyền vars | Giữ compatibility; không cần làm lại driver/UI runFlow |
| 3 file nghiệp vụ/scenario/profile | `lumi-tester/schema/lumi-test.schema.json` mô tả flow; TestFlow/NormalizedFlow là commands vector | Schema/loader mới, typed reference/version và validation, bước 3.1 |
| Phân nhóm actor + scope | parser có App/Gateway/Cloud, không Device; `src/adapter/runner.rs` định tuyến runFlow theo target | Compiler semantic actors riêng, HC-only projection, không sửa TargetId để giả Device driver; 3.2 |
| Policy inventory/repeat/evidence | `src/orchestrator/plan.rs` có execution/failure/restoration/evidence data | Tái dùng khái niệm; plan contract không tự là runtime template mới |
| Health/discovery/read/control | `src/hc/backends/v3/runtime/types.rs` và `http.rs` có primitives | Ghép API discovery/mapping thành capability target; ID string, không đoán idx; 3.4 |
| HTTP response và readback độc lập | `http.rs::control` gộp gửi và bounded readback; lỗi mismatch trả error | Tách primitive gửi/raw response khỏi expectation readback, giữ command cũ; 3.4 |
| WS quan sát liên tục | `websocket.rs::expect_state` trả ngay first matching state; `WsConnection` text-oriented, ping/pong được chuyển thành JSON giả `{}`, binary không hỗ trợ | Collector mới giữ loại frame/bytes thực nhận, liên tục trong window; không gọi normalized text là raw frame; 3.4 |
| WS semantic state | `canonical.rs::map_runtime_frame` và `websocket.rs` chuẩn hóa cell runtime state | Có thể chứng minh HC phát state, không tự chứng minh thiết bị ACK hoặc App đã nhận |
| Interval và nhiều pending observation | executor App loop await từng command; adapter runner định tuyến tuần tự | Scheduler/collector độc lập, clock test, no burst, deadline per dispatch; 3.3 |
| Tiếp tục sau lỗi và cleanup | executor có continue_on_failure; không tương đương dependency-aware lifecycle của scenario | Explicit prerequisites, independent continuation, finalization, restore fail vẫn tiếp tục; 3.3 |
| Raw evidence không âm thầm cắt | `evidence.rs` có max_raw/max frame và redact; `ssh.rs` bounded log reader với MAX_LOG_BYTES | Chế độ scenario raw stream riêng, bảo toàn legacy policy; lỗi/coverage rõ; no silent truncate; 3.4 |
| SSH không cần agent setup env | `profile.rs::V3Ssh` tham chiếu các *_env; `ssh.rs` kiểm tra known_hosts | Direct file/profile và explicit strict/lab host-key policy, transport test; không sửa SSH máy; 3.4 |
| Result theo từng expectation | runtime HC và report cũ có result/status tổng | Result contract scenario riêng, không aggregate case/run, lifecycle riêng, exit code process; 3.3/3.5 |
| App-only và full-product | driver App và multi-target có sẵn; cloud registry có nhánh unavailable/mock | Pilot chỉ HC-only; mở rộng sau, không quảng cáo real E2E đã chạy |

## Nguồn kỳ vọng cho user case HC

| Kỳ vọng chung | Nguồn hiện đủ căn cứ thiết kế | Giới hạn / kết quả khi thiếu |
| --- | --- | --- |
| HC nhận yêu cầu | HTTP status + body thực nhận đáp ứng hợp đồng API | Chỉ tầng API; response không lưu/không nhận thì không PASS chỉ từ state cuối |
| HC gửi xuống thiết bị | `docs/device-control-log-flow.md` mô tả Runtime/Serial TX là nguồn tiềm năng BLE | Chưa có semantic collector/matcher xác minh target và payload; log chỉ capture, không tự phân tích trong pilot: MISSING |
| HC nhận device feedback | Tài liệu trên mô tả Serial RX/router; chưa có adapter semantic source xác minh | WS state chưa chứng minh device-origin ACK; MISSING nếu adapter chỉ có state stream |
| HC state khớp | API state readback + index từ mapping | Không chứng minh DB persistence hoặc tác động vật lý |
| HC phát state | WS CellRuntimeData được match đúng entity/index/value sau dispatch | Không chứng minh App nhận/render; same-state không mặc định có event mới |
| Thu log HC | hcGetLog bytes + read start/end, file path, coverage metadata | CAPTURED chỉ có nghĩa thu file; timestamp không parse được thì coverage unknown, không bịa covered=true |
| App hiển thị / Device trực tiếp | Ngoài phạm vi HC-only | OUTSIDE_SCOPE, không PASS/FAILED |

Không cần đọc toàn bộ iot-v3 để đóng Phase 1. Muốn bổ sung matcher TX/RX phải có
một task adapter riêng kiểm chứng protocol/target/value; không hạ kỳ vọng thành
POST/state. Raw log vẫn được giữ để model review phân tích sau.

## Acceptance cho runtime pilot

1. Cùng template chạy nhiều target/timing qua scenario/profile, không sửa core.
2. Validate/list offline, strict types/refs, không đọc key hoặc kết nối HC.
3. Clock tests chứng minh interval, deadline, nhiều pending, late frame và ambiguity.
4. Test lỗi độc lập/prerequisite/restore đúng chính sách đã chọn; không retry ẩn.
5. Evidence request/response giữ được cả khi readback sai; collector giữ frame thật,
   metadata thiếu/gap/error; credential contents không vào artifact.
6. Result chỉ có verdict từng expectation/evidence; exit 0 không là PASS chức năng.
7. Regression flow/runFlow cũ đạt. Giả lập ghi simulated; HC thật là Phase 4 riêng.
