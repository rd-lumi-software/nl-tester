# Phase 1 — Hợp đồng pilot template/scenario

> **Trạng thái hiện hành 2026-11-15:** phần dưới lưu baseline
> `reusable-test/v1alpha1` và các quyết định thiết kế lịch sử. 3.6-A–F đã có code,
> tài liệu và kiểm tra offline đạt; kết quả từng mục ở [runtime plan](../../superpowers/plans/2026-11-14-reusable-scenario-pilot.md).
> `v2alpha1` validate/list tĩnh được nhưng CLI chưa chạy bundle v2. CLI `--live`
> hiện chỉ hỗ trợ pilot v1alpha1 HC-only với một allowlist và mapping tường minh;
> App–HC live chưa được xác minh. Giữ các example v1 cũ nguyên trạng, không lấy
> giả lập hay transport local làm bằng chứng HC thật.

Các quy tắc timing, act/read/observe, prerequisite, evidence, restore và không có
overall verdict bên dưới tiếp tục là yêu cầu hợp đồng; kết quả triển khai hiện tại
và giới hạn CLI được ghi riêng trong `CAPABILITY-GAPS.md` và runtime plan.

## Hợp đồng mở rộng 3.6-A — `reusable-test/v2alpha1` (2026-11-15)

Phần này ghi hợp đồng riêng cho schema, loader và static compiler của 3.6-A. Ba
schema v1alpha1, các fixture và simulated runner hiện có tiếp tục là baseline.
Loader chấp nhận bundle v2alpha1 cho validate/list tĩnh; report giữ
`runtimeSupported: false` và CLI `scenario run` từ chối bundle này trước khi
dispatch. B–D có runtime API/contract tests, còn CLI v2 run chưa được nối. Live
HC-only pilot ở E sử dụng tuyến v1alpha1 riêng.

### Đối chiếu diff có sẵn với baseline trước triển khai

| Phần trong workspace chưa commit | Quyết định cho 3.6-A | Lý do/phạm vi |
| --- | --- | --- |
| Types/loader v1, compiler registry, fixtures và simulated runner từ `36456b5` | Giữ | Là baseline 3.1–3.5; không viết lại và không đổi nghĩa v1 |
| Thay đổi v1 `CapabilityMapping`, validation profile và schema trong diff | Giữ riêng ở tuyến v1 đang có; không dùng làm contract implementation v2 | Không suy capability hay biến profile v1 thành thư viện command v2 |
| Refactor SSH/profile, HC adapter và async runtime | Giữ nguyên, ngoài 3.6-A | Chưa xác minh build; không dựa vào các thay đổi này để tuyên bố live runtime |
| `main.rs` thêm `--live`, `scenario/live.rs` và các sửa `e2e_parser_profile` | Giữ nhưng chặn v2 khỏi đường run | Phần live thuộc 3.6-E; A chỉ bảo đảm bundle v2 không đi vào runner cũ |
| Thay đổi nhỏ ở scheduler/runtime/simulation | Giữ nguyên; không mở rộng trong bước này | Thuộc runtime, không cần cho static contract |
| Phần schema/binding 3.6 dở trong types/loader | Thay bằng types v2 riêng và compiler tĩnh có version guard | Không nới field v1; binding phải rõ actor + execution + action |

### Ngữ pháp và quy tắc v2alpha1

- Cả template, scenario và profile phải khai báo cùng `schemaVersion` v2alpha1,
  đúng `kind`; document từ chối field lạ. Không tự nâng hoặc trộn version.
- `parameters` của core khai báo kiểu `boolean`, `string`, `number`, `enum`,
  `list` hoặc `object`. Kiểu nguyên thủy dùng scalar YAML (`boolean`); kiểu ghép
  dùng `kind: enum|list|object`, với enum có `values`, list có `items`, object có
  `properties` và `required`. Không có coercion giữa boolean/string/number.
- Mỗi core step giữ `id`, actor, `execution`, `action`, `after` và `requires`;
  `inputs` là map tên input tới `{from: literal, value: ...}`,
  `{from: parameter, name: ...}` hoặc `{from: output, step: ..., name: ...}`.
  `outputs` khai báo tên và kiểu hợp đồng của step. Output ref phải trỏ tới output
  đã khai báo; dependency cần dữ liệu đó phải có trong `requires`. Step IDs duy nhất
  và graph `after` không vòng.
- Profile implementation được chọn bằng khóa đầy đủ `(actor, execution,
  action)`. Mỗi implementation khai báo input/output type và sequence gồm native
  Lumi command YAML dạng `{command: <một lệnh Lumi>}` hoặc helper call
  `{call: {helper, inputs}}`. Input signature phải
  khớp chính xác với core step; output implementation phải đáp ứng output core.
  Helper có signature riêng, không được trùng tên, thiếu ref, sai kiểu hoặc gọi
  vòng. Leaf value trong command có thể dùng `{from: input, name: ...}`; compiler
  resolve ref theo input signature rồi parse body với giá trị mẫu đúng kiểu. Body
  chỉ được đưa qua parser command hiện có để xác nhận cú pháp, A không thực thi.
- Profile khai báo `observationSources` theo ID, actor và map field→type. Core
  expectation tham chiếu source/field và primitive predicate có whitelist:
  `equals`, `not-equals`, `greater-than`, `greater-than-or-equal`,
  `less-than`, `less-than-or-equal`, `contains`, `is-true`, `is-false`. Ví dụ:
  `observation: {source: hc-state, field: value}` và
  `predicate: {operator: equals, expected: {from: parameter, name: desired}}`.
  So sánh phải tương thích kiểu; primitive lạ bị từ chối, không evaluate code hay
  biểu thức tùy ý. Việc source có được runtime/collector hỗ trợ hay không vẫn là
  capability gate của bước sau.
- Primitive và kiểm tra tĩnh của A được chốt như sau:

  | Operator | Operand | Kiểm tra / ý nghĩa khi có evaluator |
  | --- | --- | --- |
  | `equals`, `not-equals` | Bắt buộc | Hai vế cùng kiểu; bằng nhau theo giá trị typed, không ép kiểu |
  | `greater-than`, `greater-than-or-equal`, `less-than`, `less-than-or-equal` | Bắt buộc | Chỉ nhận `number` hai vế; so sánh số |
  | `contains` | Bắt buộc | Observation là `string` (substring) hoặc `list<T>` (phần tử có kiểu T) |
  | `is-true`, `is-false` | Cấm | Observation phải là `boolean`; đánh giá giá trị boolean |

  Loader/compiler A kiểm tra operator nằm trong whitelist, source/field tồn tại,
  expected đúng/sai sự hiện diện theo operator, và kiểu hai vế tương thích.
  Object phải khai báo required field đã có trong properties; enum chỉ có giá trị
  boolean/string/number cùng kiểu và không trùng; list kiểm tra kiểu phần tử.
  A chưa đọc observation hoặc tính verdict runtime; việc thực thi predicate thuộc
  runtime sau này. Null, coercion, expression tùy ý và predicate chưa khai báo bị
  từ chối.
- Profile khai báo scope entrypoint theo `(scope, capability, actor, execution,
  action)`. Compiler yêu cầu đúng một entrypoint cho scope/capability scenario,
  đúng một core step khớp khóa và implementation tương ứng. Thiếu hoặc mơ hồ là
  lỗi validate/list trước mọi mutation. Dependency `after`/`requires` của step
  trong scope không được trỏ tới step ngoài scope vì runtime không thể thỏa prereq
  đó. Scope chỉ chọn boundary; không đổi actor ngoài scope thành PASS.
- `credentialRefs` chỉ chứa tên và path tham chiếu. Loader resolve path tương đối
  theo thư mục profile và kiểm tra file tồn tại; không mở, đọc, in, hash hoặc chép
  nội dung credential.
- Scenario v2alpha1 trong A chỉ khai báo refs, scope và capability; giá trị tham
  số lúc chạy, matrix expansion và workload/policy mở rộng thuộc bước C. V2
  schema/validate/list không tự cấp quyền chạy. V1 schema, loader, legacy flow,
  `runFlow` và simulated v1 không đổi. Command bridge, typed runtime output/read,
  collector matcher và mọi live transport nằm ngoài A.

Trạng thái lịch sử khi chốt: hoàn tất đặc tả offline ngày 2026-11-14; khi đó chưa có runtime mới.
Các quyết định chính sách đã được người dùng chọn. Những quy ước biểu diễn dưới
đây là quyết định thiết kế để triển khai pilot, không là kết quả kiểm thử thiết bị.
Thiết kế tổng: [DESIGN.md](DESIGN.md). Phạm vi: HC-only, capability switch.power,
nguồn API; App/Device vẫn có trong core để không nhân bản nghiệp vụ theo scope.

## 1. Đầu vào và quy tắc chung

Ba loại tài liệu YAML dùng một document, không dùng header `--- commands` của
flow cũ. `schemaVersion: reusable-test/v1alpha1` là contract pilot ban đầu; khi
đặc tả này được chốt ngày 2026-11-14, JSON Schema và parser chưa được triển khai.
Các bước 3.1–3.5 sau đó đã thêm baseline local/mock. Không tự nhận tài liệu mới là
TestFlow cũ. Các schema phải từ chối unknown field và sai kiểu.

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
