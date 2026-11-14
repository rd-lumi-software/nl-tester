# Thiết kế hiện hành: template + scenario + profile

Ngày: 2026-11-14. Trạng thái: Phase 1–2 hoàn tất thiết kế offline, chưa triển khai runtime.
Tài liệu này ưu tiên hơn các ví dụ cú pháp cũ khi có khác biệt. Các bản result
trong `artifacts-example` là dữ liệu hư cấu, không chứng minh HC đã được test.

Đặc tả chi tiết đã hoàn thiện: [PHASE-1-CONTRACT.md](PHASE-1-CONTRACT.md),
[CAPABILITY-GAPS.md](CAPABILITY-GAPS.md), [PHASE-2-ON-OFF.md](PHASE-2-ON-OFF.md).
Các tài liệu này cụ thể hóa và thay thế quy ước còn ghi “đề xuất” ở bản tổng quan.

## 1. Ba loại file người sử dụng cần quản lý

| File | Trách nhiệm | Không chứa |
| --- | --- | --- |
| Template | Luồng nghiệp vụ đầy đủ, parameters, kỳ vọng theo thành phần, evidence points, supporting flows | IP, credential, selector UI của một App cụ thể, payload protocol |
| Scenario | Tham chiếu template/profile, scope, target, variants, cycles, interval, timeout, retry/continue và lifecycle policy | Bản sao nghiệp vụ, protocol action, script hay binding |
| Profile | Kết nối, credential references, lựa chọn adapter/implementation và tùy chọn thu thập của môi trường | Luồng nghiệp vụ |

Một môi trường dùng chung profile cho nhiều scenario. Thêm HC cùng capability
không sinh core mới. Template chỉ đổi khi nghiệp vụ/hợp đồng kỳ vọng thay đổi.
Giá trị kết nối không được biến thành yêu cầu agent tự cấu hình shell mỗi run.

## 2. Implementation và runFlow

Không yêu cầu file `binding.yaml` riêng cho từng bài test. Registry adapter trong
Lumi Tester đăng ký cách thực hiện action/read/observe chung và điểm vào mỗi scope.
Triển khai App có thể đóng gói flow YAML với selector thật cùng implementation.
Các flow đó không phải file người chạy phải tạo cho mỗi scenario.

- Flow UI tiếp tục dùng `runFlow` hiện có để gọi thao tác dùng chung như đăng
  nhập, chọn nhà hoặc mở thiết bị. Không nhân bản kỳ vọng nghiệp vụ trong flow UI.
- Action đơn giản có thể triển khai trực tiếp; không bắt buộc một file mỗi action.
- Gọi core con là khả năng mở rộng riêng: cần namespace ID, parameters và result
  của mỗi lần gọi. Pilot chưa cần hỗ trợ; không coi `runFlow` hiện tại đã làm được.
- Không hỗ trợ vòng gọi vô hạn. Vòng lặp workload thuộc scenario, không tự gọi lại
  template để thực hiện cycles.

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

Một case = một target × một variant × một lượt lặp. Case chứa một hoặc nhiều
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
App nằm trong hợp đồng chung; thực thi App-only/full-product được bổ sung sau pilot
HC. DB JSON/SQLite, đo vật lý và phân tích log tự động không thuộc pilot.

Nhánh: `feature/reusable-test-scenarios`. Kế hoạch triển khai:
`docs/superpowers/plans/2026-11-14-reusable-scenario-pilot.md`.
Tài liệu đó chi tiết hóa Phase 3 của plan tổng bằng bước 3.1–3.5, chỉ kiểm thử
local/giả lập. Phase 4 mới là pilot HC thật với agent thấp; Phase 5 là review và
Phase 6 là mở rộng. Không dùng số phase độc lập cho kế hoạch triển khai con.
