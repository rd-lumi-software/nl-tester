# Phase 1 — Hợp đồng pilot template/scenario

Trạng thái: hoàn tất đặc tả offline ngày 2026-11-14; chưa có runtime mới.
Các quyết định chính sách đã được người dùng chọn. Những quy ước biểu diễn dưới
đây là quyết định thiết kế để triển khai pilot, không là kết quả kiểm thử thiết bị.
Thiết kế tổng: [DESIGN.md](DESIGN.md). Phạm vi: HC-only, capability switch.power,
nguồn API; App/Device vẫn có trong core để không nhân bản nghiệp vụ theo scope.

## 1. Đầu vào và quy tắc chung

Ba loại tài liệu YAML dùng một document, không dùng header `--- commands` của
flow cũ. `schemaVersion: reusable-test/v1alpha1`; version này là hợp đồng được
chọn cho pilot, JSON Schema và parser chưa được triển khai. Không tự nhận tài liệu
mới là TestFlow cũ. Các schema mới phải từ chối unknown field và sai kiểu.

| Tài liệu | Bắt buộc | Tùy chọn |
| --- | --- | --- |
| Template | schemaVersion, kind=business-template, id, version, parameters, flow, expect, evidencePoints, supportingFlows | description |
| Scenario | schemaVersion, kind=scenario-config, id, template, templateVersion, profile, scope, targets, workload, timeouts, failurePolicy, lifecycle, capture, output | description |
| Profile | schemaVersion, kind=environment-profile, hc.adapter, hc.http.baseUrl, hc.websocket.url, hc.ssh, hc.logs | description; App/Cloud để mở rộng sau, chưa chấp nhận ở schema pilot |

Template ref/profile ref tính theo thư mục scenario; credential ref theo profile.
Không tự tìm file khác hoặc đọc shell env để chữa ref sai. File thiếu được báo lỗi.
TemplateVersion so khớp chính xác; không tự chọn version gần nhất. Giá trị boolean
giữ boolean; IDs giữ string, không round-trip qua float. Index là integer lấy từ
mapping API, không từ tên/cell_idx. Không có merge profile/workload ngầm: template
giữ nghiệp vụ, scenario giữ mọi giá trị chạy, profile giữ kết nối. Không có CLI
override workload trong pilot; đổi scenario và lưu effective inputs nếu cần đổi.

`parameters` pilot chỉ có target (capability-reference switch.power) và desiredState
(boolean). `${target}`, `${desiredState}`, `${baseline.power}` là typed references:
toàn bộ scalar được thay bằng giá trị typed, không phải phép thay string tùy ý.
Không có eval code, shell hoặc expression DSL. Reference không hợp lệ bị validate lỗi.

## 2. Hợp đồng template

`flow` nhóm App/HC/Device. Mỗi step gồm id, execution=act|read|observe, action;
có thể có description, source, after (array step IDs), target/value typed
references, requires (array reference đầu ra thật sự cần) và
at=observation-deadline cho read theo cửa sổ. Supporting step thêm actor,
saveAs hoặc expectValue; output saveAs có kiểu của giá trị read được.
Step ID duy nhất trong core; không có implicit ordering theo vị trí YAML.

`after` là quan hệ thứ tự nghiệp vụ, không đòi predecessor PASS. Với act/read,
predecessor đạt trạng thái terminal thì có thể tiến hành nếu requires thỏa;
observe dùng dữ liệu đã thu, không đợi predecessor mới subscribe và không dùng
timestamp gần nhau làm bằng chứng nhân quả. Mọi observe của một dispatch dùng
cùng cửa sổ [dispatch, dispatch + observeMs], không nối thêm timeout từng hop.
Không có after-cycle hoặc core-con trong pilot; graph có vòng bị validate lỗi.

`requires` chỉ định dữ liệu/precondition không thể thiếu. Không có output thì
step phụ thuộc NOT_RUN(reason=unsatisfied_prerequisite). Bước độc lập vẫn chạy.
Readback state và kiểm tra publish không đòi expectation feedback PASS.

Expectation gồm id, assertion, observation hoặc evidenceRef, value/source nếu cần;
appliesTo tùy chọn all (mặc định) hoặc transition.
Assertion IDs/action IDs là vocabulary do adapter registry hỗ trợ, không là URL,
topic, payload. evidencePoints là danh sách item có id, kind, subject, required;
expectation evidence không bị nhân đôi trong hai danh sách. Supporting flow là
danh sách bước dùng cùng quy tắc act/read, có id và expectation kiểm tra kết quả.
capture-baseline xuất baseline.power; restore-baseline dùng đúng baseline đó.
Hook baseline/restore được scope adapter ánh xạ, không hardcode UI hoặc HTTP trong core.

## 3. Hợp đồng scenario

| Trường | Quy tắc pilot |
| --- | --- |
| scope | Chỉ hc-only thực thi được. App-only/full-product thuộc hướng mở rộng, validator báo unsupported trước mutation |
| targets | source=hc-api; capability=switch.power; selection=all-matching hoặc allowlist; allowlist là array string khi chọn allowlist; execution=sequential |
| workload.variants | Mảng id duy nhất; mỗi variant có sequence, cycles integer >=1, intervalMs integer >0 |
| sequence | Mảng giá trị true/false hoặc baseline/opposite-baseline. Resolve từ baseline trước case thành boolean, lưu cả đầu vào và giá trị đã resolve |
| timeouts | requestMs và observeMs integer >0; không default từ env hoặc timeout command cũ |
| failurePolicy | retryCount=0, quarantine=false, blockNextCase=false, continueNextCase=true, onStepFailure=continue-independent-steps, onUnsatisfiedDependency=record-not-run, onMissingPrerequisite=record-failed-check-and-skip-dependent-actions |
| lifecycle | beforeCase hook=capture-baseline; afterCase hook=restore-baseline, attempts=1, verify=true, onFailure=continue-including-same-target |
| capture | raw=true, redact=false, truncate=false; start=before-first-dispatch; closeAfter=all-deadlines-and-cleanup-finished; logSnapshots=[before-case,after-cleanup] |
| output | root là thư mục đầu ra, newRunEveryInvocation=true, resume=false; kết quả theo expectation/evidence, không aggregate verdict |

Một case = target × variant × cycle. Mỗi phần tử sequence là một lần gọi core
với desiredState cụ thể, có operation/dispatch ID riêng. Chuẩn bị, restore và đọc
đối chứng được ghi riêng, không cộng thành lệnh workload. Thứ tự target → variant
→ cycle; không overlap các case trong pilot. Trong case có thể có nhiều observe
pending nếu interval ngắn hơn timeout. Lệnh dispatch tuần tự theo lịch, không có
hai POST cùng chạy; request chậm gây lateness, không bù bằng burst. Mốc gửi tiếp
không sớm hơn actual dispatch trước + intervalMs. Ghi planned/actual/lateness.

Baseline đọc mới trước mỗi case và cố định trong case; targetInitial và finalState
lưu riêng. Restore lỗi không làm mất baseline đã dùng, không coi là đã restore;
case tiếp lấy baseline live mới, không âm thầm ghi đè targetInitial. Thiếu baseline
bắt buộc thì prep check FAILED, lệnh cần baseline NOT_RUN; vẫn thu phần đọc/log
độc lập và chuyển case kế. Không có retry ẩn, kể cả reconnect collector; mọi lỗi
collector và khoảng mất kết nối được ghi. Polling không phải retry control, nhưng
pilot đọc state trước dispatch và một lần ở deadline, không có polling ngầm.
Read-before hoàn tất trước act, lỗi của nó không tự chặn act nếu các prerequisite
khác vẫn đủ. Read-before chậm làm lịch dispatch trễ và phải được ghi.

## 4. Profile và hợp đồng adapter

Profile SSH: host string, port 1..65535, user string, privateKeyFile và
passphraseFile path, hostKeyPolicy=strict|lab-accept-presented-key; strict yêu cầu
knownHostsFile. Không đọc credential khi validate/list. Chỉ runtime đọc file và
không copy nội dung key/passphrase vào artifact. HTTP và WS dùng endpoint tường minh;
logs là map tên → absolute remote path. Không tự đổi tên file credential khi chạy.

Adapter registry cần các primitive sau; triển khai chi tiết là Phase 3:

| Primitive | Đầu vào | Đầu ra bắt buộc |
| --- | --- | --- |
| discover | profile, capability/selector | inventory raw refs; target entity/device IDs string, physicalGroup nếu có nguồn; input/state idx/type/domain/provenance; target diagnostics |
| prepare | target, capture spec | collector ready/error, supported sources, baseline typed hoặc lỗi, raw refs |
| dispatch | target, boolean, internal dispatch ID | actual start/end, request raw ref, HTTP status/body raw ref nếu nhận được, transport error; không gộp readback verdict |
| read | target | typed state, observedAt, source, raw response ref hoặc error |
| observe | stream observation | semantic, target, value, receivedAt, source/sourceTime nếu có, raw offset, candidate command IDs, ambiguity; không giả ACK correlation |
| hcGetLog | profile log paths | raw bytes/file refs, read start/end, source metadata, collection errors/coverage |
| restore | target, immutable case baseline | dispatch/read riêng qua primitive trên, từng expectation restore/verify |
| finalize | active collectors | đóng file, collection metadata/errors, phạm vi thu; không xóa evidence của bước lỗi |

Scope HC-only chuyển app.request-power thành đúng một dispatch HC; các hop HC và
Device sau đó là observe/read, không gửi thêm lệnh để "thực hiện hop". Expectation
App/Device OUTSIDE_SCOPE. Thiếu nguồn quan sát HC giữ expectation MISSING; không
cấm cả case. Thiếu primitive thiết yếu như control hoặc read baseline thì prep
FAILED và chỉ bỏ action phụ thuộc. Mapping nhiều entity cùng thiết bị chỉ dùng
physicalGroup từ API; không suy từ tên. Không hỗ trợ loại target khác bằng suy đoán.

## 5. Kết quả, deadline và exit code

- Expectation: PASS, FAILED, MISSING, NOT_RUN, OUTSIDE_SCOPE, với reason và refs.
- Evidence item: CAPTURED, MISSING, ERROR, với đường dẫn/offset, coverage và lỗi.
- Operation: executionStatus=completed|error|not_run; case/run thêm cancelled.
- Không có overallVerdict, caseStatus PASS/FAILED hoặc tổng số case pass/fail.
  Summary chỉ đếm kết quả expectation/evidence và số operation thực sự dispatch.
- Timeout không matching event với collector đủ hoạt động: FAILED. Source không
  tồn tại hoặc cửa sổ có gap không thể đánh giá: MISSING. Có match hợp lệ dù capture
  bị gap: có thể PASS expectation match, đồng thời evidence item ghi coverage thiếu.
  NOT_RUN khi prerequisite ngăn thực hiện; không dùng MISSING thay NOT_RUN.
- Nếu đã biết không có source, kết thúc observation MISSING ngay, không chờ giả.
  Deadline vẫn neo dispatch cho các expectation/read còn lại.
- Same-state: không có event mới không tự là FAILED; template dùng applicability
  theo loại operation (transition/repeat), kỳ vọng event chỉ áp dụng transition.
  Phân loại bằng state đọc trước dispatch so với desiredState, không dùng lệnh
  trước hoặc sequence để giả định đã đạt state. Thiếu read-before thì classification
  unknown, expectation phụ thuộc classification MISSING; các mục độc lập vẫn đánh giá.
  Sequence chỉ biểu diễn ý định workload; kết quả ghi intended/observed distinction.
  Kỳ vọng không áp dụng được ghi NOT_RUN(reason=not_applicable_same_state).
- Observation deadline đóng expectation event; readback bắt đầu ở deadline có
  requestMs riêng để hoàn tất. Log expectation/evidence đóng ở capture-finalized.
  Không cho timeout 75s của event làm log/readback chưa chạy bị kết luận timeout.
- Event muộn lưu như late observation, không đổi kết quả đã chốt. Matching theo
  target/value/window, không suy unique ACK, DB persistence hoặc tác động vật lý.
- CLI exit code thiết kế: 0 khi invocation hoàn tất/finalize được kể cả expectation
  FAILED/MISSING; 2 khi input/validation không thể khởi chạy; 1 khi invocation lỗi
  không thể tiếp tục/finalize đầy đủ; 130 khi hủy được xử lý. Lỗi từng operation/
  collector/restore có artifact vẫn là dữ liệu result, không tự làm cả invocation lỗi.
  Agent bàn giao exit code và artifact, không dùng exit 0 để kết luận chức năng tốt.

Mỗi run lưu run.json, result.json, timeline.jsonl, inputs/, discovery/, cases/,
evidence/, cleanup/. Mỗi artifact có runId, ID liên quan, source và timestamp.
run.json ghi runner/adapter/template versions, effective config, scope và simulated.
timeline ghi planned/actual dispatch, request/response, collector lifecycle,
readback, event offset, expectation kết thúc và restore. Timestamp client UTC +
monotonic dùng deadline; source clock không đồng bộ phải ghi, không suy nhân quả.

## 6. Tiêu chí đóng Phase 1 và bàn giao

- [x] Phân rõ ba file, schema version, types/reference/path/version rules.
- [x] Case/operation, scheduling/dependency/deadline/lifecycle đã có ngữ nghĩa.
- [x] Kết quả theo từng mục, không verdict tổng; CLI exit không là chất lượng tổng.
- [x] Hợp đồng adapter và xử lý thiếu nguồn/thiếu prerequisite đã xác định.
- [x] Nguồn HC và phần thiếu được đối chiếu trong [CAPABILITY-GAPS.md](CAPABILITY-GAPS.md).
- [x] Pilot HC, runtime chưa triển khai, kiểm tra giả lập trước HC thật đã phân rõ.

Các giới hạn không chặn đóng đặc tả: chưa có schema executable; chưa đo latency
thật; chưa xác minh SSH; dispatch/device-feedback source chưa chứng minh được.
Chúng trở thành implementation task hoặc MISSING minh bạch, không đẩy sang agent
thực thi tự giải quyết. Phase 2 hoàn thiện template/scenario theo hợp đồng này.
