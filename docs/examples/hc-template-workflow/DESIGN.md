# Thiết kế hiện hành: template + scenario + profile

Cập nhật: 2026-11-15. Trạng thái: 3.1–3.5 đã triển khai local/mock theo hợp đồng
v1alpha1; 3.6-A–F có code/tài liệu và gate offline đã đạt. `reusable-test/v2alpha1` có validate/list tĩnh, compiler và runtime
API được kiểm tra bằng tests, nhưng CLI chưa chạy bundle v2. `scenario run --live`
chỉ hỗ trợ pilot v1alpha1 HC-only, chưa có kết nối HC thật được thực hiện.
Tài liệu này ưu tiên hơn các ví dụ cú pháp cũ khi có khác biệt. Các bản result
trong `artifacts-example` là dữ liệu hư cấu, không chứng minh HC đã được test.

Đặc tả chi tiết và bằng chứng hiện tại: [PHASE-1-CONTRACT.md](PHASE-1-CONTRACT.md),
[CAPABILITY-GAPS.md](CAPABILITY-GAPS.md), [PHASE-2-ON-OFF.md](PHASE-2-ON-OFF.md).
Các tài liệu này tách baseline v1alpha1, contract/runtime v2alpha1, giới hạn
CLI hiện tại và live HC-only pilot. Quyết định thiết kế không đồng nghĩa CLI
đã hỗ trợ chạy bundle v2 hoặc App–HC live.

## 1. Ba loại file người sử dụng cần quản lý

| File | Trách nhiệm | Không chứa |
| --- | --- | --- |
| Template | Luồng nghiệp vụ đầy đủ, parameters, kỳ vọng theo thành phần, evidence points, supporting flows | IP, credential, selector UI của một App cụ thể, payload protocol |
| Scenario | Tham chiếu template/profile, scope, target, tham số và ma trận, variants/cycles, timing, policy, lifecycle, capture/output | Bản sao nghiệp vụ, selector, payload protocol hoặc implementation |
| Profile | Kết nối, credential references, thư viện implementation action/read/observe bằng command YAML, mapping và cấu hình nguồn evidence | Ma trận workload, entity allowlist, baseline của case hoặc kỳ vọng nghiệp vụ |

Một môi trường dùng chung profile cho nhiều scenario. Thêm HC cùng capability
không sinh core mới. Template chỉ đổi khi nghiệp vụ/hợp đồng kỳ vọng thay đổi.
Giá trị kết nối không được biến thành yêu cầu agent tự cấu hình shell mỗi run.

## 2. Implementation và runFlow

Implementation nằm ngay trong profile: một hoặc nhiều command Lumi Tester,
đầu vào/đầu ra có kiểu và quy tắc chọn implementation. Binding phân biệt actor,
execution=act|read|observe và tên action; không chỉ tra một chuỗi action toàn cục.
Profile có thể chứa cả App Android và HC trong một môi trường khi loader mới
hỗ trợ. Không bắt buộc file binding hoặc file flow cũ thứ tư.

Runner resolve core/scenario/profile thành execution plan trong bộ nhớ và gọi
command/driver/backend dùng chung. Không sinh flow YAML trung gian hoặc script
ngoài để chạy scenario. Legacy flow/runFlow tiếp tục có đường chạy tương thích;
tái sử dụng parser/types/executor không đồng nghĩa yêu cầu người dùng tạo flow cũ.

- Rust cung cấp command, driver, transport/parser protocol, resolver, scheduler,
  collector và evaluator chung; không chứa nhánh riêng cho dashboard/nhóm/phòng.
- Chuỗi mở màn, selector, cách đặt/đọc state của App và cách ghép command của HC
  là implementation YAML. Đổi selector hay thêm màn từ command đã hỗ trợ không
  yêu cầu sửa Rust sau khi cơ chế chung hoàn thiện.
- Một implementation có thể gọi helper nội bộ profile có inputs/outputs rõ;
  validate phát hiện vòng gọi. Không tự coi runFlow đã hỗ trợ helper/profile/core.
- Read phải trả giá trị typed, source, observedAt và raw refs; assertion `see`
  thành công không tự trả boolean power. Output thiếu/sai kiểu là lỗi có lý do.
- Observe dùng stream collector đã mở trước trigger, không phát control hoặc
  mở thêm một timeout nối tiếp. Parser/matcher không được YAML hỗ trợ thì báo
  capability gap, không chuyển sang eval/shell hay để agent tự parse giữa run.
- Lựa chọn command phải giữ hợp đồng: hcControl legacy có readback ghép; cần
  primitive dispatch-only hoặc mode được đặc tả/test trước khi dùng cho lịch
  scenario. Không lặng lẽ đổi hành vi legacy hoặc dùng readback ghép thay deadline.

Entrypoint theo scope phải khai báo và validate rõ. App–HC: App tạo yêu cầu,
HC nhận/dispatch/feedback/publish là các bước observe/read; không gửi thêm control
ở các hop. HC-only thay boundary App bằng đúng một act HC. Cấu hình scope không
được làm actor chưa test thành PASS. App–HC chưa là scope executable của v1alpha1.

## 3. Ngữ nghĩa thực thi

Core nhóm theo App/HC/Device. Các ID bước duy nhất và `after` thể hiện quan hệ;
vị trí nhóm trong YAML không là thứ tự chạy. `act` gây tác động, `read` đọc dữ liệu,
`observe` kiểm tra hành vi trên dữ liệu collector đã thu. Collector mở trước trigger.

Scope compiler chọn entrypoint đã đăng ký, kỳ vọng trong scope và dependency
hiệu lực; không đơn giản xóa nhóm ngoài scope. HC-only tạo yêu cầu ở boundary HC,
đánh giá HC, ghi App/Device là `outside_scope`. App-only thao tác App thật và đánh
giá UI bằng observation/deadline App; không đợi một bước HC không được quan sát.
Full-product yêu cầu implementation và nguồn evidence tương ứng của các thành phần.
Không tạo giả phản hồi của đối tượng đang được kiểm thử.

Khoảng gửi là dispatch-to-dispatch. Scheduler ghi lịch dự kiến, thời điểm dispatch
thật và độ trễ; không bù lịch bằng burst lệnh khi request trước chậm. Quan sát đang
chờ độc lập với lần gửi kế tiếp. Timeout neo tại dispatch, không reset bởi event
trung gian. Event muộn được giữ, verdict đã hết hạn không đổi.

Không dùng request ID do runner tạo để giả định thiết bị có correlation. Match
target/value/window; ghi các candidate và ambiguity. Quan sát khớp không tự chứng
minh ACK riêng hoặc tác động vật lý. Adapter không có nguồn quan sát cho một kỳ
vọng thì kỳ vọng đó MISSING với lý do thiếu nguồn, không tự bỏ hoặc chấm PASS.

Một invocation là run mới hoàn toàn. Người dùng hủy thì dừng dispatch mới, lưu
artifact/finalization khi có thể; không hứa cleanup khi tiến trình đã bị kill.

## 4. Result và evidence

Theo quyết định Phase 1 mới nhất của người dùng, không tổng hợp PASS/FAILED cho
case, operation hoặc run. Ghi kết quả từng expectation, từng yêu cầu evidence và
trạng thái thực thi riêng; case/run chỉ có trạng thái vòng đời, không là verdict chất lượng.

Baseline v1alpha1: một case = một target × một variant × một lượt lặp. Thiết kế
ma trận mới thêm một tổ hợp tham số vào định danh case; không khai báo trục ma
trận tương đương baseline (khác với khai báo một trục không có giá trị). Case chứa một hoặc nhiều
operation theo chuỗi workload; không mặc định mỗi lần gọi core là một case.

Quy tắc đã chốt:
- Một bước lỗi: tiếp tục các bước độc lập; bước cần kết quả không có được ghi
  NOT_RUN kèm dependency/reason. Không coi mọi `after` là yêu cầu bước trước PASS:
  phân biệt quan hệ thứ tự với dữ liệu/precondition thực sự cần.
- Thiếu mapping hoặc baseline bắt buộc: check chuẩn bị FAILED kèm lý do; không
  gửi lệnh cần dữ liệu thiếu, tiếp tục target/case khác. Không dùng baseline cũ.
- Cleanup luôn được thực hiện khi đủ dữ liệu, là nhánh finalization riêng.
- Restore lỗi: ghi kết quả từng bước restore/verify, không retry, không quarantine,
  tiếp tục lịch kể cả target đó. Mỗi thao tác tiếp theo vẫn phải đủ dữ liệu bắt buộc;
  không giả định state sau restore lỗi đã bằng baseline.
- Pilot retry 0, continue; policy chưa hỗ trợ bị từ chối ở validate, không âm thầm
  thay bằng mặc định. Agent thực thi không đổi policy khi gặp lỗi.

Hợp đồng trạng thái đề xuất để biểu diễn đúng lựa chọn trên:

| Đối tượng | Trạng thái và ý nghĩa |
| --- | --- |
| Expectation | PASS: đạt điều kiện; FAILED: không đạt, gồm timeout khi nguồn quan sát đủ hoạt động; MISSING: thiếu nguồn/dữ liệu để đánh giá; NOT_RUN: không được thực hiện; OUTSIDE_SCOPE: không thuộc phạm vi |
| Evidence item | CAPTURED: có artifact, ghi phạm vi/coverage; MISSING: không thu được; ERROR: collector gặp lỗi, giữ phần đã thu và chi tiết lỗi |
| Operation | Trạng thái thực thi như completed/error/not_run; không dùng làm verdict nghiệp vụ |
| Case/run | Trạng thái vòng đời như completed/cancelled/error; không có overall PASS/FAILED |

Không có matching event trước deadline là FAILED nếu collector hoạt động đủ cửa
sổ. Collector hỏng/thiếu frame cần thiết thì MISSING kèm capture error, không kết
luận thiết bị không phản hồi. Event muộn vẫn lưu, không sửa kết quả đã chốt.
Evidence log thiếu không làm mất PASS của expectation state độc lập đã đạt.
Summary chỉ đếm trạng thái từng mục; không tạo overallVerdict hoặc case PASS/FAILED.
Exit code phản ánh tình trạng thực thi CLI, không là verdict chất lượng tổng:
0 invocation hoàn tất, 2 input lỗi, 1 invocation không hoàn tất do lỗi, 130 hủy.

Raw evidence được ghi ra file trong cửa sổ capture; không dùng `events.jsonl`
execution làm bằng chứng toàn bộ stream WS. Giữ request, response thực nhận, frame,
API readback và HC log qua hcGetLog, timestamp/provenance, lỗi collector và phạm vi
bao phủ. Không mặc định state API chứng minh DB persistence hay device feedback.
Không lọc/cắt raw âm thầm; lỗi ghi file/disk được ghi cho evidence item và đánh dấu
expectation thiếu dữ liệu liên quan, không đổi các expectation độc lập đã đạt.
Không nhúng nội dung private key/passphrase vào cấu hình snapshot.

## 5. Phạm vi triển khai thử

Đầu tiên: schema/loader/compiler + runtime có clock/transport giả lập để kiểm tra
đúng ngữ nghĩa; sau đó adapter HC On/Off qua API/WS/SSH và một run giới hạn trên HC
thật. Dữ liệu giả lập phải được gắn nhãn và không dùng để kết luận về HC thật.
Cơ chế implementation YAML và ma trận chung cần được chứng minh offline bằng
HC mock và App driver giả trước handoff 3.6. Không yêu cầu hoàn thiện mọi App/HC
hay chạy App thật để đạt kiểm tra kiến trúc. Pilot live đầu tiên vẫn là HC-only,
một target được duyệt; App–HC live phải có bundle, evidence sources và phạm vi
được duyệt riêng. DB JSON/SQLite, đo vật lý và phân tích log tự động ngoài pilot.

Nhánh: `feature/reusable-test-scenarios`. Kế hoạch triển khai:
`docs/superpowers/plans/2026-11-14-reusable-scenario-pilot.md`.
Tài liệu đó chi tiết hóa Phase 3 của plan tổng bằng bước 3.1–3.5, chỉ kiểm thử
local/giả lập. Phase 4 mới là pilot HC thật với agent thấp; Phase 5 là review và
Phase 6 là mở rộng. Không dùng số phase độc lập cho kế hoạch triển khai con.

## 6. Tham số, ma trận và điều kiện tái sử dụng

### Cơ chế chung cần phát triển một lần

- Core khai báo inputs có kiểu boolean/string/number/enum/list/object và outputs
  cần dùng; reference giữ kiểu, có namespace và scope cho mỗi lần gọi.
- Scenario truyền inputs và các trục ma trận hữu hạn; compiler mở rộng tích
  Descartes theo thứ tự xác định, ghi count trước run. Trục rỗng, sai kiểu hoặc
  tổ hợp vượt giới hạn được cấu hình phải bị từ chối trước mutation.
- Core có điều kiện và lặp hữu hạn trên input/output đã khai báo. Thứ tự/thao tác
  nghiệp vụ nằm ở core, scenario chỉ chọn dữ liệu/biến thể core đã định nghĩa.
  Workload cycles khác với vòng duyệt danh sách màn trong một operation.
- Expectation nghiệp vụ được ghép từ primitive đánh giá typed và observation
  predicates đã hỗ trợ; không đăng ký một assertion Rust mới chỉ vì đặt tên bài
  test mới. Bổ sung primitive/parser khi thực sự thiếu khả năng; không eval code.
- Profile resolve implementation bằng input đã kiểm tra, không eval code tùy ý.
  Resolve thiếu hoặc mơ hồ bị báo rõ; không chọn implementation gần đúng.
- Cú pháp cụ thể và version schema mới phải chốt bằng schema + loader + fixture
  tests ở bước 3.6-A; các tên `controlSurface`, `matrix`, `implementations` trong
  thảo luận không phải cam kết field đã executable của v1alpha1.

### Ví dụ cùng thiết bị trên nhiều màn

Core có thể nhận một nơi điều khiển và danh sách nơi kiểm tra, gọi các action
mở màn/đặt power/đọc power, giữ kiểm tra HC độc lập. Các tên dashboard/devices/
group/room chỉ là dữ liệu do profile hỗ trợ, không là keyword trong Rust.

| Thay đổi | Tài sản cần sửa sau khi engine hỗ trợ |
| --- | --- |
| Dashboard sang phòng, đổi target/số vòng/timing | Scenario |
| Thêm màn yêu thích từ các command hiện có | Implementation profile và scenario; core giữ nguyên nếu đã nhận nơi thao tác/đọc |
| Đổi selector hoặc chuỗi điều hướng App | Profile |
| Thêm kiểm tra đồng bộ các màn khi core chưa có bước này | Core có version mới; scenario chọn danh sách màn |
| Thêm luồng ngắt/kết nối lại | Core và implementation profile; code chỉ khi thiếu command/khả năng runtime |
| Nút điều khiển cả nhóm thay vì một công tắc trong nhóm | Core/hợp đồng target và kỳ vọng nhóm riêng |

Một scenario có thể chứa toàn ma trận; không sinh một file scenario/template
cho từng màn hoặc tổ hợp. Có thể tách smoke/regression khi cần quản lý riêng.
Với 1 target × 4 màn × 2 variant × 1 cycle: 8 case; nếu mỗi variant có 2 phần tử
thì 16 workload controls, cleanup đếm riêng. Một core kiểm tra 4 màn sau một
dispatch vẫn chỉ có một operation, không được tính thành 4 lần control.

Discovery trả identity/protocol/model; capability/input/state mapping phải có
nguồn xác nhận. Profile cung cấp cách tìm đúng entity HC trên UI và read state
theo từng màn. Thiếu/không duy nhất liên kết App–HC thì bỏ action phụ thuộc,
không đoán từ tên gần giống. `set_power(true)` phải đặt đúng state: với UI toggle
cần đọc state trước khi quyết định tap; không được mặc định tap là bật.

Agent thiết kế có thể thêm core/scenario từ thư viện hiện có; không được tự tạo
command/parser/kiểu assertion chưa hỗ trợ rồi coi YAML chạy được. Khả năng mới
ngoài engine là task phát triển riêng. Điều này không hứa mọi bài test tương lai
đều chỉ sửa YAML.

### Phần tái sử dụng và trạng thái thực tế

Tái sử dụng command parser/types, PlatformDriver/TestExecutor, backend HC và
scheduler/lifecycle/collector/result 3.1–3.5 sau khi đối chiếu contract; không
viết lại toàn bộ. Vocabulary `switch.power`, parameter/expectation và simulator
đang đặc thù On/Off phải được rà để tách khỏi cơ chế chung.

Các file example `.yaml` hiện có giữ baseline v1alpha1 local/mock. Bundle v2
versioned dùng làm fixture tại
`lumi-tester/tests/fixtures/scenario-v2/`; validate/list báo
`runtimeSupported: false`, còn `scenario run` từ chối v2. Live CLI dùng riêng
schema v1alpha1 HC-only, adapter `lumi-iot-v3`, một entity allowlist và mapping
tường minh. E đã kiểm tra HTTP/WS/log bằng transport local được tiêm; chưa chạy
HC/App thật. `UiObservationFieldV2` hiện chỉ có `text` và `visible`; thao tác
toggle giả đọc nhãn trước, tap có điều kiện bằng command hiện có, nhưng không xác
nhận identity App–HC hoặc rendering App từ HC. Cargo offline check/test hiện đạt;
xem kết quả lệnh trong runtime plan. Không suy readiness phần cứng từ test mock.
