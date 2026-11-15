# Phase 2 — Thiết kế bài On/Off và ma trận nghiệm thu

> **Trạng thái hiện hành 2026-11-15:** đây vẫn là baseline On/Off HC-only
> local/mock, giữ core `0.5.0-draft` và các YAML example hiện có. Các bước 3.6-A–F
> đã có code/tài liệu và kiểm tra offline; chi tiết lệnh/kết quả nằm trong runtime plan.
> v2alpha1 validate/list tĩnh, chưa chạy qua CLI; `--live` hiện nhận pilot
> v1alpha1 HC-only với một target và explicit mapping. Không tự thêm `app-hc`,
> `matrix` hoặc `controlSurface` vào file baseline. Điều khiển cả nhóm cần hợp đồng
> riêng, khác với điều khiển một công tắc. Fixture/mocked transport không phải
> evidence live.

Trạng thái lịch sử khi chốt: hoàn tất thiết kế offline ngày 2026-11-14; khi đó chưa triển khai schema/runtime,
chưa chạy HC. Dùng [hợp đồng Phase 1](PHASE-1-CONTRACT.md) và core 0.5.0-draft.
Hoàn tất tài liệu không đồng nghĩa target HC đã đủ mapping hoặc expectation đã PASS.

## 1. Bộ file và capability áp dụng

- Core: `templates/switch-power.template.yaml`.
- Scenario chức năng: `configs/hc-switch-independent.scenario.yaml`.
- Scenario biến thể timing: `configs/hc-only.run.yaml`, dùng cùng core/profile.
- Profile môi trường: `profiles/hc-lab.profile.yaml`.

Chỉ bind target mà API cho thấy input điều khiển boolean và state boolean có
mapping idx/type rõ; domain semantic ON/OFF được adapter xác minh, không dùng tên
thiết bị để suy capability. ID/entity/device/cell giữ string. Physical group chỉ
dùng khi discovery cung cấp quan hệ. Không mapping/baseline thì prep FAILED và
action cần chúng NOT_RUN, không đoán idx, không lấy baseline từ hội thoại trước.

## 2. Ma trận workload — cùng core, khác dữ liệu scenario

Mỗi variant chạy 1 cycle trong ví dụ; người dùng có thể đổi cycles mà không sửa core.
B là baseline live trước case, !B là boolean đối lập. Mỗi case có cleanup riêng.

| Variant | Sequence | Mục đích | Nguồn kỳ vọng | Restore |
| --- | --- | --- | --- | --- |
| toggle-and-reverse | !B, B | Yêu cầu đổi rồi đổi ngược | User case On/Off; hợp đồng boolean từ mapping API | baseline case B |
| repeat-baseline | B, B | Đặt lại state ban đầu hai lần | Yêu cầu gửi cùng state; không bắt buộc event mới | B |
| repeat-changed | !B, !B, B | Gửi lại state đã yêu cầu đổi và trở về | User case + chính sách không mặc định event lặp | B |

Ba variant là 3 case và 7 lệnh workload/target với cycles=1. Cleanup có thể phát
thêm 1 lệnh/case và phải đếm riêng, không làm sai số workload. Bắt đầu mỗi case
đọc baseline mới, không coi restore trước thành công nếu không có verify.

Sequence là ý định, không chứng minh state đã thay đổi. Core đọc state trước từng
lệnh; result ghi trạng thái trước thực đọc và classification transition/repeat/unknown.
Nếu lệnh !B đầu không đạt, lần !B tiếp có thể vẫn là transition, không gọi là đã
kiểm tra same-state thành công. Capture đủ thì chấm từng kỳ vọng theo dữ liệu thật.

## 3. Scope HC và thứ tự thực thi

1. Discovery mới, bind mapping và physical group có nguồn; lưu raw response.
2. Trước case: mở log/capture, subscribe WS chờ ready hoặc ghi lỗi, đọc baseline.
3. Resolve sequence từ baseline. Trước mỗi dispatch đọc state và các entity cùng
   nhóm có mapping nếu được hỗ trợ. Không bỏ các bước độc lập vì collector lỗi.
4. Adapter biến app.request-power thành một HTTP control HC; lưu request và phản
   hồi thực nhận, không gửi thêm control ở các hop observe.
5. Collector đánh giá HC accepted/dispatched/feedback/published trong cùng window;
   known unsupported source → MISSING; không timeout nối tiếp qua từng hop.
6. Đọc API tại cuối window, độc lập với feedback. Read có requestMs riêng. Nếu
   nhiều pending thì các operation/read được gắn ID riêng; lưu observedAt.
7. Đợi các operation của case settle, chạy restore hook một lần nếu đủ baseline,
   chờ verify theo observeMs rồi đọc state; lưu finalState, log ngay sau cleanup.
8. Đóng capture và ghi từng mục; case sau kể cả cùng target vẫn chạy theo lịch.

Ở pilot functional, requestMs=15s, observeMs=75s, intervalMs=80s là thông số
scenario minh họa từ ví dụ phản hồi 35–60s, không là latency đã đo hay chuẩn lỗi
thiết bị. Capture đóng sau cả deadline, readback, restore và log collection.
Scenario timing riêng có interval ngắn để kiểm scheduler/ambiguity trong giả lập;
không mặc định dùng workload nhanh trên HC thật.

## 4. Ma trận kỳ vọng và evidence

| ID | Áp dụng | PASS / điều kiện đánh giá | Thiếu hoặc lỗi | Evidence |
| --- | --- | --- | --- | --- |
| hc-accepted | Mọi operation | HTTP status/body đúng hợp đồng API | Phản hồi reject → FAILED; không nhận response do timeout → FAILED nếu request deadline; không giữ response → MISSING | Request/response bytes thực nhận và transport result |
| hc-dispatched | Transition | Nguồn semantic chứng minh HC gửi đúng target/value | Pilot chưa có matcher TX xác minh → MISSING | Raw log/source offset, chưa tự phân tích nội dung log |
| hc-feedback | Transition | Nguồn device-origin đã xác minh khớp target/value/window | Không có source hợp lệ → MISSING; đủ source không match đến deadline → FAILED | Raw message/source và candidate IDs |
| hc-state | Mọi operation | API reported boolean đúng desiredState tại lần đọc | Giá trị khác → FAILED; read lỗi → MISSING kèm operation error | API response/index mapping/observedAt |
| hc-published | Transition | HC WS phát đúng entity/index/value trong window | Collector đủ không match → FAILED; collector thiếu → MISSING | Raw frame type/bytes và offset |
| hc-http/hc-events/hc-api/hc-log | Mọi case phù hợp | Evidence item CAPTURED với coverage, không là verdict chức năng | MISSING/ERROR, giữ phần đã thu | Raw files và collection metadata |
| related-state | Khi có physical group và mapping | Quan sát before/after được lưu | Không có quan hệ nguồn → ghi reason, không đoán; thay đổi chỉ ghi finding nếu chưa có hợp đồng isolation | State từng entity và mapping source |
| baseline / restore-verify | Lifecycle được scenario chọn | Baseline boolean hợp lệ; state verify bằng baseline case | Prep FAILED hoặc restore verify FAILED/MISSING tùy nguồn; vẫn tiếp tục độc lập | Read/control/verify raw, case baseline và final |
| App/Device | Ngoài HC-only | OUTSIDE_SCOPE | Không đánh giá thành PASS/FAILED | Không giả tạo ảnh App hoặc đo vật lý |

Same-state đã được read-before xác minh: hc-dispatched/hc-feedback/hc-published
NOT_RUN(not_applicable_same_state), vì nghiệp vụ chưa yêu cầu HC phải gửi hoặc
publish lại. Frame thực nhận vẫn giữ. Read-before lỗi: classification unknown,
các kỳ vọng phụ thuộc classification MISSING; acceptance/state vẫn được đánh giá.
State đã đúng từ trước chỉ chứng minh idempotent reported state, không chứng minh
lệnh được gửi xuống thiết bị. Không có overall PASS/FAILED cho case/run.

## 5. Mẫu lỗi cần Phase 3 kiểm chứng

| Fixture tình huống | Kết quả thiết kế mong muốn |
| --- | --- |
| Baseline OFF/ON | Cùng core resolve !B/B đúng cả hai, IDs không đổi kiểu |
| Same-state không event | Acceptance/state có thể PASS, event expectation NOT_RUN; capture rỗng có window hợp lệ |
| POST OK, state sai | hc-accepted PASS, hc-state FAILED; giữ POST response và không kết luận lỗi vật lý |
| API state đúng, log lỗi | hc-state PASS; hc-log ERROR/MISSING; không verdict tổng |
| Feedback source không hỗ trợ | hc-feedback MISSING; API read vẫn thực hiện |
| WS collector đủ, event trễ | hc-published FAILED tại deadline; frame trễ giữ và không sửa kết quả |
| WS mất kết nối | Evidence ERROR/coverage gap; expectation không đủ dữ liệu MISSING; không reconnect ẩn |
| Nhiều lệnh cùng value pending | Candidate IDs/ambiguity; không dùng một frame thành unique ACK nhiều lệnh |
| Mapping/baseline thiếu | Prep FAILED; action phụ thuộc NOT_RUN; target/case khác tiếp tục |
| Restore sai | Verify FAILED, không retry, tiếp tục cùng target; case mới baseline mới, targetInitial giữ nguyên |
| Người dùng hủy | Không dispatch mới; cancelled khi finalization thực hiện được; run sau mới hoàn toàn |

## 6. Rà soát thiết kế Phase 2

- [x] Core không chứa HC IP, device ID, protocol payload hoặc input index cố định.
- [x] Chuyển/đổi ngược/cùng state có variant rõ; cùng core cho nhiều timing.
- [x] Baseline/restore nằm trong supporting flows, scenario chọn lifecycle.
- [x] State readback không bị chặn bởi kỳ vọng feedback không đạt.
- [x] Có nguồn kỳ vọng và giới hạn capture cho từng mục; TX/RX chưa có source được ghi MISSING.
- [x] Related entities chỉ quan sát theo physical mapping có thật; không tự quy lỗi isolation.
- [x] Ví dụ cùng schemaVersion/version/types/refs; kết quả không verdict tổng.

Đầu ra đủ để giao Phase 3 triển khai và kiểm thử giả lập. Workload/timing và
allowlist cho HC thật cần được chuẩn bị riêng ở Phase 4; việc đóng thiết kế không
khởi động campaign đã hủy hoặc tự phê duyệt run all-target.

## 7. Kiểm tra tài liệu đã thực hiện

Ngày 2026-11-14: kiểm tra tĩnh 11 flow step IDs không trùng, dependency refs hợp
lệ và graph không vòng; cả 4 YAML cùng schemaVersion, refs template/profile và
templateVersion thống nhất. Các JSON ví dụ parse được; mẫu hiện hành không có
overallVerdict hoặc case status PASS/FAILED. Link tài liệu resolve được. Credential
refs chỉ kiểm tra file tồn tại, không đọc nội dung.

Chưa parse YAML bằng thư viện hoặc validate bằng schema mới: Python không có
PyYAML, Node không có trong PATH; không cài hoặc sửa môi trường để kiểm tra. Vì
vậy kiểm tra trên không chứng minh YAML runtime hợp lệ. Phase 3 phải dùng parser/
schema trong Lumi Tester và tạo các test executable trước khi nhận là chạy được.
Không chạy cargo test, HC HTTP/WS/SSH hoặc đọc credential trong Phase 1–2 này.
