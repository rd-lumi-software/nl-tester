# Phase 3 — Kế hoạch triển khai runtime template/scenario

> **For agentic workers:** Use the `executing-plans` skill to implement task by task in this session. Do not delegate by default. Steps use checkboxes to track progress.

**Goal:** Giữ baseline On/Off HC-only 3.1–3.5; mở rộng 3.6 thành runtime dùng implementation command YAML trong profile, tham số/ma trận chung và cầu nối live, trả result/evidence theo hợp đồng. Pilot live đầu tiên vẫn HC-only sau duyệt riêng.

**Architecture:** Core giữ nghiệp vụ và kỳ vọng; profile giữ môi trường cùng thư viện implementation act/read/observe bằng command; scenario chọn inputs/ma trận/workload. Resolve execution plan trong bộ nhớ, dùng lại command parser/driver/backend và scheduler/lifecycle/collector/result. Không bắt file binding hoặc flow YAML sinh trung gian; giữ compatibility flow/runFlow cũ.

**Tech Stack:** Rust, Serde YAML/JSON, JSON Schema, runtime/transport hiện có, clock và transport giả lập trong test.

**Plan tổng:** `2026-11-14-hc-template-agent-workflow-plan.md` trong cùng thư mục quản lý Phase 1–6. Tài liệu này chi tiết hóa Phase 3; các bước 3.1–3.5 không phải phase mới.

**Design:** `docs/examples/hc-template-workflow/DESIGN.md` là thiết kế hiện hành. Khi có khác biệt với các đoạn lịch sử trong plan tổng, dùng quyết định hiện hành và ghi lại thay đổi.

**Cập nhật 2026-11-15:** các checkbox 3.1–3.5 là baseline local/mock đã xác minh
ở 1da4c77 và 36456b5; không chạy lại như công việc chưa làm. Trong lượt này,
3.6-A–F đã có code/tài liệu và kiểm tra offline đạt.
Cargo offline hiện dùng được, không còn blocker cache `ssh2`. Không có kết nối
HC thật. `v2alpha1` validate/list tĩnh; live CLI hiện chỉ nhận pilot v1alpha1
HC-only với một entity allowlist và explicit mapping. Không reset/stash diff có sẵn.

**Branch:** `feature/reusable-test-scenarios`, tạo từ `feature/yaml-multi-target`. Workspace có thay đổi từ trước trong README/main.rs/report và các file khác; giữ nguyên, không đưa chúng vào commit của pilot. Không reset/stash tự động. Nếu cần sửa main.rs phải bổ sung hunk nhỏ và kiểm tra diff trước/sau.

## Điểm bắt đầu và phạm vi bàn giao

**Điều kiện bắt đầu đã đáp ứng ở mức đặc tả offline:**
`docs/examples/hc-template-workflow/PHASE-1-CONTRACT.md`, `CAPABILITY-GAPS.md` và
`PHASE-2-ON-OFF.md` đã hoàn thiện; YAML mẫu 0.5.0-draft dùng hợp đồng
`reusable-test/v1alpha1`. Đây là điều kiện đặc tả tại thời điểm bắt đầu lịch sử;
3.1–3.5 đã hoàn tất local/mock. Hiện chỉ giao tiếp bước 3.6-A–F khi được yêu cầu
triển khai, không thực hiện lại chuỗi chuẩn bị → 3.1–3.5. Chưa chạy HC thật.

Agent phát triển, kể cả Luna extra high, được sửa code/schema/test trong phạm vi
Phase 3. Đây khác vai trò agent thực thi test ở Phase 4: agent Phase 4 chỉ gọi
CLI đã hoàn thiện. Không áp giới hạn “chỉ gọi CLI” lên agent đang phát triển runtime.

Prompt lịch sử cho 3.1–3.5 (đã hoàn tất, không dùng để giao lại):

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
  `feature/reusable-test-scenarios`; Phase 4 chưa bắt đầu. Đây là handoff
  local/mock, chưa phải bàn giao CLI đủ khả năng thực thi HC thật. Bổ sung 3.6
  bên dưới; giữ nguyên kết quả và checkbox 3.1–3.5 đã hoàn tất.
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

Phase 4 không bao gồm phát triển runtime. Chỉ bắt đầu khi gate bổ sung 3.6 bên
dưới đạt, có CLI live/bundle cụ thể và người dùng chốt target/phạm vi pilot mới.
Qua bước 3.5 hoặc thay endpoint trong profile chưa đủ: CLI hiện chỉ hỗ trợ
`scenario run --simulate`. Không mặc định quyền điều khiển từ campaign đã hủy
là quyền khởi động lại campaign đó.

### Bước 3.6 bổ sung — Implementation YAML, engine chung và cầu nối live

**Vai trò:** agent phát triển công cụ; không phải agent chỉ thực thi Phase 4.
Giữ Phase 1–6; bổ sung bước này vào Phase 3, không làm lại 3.1–3.5. Cập nhật
plan không tự cấp quyền triển khai hoặc chạy HC thật.

**Thay đổi phạm vi 2026-11-15:** hoàn thiện engine khai báo chung trước đường
live. Không tiếp tục gắn action vào nhánh Rust riêng cho từng feature/màn. Các
mục A–F dưới đây cùng thuộc 3.6; checklist cầu nối phía sau là acceptance bổ sung,
không thay cho A–F. Không tự commit/push, cài dependency, sửa môi trường hoặc tạo
script điều phối phụ. Không HTTP/WS/SSH thật, không đọc credential thật.

#### 3.6-A — Chốt schema mở rộng và typed binding

**Modify:** `lumi-tester/src/scenario/{contract_v2.rs,types.rs,loader.rs,compiler.rs,cli.rs,schema.rs,mod.rs}`
và ba schema `business-template-v2alpha1`, `scenario-config-v2alpha1`,
`environment-profile-v2alpha1` dưới `lumi-tester/schema/`. **Tests/fixtures:**
`lumi-tester/tests/scenario_contract_v2.rs` và `lumi-tester/tests/fixtures/scenario-v2/`.

- [x] Đối chiếu diff code dở với baseline; lập bảng phần giữ/tích hợp/thay thế
  trước mutation. Không giả định code SSH/profile/async đã compile.
- [x] Chốt version/schema riêng `reusable-test/v2alpha1` và ghi ngữ pháp trong
  PHASE-1-CONTRACT.md trước authoring bundle mới.
- [x] Xác minh parse/run v1alpha1 baseline và strict unknown-field rejection;
  không sửa simulator thành live.
- [x] Định nghĩa core parameters có kiểu, profile implementation key gồm actor +
  execution + action, inputs/outputs, helpers, nguồn observation, entrypoint scope.
  Profile chọn App/HC implementation cùng môi trường; allowlist/workload ở scenario.
- [x] Chốt primitive typed comparison/observation predicate và cách template
  khai báo kỳ vọng từ chúng; tên kỳ vọng mới không bắt sửa enum/registry Rust.
  Test primitive chưa hỗ trợ được báo rõ, không chạy expression tùy ý.
- [x] Test thiếu/mơ hồ implementation, sai kiểu, output/reference không tồn tại,
  vòng gọi helper, unsupported command và scope thiếu capability: lỗi rõ trước
  mutation khi có thể xác định tĩnh. Metadata credential refs được kiểm tra nhưng
  không mở nội dung credential.

**Xác minh offline 2026-11-15:** Lần chạy đầu bị chặn do cache không có `ssh2`; chạy lại cùng lệnh sau đó đạt, exit 0:
`cargo test --offline --manifest-path lumi-tester/Cargo.toml --test scenario_loading --test scenario_compilation --test scenario_contract_v2`.
Gate A hiện đạt; test xác nhận load/strict fields, binding, predicate, schema và các lỗi static trước execution.

#### 3.6-B — Command bridge và output contract

**Modify:** `src/scenario/{adapter.rs,runtime.rs,hc_adapter.rs}`; tạo module
`src/scenario/implementation.rs` cho resolver/command bridge. Rà và tái sử dụng
`src/parser/{yaml.rs,types.rs}`, `src/runner/{executor.rs,context.rs}`,
`src/adapter/registry.rs`, `src/hc/backends/v3/runtime/` dưới `lumi-tester/`.
**Tests:** thêm `lumi-tester/tests/scenario_implementation.rs`.

- [x] Parse command bodies bằng command schema/types hiện có; thực thi trong bộ
  nhớ qua driver/backend chung. Không sinh file flow YAML hoặc script trung gian.
- [x] Inputs resolve giữ kiểu; mỗi lần gọi/helper có scope outputs riêng; không
  để output case trước hoặc biến default không được khai báo chữa input thiếu.
- [x] Read trả typed value, source, timestamp/raw refs. Thử UI state qua fake
  driver; không suy boolean từ `see` PASS. Thiếu khả năng đọc thì báo gap, không
  thêm command giả vào profile. Chốt primitive bổ sung nếu command engine thiếu.
- [x] Tách dispatch/readback đúng deadline bằng primitive hoặc command mode có
  contract; giữ hcControl legacy tương thích. Command chưa có semantics cần thiết
  bị từ chối trước workload, không dùng readback ghép để lách scheduler.
- [x] Observe chỉ consume collector; parser/matcher được hỗ trợ phải khai báo
  source/target/value/window. Matcher không hỗ trợ → MISSING/gap có lý do; không
  eval/shell, không tự đồng nhất WS state với device ACK.
- [x] Test cùng action có implementation App/HC khác nhau; sequence command,
  lỗi command/output/ghi artifact được quy về đúng step và không mất raw đã thu.

**Xác minh offline 2026-11-15:**
- `cargo check --offline --manifest-path lumi-tester/Cargo.toml` — PASS, exit 0.
- `cargo test --offline --manifest-path lumi-tester/Cargo.toml --test scenario_implementation --test e2e_hc_contract` — PASS, 28 test.
- `cargo test --offline --manifest-path lumi-tester/Cargo.toml --lib dispatch_result_keeps_acceptance_separate_from_readback` — PASS, 1 test.

#### 3.6-C — Parameters, ma trận và core điều khiển hữu hạn

**Modify:** `src/scenario/{types.rs,loader.rs,compiler.rs,runtime.rs,cli.rs}`,
`src/scenario/scheduler.rs` và schema tương ứng. **Tests:**
`tests/scenario_compilation.rs`, `tests/scenario_runtime.rs`,
`tests/scenario_cli.rs` dưới `lumi-tester/`.

- [x] Scenario truyền parameters và trục ma trận typed; mở rộng tích Descartes
  theo thứ tự ổn định, validate trục rỗng/tổ hợp sai và giới hạn số tổ hợp trước
  dispatch. Case = target × tổ hợp tham số × variant × cycle; matrix không có
  giữ nguyên case count baseline. Workload control/cleanup được đếm riêng.
- [x] Core có điều kiện và lặp hữu hạn trên input/output đã khai báo, namespace
  step/expectation/evidence của mỗi lượt rõ ràng; không thêm field Rust riêng cho
  controlSurface/dashboard/group/room hay viết vocabulary mới cho từng kịch bản.
- [x] `list` hiển thị matrix count, binding, prerequisites, observation sources
  và unsupported capabilities offline; target chưa discover vẫn ghi chưa bind.
- [x] Fixture 1 target × 4 màn × 2 variants × 1 cycle sinh 8 case; mỗi variant
  2 controls sinh 16 workload controls, cleanup riêng. Core kiểm tra 4 màn sau
  một dispatch không tự nhân control thành 4 lần. Baseline mới theo case.
- [x] Fixture thêm một màn thứ năm chỉ đổi profile/scenario, giữ cùng core và
  code Rust. Fixture đổi luồng nghiệp vụ sửa core dùng lại action có sẵn; action
  chưa hỗ trợ được báo gap. Đây là acceptance bắt buộc cho tính mở rộng bằng YAML.

**Xác minh offline 2026-11-15:** `cargo test --offline --manifest-path lumi-tester/Cargo.toml --test scenario_contract_v2 --test scenario_compilation --test scenario_runtime --test scenario_cli` — PASS, exit 0; toàn bộ test được chọn đạt.

#### 3.6-D — Tích hợp scheduler, lifecycle, collector và attribution

**Modify:** `src/scenario/{runtime.rs,scheduler.rs,collector.rs,result.rs,
simulation.rs}` và bridge implementation. **Tests:** `tests/scenario_runtime.rs`,
`tests/scenario_implementation.rs` cùng unit tests collector/scheduler.

- [x] Reuse interval actual-to-actual, no burst, deadline từ dispatch, nhiều
  pending observation, late/ambiguous frame và read-before/read-at-deadline.
  Navigation/UI read không được làm reset observation deadline hoặc chặn read
  HC độc lập chỉ vì feedback expectation lỗi.
- [x] Baseline immutable mỗi case, final state trước restore, restore một lần
  kèm verify; cancellation dừng workload mới và finalization khi có thể. Lỗi
  final-state/log không tự bỏ restore khi vẫn đủ prerequisite.
- [x] Result chứa target/tổ hợp/variant/cycle, step/core/version, implementation,
  command index, resolved input không bí mật, output source và raw refs. Thiếu
  dữ liệu → MISSING/NOT_RUN phù hợp; không có overall PASS/FAILED case/run.
- [x] Fake transports/driver kiểm failure continuation, missing output, cleanup
  failure, cancel và partial artifacts. Tất cả mock evidence phải gắn nhãn mock,
  không vì chạy bridge thật mà ghi realHcEvidence=true cho mock.

**Xác minh offline 2026-11-15:**
- `cargo test --offline --manifest-path lumi-tester/Cargo.toml --test scenario_runtime --test scenario_cli --test scenario_implementation --test e2e_hc_contract` — PASS, 40 test; không kết nối HC thật.
- `cargo test --offline --manifest-path lumi-tester/Cargo.toml --lib scenario::collector::tests` — PASS, 4 test.
- `cargo check --offline --manifest-path lumi-tester/Cargo.toml` — PASS, exit 0 (21 warning hiện hữu).
- `rustfmt --edition 2021 --check --config skip_children=true lumi-tester/src/scenario/runtime.rs lumi-tester/src/scenario/result.rs lumi-tester/src/scenario/simulation.rs lumi-tester/src/scenario/live.rs lumi-tester/tests/scenario_runtime.rs lumi-tester/tests/scenario_cli.rs` — PASS.
- `git diff --check -- lumi-tester/src/scenario/runtime.rs lumi-tester/src/scenario/result.rs lumi-tester/src/scenario/simulation.rs lumi-tester/src/scenario/live.rs lumi-tester/src/scenario/mod.rs lumi-tester/tests/scenario_runtime.rs lumi-tester/tests/scenario_cli.rs` — PASS (chỉ có cảnh báo LF→CRLF).

#### 3.6-E — Nối HC live và kiểm chứng App–HC offline

**Modify/review:** `src/scenario/live.rs` dở hiện tại, `main.rs`, `hc_adapter.rs`,
backend HTTP/WS/SSH/profile. **Tests:** `scenario_hc_adapter`,
`scenario_implementation`, `scenario_cli`, `e2e_hc_contract`, `e2e_parser_profile`.

- [x] Nạp endpoint/credential references từ profile, discovery mới + mapping
  tường minh; không đoán từ tên/cell_idx. App–HC identity chưa xác nhận/không duy
  nhất thì bỏ action phụ thuộc với lý do, không chọn đại một công tắc trên UI.
- [x] Nối HC qua implementation chung. Fake App tạo yêu cầu và fake HC phát
  evidence; chỉ một trigger, observe không phát control. HC-only entrypoint dùng
  đúng một dispatch thay App; không hardcode bước App thành mọi action.
- [x] Với UI toggle, set desired state đọc UI trước rồi tap khi cần; kiểm tra
  transition/repeat và thiếu state UI. Profile đổi selectors/đường điều hướng
  từ command hiện có không sửa Rust/core.
- [x] WS subscribe trước trigger, thu liên tục qua mọi deadline/cleanup; raw
  refs/coverage/source error thật. Review code SSH/profile chưa kiểm chứng; lab
  host-key policy qua profile, không yêu cầu setup known_hosts/env của máy.
- [x] Kiểm tra CLI mode/invalid bundle bằng transport local. Không chạy --live
  với profile thật hoặc giả lập chỉ bằng endpoint localhost; tests tiêm transport.

Phạm vi live của pilot là HC-only; bundle App–HC bị từ chối trước transport,
nên không tuyên bố identity/evidence App–HC live đã được xác nhận.

**Xác minh offline 2026-11-15:**
- `cargo test --offline --manifest-path lumi-tester/Cargo.toml --lib scenario::live::tests` — PASS, 3/3; mock HTTP/WS/log được tiêm, không gọi HC thật.
- `cargo test --offline --manifest-path lumi-tester/Cargo.toml --test scenario_hc_adapter --test scenario_implementation --test scenario_cli --test e2e_hc_contract --test e2e_parser_profile` — PASS, 78/78.
- `cargo test --offline --manifest-path lumi-tester/Cargo.toml --test scenario_implementation app_toggle_profile_reads_state_before_tapping_and_skips_repeat_or_unknown_state` — PASS; state được đọc trước tap, state đích lặp thì không tap, state thiếu thì fail.
- `cargo check --offline --manifest-path lumi-tester/Cargo.toml` — PASS, exit 0; còn 21 warning hiện hữu.
- `rustfmt --edition 2021 --check --config skip_children=true lumi-tester/src/scenario/live.rs lumi-tester/tests/scenario_implementation.rs lumi-tester/tests/scenario_cli.rs` — PASS.
- `git diff --check -- lumi-tester/src/scenario/live.rs lumi-tester/tests/scenario_implementation.rs lumi-tester/tests/scenario_cli.rs` — PASS; chỉ cảnh báo LF→CRLF.
- Lần đầu của lệnh bộ test E phía trên thất bại ở `existing_command_bridge_uses_fake_platform_driver_for_commands_and_typed_ui_reads`: fake ghép nhãn nút `Power` với nhãn state sau tap. Fixture được tách selector nút khỏi state; test lỗi chạy riêng và toàn bộ lệnh bộ test E sau đó đều PASS.

#### 3.6-F — Regression, tài liệu và bàn giao

**Modify:** `docs/examples/hc-template-workflow/{DESIGN.md,PHASE-1-CONTRACT.md,
CAPABILITY-GAPS.md,PHASE-2-ON-OFF.md,README.md}`, hai plan; cập nhật skill
orchestrator/tester trong task phát triển tương ứng để phản ánh contract đã có.

- [x] Giữ example v1alpha1 simulated cũ; thêm fixture/bundle version mới sau khi
  schema/loader hỗ trợ. Không đưa pseudocode cuộc thảo luận vào file executable.
- [x] Chạy local/mock regression bằng lệnh bên dưới, thêm
  `--test scenario_implementation --test e2e_parser_profile --test multi_target_yaml --test multi_target_runner`.
  Test names mới chỉ dùng sau khi tạo đúng target test. Không HTTP/WS/SSH HC thật.
- [x] Ghi chính xác lệnh/exit/lỗi; thiếu dependency thì dùng --offline để không
  tải/cài, ghi blocker và không đánh dấu gate đạt. Blocker cache `ssh2` đã được
  giải quyết trong môi trường hiện tại; chỉ ghi PASS cho lệnh vừa chạy.
- [x] Bàn giao CLI validate/list/run chính xác, binding/coverage trace, kết quả
  regression, giới hạn UI reader/matcher và bundle pilot HC-only có version.
  App–HC live chỉ chuẩn bị khi scope/nguồn evidence được hỗ trợ và duyệt riêng.

**Xác minh offline 2026-11-15:**
- `cargo test --offline --manifest-path lumi-tester/Cargo.toml --test scenario_loading --test scenario_compilation --test scenario_contract_v2 --test scenario_implementation --test scenario_runtime --test scenario_hc_adapter --test scenario_cli --test e2e_hc_contract --test e2e_parser_profile --test multi_target_yaml --test multi_target_runner` — PASS, exit 0, 172/172.
- `cargo test --offline --manifest-path lumi-tester/Cargo.toml --lib scenario::live::tests` — PASS, 3/3, transport HTTP/WS/log local được tiêm.
- `cargo check --offline --manifest-path lumi-tester/Cargo.toml` — PASS, exit 0; 21 compiler warnings.
- `cargo run --offline --manifest-path lumi-tester/Cargo.toml -- scenario validate lumi-tester/tests/fixtures/scenario-v2/scenario.yaml --json` — PASS; `valid=true`, `runtimeSupported=false`, không mở kết nối.
- `cargo run --offline --manifest-path lumi-tester/Cargo.toml -- scenario list lumi-tester/tests/fixtures/scenario-v2/scenario.yaml --json` — PASS; `targetsBound=false`, `runtimeSupported=false`, một binding HC dispatch tối đa.
- `cargo run --offline --manifest-path lumi-tester/Cargo.toml -- scenario run lumi-tester/tests/fixtures/scenario-v2/scenario.yaml --simulate --inventory docs/examples/hc-template-workflow/fixtures/discovery-response.json --output ./lumi-tester/target/scenario-v2-run-rejected --json` — cargo exit 1; Lumi child exit 2 theo chủ đích, kèm thông báo v2 chỉ static validate/list và không hỗ trợ scenario run.
- `rustfmt --edition 2021 --check --config skip_children=true lumi-tester/src/scenario/live.rs lumi-tester/src/scenario/loader.rs lumi-tester/tests/scenario_implementation.rs lumi-tester/tests/scenario_cli.rs` — PASS.
- `git diff --check -- docs/examples/hc-template-workflow/README.md docs/examples/hc-template-workflow/DESIGN.md docs/examples/hc-template-workflow/PHASE-1-CONTRACT.md docs/examples/hc-template-workflow/PHASE-2-ON-OFF.md docs/examples/hc-template-workflow/CAPABILITY-GAPS.md docs/superpowers/plans/2026-11-14-reusable-scenario-pilot.md docs/superpowers/plans/2026-11-14-hc-template-agent-workflow-plan.md .agents/skills/lumi-test-orchestrator/SKILL.md .agents/skills/lumi-test-orchestrator/references/workflow.md .agents/skills/lumi-tester-agent/references/execution-only.md lumi-tester/src/scenario/loader.rs lumi-tester/tests/scenario_cli.rs` — PASS; only LF→CRLF warnings.
- Offline Cargo trước đó báo không có `ssh2` trong cache; lệnh hiện tại check/test/run đều hoạt động. Không cài dependency hay kết nối thật.

**Phân biệt bàn giao:** code A–F có; `cargo check` build đạt; regression tests đạt; gate 3.6 hoàn tất offline sau khi cập nhật tài liệu/skill. Chưa có test HC/App thật và chưa có gate pilot Phase 4.

**Thứ tự thực hiện:** A → B → C → D → E → F. Mỗi phần thêm tests fixture/mock
trước implementation; xác minh trên môi trường cho phép, không chữa môi trường
để vượt blocker. Các checkbox trên chưa hoàn tất chỉ vì đã cập nhật tài liệu.

**Vị trí triển khai và kiểm tra:**

- `lumi-tester/src/scenario/adapter.rs`, `hc_adapter.rs`, `runtime.rs`: nối
  entrypoint/action/read/collector vào vòng đời scenario, dùng lại primitive HC.
- `lumi-tester/src/scenario/loader.rs`, `types.rs`, `schema.rs` và schema profile
  trong `lumi-tester/schema/`: hỗ trợ lựa chọn adapter live một cách tường minh,
  validate đủ thông tin và giữ tương thích simulated.
- `lumi-tester/src/scenario/cli.rs` và khai báo CLI hiện có: nối đường live,
  giữ `--simulate` có ý nghĩa rõ; không chỉ bỏ guard để dùng simulator cho run thật.
- `lumi-tester/src/hc/backends/v3/runtime/`: dùng chung HTTP/WS/SSH và mapping đã
  có; semantic action không cần được chuyển thành file YAML `hcControl` trung gian.
- `lumi-tester/tests/scenario_loading.rs`, `scenario_compilation.rs`,
  `scenario_runtime.rs`, `scenario_hc_adapter.rs`, `scenario_cli.rs` và
  `e2e_hc_contract.rs`: kiểm tra bằng fixture/transport local, không dùng HC thật.
- `docs/examples/hc-template-workflow/README.md`: tài liệu hóa CLI live sau khi
  triển khai; giữ ví dụ simulated hiện tại và phân biệt hai loại evidence.

- [x] Viết regression test local cho đường live còn thiếu trước khi triển khai;
  test không mở kết nối mạng thật hoặc đọc credential thật.
- [x] Nạp HTTP/WS/SSH và credential file references từ profile của bundle vào
  adapter; không set biến môi trường toàn máy, đọc/in bí mật hay tạo script phụ.
  Giữ chính sách lab đã chọn và profile strict được khai báo rõ.
- [x] Discovery mới cung cấp inventory; chỉ bind target được duyệt có mapping
  protocol/model/capability và input/state index tường minh. Thiếu mapping thì
  ghi lý do và không dispatch; không suy từ tên, cell_idx hay baseline cũ.
- [x] Nối control/readback cùng subscribe trước dispatch và log collector;
  các bước observe không phát thêm lệnh control. Dùng lại backend primitive,
  không giao việc ghép payload cho agent.
- [x] Nối scheduler/lifecycle với I/O live: timing gửi thực, deadline, lỗi bước
  độc lập, không retry, baseline mới, final state và restore một lần có verify.
  Kiểm tra cancellation/finalization bằng transport local; không hứa restore
  thành công khi thiếu readback hoặc tiến trình bị kill cứng.
- [x] Ghi raw refs, timestamp, nguồn và kết quả từng expectation/evidence item
  bằng dữ liệu thực thu; không dùng mock làm evidence thật hoặc đồng nhất
  API accepted/state report với ACK thiết bị/tác động vật lý. Nguồn thiếu ghi
  MISSING/limitation; không có verdict tổng case/run.
- [x] Công bố cú pháp CLI live thực tế và kiểm tra CLI mode/invalid bundle bằng
  transport local được tiêm. `--live` chỉ nhận pilot v1alpha1 HC-only; không dùng
  flow cũ/API thủ công hoặc profile simulated để vượt giới hạn.
- [x] Chạy regression local/mock và ghi lệnh/kết quả/limitation:
  `cargo test --offline --manifest-path lumi-tester/Cargo.toml --test scenario_loading --test scenario_compilation --test scenario_contract_v2 --test scenario_implementation --test scenario_runtime --test scenario_hc_adapter --test scenario_cli --test e2e_hc_contract --test e2e_parser_profile --test multi_target_yaml --test multi_target_runner`.
  Kỳ vọng: tất cả test đạt, không có kết nối HC thật. Nếu thiếu dependency/build
  bị chặn thì ghi nguyên lỗi, không sửa môi trường và không đánh dấu gate đạt.
- [x] Bàn giao template/version, scenario giới hạn, profile reference, cú pháp
  validate/list/run chính xác, test evidence và các nguồn quan sát chưa hỗ trợ.
  Bundle chưa có target được duyệt chỉ là bản chuẩn bị, chưa được chạy live.

**Gate kỹ thuật:** đường scenario live đã triển khai và kiểm tra offline; giữ
simulator/flow cũ hoạt động. Kiểm chứng mạng, thiết bị và evidence thật là công
việc pilot sau khi được duyệt, không phải điều kiện buộc phải chạy trước gate.
Sửa SSH cho `hcGetLog` riêng lẻ không đồng nghĩa hoàn tất đường scenario live.

### Checklist thực thi Phase 4 sau gate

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

Phần cơ chế implementation App, typed read và reuse command engine đã chuyển
vào 3.6-A–F để kiểm tra offline. Các mục dưới chỉ còn là rollout App thật/nguồn
evidence bổ sung sau pilot HC; không coi driver giả đã chứng minh App live.
Phase 5 vẫn là review kết quả, không thay bằng task phát triển CLI.

- [ ] Hoàn thiện/kiểm chứng implementation profile của App thật với selector và
      state reader có nguồn; dùng cơ chế typed read/command reuse từ 3.6.
- [ ] Kiểm chứng cùng core qua các màn App thật; identity App–HC và evidence
      correlation có nguồn; không tạo binding/flow file bắt buộc cho từng scenario.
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
