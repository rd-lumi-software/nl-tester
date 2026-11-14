# Phase 3 — Kế hoạch triển khai runtime template/scenario

> **For agentic workers:** Use the `executing-plans` skill to implement task by task in this session. Do not delegate by default. Steps use checkboxes to track progress.

**Goal:** Chạy On/Off HC-only từ template + scenario + profile bằng một lệnh Lumi Tester, trả kết quả từng expectation/evidence item, không tổng hợp PASS/FAILED case/run; không yêu cầu agent viết script hoặc sửa môi trường.

**Architecture:** Thêm lớp scenario độc lập, compile core theo scope thành execution plan rồi chạy bằng scheduler/collector. Dùng lại driver App và backend HC, tách primitive gửi/đọc/thu evidence khỏi verdict nếu cần. Giữ nguyên flow YAML cũ và cơ chế runFlow.

**Tech Stack:** Rust, Serde YAML/JSON, JSON Schema, runtime/transport hiện có, clock và transport giả lập trong test.

**Plan tổng:** `2026-11-14-hc-template-agent-workflow-plan.md` trong cùng thư mục quản lý Phase 1–6. Tài liệu này chi tiết hóa Phase 3; các bước 3.1–3.5 không phải phase mới.

**Design:** `docs/examples/hc-template-workflow/DESIGN.md` là thiết kế hiện hành. Khi có khác biệt với các đoạn lịch sử trong plan tổng, dùng quyết định hiện hành và ghi lại thay đổi.

**Branch:** `feature/reusable-test-scenarios`, tạo từ `feature/yaml-multi-target`. Workspace có thay đổi từ trước trong README/main.rs/report và các file khác; giữ nguyên, không đưa chúng vào commit của pilot. Không reset/stash tự động. Nếu cần sửa main.rs phải bổ sung hunk nhỏ và kiểm tra diff trước/sau.

## Điểm bắt đầu và phạm vi bàn giao

**Điều kiện bắt đầu đã đáp ứng ở mức đặc tả offline:**
`docs/examples/hc-template-workflow/PHASE-1-CONTRACT.md`, `CAPABILITY-GAPS.md` và
`PHASE-2-ON-OFF.md` đã hoàn thiện; YAML mẫu 0.5.0-draft dùng hợp đồng
`reusable-test/v1alpha1`. Đây không là schema executable hoặc bằng chứng runtime.
Tiếp theo thực hiện chuẩn bị → 3.1 → 3.2 → 3.3 → 3.4 → 3.5. Chưa chạy HC thật.

Agent phát triển, kể cả Luna extra high, được sửa code/schema/test trong phạm vi
Phase 3. Đây khác vai trò agent thực thi test ở Phase 4: agent Phase 4 chỉ gọi
CLI đã hoàn thiện. Không áp giới hạn “chỉ gọi CLI” lên agent đang phát triển runtime.

Prompt có thể giao trực tiếp cho agent phát triển:

```text
Triển khai Phase 3 trong docs/superpowers/plans/2026-11-14-reusable-scenario-pilot.md
trên nhánh feature/reusable-test-scenarios, theo DESIGN.md, PHASE-1-CONTRACT.md,
CAPABILITY-GAPS.md và PHASE-2-ON-OFF.md được tham chiếu.
Bắt đầu mục chuẩn bị rồi thực hiện tuần tự 3.1–3.5. Giữ các thay đổi có sẵn,
giữ compatibility flow/runFlow cũ. Tự giải quyết lựa chọn code thông thường,
không tạo binding file bắt buộc hoặc script điều phối bên ngoài Lumi Tester.
Chỉ test local/giả lập; không HTTP/WS/SSH tới HC thật, không đọc credential thật,
không cài dependency hệ thống hoặc sửa môi trường. Nếu có lỗi môi trường thì
ghi lệnh, lỗi và phần việc chưa xác minh; không sa đà sửa môi trường.
Cập nhật checkbox và báo file thay đổi, test đã chạy, limitation còn lại.
Hoàn tất Phase 3 thì bàn giao; chưa thực hiện Phase 4.
```

## Chuẩn bị Phase 3 — Ranh giới pilot và baseline

- [x] Cập nhật thiết kế 3 file và vai trò runFlow; tạo nhánh mới.
- [x] Rà `git status` và diff ban đầu để phân biệt thay đổi có sẵn; không sao chép credential.
- [x] Chạy baseline: `cargo test --manifest-path lumi-tester/Cargo.toml --test multi_target_yaml --test multi_target_runner`.
- [x] Ghi baseline trước thay đổi: PASS, 54 test (multi_target_runner 35, multi_target_yaml 19), 0 failed.

Runtime pilot cung cấp HC-only On/Off, API discovery, targets ID dạng chuỗi và idx
lấy từ mapping thực tế, baseline/restore, log và WS collector. Phase 3 kiểm chứng
bằng fixture/transport local; Phase 4 mới chọn một target đầu tiên trên HC thật.
Không dùng inventory/baseline cũ. Không tự đổi case để né nguồn evidence thiếu.

## Bước 3.1 — Schema, loader và CLI không kết nối thiết bị

**Create:**
- `lumi-tester/schema/business-template.schema.json`
- `lumi-tester/schema/scenario-config.schema.json`
- `lumi-tester/schema/environment-profile.schema.json`
- `lumi-tester/src/scenario/{mod.rs,types.rs,loader.rs,cli.rs}`
- `lumi-tester/tests/scenario_loading.rs`
- `lumi-tester/tests/fixtures/scenario/` cho dữ liệu test không chứa bí mật.

**Modify:** `lumi-tester/src/lib.rs`, `lumi-tester/src/main.rs` (hunk tối thiểu).

CLI đích, chưa tồn tại tại thời điểm viết plan:

```text
lumi-tester scenario validate <scenario.yaml> --json
lumi-tester scenario list <scenario.yaml> --json
lumi-tester scenario run <scenario.yaml> --output <directory>
lumi-tester scenario schema --kind template|scenario|profile --json
```

- [x] Viết test parse bộ 3 file, resolve path theo file chứa ref, ID lớn giữ string,
      giữ boolean typed, unknown field bị báo lỗi, templateVersion không khớp bị báo lỗi.
- [x] Chạy test trước implementation; lần đầu thất bại do module scenario chưa tồn tại, đúng như dự kiến.
- [x] Thêm Serde types/loader và ba schema riêng; không reuse TestFlow.
- [x] Validate ID dependency trùng/thiếu/vòng; từ chối timing/cycle bằng 0, retry khác 0 và policy không hỗ trợ.
- [x] Validate/list không mở kết nối; fixture dùng endpoint loopback và file tham chiếu giả. Loader chỉ kiểm tra metadata file, không đọc nội dung credential. List đánh dấu target chưa bind.
- [x] Chạy lại: `scenario_loading` 8/8 PASS; loader graph unit tests 2/2 PASS; cả ba schema parse được JSON.

Giới hạn xác minh 3.1: schema được parse như JSON và loader/Serde được test qua fixture;
chưa dùng JSON Schema validator độc lập để kiểm tra tính tương thích đầy đủ giữa hai biểu diễn.

Schema mới triển khai hợp đồng `reusable-test/v1alpha1` đã chọn trong Phase 1.
Mỗi field trong ví dụ được thực thi, hoặc validate từ chối rõ; không cho pass parse
rồi bỏ qua policy. Chưa hỗ trợ gọi core con; runFlow UI cũ vẫn hoạt động.

## Bước 3.2 — Compile scope và hợp đồng adapter

**Create:** `lumi-tester/src/scenario/{compiler.rs,adapter.rs}` và `lumi-tester/tests/scenario_compilation.rs`.

- [x] Viết test cùng core full flow compile HC-only: entrypoint HC, kỳ vọng HC;
      App/Device outside_scope, không để dependency treo.
- [x] Viết test App-only không phụ thuộc vào quan sát hc.publishes-state bị loại khỏi scope;
      phạm vi chưa có implementation bị báo rõ trước mutation.
- [x] Viết test source evidence không đủ: giữ nguyên expectation, không hạ chuẩn hoặc suy event state thành device ACK.
- [x] Chạy test trước implementation (đỏ vì compiler chưa có); thêm execution plan và registry contract:
      action/read/observation sources, scope entrypoint, capability binding, lifecycle hooks.
- [x] Registry là implementation code, không yêu cầu binding.yaml ở mỗi scenario.
- [x] Chạy lại: `scenario_compilation` 3/3 và `scenario_loading` 8/8 PASS; `scenario list` hiển thị execution plan, nguồn, lifecycle, expectation/evidence và `outsideScopeStepIds`.

Giới hạn xác minh 3.2: registry hiện là contract/mapping code cho pilot, chưa gọi transport thật;
`scenario list` chỉ biên dịch kế hoạch tĩnh, target vẫn chưa bind từ inventory.

## Bước 3.3 — Scheduler, deadline, lifecycle và kết quả

**Create:** `lumi-tester/src/scenario/{runtime.rs,scheduler.rs,result.rs}` và `lumi-tester/tests/scenario_runtime.rs`.

- [x] Viết test bằng clock/adapter giả lập: interval 200 ms, observe 1500 ms;
      response chậm không biến interval thành sleep-after-response; có nhiều pending observation.
- [x] Test send chậm gây lịch trễ: ghi planned/actual/lateness, không dispatch burst để bù.
- [x] Test timeout FAILED; frame muộn còn trong evidence nhưng không sửa verdict;
      intermediate event không reset deadline; overlapping match ghi ambiguity.
- [x] Test bước đầu lỗi nhưng bước độc lập và case sau vẫn chạy; bước thiếu dữ liệu
      prerequisite NOT_RUN; retry 0 không gửi lại. Cleanup vẫn chạy nếu đủ dữ liệu;
      cleanup lỗi ghi riêng và tiếp tục kể cả cùng target, không giả định đã restore.
- [x] Test cancel dừng dispatch mới và run tiếp theo luôn tạo ID/baseline mới.
- [x] Chạy test trước implementation (đỏ vì runtime API chưa có), implement scheduler/finalizer và chạy lại: `scenario_runtime` 6/6 PASS.
- [x] Kết quả từng expectation: PASS/FAILED/MISSING/NOT_RUN/OUTSIDE_SCOPE;
      evidence item: CAPTURED/MISSING/ERROR cùng raw refs, coverage và error detail.
      Case = target × variant × cycle. Không tổng hợp PASS/FAILED case/run/operation;
      giữ execution lifecycle và cleanup riêng. Không đè kết quả khi review sau.
- [x] Test state expectation PASS vẫn giữ khi evidence capture ERROR; timeout với collector đủ
      hoạt động là FAILED, collector lỗi là MISSING kèm nguyên nhân; không có overallVerdict.

## Bước 3.4 — HC adapter và raw collectors

**Create:** `lumi-tester/src/scenario/{hc_adapter.rs,collector.rs}`; `lumi-tester/tests/scenario_hc_adapter.rs`.

**Inspect/modify narrowly as needed:**
- `lumi-tester/src/hc/backends/v3/runtime/{http.rs,websocket.rs,evidence.rs,profile.rs,ssh.rs,mod.rs}`
- `lumi-tester/src/hc/backends/v3/runtime/types.rs`

- [x] Test response-shape fixture theo canonical HC contract: giữ entity ID dạng chuỗi,
      dùng mapping explicit cho input/state index và boolean range; thiếu mapping/baseline
      làm target prep FAILED và không dispatch. Fixture là mock, chưa thay thế inventory HC live.
- [x] Tách gửi control khỏi readback/assert; `dispatch` giữ POST response, còn `control`
      vẫn giữ hành vi readback cũ để tránh thay đổi compatibility.
- [x] Test POST response vẫn có trong evidence khi readback mismatch; transport lỗi không
      tạo response evidence và không được kết luận HTTP thành công.
- [x] Collector chỉ mở capture sau subscribe ack; API sink ghi frame trong cửa sổ,
      không dùng `wsExpect` first-match làm full capture.
- [x] Ghi raw frame qua sink theo từng frame, kèm index/provenance và coverage metadata;
      test nhiều frame qua cap legacy và stream đóng sớm; lỗi ghi được trả về caller.
      Capture chỉ đại diện application text frames trong cửa sổ, không phải toàn bộ transport.
- [x] Profile trực tiếp nhận IP/port/key-file/passphrase-file; loader resolve path tương đối.
      Credential chỉ mở khi gọi SSH runtime, không log/copy nội dung vào artifact.
- [x] `hostKeyPolicy` strict kiểm tra known_hosts; lab-accept-presented-key yêu cầu host key
      được trình bày nhưng không cần known_hosts. Không sửa cấu hình SSH máy.
- [x] HC log adapter dùng primitive SFTP và trả raw bytes, truncation, coverage/timestamp;
      fake transport kiểm tra hai lần đọc mẫu mà không phân tích log thành ACK.
      Runtime orchestration sẽ đặt và persist các mốc quanh workload/cleanup ở 3.5.
- [x] Chạy `scenario_hc_adapter` 9/9; raw collector unit tests 4/4; HC runtime unit tests 21/21;
      `e2e_hc_contract` 17/17 PASS. Không kết nối HC thật hoặc đọc credential thật.

## Bước 3.5 — Tích hợp CLI giả lập và regression

**Create:** `lumi-tester/tests/scenario_cli.rs`; cập nhật bộ ví dụ `docs/examples/hc-template-workflow/` theo schema chạy được.

- [x] Test CLI validate/list/run/schema trên fixture local, không dùng HC thật;
      labels ghi simulated, mỗi run ID mới. Exit code 0 hoàn tất dù có expectation
      FAILED/MISSING; 2 input lỗi; 1 invocation lỗi; 130 hủy. Không dùng exit code
      làm verdict chất lượng tổng. Đã test process CLI cho 0/1/2; mapping 130 và
      semantics hủy được test riêng ở runtime/unit, chưa có test process gửi Ctrl+C.
- [x] Run giả lập chứng minh artifact tồn tại: effective inputs (credential refs), discovery,
      timeline, request/response/frame/readback/log, result và cleanup. `rawRefs` được
      kiểm tra trỏ tới file thực tế; các artifact ghi nguồn mock/simulated.
- [x] Chạy regression parser/multi-target/runFlow; giữ schema flow cũ không đổi ý nghĩa.
- [x] Bàn giao hướng dẫn validate/list/run, schema version, ví dụ hợp lệ, artifact layout,
      mã lỗi/exit code, test đã chạy và giới hạn nguồn evidence trong README ví dụ.
      Agent Phase 4 có thể theo tài liệu mà không phải đọc source.

**Điều kiện hoàn thành Phase 3:** bộ 3 file hợp lệ chạy được qua CLI local; đổi
target/timing không sửa core; dispatch/deadline/continue/cleanup đúng trong test;
raw artifact và limitation được ghi; regression liên quan đạt. Việc chưa chạy HC
thật phải được ghi rõ, không dùng kết quả giả lập để kết luận về thiết bị.

### Handoff Phase 3 — 2026-11-14

- Trạng thái: 3.1–3.5 hoàn tất và đã kiểm tra trên branch
  `feature/reusable-test-scenarios`; Phase 4 chưa bắt đầu.
- Dùng lệnh chạy trong `docs/examples/hc-template-workflow/README.md` để
  `scenario run --simulate`; artifact nằm dưới `<output>/<runId>/`.
- Regression: 98 test trong `scenario_loading`, `scenario_compilation`,
  `scenario_runtime`, `scenario_hc_adapter`, `scenario_cli`, `multi_target_yaml`,
  `multi_target_runner`, `e2e_hc_contract`; 7 scenario/collector unit tests;
  21 HC runtime unit tests. `rustfmt --check` trên file mới/sửa và `git diff --check`
  cũng đạt.
- Giới hạn: không kết nối HC và không đọc credential; chưa có process-level
  Ctrl+C test. Cancellation semantics và exit-code mapping 130 có test riêng.
- Chuyển máy: sau khi branch được push lên remote, máy đích chạy
  `git fetch origin` rồi `git switch --track origin/feature/reusable-test-scenarios`.
  Lần làm này chỉ tạo commit local, chưa push. Không tự chạy Phase 4; pilot HC thật
  cần được bắt đầu riêng với target/scope đã xác định.

## Chuyển giao sang Phase 4 của plan tổng — Pilot agent model thấp

Đây là phase tiếp theo, không thuộc phạm vi triển khai Phase 3. Chỉ bắt đầu khi
runtime đã qua bước 3.5 và có scenario/profile cụ thể cho run thật. Không mặc định
quyền điều khiển từ campaign đã hủy là quyền khởi động lại campaign đó.

- [ ] Chọn một target On/Off từ inventory mới, tạo scenario pilot giới hạn; ghi rõ timing,
      nguồn kỳ vọng, lifecycle và output. Không khởi động lại campaign cũ/all-target mặc định.
- [ ] Validate và list trước run thật. Gọi CLI mới một lần; không script ngoài,
      không agent sửa môi trường/retry nếu lỗi. Báo failure và artifact path để review.
- [ ] Agent thấp chỉ bàn giao run ID, exit code và artifact paths; ghi thời gian chuẩn bị,
      số lần gọi CLI và can thiệp thủ công. Không review evidence, retry hoặc sửa môi trường.
- [ ] Chuyển result/evidence sang Phase 5 để model cao kiểm tra baseline/final/restore,
      log coverage và nguồn quan sát. Thiếu nguồn thì expectation MISSING/limitation;
      mọi thay đổi adapter trở thành công việc phát triển riêng, không sửa giữa run.

**Điều kiện pilot đạt:** cùng core chạy được trên fixture và HC profile; scenario đổi
target/timing không cần sửa core; dispatch/deadline/continue/cleanup đúng; artifact
phản ánh dữ liệu thực thu và giới hạn; agent thực thi chỉ gọi CLI rồi bàn giao.
Expectation FAILED không tự có nghĩa runtime sai, cũng không tự là bằng chứng lỗi thiết bị.

## Hạng mục mở rộng thuộc Phase 6 của plan tổng

Không triển khai các hạng mục này trong Phase 3 pilot HC. Phase 5 của plan tổng
vẫn dành cho model cao review kết quả; không bị thay bằng task phát triển CLI.

- [ ] Dùng lại `PlatformDriver`, `TestExecutor` và runFlow UI; thêm action/read contract
      cho trạng thái switch (không giả định assertion visible tự trả boolean power).
- [ ] Đóng gói selectors/flow thao tác trong App implementation; profile chọn implementation;
      không tạo binding file cho từng scenario.
- [ ] Test App-only không yêu cầu quan sát HC; thêm scope full-product khi đủ nguồn evidence.
- [ ] Chỉ bổ sung core con/runFlow nghiệp vụ khi có nhu cầu tái sử dụng thực tế; đặc tả
      namespace ID, parameters, source path, result attribution và cycle detection trước khi implement.

## Verification và handoff

Mỗi bước cập nhật checkbox, lệnh kiểm tra và limitation thực tế. Không ghi test
đạt nếu chưa chạy. Trước commit/push/PR thực hiện gate repository:

```text
./scripts/pre-commit-check.sh
```

Nếu gate không chạy được trên máy hiện tại, ghi rõ lỗi; không tự cài/sửa môi trường
ngoài phạm vi chỉ để làm gate xanh. Không commit credential hay thay đổi có sẵn
không thuộc pilot. Không cần thiết kế lại toàn bộ project trước bước 3.1.
