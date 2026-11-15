# Kế hoạch template test HC và phân vai agent

Ngày: 2026-11-14
Trạng thái: **v1.5 — cập nhật 2026-11-15: 3.6-A–F đã triển khai/kiểm tra offline; handoff HC thật chưa bắt đầu**
Project: `D:\Lumi-projects\nl-tester`

## 1. Mục tiêu

Xây dựng quy trình trong đó model cao thiết kế template test có thể tái sử dụng,
model thấp gọi Lumi Tester để thực thi, và model cao review result/evidence sau
chạy. Template được thiết kế một lần và quản lý phiên bản; không sinh lại chỉ vì
chuyển sang một HC khác.

Tài liệu này lưu yêu cầu, các phase và lịch sử quyết định. Trạng thái triển khai
hiện hành nằm tại `docs/examples/hc-template-workflow/README.md` và
`CAPABILITY-GAPS.md`; kế hoạch chi tiết 3.6 ở
`2026-11-14-reusable-scenario-pilot.md`. CLI validate/list hỗ trợ v1/v2; v2 chỉ
kiểm tra tĩnh và không chạy. `scenario run --simulate` dùng v1alpha1 cùng fixture;
`scenario run --live` có pilot v1alpha1 HC-only, đã test bằng transport local
tiêm sẵn nhưng chưa xác minh trên HC thật. Việc cập nhật tài liệu không khởi động
lại chiến dịch test HC đã dừng trước đó.

Các mục thảo luận cũ bên dưới lưu lịch sử. Hợp đồng hiện hành đã hoàn thiện nằm
tại `docs/examples/hc-template-workflow/PHASE-1-CONTRACT.md`, bảng thiếu hụt tại
`CAPABILITY-GAPS.md` và ma trận On/Off tại `PHASE-2-ON-OFF.md` cùng thư mục.
Những tài liệu này ưu tiên khi các đoạn lịch sử khác với quyết định mới nhất.

**Quyết định thiết kế lịch sử 2026-11-15:** mục 2.3 bên dưới và DESIGN.md là hướng thiết kế mới,
thay phần binding chủ yếu trong Rust của hợp đồng baseline. Profile chứa thư viện
action/read/observe bằng command YAML; core giữ nghiệp vụ; scenario giữ dữ liệu
và ma trận. Các example v1alpha1 vẫn là baseline executable local/mock, không
được tự thêm field mới rồi báo hợp lệ. Kết quả thực thi 3.6 mới nhất nằm trong
runtime plan; các đoạn trạng thái cũ bên dưới được giữ lại làm lịch sử.

## 2. Những mong muốn đã xác định

- Agent model cao thiết kế các template test.
- Agent model thấp chỉ thực thi Lumi Tester theo template và cấu hình được cấp.
- Lumi Tester trả result và evidence để agent model cao review sau chạy.
- Tái sử dụng template; chỉ sửa khi bổ sung bài test, sửa kỳ vọng hoặc thay đổi
  hợp đồng capability.
- Dữ liệu của HC cụ thể được nạp riêng, dự kiến từ một file DB hoặc bản export.
- Hướng tới nhiều loại HC. Template theo capability/hành vi; adapter xử lý khác
  biệt giao tiếp của từng loại HC.
- Agent thực thi không tự viết script phụ, sửa môi trường hoặc thay đổi bài test
  để cố làm cho một lần chạy thành công.

Các chính sách của chiến dịch trước như số lượt, timeout và khoảng lấy mẫu chưa
được mặc định thành chính sách cố định cho mọi template trong hệ thống mới.

### 2.1. Các quyết định được người dùng bổ sung

- Giai đoạn đầu lấy dữ liệu HC qua API. Import JSON/SQLite và quan sát DB live
  được để cho giai đoạn mở rộng, không là điều kiện bắt đầu pilot.
- DB thay đổi do test là hành vi dự kiến: config và state không bất biến trong run.
- Template dùng chung theo nghiệp vụ; loại HC và scope thực thi được chọn ở cấu
  hình chạy. Không tạo một template riêng cho mỗi HC.
- Ưu tiên YAML nếu đáp ứng được hợp đồng; cú pháp cụ thể chưa chốt.
- Timeout do template quy định. Không đạt kỳ vọng khi hết timeout thì FAILED;
  kết quả đến muộn không sửa verdict của lần chạy đó.
- Không retry, không cách ly entity, không tự dừng suite vì một case lỗi, không
  dùng BLOCKED để ngăn các case tiếp theo. Ghi lỗi rồi tiếp tục case/template kế.
- Agent thực thi chỉ gọi Lumi Tester; không kiểm tra evidence, đánh giá lại kết
  quả, sửa môi trường, sửa template hoặc tự tạo script.
- Evidence do template yêu cầu. Lumi Tester chấm PASS/FAILED theo kỳ vọng; phần
  lý giải sâu và phân tích log thuộc agent review.
- Evidence bàn giao raw theo nguồn đã chọn, không tự redact, lọc nội dung hoặc
  cắt ngầm. Dữ liệu nhận được không đầy đủ phải ghi đúng tình trạng thực tế.
- Model review nhận báo cáo thực thi, result và evidence; thiết kế quy trình/skill
  phân tích chi tiết được ưu tiên sau khi luồng thực thi ổn định.
- Người dùng review template và mô tả trước khi đưa vào thư viện; chỉ thiết kế
  thêm/sửa template khi có tính năng hoặc yêu cầu test mới.
- Mỗi lần khởi chạy là run mới, không resume run trước.

Các quyết định này thay thế đề xuất cách ly/dừng/retry của bản nháp v0.1.

### 2.2. Chốt thêm trong vòng thảo luận thứ hai

- Tách template nghiệp vụ và config chạy thành hai tài sản riêng.
- Template mô tả core của tính năng và flow logic toàn sản phẩm, bao gồm action
  và kỳ vọng theo thành phần như App, Cloud, HC, Device khi nghiệp vụ có chúng.
- Config chọn thành phần thực sự được kiểm thử, adapter, nguồn đầu vào tại ranh
  giới scope, evidence/result và chính sách thực thi.
- Nếu chỉ test HC, runner tạo bản tin đầu vào HC thay cho thao tác App; chỉ đánh
  giá các kỳ vọng thuộc HC. Không tuyên bố App/Cloud đã được kiểm thử.
- Cách nhận event qua MQTT/WS và định dạng wire thuộc adapter. Template dùng
  ý nghĩa chung như nhận phản hồi điều khiển hoặc state khớp.
- Delay, tần suất, số lượt, timeout và restore/cleanup thuộc config chạy; không
  nhân bản template chỉ vì đổi các giá trị này.
- Người dùng hủy hoặc tiến trình ngắt được coi là hủy run. Lượt sau là run mới
  hoàn toàn, không tiếp tục checkpoint hay baseline của run cũ.
- Mục tiêu dài hạn là test E2E toàn sản phẩm hoặc chọn test riêng một thành phần,
  có kết quả/evidence theo thành phần để hỗ trợ khoanh vùng vấn đề.

### 2.3. Thư viện implementation YAML và nhiều kịch bản — 2026-11-15

- Mục tiêu dài hạn: xác nhận cùng thiết bị được tích hợp/điều khiển đúng trên
  nhiều màn App và đối chiếu HC; agent thiết kế được thêm luồng và ma trận bằng
  YAML từ thư viện khả năng có sẵn, không sửa Rust cho từng màn/kịch bản.
- Core giữ flow App/HC/Device, id/after/requires, act/read/observe, expect,
  evidencePoints và supportingFlows. Thêm core/version khi trình tự hoặc kỳ vọng
  nghiệp vụ thay đổi; đổi target/màn/timing không tự sinh core mới.
- Profile giữ môi trường và thư viện implementation nhận/trả dữ liệu có kiểu,
  dùng command Lumi Tester. Thao tác App/selector và cách ghép command nằm trong
  profile. Mapping HC và liên kết identity App–HC phải có nguồn xác nhận.
- Scenario chọn target, scope, parameters/ma trận, variants/cycles/timing/policy.
  Một file có thể chứa nhiều tổ hợp; không bắt buộc file riêng theo từng màn.
- Không bắt buộc binding.yaml/flow YAML cũ/file sinh trung gian. Resolve trong
  bộ nhớ; tái sử dụng command/parser/driver/backend, scheduler và evidence.
- Code cung cấp engine generic; thêm command/parser/kiểu đánh giá chỉ khi các
  khả năng hiện có không biểu đạt được yêu cầu. Không hardcode controlSurface,
  dashboard, phòng hoặc switch.power vào cơ chế resolve/ma trận.
- Giữ v1alpha1 local/mock và legacy flow. Version hợp đồng mở rộng, fixture và
  regression phải được chốt/kiểm tra trước khi coi bundle mới chạy được.

## 3. Luồng đề xuất

```text
Model cao thiết kế + review template
                  |
                  v
       Template có phiên bản
                  |
       + Profile môi trường / thư viện implementation command YAML
       + Scenario: target, tham số, ma trận, timing và phạm vi được phép
       + Discovery mới / mapping có nguồn / credential references
                  |
                  v
Model thấp gọi Lumi Tester theo giao diện đã quy định
                  |
                  v
Lumi Tester validate, resolve implementation, ghép target và thực thi
                  |
                  v
          Result + evidence của run
                  |
                  v
          Model cao review offline
```

Mũi tên quay lại thiết kế chỉ xuất hiện khi cần sửa hoặc mở rộng template. Một
lần review không tự động cấp quyền điều khiển HC hoặc khởi chạy lại bài test.

## 4. Ranh giới trách nhiệm

| Thành phần | Trách nhiệm | Đầu ra |
| --- | --- | --- |
| Agent thiết kế, model cao | Thiết kế template nghiệp vụ và bộ config/biến thể chạy phù hợp; trình người dùng review | Template có phiên bản, mô tả và config/ma trận biến thể |
| Agent thực thi, model thấp | Gọi lệnh thực thi Lumi Tester; ghi nhận lỗi được công cụ trả về và chuyển sang template tiếp theo; bàn giao đường dẫn artifact | Báo cáo lệnh đã gọi, exit code, run ID và result/evidence references |
| Lumi Tester | Ghép target; điều phối bước test, timing, timeout, baseline và cleanup theo template; capture raw; ghi PASS/FAILED và tiếp tục case sau khi lỗi | Run manifest, result, raw evidence và metadata capture |
| Agent review, model cao | Đối chiếu kỳ vọng với quan sát; phân biệt lỗi operation, lỗi môi trường, thiếu capture và giả thuyết lỗi sản phẩm | Báo cáo review có dẫn chứng |
| Profile implementation | Ghép command thành action/read/observe cho App/HC và môi trường cụ thể | Thư viện YAML tái sử dụng, inputs/outputs và raw refs |
| Adapter/protocol pack | Cung cấp command/driver/transport/parser và khả năng protocol; không hardcode chuỗi thao tác từng màn | Công cụ thực thi dùng chung |
| Luồng phát triển công cụ riêng | Bổ sung chức năng runner/adapter còn thiếu sau khi có thiết kế được duyệt | Phiên bản Lumi Tester đáp ứng hợp đồng |

Việc dùng model thấp khả thi khi runner đã xử lý đủ vòng đời test. Chỉ thay đổi
skill hoặc tên model sẽ không giải quyết được các bước mà runner chưa hỗ trợ.

## 5. Ba hợp đồng cần thiết kế

### 5.1. Template và đầu vào của runner

Template cần diễn tả được:

- Định danh và phiên bản template; mục đích kiểm thử.
- Capability và điều kiện chọn target.
- Input/state mapping, kiểu dữ liệu, range và đơn vị bắt buộc.
- Các bước nghiệp vụ và kỳ vọng theo từng thành phần của flow.
- Các điểm nhận tham số từ config để chọn giá trị hợp lệ, timing và capture.
- Các thao tác đọc baseline/restore mà tính năng hỗ trợ; config chọn chính sách
  áp dụng, không ghi cứng restore sau mỗi case trong template core.
- Quy tắc kết thúc case khi lỗi và cleanup trước khi chuyển case tiếp; không
  quarantine, retry hoặc tự chặn suite vì một case FAILED.
- Evidence bắt buộc, evidence tùy chọn và cách biểu diễn capture thiếu.
- Nguồn kỳ vọng: yêu cầu chức năng, hợp đồng capability hoặc nguồn được chỉ rõ.

Không gắn ID, endpoint hay bí mật của một HC cụ thể vào template dùng chung.

### 5.2. Runner và agent thực thi

Cần quy định một luồng gọi CLI/MCP cố định, gồm các bước kiểm tra đầu vào và chạy.
Tên lệnh và tham số sẽ được chốt sau khi đối chiếu tính năng hiện có; tài liệu
này chưa đưa ra lệnh mới để sử dụng.

Agent thực thi chỉ bàn giao trạng thái công cụ trả về. Lỗi môi trường phải có mã
lỗi và bước xảy ra lỗi; agent ghi lại rồi gọi template tiếp theo trong danh sách,
không đọc source, review evidence hoặc tìm cách sửa môi trường.

Lumi Tester tự tiếp tục các case trong một invocation. Exit code không thành công
của một template không làm agent hủy danh sách template còn lại. Nếu tiến trình
không thể chạy, báo lỗi invocation riêng; không giả tạo evidence rằng case đã chạy.

### 5.3. Result/evidence và agent review

Gói kết quả cần giữ:

- Run ID, phiên bản runner/adapter/template và dấu nhận diện dữ liệu đầu vào.
- Phạm vi target, các case được chọn, PASS/FAILED, case chưa chạy do người dùng
  hủy hoặc tiến trình bị ngắt, cùng lý do và trạng thái dispatch thực tế.
- Timeline từng operation: lệnh dự kiến, lệnh thực hiện, thời gian, trạng thái.
- Request/response thực sự được lưu; readback, WS và log thực sự capture được.
- State đầu/cuối và kết quả khôi phục theo từng target/lượt.
- Giới hạn capture: timeout, first-match-only, frame thiếu, cắt dữ liệu, log không
  bao phủ thao tác, hoặc response không được giữ khi operation lỗi.
- Liên kết giữa kết luận/assertion và evidence hỗ trợ nó.

Phân biệt trạng thái thực thi của operation, kết quả assertion và đánh giá của
AI review. Không suy ra thiết bị thực thi chỉ từ POST thành công hoặc state cuối.

## 6. Các phase

### Trạng thái hiện tại và tài liệu con

**Cập nhật chính sách Phase 1:** người dùng đã chọn đơn vị case = target × variant ×
cycle; tiếp tục bước độc lập sau lỗi; thiếu prerequisite thì không gửi lệnh phụ
thuộc; restore lỗi vẫn tiếp tục kể cả cùng target, không retry. Kết quả chỉ đánh
giá từng expectation/evidence item, không có PASS/FAILED tổng case/run. Quyết định
này thay thế các đoạn mô tả case PASS/FAILED trong lịch sử bên dưới. Đặc tả và
đối chiếu source đã hoàn thiện trong PHASE-1-CONTRACT.md/CAPABILITY-GAPS.md;
ma trận Phase 2 đã đồng bộ core/scenario/profile 0.5.0-draft. Phase 3 đã thêm
runtime/schema và CLI mô phỏng cục bộ; không kết nối HC hoặc đọc credential thật.

Chỉ dùng số Phase 1–6 ở mục này cho toàn bộ chương trình. Tài liệu triển khai
dùng bước 3.1–3.6 bên trong Phase 3, không mở một hệ phase khác. Bước 3.6 là
phần bổ sung để nối runtime live; không làm lại phần local/mock đã hoàn tất.

| Phase | Trạng thái hiện tại | Tài liệu/đầu ra |
| --- | --- | --- |
| 1 — Hợp đồng | **Hoàn tất đặc tả offline** | PHASE-1-CONTRACT.md + CAPABILITY-GAPS.md |
| 2 — Template On/Off | **Hoàn tất thiết kế offline**, chưa chạy | PHASE-2-ON-OFF.md + core/scenario/profile 0.5.0-draft |
| 3 — Runtime | **3.1–3.5 baseline local/mock; 3.6-A–F đã có code, build/test offline đạt.** v2 CLI validate/list tĩnh; `scenario run --live` chỉ pilot v1alpha1 HC-only. Chưa có run HC thật hoặc App–HC live. | `2026-11-14-reusable-scenario-pilot.md`; `docs/examples/hc-template-workflow/README.md` |
| 4 — Pilot agent thấp | Chưa bắt đầu; cần hoàn tất 3.6 và người dùng chốt target/phạm vi riêng | Run HC thật giới hạn và báo cáo thực thi |
| 5 — Review model cao | Chưa bắt đầu; sau Phase 4 | Review result/evidence |
| 6 — Đóng phiên bản/mở rộng | Sau review | Tái sử dụng HC khác, App/E2E, capability khác |

**Bước tiếp theo:** gate kỹ thuật 3.6 đã đạt offline. Phase 4 vẫn cần bundle/profile
được chuẩn bị riêng, target HC cụ thể và phạm vi mutation được người dùng duyệt.
Không lấy transport mock, fixture hoặc endpoint/credential reference làm bằng
chứng HC thật hay quyền chạy mới; không dùng campaign cũ làm quyền điều khiển.

### Phase 1 — Chốt hợp đồng và đánh giá phần thiếu

**Chủ trì:** model cao, làm việc offline từ tài liệu và dữ liệu mẫu.

- [x] Chọn API làm nguồn discovery/state cho pilot; import DB JSON/SQLite để mở rộng sau.
- [x] Tách dữ liệu đọc lúc chạy, profile kết nối và hợp đồng adapter theo DESIGN.md.
- [x] Chốt các hợp đồng ở mục 5 bằng PHASE-1-CONTRACT.md.
- [x] Đối chiếu chúng với Lumi Tester hiện có trong CAPABILITY-GAPS.md.
- [x] Chốt phạm vi pilot và tiêu chí đánh giá quy trình; thiếu TX/RX source phải minh bạch MISSING.

**Đầu ra:** đặc tả hợp đồng, bảng phần thiếu và danh sách quyết định đã chốt.

**Điều kiện hoàn thành:** biết rõ đầu vào/đầu ra và không giao trách nhiệm còn
thiếu của runner cho agent thực thi.

### Phase 2 — Thiết kế một template On/Off đầu tiên

**Chủ trì:** model cao.

- [x] Xác định capability On/Off giữ trạng thái và các điều kiện áp dụng.
- [x] Thiết kế flow core và kỳ vọng theo App/HC/Device phù hợp nghiệp vụ hiện tại;
  pilot thực thi scope HC, không bắt buộc hoàn thiện mọi adapter E2E trước.
- [x] Thiết kế config/biến thể cho chuyển trạng thái, đổi ngược, cùng state và cleanup.
- [x] Tách số lượt, timing, timeout, workload và chính sách restore ra config.
- [x] Xác định quan sát state liên quan/entity cùng thiết bị khi physical mapping có nguồn.
- [x] Ghi kỳ vọng, nguồn kỳ vọng và evidence cần cho từng bước trong PHASE-2-ON-OFF.md.
- [x] Rà template để loại bỏ ID cụ thể/suy đoán mapping; nguồn chưa có phải ghi MISSING.

**Đầu ra:** template On/Off dự thảo và các ví dụ ghép với dữ liệu HC.

**Điều kiện hoàn thành:** một template có thể áp dụng cho nhiều entity có cùng
hợp đồng capability; thiếu mapping hoặc dữ liệu phải tạo kết quả có lý do rõ.

### Phase 3 — Hoàn thiện khả năng thực thi trong Lumi Tester

**Chủ trì:** agent phát triển công cụ (có thể giao Luna extra high), khác vai trò agent chỉ thực thi test ở Phase 4.

**Kế hoạch chi tiết:** [Phase 3 runtime](2026-11-14-reusable-scenario-pilot.md).
Chuẩn bị baseline, rồi lần lượt: **3.1 schema/loader/CLI → 3.2 compile scope/adapter
contract → 3.3 scheduler/lifecycle/result → 3.4 HC adapter/collector → 3.5 tích hợp
CLI giả lập/regression**. Các bước này đã hoàn tất. Bổ sung **3.6 nối scenario
runner với HC live qua implementation YAML, parameters/ma trận và kiểm tra offline**
trước handoff Phase 4. Đối chiếu phần gắn riêng switch.power để tách khỏi engine,
giữ kết quả baseline 3.1–3.5, không làm lại từ đầu. Trong phần phát
triển/kiểm tra offline này không gọi HC thật hoặc đọc credential thật.

- [x] Chốt biểu diễn template và cơ chế nạp/chuẩn hóa dữ liệu HC bằng schema cùng fixture mapping tường minh.
- [x] Thực hiện runner ghép target và chạy vòng đời test trong simulator local.
- [x] Đảm bảo timing, vòng lặp, baseline và khôi phục được runner xử lý; kiểm tra bằng virtual clock.
- [x] Đảm bảo result/evidence được ghi khi operation lỗi hoặc runtime bị hủy; mapping exit 130 đã test.
- [x] Chuẩn hóa lỗi input/invocation, không retry và tiếp tục operation/case độc lập sau lỗi.
- [x] Đưa HTTP/SSH/credential references vào profile/config; simulator chỉ ghi references, không mở bí mật.
- [x] Kiểm chứng nhánh lỗi và khôi phục qua test local/mock.

**Giới hạn Phase 3:** chưa có kiểm thử process-level gửi Ctrl+C. Không thực hiện
HTTP/WS/SSH tới HC thật nên chưa chứng minh profile/adapter hoạt động với thiết bị
hoặc mạng thật; phần này thuộc pilot Phase 4 sau khi được duyệt. CLI v2 chỉ
validate/list; pilot `--live` hiện là v1alpha1 HC-only, còn App–HC live và UI–HC
identity/correlation cần scope và nguồn evidence riêng.

**Đầu ra:** schema/runtime local simulator và hướng dẫn CLI/artifact tại
`docs/examples/hc-template-workflow/README.md`.

**Điều kiện hoàn thành local:** agent có thể validate/list/run template trên fixture,
không cần script điều phối, ghép payload hoặc tự xử lý restore. Khả năng kết nối HC
thật chưa được kết luận ở Phase 3.

#### Bước 3.6 bổ sung — Điều kiện kỹ thuật trước handoff live

**Chủ trì:** agent phát triển công cụ. Checklist và vị trí code/test được ghi
trong [kế hoạch runtime](2026-11-14-reusable-scenario-pilot.md#bước-36-bổ-sung--nối-runtime-live-trước-handoff).

- [x] Chốt schema/version và typed inputs/outputs; core gọi implementation YAML
  trong profile qua command engine chung, không bắt file binding/flow cũ trung gian.
- [x] Parameters/ma trận, điều kiện/lặp hữu hạn và lựa chọn implementation được
  resolve từ dữ liệu; đổi/thêm màn từ command có sẵn không sửa Rust.
- [x] Nối semantic action qua implementation vào backend HTTP/WS/SSH hiện có;
  scenario không chứa payload/index hoặc script điều khiển.
- [x] Nạp profile live qua cơ chế được hỗ trợ, bind target từ discovery mới và
  mapping capability tường minh; baseline/final/restore phải dùng dữ liệu mới.
- [x] Nối lịch gửi, deadline, collector và result/evidence thật vào cùng vòng đời
  scenario; thiếu nguồn quan sát phải được ghi đúng, không tạo evidence giả.
- [x] Cung cấp đường chạy live được tài liệu hóa và test bằng transport local/mock,
  bao gồm lỗi/cleanup/cancellation; giữ nguyên đường mô phỏng và flow cũ.
- [x] Chứng minh offline cùng core chạy qua implementation HC mock và các đường
  UI App giả; trace step → implementation → command → evidence đầy đủ. Không
  bắt buộc chạy App/HC thật để kiểm tra cơ chế chung.
- [x] Bàn giao bundle có phiên bản, hướng dẫn CLI chính xác, kết quả kiểm tra
  offline và limitation. Lỗi build/dependency còn chặn thì chưa đạt gate.

**Gate handoff:** triển khai live tồn tại và đã kiểm tra offline; chưa tuyên bố
HC thật hoạt động trước pilot. HC-only live là pilot đầu; App–HC live cần chuẩn
bị/duyệt scope riêng, không bị ngầm thêm vào quyền pilot HC. Hoàn tất local/mock
3.1–3.5 hoặc sửa riêng SSH
cho `hcGetLog` không thay thế gate này. Không tự triển khai bước 3.6 chỉ vì cập
nhật plan, không tự chạy HC khi gate đạt.

**Bằng chứng handoff 2026-11-15:** 3.6-A–F có code/tài liệu, `cargo check
--offline` đạt; 172 integration tests cùng 3 live-local unit tests đạt. Bộ lệnh
đầy đủ, lệnh validate/list v2 và lý do run v2 bị từ chối được ghi tại
`2026-11-14-reusable-scenario-pilot.md`. Không kết nối HC/App thật. Phase 4 vẫn
cần một target và phạm vi mutation được duyệt riêng.

### Phase 4 — Pilot với agent model thấp

**Chủ trì:** model thấp thực thi; phạm vi HC và quyền mutation được cấp riêng.

**Điều kiện bắt đầu:** gate 3.6 đạt; có bundle template/scenario/profile và lệnh
CLI live đã được bàn giao; người dùng chốt một target On/Off cùng phạm vi pilot
mới. Thiếu đường live thì trả về công việc phát triển, không chạy vòng qua flow
cũ hoặc gọi API thủ công để thay thế scenario.

- [ ] Chuẩn bị template có phiên bản, dữ liệu HC và profile kết nối hợp lệ.
- [ ] Ghi target, số case/control, timing, nguồn evidence, lifecycle và output đã
  được duyệt; không dùng all-target/campaign cũ mặc định.
- [ ] Agent chạy đúng luồng Lumi Tester được quy định.
- [ ] Ghi lại số lệnh agent phải gọi, thời gian từng giai đoạn và mọi can thiệp thủ công.
- [ ] Bàn giao run ID, lệnh đã gọi, exit code, artifact paths và trạng thái
  cleanup công cụ ghi nhận; model cao kiểm tra evidence khôi phục ở Phase 5.
- [ ] Ghi nhận lỗi môi trường hoặc chỗ agent phải suy luận ngoài hợp đồng để sửa thiết kế.

**Đầu ra:** một run pilot và nhật ký đánh giá quy trình thực thi.
Agent thực thi không viết adapter, ghép payload, sửa môi trường, retry hoặc
review evidence giữa run; lỗi được ghi và bàn giao theo hợp đồng đã chuẩn bị.

**Điều kiện hoàn thành:** gọi chạy bằng giao diện cố định, không có can thiệp thủ
công của agent; lỗi được ghi rõ và case/template kế vẫn được thực thi. Thời gian
agent chuẩn bị được tách khỏi thời gian timeout/capture do template yêu cầu.

### Phase 5 — Model cao review kết quả và chất lượng evidence

**Chủ trì:** model cao; review offline, không được ngầm khởi động lượt chạy mới.

- [ ] Kiểm tra phạm vi thực thi và đối chiếu kỳ vọng với evidence.
- [ ] Phân biệt lỗi sản phẩm, lỗi operation, lỗi môi trường và điều chưa kết luận được.
- [ ] Kiểm tra state cuối và bằng chứng khôi phục.
- [ ] Ghi các giả thuyết, dữ liệu còn thiếu và đề xuất cải thiện template/runner.
- [ ] Đánh giá AI có review được từ gói bàn giao mà không cần hội thoại cũ hay không.

**Đầu ra:** báo cáo review dẫn chiếu evidence và danh sách cải tiến có căn cứ.

**Điều kiện hoàn thành:** các kết luận truy được nguồn; không nâng giả thuyết
thành kết luận hoặc coi capture thiếu là bằng chứng không có event.

### Phase 6 — Đóng phiên bản và mở rộng thư viện

**Chủ trì:** model cao cho thiết kế/review; model thấp cho các lần thực thi.

- [ ] Chốt template On/Off sau pilot và ghi điều kiện tương thích.
- [ ] Kiểm chứng tái sử dụng cùng template với dữ liệu entity/HC khác.
- [ ] Bổ sung dimmer, RGB, CCT hoặc sensor theo nhu cầu, qua cùng quy trình.
- [ ] Với HC khác, xác định adapter tương thích hay thiếu hỗ trợ trước khi áp dụng template.
- [ ] Quản lý thay đổi template và giữ khả năng xác định phiên bản của mỗi run.

**Đầu ra:** thư viện template tái sử dụng và hướng dẫn cho từng vai trò agent.

**Điều kiện hoàn thành:** thêm HC cùng hợp đồng capability không buộc AI thiết
kế lại bài test; khác biệt về hành vi được mô tả bằng capability/template phù hợp.

## 7. Nguyên tắc dữ liệu và thực thi đề xuất

- DB dùng để cung cấp inventory/capability/mapping theo hợp đồng được chốt.
  State lịch sử trong DB không tự động trở thành baseline khôi phục.
- Runner lấy baseline hiện tại trước mutation và ghi lại nguồn/thời điểm.
- DB/config/state được phép thay đổi theo thao tác test; không tự coi mọi thay
  đổi DB là inventory drift và hủy run.
- ID được giữ dạng chuỗi; không suy đoán control index từ tên hoặc `cell_idx`.
- Cách xác nhận dữ liệu DB còn phù hợp với HC thực tế phải được định nghĩa trong
  hợp đồng; agent thiết kế không cần trực tiếp discovery HC.
- Readback tại một mốc thời gian là quan sát. Ý nghĩa đạt/không đạt phải dựa trên
  kỳ vọng được khai báo, không tự biến thời gian lấy mẫu thành ngưỡng lỗi thiết bị.
- Không retry khi thao tác thất bại. Chờ một response/event hoặc quan sát trong
  cửa sổ timeout là một bước kiểm thử; polling nhiều lần nếu cần phải được khai
  báo rõ trong template, không tự thêm retry ẩn. Cleanup không phải retry case.
- Case hết timeout mà không đạt kỳ vọng được ghi FAILED; dữ liệu đến sau vẫn
  được lưu nếu nằm trong cửa sổ capture, không thay đổi verdict đã chốt.
- Thiếu mapping/target/đầu vào cần thiết thì ghi FAILED với nguyên nhân, không
  đoán giá trị để dispatch; không chặn các case tiếp theo hoặc cách ly entity.
- Không tự động đánh dấu case PASS chỉ vì đã chạy xong lệnh. Runner đánh giá các
  assertion và yêu cầu capture đã khai báo trong template.
- Thu request/response và dữ liệu lỗi trước khi kết thúc operation; thiếu capture
  phải được khai báo rõ trong result.
- Credential được tham chiếu qua cơ chế hỗ trợ. Raw evidence của nguồn đã chọn
  được lưu nguyên nội dung, không tự redact hoặc cắt bớt. Metadata có thể chuẩn
  hóa riêng nhưng không thay thế bản raw. Không sao chép file credential vào
  evidence chỉ vì runner sử dụng file đó để xác thực.
- Việc chuẩn bị môi trường được quản lý riêng, có cấu hình dùng lại được. Quy trình
  test không tự cài dependency hoặc sửa cấu hình HC. Chính sách SSH trust thuộc
  cấu hình runner được người dùng chọn, không do agent tự quyết từng phiên.

## 8. Vị trí lưu tài sản đề xuất

Các đường dẫn sau là đề xuất tổ chức, chưa khẳng định đã có schema hoặc tính
năng tương ứng trong Lumi Tester:

| Tài sản | Vị trí đề xuất |
| --- | --- |
| Plan theo phase | Tài liệu hiện tại trong `docs/superpowers/plans/` |
| Đặc tả hợp đồng được duyệt | `docs/superpowers/specs/` |
| Template được quản lý phiên bản | `lumi-tester/templates/hc/` |
| Hướng dẫn agent thiết kế/thực thi/review | Các skill tương ứng; cấu trúc cụ thể chốt ở phase 1 |
| Profile kết nối và dữ liệu HC | Tách khỏi template; vị trí/chính sách Git chốt ở phase 1 |
| Result/evidence và review của từng run | `output/<run-id>/` |

Không sinh thêm bộ script điều phối riêng cho mỗi phiên. Nếu cần chức năng dùng
lại, thiết kế nó thành khả năng được duy trì của Lumi Tester.

## 9. Trạng thái các câu hỏi sau vòng thảo luận đầu

| ID | Quyết định / phần còn mở |
| --- | --- |
| Q01 | Giai đoạn đầu dùng API. JSON/SQLite/DB live để mở rộng sau. |
| Q02 | Adapter lấy capability/mapping/range từ API và hợp đồng loại HC; schema DB không chặn pilot. |
| Q03 | Ưu tiên YAML. Schema/cú pháp template cần thiết kế; YAML hiện có không mặc nhiên đã hỗ trợ mọi yêu cầu. |
| Q04 | Template core mô tả flow chung; config riêng chọn actor/scope, adapter và cách tạo đầu vào. Xem mục 13. |
| Q05 | Scope HC kiểm tra log capture, phản hồi điều khiển được adapter chuẩn hóa và state khớp qua API. API readback không tự chứng minh DB commit; assertion DB persistence để mở rộng sau. |
| Q06 | Timing, số lượt/tần suất và biến thể đặt trong config; template không nhân bản. Cần chốt schema ma trận và lịch gửi lệnh. |
| Q07 | Hết timeout không đạt kỳ vọng: FAILED; giải thích kết quả đến muộn thuộc review sau. |
| Q08 | Không quarantine/retry/dừng suite vì case lỗi; hủy thì không resume. Config chọn cleanup/restore; cách xử lý các bước phụ thuộc sau lỗi cần chốt. |
| Q09 | Template quy định evidence và kỳ vọng. Runner ghi PASS/FAILED; agent không kiểm tra thiếu/đủ và không tự sửa. |
| Q10 | Agent chỉ gọi thực thi và ghi nhận thông tin công cụ trả về; gặp lỗi vẫn gọi template tiếp theo. |
| Q11 | Cần cấu hình kết nối đầy đủ, dùng lại được, không phụ thuộc agent set env/trust thủ công. Chính sách host key cụ thể cần chọn; xem mục 11. |
| Q12 | Bàn giao raw, không lọc/redact/cắt ngầm. Phạm vi nguồn và cửa sổ capture do template định nghĩa. |
| Q13 | Review dựa trên báo cáo thực thi, result và evidence, dùng skill/quy trình riêng ở phase sau. |
| Q14 | Người dùng review template khi thêm/sửa tính năng. Thực thi phải gần với gọi lệnh, không chuẩn bị thủ công; chi phí thiết kế/review không nằm trong lượt thực thi. |

## 10. Đề xuất nguồn dữ liệu và DB thay đổi — chưa chốt

Phân biệt ba mục đích, không buộc tất cả dùng cùng một nguồn:

1. **Danh mục và mapping:** nạp JSON/SQLite/API qua adapter; runner chốt danh sách
   target và binding cho run. Lưu bản dữ liệu đầu vào kèm thời điểm/hash để truy vết.
2. **Baseline và quan sát live:** đọc state/config hiện tại tại bước test cần nó.
   DB thay đổi do điều khiển/config là kết quả cần quan sát, không phải lý do tự
   hủy suite. Template config có thể đọc lại metadata sau thao tác nếu bài yêu cầu.
3. **Chứng minh persistence:** đọc DB live hoặc một snapshot mới có tính nhất quán.
   Một file export lúc đầu không thể chứng minh các cập nhật diễn ra sau đó.

Quyết định cho giai đoạn đầu: dùng API để lấy metadata/state live qua adapter.
DB read, JSON/SQLite import và xác nhận persistence để mở rộng sau. Không bắt
pilot chuẩn bị DB hoặc đồng thời triển khai nhiều loại nguồn dữ liệu.

Nếu chỉ có một file DB tĩnh, template yêu cầu xác nhận DB live không có nguồn
quan sát phù hợp sẽ FAILED với lý do rõ; không tự thay bằng assertion API yếu hơn.
API trả state không tự chứng minh DB đã commit, trừ khi có hợp đồng API đảm bảo
điều đó và loại xác nhận này được template cho phép.

SQLite live cần đọc qua giao dịch đọc hoặc cơ chế snapshot nhất quán. Khi cần
copy DB đang ghi, dùng SQLite Online Backup API hoặc cơ chế export tương đương;
không chỉ copy file `.db` và mặc định đó là đầy đủ dữ liệu live.
Tham khảo: [SQLite Online Backup API](https://www.sqlite.org/backup.html).

JSON live cần nguồn xuất file/snapshot nguyên vẹn. File JSON do người dùng nạp
một lần là snapshot, không tự biến thành kết nối tới DB đang chạy của HC.

Runner không ghi trực tiếp vào DB để làm cho assertion đạt. Thao tác test đi
qua giao diện của chức năng được kiểm thử, DB là nguồn dữ liệu/quan sát.

## 11. Đề xuất kết nối và SSH — chưa chốt chính sách

Thiết kế profile có đủ HTTP/WS endpoint, SSH host/port/user, key reference,
passphrase reference và host-key policy. Lumi Tester tự giải quyết cấu hình
trong cùng invocation; không yêu cầu agent mở shell để set biến môi trường.

Trong code hiện tại, `V3Ssh` tham chiếu cấu hình bằng tên biến môi trường và
`Ssh2SftpTransport` xác minh key bằng file known_hosts trước khi xác thực. Cần
thay đổi runner/profile nếu muốn các lựa chọn dưới đây; đây chưa phải option
đang dùng được chỉ bằng cách thêm YAML.

| Lựa chọn đề xuất | Hành vi |
| --- | --- |
| Pinned fingerprint/key | Cấp key/fingerprint mong đợi trong profile; không cần chuẩn bị known_hosts toàn máy. Key khác thì operation FAILED. |
| Tự ghi nhận lần đầu (TOFU) | Runner nhận và lưu key lần đầu vào kho riêng do công cụ quản lý, không hỏi tương tác. Key đã lưu mà đổi thì FAILED. Không phải xác minh danh tính ngoài băng lần đầu. |
| Chấp nhận key do endpoint trình ra trong môi trường lab | Không kiểm tra danh tính server theo host key; tránh lỗi unknown/changed-host-key theo chính sách được chọn. Vẫn có thể lỗi mạng, xác thực hoặc SFTP. |

Đề xuất ưu tiên pinned key khi có quản lý thiết bị; nếu cần vận hành lab không
chuẩn bị fingerprint thì cân nhắc TOFU hoặc chính sách lab rõ ràng. Người dùng
chọn chính sách một lần trong profile; agent thực thi không tự đổi chính sách.
OpenSSH có hành vi `accept-new` tương tự TOFU: tự nhận host mới nhưng từ chối key
đã biết bị thay đổi. [OpenSSH ssh_config](https://man.openbsd.org/ssh_config)

Không thể bảo đảm SSH luôn thành công chỉ từ IP/port/key/passphrase: HC có thể
không kết nối được, key sai, thuật toán không tương thích, thiếu SFTP hoặc file log
không đọc được. Mục tiêu là loại bỏ thao tác chuẩn bị thủ công và lỗi cấu hình
lặp lại; lỗi thực tế được ghi FAILED, không retry/sửa môi trường rồi chạy lại.

Làm rõ điều kiện của người dùng: giả sử mạng, SSH service, file key/passphrase và
quyền truy cập log đã đúng. Trong điều kiện đó, runner phải chạy không tương tác,
nhận trực tiếp profile và không yêu cầu agent set env hay chuẩn bị known_hosts.
Nếu chỉ muốn cung cấp IP/port/key/passphrase trong lab, có thể chọn chính sách
lab chấp nhận host key của endpoint một lần trong config. Chính sách này loại bỏ
việc kiểm tra danh tính server bằng host key; không phải pinned trust. TOFU vẫn
có thể từ chối khi HC được flash lại hoặc IP được dùng cho key khác.

## 12. Giải thích Q06 và các quyết định còn lại

Q06 hỏi: các giá trị như timeout, số lượt và phạm vi target được viết trong
template hay được người dùng truyền lúc chạy; agent có được tự chọn không?

Quyết định: timing, số lượt, tần suất, scope, target và chính sách restore nằm ở
config chạy; template nhận tham số để thực thi cùng flow nghiệp vụ. Một config
có thể khai báo nhiều biến thể của cùng template. Agent truyền nguyên cấu hình
đã duyệt; runner lưu giá trị hiệu lực cùng result, không tự sáng tạo biến thể.

Các điểm cần làm rõ tiếp, theo thứ tự:

1. Hợp đồng semantic action/event mà template gọi; việc map API/MQTT/WS cụ thể
   thuộc adapter, không yêu cầu template biết tên event của từng HC.
2. Khi một bước FAILED, kết thúc case rồi cleanup và sang case kế hay vẫn chạy
   các bước nghiệp vụ còn lại? Đề xuất kết thúc luồng chính của case, cố capture
   phần evidence còn lại và chạy cleanup được khai báo, rồi tiếp tục case kế.
   Cleanup lỗi vẫn ghi FAILED và tiếp tục; không quarantine.
3. Schema config về scope/thay thế action đầu vào, workload/biến thể, timing và
   cleanup; xem mục 13. Không cần chốt schema DB để làm pilot API.
4. Chọn host-key policy trong profile; điều kiện hạ tầng mạng/xác thực đã hợp lệ.

“Ngắt” là người dùng hủy, tiến trình bị kill hoặc máy mất điện, không phải case
FAILED. Run mới luôn tạo run ID mới và đọc lại baseline; không resume run cũ.
Nếu tiến trình còn khả năng finalization, lưu phần evidence đang có; nếu bị kill
cứng thì không thể hứa cleanup/restore đã chạy. Không tự restore về baseline cũ
trong run mới.

Raw capture cần ghi theo luồng ra artifact để tránh giới hạn do nhét log/frame vào
JSON trong bộ nhớ. Template xác định nguồn và cửa sổ capture; trong cửa sổ đó
không tự bỏ frame/dòng hay truncate. Lỗi lưu trữ/transport được ghi cùng số byte/
frame thực nhận; không tuyên bố đã capture đầy đủ khi thực tế thiếu.

Mốc tiếp theo vẫn là hoàn thiện phase 1 và một template On/Off dùng chung. Phần
review nâng cao được để sau khi thực thi bằng Lumi Tester ổn định.

## 13. Template core + config scope + ma trận biến thể

### 13.1. Ba tài sản chính

| Tài sản | Nội dung | Khi thay đổi |
| --- | --- | --- |
| Template YAML core | Flow logic của tính năng, action semantic, các kỳ vọng theo thành phần, điểm nhận tham số | Khi thay đổi/bổ sung tính năng hoặc bài kiểm tra nghiệp vụ |
| Config YAML chạy | Scope, profile môi trường, target, capture, timeout/workload/variants, policy và cleanup | Khi đổi môi trường, scope, thiết bị hoặc cách vận hành bài test |
| Adapter | Map semantic action/event/state sang API, UI, WS, MQTT và log của implementation cụ thể; giữ raw evidence | Khi hỗ trợ implementation hoặc giao thức mới |

Cấu trúc YAML cụ thể là phần cần đặc tả. Các tên semantic trong tài liệu chỉ
minh họa, không phải lệnh Lumi Tester đã có.

### 13.2. Chọn scope mà không nhân bản flow

Ví dụ core: người dùng yêu cầu đổi power trên App; yêu cầu được chuyển qua các
thành phần của sản phẩm tới HC/Device; quan sát kết quả theo từng thành phần.

| Scope config | Đầu vào thực thi | Assertion và evidence được đánh giá |
| --- | --- | --- |
| Toàn sản phẩm | Thao tác App thật, các hop Cloud/HC/Device thực tùy topology sản phẩm | Các thành phần đã khai báo trong scope |
| HC độc lập | Tạo bản tin tại input boundary của HC thay cho thao tác/hop ngoài scope | Chỉ các kỳ vọng HC; giữ evidence phân biệt input được giả lập |
| App độc lập | App thật; backend ngoài scope được thay thế bằng mô phỏng đã cấu hình | Chỉ kỳ vọng App; không tuyên bố backend thật đã được test |

Scenario chỉ chọn scope. Entrypoint và cách tạo input thay thao tác UI là hợp
đồng thực thi đã đăng ký trong adapter/runner; không ghi tên hàm/bản tin hoặc
`inputBindings` trong scenario. Runner không tự đoán bản tin và agent không sinh
script trong phiên. Thiếu hỗ trợ scope thì ghi FAILED với nguyên nhân.

Một action ngoài scope có thể được thay bằng input của thành phần trong scope;
không giả lập assertion thành công của chính thành phần đang được kiểm thử.
Nếu cần thiết bị thật để chứng minh phản hồi trong scope HC thì vẫn dùng thiết
bị thật; không tạo giả ACK rồi báo PASS.

App/Cloud không được chọn có trạng thái phạm vi `outside_scope`, không tính là
PASS, FAILED hay BLOCKED của run HC. Chúng không phải case đã được lên lịch nhưng
bị lỗi. Case đã chọn mà adapter thiếu thao tác/capture cần thiết thì FAILED,
không tự thay sang scope hoặc expectation yếu hơn.

### 13.3. Biến thể là dữ liệu, không phải bản sao template

Model cao có thể thiết kế cùng một template `device-control` với config gồm:

| Variant minh họa | Khoảng gửi lệnh | Số chu kỳ |
| --- | --- | --- |
| slow | 2 giây | 10 |
| normal | 1 giây | 20 |
| fast | 200 mili giây | 50 |

Các con số chỉ là ví dụ, chưa phải workload được chọn cho HC thực tế.

Runner mở rộng ma trận thành các case instance. Mỗi instance ghi template
version, variant ID, target, tham số, PASS/FAILED và evidence riêng. Model thấp
chỉ gọi config đã chuẩn bị; không nghĩ ra tổ hợp mới hoặc viết lại YAML core.

Ma trận có thể mở rộng theo giá trị, chu kỳ, delay và timeout. Nếu dùng tích
Descartes phải khai báo rõ và báo số instance trước khi chạy để tránh vô tình
nhân số lượng test. Lỗi instance không làm runner bỏ các instance tiếp theo.

Đã chốt: `interval` là khoảng cách giữa thời điểm gửi hai lệnh. Lịch gửi dự kiến
là `t0`, `t0 + interval`, `t0 + 2*interval`...; không tính khoảng nghỉ từ lúc lệnh
trước kết thúc. Nếu response chậm hơn interval, runner vẫn cần quản lý các lệnh
đang chờ với correlation và timeout riêng; không tự kéo giãn nhịp gửi để chờ.
Lịch dự kiến và thời điểm gửi thật đều được lưu. Nếu không đáp ứng nhịp yêu cầu,
ghi nhận lỗi timing; không báo đã thực hiện đúng workload khi thực tế khác.
Thiết kế lịch này là công việc runner, không phải script của agent thực thi.

### 13.4. Event chung và khoanh vùng kết quả

Template yêu cầu các ý nghĩa chung như control feedback/state match/log capture;
adapter phụ trách subscribe trước action, nhận WS/MQTT, parse và correlation.
Chuẩn hóa phải giữ nguồn và mức bằng chứng: dispatch accepted, HC state report,
device acknowledgment là các sự kiện khác nhau, không được gán cùng một ý nghĩa
chỉ vì đều có entity/value.

Có thể khai báo quy tắc phân loại này bằng config/profile adapter: nguồn hoặc
topic, matcher loại message, đường dẫn entity/value/request ID và semantic event
tương ứng. Adapter đọc config, parse/match/correlate và lưu raw; template không
chứa event name riêng của từng HC. Mapping được review một lần theo hợp đồng
implementation, không phải do agent thực thi tự suy luận. Khai báo trong config
không tự biến event HC state thành bằng chứng thiết bị xác nhận; nếu nguồn
không có bằng chứng đó thì expectation tương ứng không được coi là đạt.
Logic parse/protocol vượt khả năng mapping khai báo vẫn phải được adapter hỗ trợ.

Result ghi assertion theo thành phần, input/output boundary và timeline giữa các
hop. Raw evidence giữ nguyên để model review phân tích sau. Runner xác định điểm
quan sát nào không đạt theo template; nguyên nhân gốc có thể cần review đối chiếu
nhiều thành phần, không tự quy lỗi HC/App/Cloud chỉ vì nơi đó phát hiện timeout.

### 13.5. Các quyết định thiết kế còn cần chốt

1. Bộ semantic action/assertion tối thiểu cho core On/Off và chuẩn capability của adapter.
2. Schema config chọn scope/profile; hợp đồng adapter/runner xác định input cho scope.
3. Schema ma trận biến thể và xử lý các command chưa có response; ý nghĩa interval
   đã chốt là khoảng cách giữa hai lần gửi.
4. Sau lỗi một bước: hành vi đối với các bước phụ thuộc trong cùng case; tiếp tục
   case kế đã được chốt, còn các bước trong case cần quy định.
5. Chính sách restore trong config: sau case, sau variant hay sau suite; hành vi
   cleanup khi người dùng hủy một run còn khả năng kết thúc có kiểm soát.

Các điểm trên là hợp đồng cần thiết kế một lần. Không yêu cầu agent thực thi
hỏi lại hoặc quyết định chúng mỗi lần chạy.

## 14. Thiết kế template từ mô tả nghiệp vụ tự nhiên

Người dùng có thể mô tả tính năng và mong muốn kiểm thử bằng ngôn ngữ tự nhiên,
không cần tự viết schema hoặc YAML trước.

Quy trình:

1. Người dùng mô tả flow, thành phần liên quan, kỳ vọng và các tình huống muốn thử.
2. Model cao đề xuất template core, config scope/biến thể, assertion và evidence;
   đánh dấu các giả định hoặc kỳ vọng chưa có nguồn quan sát.
3. Người dùng review nghiệp vụ và các biến thể. Model cao hỏi tập trung vào phần
   còn mơ hồ ảnh hưởng kết quả, không bắt người dùng thiết kế cú pháp YAML.
4. Chốt YAML/schema phù hợp với runner, ghi phần khả năng công cụ còn thiếu nếu có.
5. Lưu template/config có phiên bản để model thấp gọi thực thi nhiều lần.

Không xem YAML minh họa là cú pháp được Lumi Tester hỗ trợ trước khi đã đối chiếu
parser/schema. Giai đoạn thảo luận này chưa chạy HC hoặc triển khai code runner.

## 15. Bộ file minh họa để review

Đã tạo ví dụ tại `docs/examples/hc-template-workflow/README.md`, gồm template
core, config scope HC với hai variant timing, profile kết nối, result và báo cáo
bàn giao hư cấu. Cú pháp là đề xuất thiết kế, chưa phải schema CLI hiện có.

Phạm vi đã chốt: xác nhận bản tin/phản hồi, state báo về và capture raw evidence.
Đo tác động vật lý để mở rộng sau; không yêu cầu pilot có cảm biến hoặc đo điện.

Các lựa chọn timeout/số lượt, cleanup sau variant và xử lý bước phụ thuộc trong
ví dụ chưa được xem là chính sách đã duyệt. Không thực hiện HC operation.

## 16. Làm rõ ranh giới template core và scenario config

Theo yêu cầu bổ sung, core phải mô tả đầy đủ flow chuẩn của tính năng và action
của các thành phần, không chỉ một action đầu vào cộng danh sách expectation.
Config đóng vai trò scenario, chọn cách thực thi core thay vì định nghĩa lại core.

- **Core:** action/observation của từng thành phần, thứ tự/quan hệ của luồng,
  assertion nghiệp vụ, evidence points và các supporting flow dùng cho lifecycle.
- **Scenario config:** target, scope/profile, ON/OFF và biến thể, chu kỳ,
  khoảng cách gửi, timeout, retry/continue/block policy và before/after hooks.
- **Adapter:** cách thực hiện/quan sát cụ thể qua UI, API, MQTT/WS và protocol.

Phân biệt bước runner chủ động gây tác động (`act`), quan sát hệ thống (`observe`)
và đọc trạng thái (`read`). Ví dụ sau khi App phát yêu cầu, các bước HC nhận/gửi
và thiết bị phản hồi là hành vi cần quan sát, không phải runner gửi lại lệnh ở
từng hop. Chỉ binding ở boundary đã chọn mới thay action ngoài scope bằng input
phù hợp khi chạy component test.

Before/after config tham chiếu supporting flow do core định nghĩa, không chứa
script hoặc bản sao flow chính. Nếu cần thao tác nghiệp vụ hỗ trợ mới thì model
cao bổ sung vào core/thư viện và trình người dùng review.

Các policy không retry/không quarantine/tiếp tục case đã chốt trước vẫn là giá
trị của scenario minh họa hiện tại. Yêu cầu mới cho phép thiết kế chúng thành
cấu hình có thể lựa chọn, không hardcode thành luật duy nhất của mọi scenario.
Agent thực thi không tự thay đổi policy; chi tiết retry/block và ảnh hưởng tới
lịch gửi/correlation phải được đặc tả trước khi hỗ trợ giá trị khác.

Ví dụ core đã cập nhật version `0.2.0-draft`; artifact hư cấu của ví dụ trước
giữ `0.1.0-draft`, không coi là kết quả của core mới. Chưa triển khai parser/schema
hoặc thực thi trên HC.

## 17. Scenario không chứa chi tiết adapter

Config mẫu đã rút gọn thành `scope: hc-only`, bỏ `inputBindings`, boundary và
`adapterAction: switch.set_power`. Các chi tiết này không cần người dùng hay
model thiết kế scenario lặp lại; chúng thuộc khả năng thực thi của adapter/runner.

Chú thích "không giả lập phản hồi" trước đây giải thích nguyên tắc test, không
phải một field scenario cần khai báo. Result vẫn ghi chính xác thành phần thật,
đầu vào được tạo như thế nào và nguồn evidence; đây là metadata do runner sinh.

## 18. Minh họa core nhóm theo thành phần

Template mẫu `switch-power` phiên bản `0.3.0-draft` đã chia `flow` thành các nhóm
App, HC và Device. Mỗi bước có ID duy nhất; `after` khai báo phụ thuộc xuyên nhóm.
Vị trí nhóm và vị trí bước trong YAML không tạo ra thứ tự thực thi ngầm.

Luồng phản hồi đi từ App qua HC tới Device rồi ngược về App. Bước đọc API HC là
nhánh kiểm tra sau phản hồi, không được ép sản phẩm chờ thao tác test này mới phát
state. Collector mở trước khi kích hoạt; các bước observe nhận từ stream đã thu.

Đây vẫn là schema đề xuất cần review, chưa phải parser/runner đã triển khai.
Scenario không cần thêm tên step, input binding hay chi tiết protocol để sử dụng
core dạng nhóm; runner/adapter chịu trách nhiệm xử lý scope và dependency.

## 19. User case HC độc lập được cụ thể hóa

Theo mô tả người dùng: HC `10.10.61.237`, HTTP 8080, SSH 22, credential references
`hcg1_lumi` và `passpharse.txt`; flow App → HC → Device → HC → App, scope HC độc lập.

Tài liệu cụ thể: `docs/examples/hc-template-workflow/HC-SWITCH-USER-CASE.md`.
Scenario: `configs/hc-switch-independent.scenario.yaml` trong cùng bộ ví dụ.
Core dùng chung cập nhật `0.4.0-draft`, không nhân bản template cho HC cụ thể.

Quyết định mới nhất về tổ chức file và triển khai nằm trong
`docs/examples/hc-template-workflow/DESIGN.md` và
`docs/superpowers/plans/2026-11-14-reusable-scenario-pilot.md`.
Bộ người sử dụng quản lý chỉ gồm template, scenario, profile; không cần binding
riêng. Implementation adapter có thể dùng lại runFlow UI. Timeout nằm trong
scenario theo quyết định bổ sung, thay thế phát biểu timeout cố định ở core
trong lịch sử yêu cầu đầu tài liệu. Nhánh thử: `feature/reusable-test-scenarios`.

Đã bỏ `fromAction` vì thiết bị không có request ID và phản hồi bất đồng bộ. Adapter
ghi target/value/timestamp/window và mức liên kết có thể xác định. Quan sát trong
cửa sổ có thể đạt kỳ vọng đã khai báo nhưng không tự chứng minh ACK riêng từng lệnh.
`after` vẫn biểu diễn phụ thuộc nghiệp vụ, không tạo correlation ID hoặc bằng
chứng nhân quả mà giao thức không cung cấp.

Scenario đề xuất một cặp ON/OFF, observe timeout 75s, interval gửi-gửi 80s để giảm
chồng lấn. Đây là giá trị để người dùng review từ ví dụ delay 35–60s đã thảo luận,
không phải đo trên HC này. Target all-matching, cleanup và request timeout cũng
là đề xuất, chưa được duyệt để thực thi. Không gọi HC hay đọc credential.
