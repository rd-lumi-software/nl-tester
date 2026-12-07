# Một khung testcase chung: dữ liệu → gọi flow → thực thi

Ngày: 2026-12-06. Tài liệu này thay toàn bộ nội dung so sánh ba phương án trước đây.

**Nguyên tắc:** spec tính năng + môi trường/thông số + thư viện flow → tạo testcase → validate → execute → output. Người tạo testcase quyết định dữ liệu, giao tiếp, trình tự và điều kiện kiểm tra. Lumi cung cấp công cụ thực thi, không chứa nghiệp vụ smarthome.

**Trạng thái:** đã triển khai khung điều phối `data/components/flow+with/runs` cho CLI/MCP, xem [kế hoạch và kết quả kiểm chứng](../plans/2026-12-06-testcase-runs-runtime.md). Tên flow trong ví dụ nghiệp vụ là minh họa, chưa phải thư viện đã có và chưa chạy trên HC thật. Ví dụ đã kiểm chứng không cần thiết bị nằm tại [testcase-runs](../../examples/testcase-runs/README.md).

## Đọc phần nào trước?

- [1. Khung duy nhất](#khung): bốn phần chính.
- [2. Một file đầy đủ](#day-du): toàn tuyến, HC → Device, chỉ đầu ra HC.
- [3. Flow con và dữ liệu](#flow-con): payload, auth, tham số và kết quả.
- [4. Các kiểu test](#vi-du): tra ví dụ theo nhu cầu.
- [5. Quy tắc thực thi chung](#thuc-thi): hoàn thiện một lần cho mọi tính năng.
- [6. Nguồn tính năng Lumi](#nguon).

Đọc mục 1–3 để hiểu cách viết. Mục 4 là các ví dụ độc lập, không phải những cấu trúc khác nhau phải học thêm.

<a id="khung"></a>
## 1. Khung duy nhất

```yaml
name: Tên bài test
data:
  target: device-01
components:
  App:
    action:
      operate:
        flow: app/operate.yaml
        with: {target: "${data.target}"}
  Device:
    expect:
      correct:
        flow: device/check.yaml
        with: {target: "${data.target}"}
runs:
  full:
    steps:
      1: App.action.operate
      2: Device.expect.correct
```

| Phần | Ý nghĩa |
| --- | --- |
| `data` | Giá trị của lần chạy; tên field do người viết đặt |
| `components` | Nhóm và đặt tên thao tác/kiểm tra |
| `flow` + `with` | Gọi file nào, truyền tham số gì |
| `runs.<tên>.steps` | Kịch bản nào, gọi gì trước/sau |

App, Cloud, HC, Device, Lab, Timing… đều do file đặt. Không bắt buộc đủ bốn thành phần. Action/expect cùng gọi flow; phân loại để đọc/report, không suy luận hành vi từ tên.

Không có component input kế thừa, isolated, simulated, select/after/replace, pack hay context riêng. Chọn phạm vi bằng run. Cấp đầu vào thay App hoặc khởi động peer giả cũng là action gọi flow bình thường.

Tên key thống nhất là `runs`, chọn bằng `--run <tên>`. Component/action/expect/run dùng tên bắt đầu bằng chữ ASCII hoặc `_`, sau đó là chữ, số hoặc `_`. Cơ chế chọn/ghi đè binding thật và giả theo run được để lại cho đợt sau; binding hiện được dùng chung giữa các run. Khung runtime đợt này chỉ điều phối các tool đang có, chưa bổ sung server, nhánh song song hoặc các control-flow mà component prototype đang từ chối.

**Đánh đổi:** hai run có thể lặp vài tham chiếu ngắn. Đổi lại runtime không đoán/bỏ bước. Chuỗi dài thực sự dùng lại được gom vào flow con. Chọn tên component không tự tạo input hay ACK.

Scenario cần dọn dữ liệu/khôi phục lab có `cleanup`, cùng dạng numbered steps; xem ví dụ simulated. Đây là lifecycle chung, không đặc thù HC. Step cuối thông thường không thay cleanup vì khi bước trước lỗi, step cuối có thể không chạy.

<a id="day-du"></a>
## 2. Một file đầy đủ

Cùng một bài điều khiển đèn, có App thật và flow gửi thay phía App. MQTT chỉ minh họa, chưa xác nhận giao tiếp HC thật.

```yaml
name: Điều khiển đèn
data:
  device: light-01
  value: true
  expected: true
  broker:
    url: mqtts://broker.example:8883
    username: test-user
    password: test-password
components:
  App:
    action:
      turnOn:
        flow: app/set-state.yaml
        with: {device: "${data.device}", value: "${data.value}"}
      sendAsClient:
        flow: boundary/publish-control.yaml
        with: {connection: "${data.broker}", device: "${data.device}", value: "${data.value}"}
    expect:
      showsOn:
        flow: app/check-state.yaml
        with: {device: "${data.device}", expected: "${data.expected}"}
  Cloud:
    expect:
      forwarded:
        flow: cloud/check-forwarded.yaml
        with: {device: "${data.device}", expected: "${data.expected}"}
  HC:
    action:
      watch:
        flow: hc/watch-command.yaml
        with: {connection: "${data.broker}", device: "${data.device}"}
    expect:
      sentCommand:
        flow: hc/check-command.yaml
        with: {device: "${data.device}", expected: "${data.expected}"}
  Device:
    expect:
      isOn:
        flow: device/check-state.yaml
        with: {device: "${data.device}", expected: "${data.expected}"}
runs:
  full:
    steps:
      1: HC.action.watch
      2: App.action.turnOn
      3: Cloud.expect.forwarded
      4: HC.expect.sentCommand
      5: Device.expect.isOn
      6: App.expect.showsOn
  hc_device:
    steps:
      1: HC.action.watch
      2: App.action.sendAsClient
      3: HC.expect.sentCommand
      4: Device.expect.isOn
  hc_output:
    steps:
      1: HC.action.watch
      2: App.action.sendAsClient
      3: HC.expect.sentCommand
```

- `full`: UI App thật và các điểm có evidence.
- `hc_device`: đầu vào thay phía App, kiểm tra HC và thiết bị thật.
- `hc_output`: chỉ đầu ra HC; Device thật có thể vẫn đang nối. Chưa phải cô lập hoàn toàn HC.

Mỗi lần thực thi chọn một run bằng CLI `--run <tên>` hoặc MCP `run`. Nếu file chỉ có một run thì có thể bỏ tên; nếu có nhiều run thì phải chọn. Muốn chạy tất cả, gọi từng run tường minh; các lần thực thi độc lập.

Cloud expect phải có evidence Cloud, ví dụ audit lưu event. Nếu chỉ có stream không replay, thêm watch Cloud trước thao tác App. Event HC không chứng minh Cloud chuyển tiếp. Device expect phải nêu rõ reported state, phản hồi thiết bị hay đo vật lý; report chỉ kết luận đến mức đó. Credentials trên là chuỗi giả; credentials thật cần nguồn secret và redaction.

<a id="flow-con"></a>
## 3. Flow con và dữ liệu

### 3.1 Dữ liệu nối thế nào? Payload ở đâu?

`data.broker` → `with.connection` → `${input.connection}` trong flow. Input chỉ là namespace tham số flow nhận; không có thêm block input ở component.

```yaml
# boundary/publish-control.yaml
platform: protocol
---
- connect:
    adapter: mqtt
    session: upstream
    url: "${input.connection.url}"
    username: "${input.connection.username}"
    password: "${input.connection.password}"
- send:
    session: upstream
    topic: "example/hc/${input.device}/control"
    json:
      target: "${input.device}"
      params: {on: "${input.value}"}
- disconnect: {session: upstream}
```

Payload/topic/target/on do flow đặt, không hardcode trong Rust. Đổi dữ liệu tổng chỉ sửa mapping `with`; flow giữ tham số ổn định. Flow App thật chứa UI commands; flow thay App chứa request/send theo giao tiếp thực tế.

### 3.2 Nhiều API, auth và protocol

| Nội dung | Nơi khai báo |
| --- | --- |
| Thiết bị, lệnh, expected | `data`, truyền qua `with` |
| URL/auth/CA theo môi trường | Dữ liệu cấu hình cấp vào tham số connection |
| Method, API path, payload, topic, response mapping | Flow kỹ thuật |
| Login, lấy/refresh token, subscribe/ACK | Flow kỹ thuật hoặc flow auth dùng lại |
| Trình tự, delay, điều khiển chéo | Scenario gọi flow |

Một action có thể HTTPS login rồi WSS; action khác dùng MQTT. Hai API cùng Cloud có thể nhận hai connection/auth riêng. Không gắn protocol cố định cho component. Không bắt rèm/điều hòa dùng field power.

Cấu hình môi trường có thể ở file riêng, công cụ tạo testcase/runner nạp theo khai báo tường minh để cấp dữ liệu. Không tự dò file/đọc OS env vì trùng tên. Ví dụ nhỏ khai báo trực tiếp để không phải học thêm import.

### 3.3 Output giữa hai flow

Local riêng cho từng invocation. Cần chia sẻ kết quả thì flow export tường minh:

```yaml
# cloud/read-device.yaml
platform: protocol
output:
  response: "${local.response}"
---
- request:
    adapter: http
    url: "${input.api.baseUrl}/devices/${input.device}"
    method: GET
    headers: {Authorization: "Bearer ${input.api.token}"}
    saveAs: response
```

Expect nhận `${outputs.Cloud.action.read.response}` qua with như ví dụ API dưới. Object/bool/number giữ kiểu; thiếu path/biến phải lỗi. Không chia sẻ ngầm toàn bộ local của flow trước.

<a id="vi-du"></a>
## 4. Các kiểu test

Ví dụ là **testcase độc lập**, cùng format mục 1. Đường dẫn flow là bố cục thư viện đề xuất, không khẳng định file đã tồn tại. Tác giả cung cấp flow/auth/evidence theo hệ thống thật. Bài thay cấu hình cần cleanup khôi phục; ví dụ ngắn chỉ ghi cleanup khi làm rõ lifecycle.

### 4.1 Cấu hình mạng HC: App thật hoặc API thay App

```yaml
name: Cấu hình mạng HC
data:
  hc: hc-01
  network: {ipMode: static, address: 192.168.1.101, netmask: 255.255.255.0, gateway: 192.168.1.1, dns: 8.8.8.8}
  api: {baseUrl: "https://example.invalid", token: test-token}
components:
  App:
    action:
      configure: {flow: app/configure-network.yaml, with: {hc: "${data.hc}", network: "${data.network}"}}
      sendAsClient: {flow: boundary/configure-network-api.yaml, with: {connection: "${data.api}", hc: "${data.hc}", network: "${data.network}"}}
    expect:
      showsConfiguration: {flow: app/check-network.yaml, with: {hc: "${data.hc}", expected: "${data.network}"}}
  HC:
    expect:
      applied: {flow: hc/check-network.yaml, with: {hc: "${data.hc}", expected: "${data.network}"}}
runs:
  through_app:
    steps:
      1: App.action.configure
      2: HC.expect.applied
      3: App.expect.showsConfiguration
  through_api:
    steps:
      1: App.action.sendAsClient
      2: HC.expect.applied
```

DHCP/static, AP/station, LAN/Wi-Fi và reset là dữ liệu/flow khác theo thao tác thật, không đổi khung. Mode Wi-Fi khác mode cấp IP. Flow phải xử lý đổi IP, mất kết nối tạm thời, kết nối lại điện thoại và kiểm tra khi HC lên lại. API nhận request chưa chứng minh áp dụng. Cleanup khôi phục phải còn đường thực thi sau đổi mạng.

### 4.2 Chỉ kiểm tra một API Cloud

```yaml
name: Đọc trạng thái từ Cloud
data:
  device: light-01
  api: {baseUrl: "https://example.invalid", token: test-token}
components:
  Cloud:
    action:
      read: {flow: cloud/read-device.yaml, with: {api: "${data.api}", device: "${data.device}"}}
    expect:
      correct:
        flow: common/check-response.yaml
        with: {response: "${outputs.Cloud.action.read.response}", status: 200, device: "${data.device}"}
runs:
  read_device:
    steps:
      1: Cloud.action.read
      2: Cloud.expect.correct
```

Không mở điện thoại/HC. Expect kiểm tra status và body, không mặc định HTTP 200 là nghiệp vụ đúng. Auth sai, không có quyền hoặc ID không tồn tại dùng dữ liệu/flow tương ứng; không sửa Rust theo mã lỗi sản phẩm.

### 4.3 Cùng bài test trên nhiều HC độc lập

Giữ testcase 4.1. Mỗi lần runner cấp một object data khác nhau:

```json
[
  {"hc":"hc-01","network":{"ipMode":"dhcp"},"api":{"baseUrl":"https://example.invalid","token":"test-token"}},
  {"hc":"hc-02","network":{"ipMode":"static","address":"192.168.1.102","netmask":"255.255.255.0","gateway":"192.168.1.1","dns":"8.8.8.8"},"api":{"baseUrl":"https://example.invalid","token":"test-token"}}
]
```

**Cách nối:** người chạy chọn testcase + run + file dữ liệu → runner overlay bản ghi 1 lên `data` gốc của testcase, chạy và tạo kết quả riêng → làm tương tự bản ghi 2 trên `data` gốc. Object được merge đệ quy; array/scalar thay giá trị cũ. Không kế thừa dữ liệu hay output của bản ghi trước và không tự tìm dataset. Bind bản ghi trước khi resolve `with`; tất cả bản ghi được preflight trước khi bắt đầu thực thi.

CLI hỗ trợ `--data` CSV/JSON cho canonical và component testcase; MCP dùng tham số `data`. CSV giữ giá trị dạng chuỗi, JSON giữ kiểu dữ liệu. Không cần nhân bản testcase theo thiết bị; tách testcase khi mục đích khác, như DHCP, reset, sai mật khẩu.

### 4.4 Nhiều thiết bị trong cùng một kịch bản

```yaml
name: Cảnh ra ngoài
data:
  scene: Ra ngoài
  expected:
    - {device: light-01, state: false}
    - {device: curtain-01, position: 0}
    - {device: ac-01, mode: "off"}
components:
  App:
    action:
      activate: {flow: app/activate-scene.yaml, with: {scene: "${data.scene}"}}
  Device:
    expect:
      allCorrect: {flow: device/check-many.yaml, with: {expected: "${data.expected}"}}
runs:
  activate_scene:
    steps:
      1: App.action.activate
      2: Device.expect.allCorrect
```

Flow check-many lặp danh sách và gọi flow phù hợp từng loại. Một run nhiều thiết bị khác với nhiều run độc lập ở 4.3. Muốn chứng minh đồng thời/độ trễ từng đầu ra cần thu theo thời gian, không chỉ đọc trạng thái cuối.

### 4.5 Device chưa sẵn sàng: dùng peer giả

```yaml
name: App điều khiển qua HC tới peer giả
data:
  runId: example-unique-run
  hc: hc-01
  device: light-01
  value: true
  lab: {managerUrl: "https://lab.example"}
components:
  Lab:
    action:
      start: {flow: lab/start-device-peer.yaml, with: {lab: "${data.lab}", runId: "${data.runId}", device: "${data.device}"}}
      stop: {flow: lab/stop-device-peer.yaml, with: {lab: "${data.lab}", runId: "${data.runId}"}}
      inject: {flow: lab/inject-hc-input.yaml, with: {lab: "${data.lab}", hc: "${data.hc}", device: "${data.device}", value: "${data.value}"}}
    expect:
      ready: {flow: lab/check-peer-ready.yaml, with: {lab: "${data.lab}", runId: "${data.runId}"}}
      received: {flow: lab/check-peer-command.yaml, with: {lab: "${data.lab}", runId: "${data.runId}", expected: "${data.value}"}}
  App:
    action:
      operate: {flow: app/set-state.yaml, with: {device: "${data.device}", value: "${data.value}"}}
  HC:
    action:
      watch: {flow: lab/watch-hc-command.yaml, with: {hc: "${data.hc}", device: "${data.device}"}}
    expect:
      sent: {flow: hc/check-command.yaml, with: {device: "${data.device}", expected: "${data.value}"}}
runs:
  real_app_fake_device:
    steps:
      1: Lab.action.start
      2: Lab.expect.ready
      3: App.action.operate
      4: Lab.expect.received
    cleanup:
      1: Lab.action.stop
  hc_isolated:
    steps:
      1: Lab.action.start
      2: Lab.expect.ready
      3: HC.action.watch
      4: Lab.action.inject
      5: HC.expect.sent
      6: Lab.expect.received
    cleanup:
      1: Lab.action.stop
```

Giả định lab service giữ peer nhận/phản hồi nền. Flow start/ready thiết lập, xác nhận routing và tránh Device thật cùng phản hồi. ACK/reported state nằm trong cấu hình peer. RunId duy nhất; stop chịu được start dở và không phụ thuộc output chưa tạo.

`hc_isolated` dùng lab cấp đầu vào thay upstream, không gọi UI App. Flow lab/watch-hc-command nhận HC/device và dùng cấu hình quan sát của lab. Peer giả cần đáp ứng mọi handshake/ACK case yêu cầu; nếu HC còn dependency upstream nền thì lab phải cung cấp thêm hoặc không được gọi là cô lập hoàn toàn.

Giả Cloud hoặc test App riêng dùng cùng flow start/ready/stop. Nếu HC/App là WSS client thì cần server giả và cấu hình client thật kết nối vào đó; client WSS/observer hiện tại không tự làm server. Chỉ kiểm tra đầu ra HC có thể không cần peer phản hồi.

Cloud chỉ sẵn sàng một phần: thay đúng API/event bằng connection/proxy được khai báo. API giả tạo cảnh không tự tạo dữ liệu mà API thật có thể đọc/thực thi; cần đồng bộ state hoặc giới hạn kết luận.

### 4.6 Rule AND/OR và thứ tự đầu vào

```yaml
name: Cửa mở và có người thì bật đèn
data:
  rule: {name: rule-test, logic: AND, inputs: [door-01, presence-01], output: light-01}
  events:
    - {device: door-01, state: open}
    - {device: presence-01, state: detected}
components:
  App:
    action:
      create: {flow: app/create-rule.yaml, with: {rule: "${data.rule}"}}
      remove: {flow: app/delete-rule.yaml, with: {rule: "${data.rule.name}"}}
  HC:
    action:
      watch: {flow: hc/watch-rule-output.yaml, with: {rule: "${data.rule.name}"}}
    expect:
      triggered: {flow: hc/check-rule-output.yaml, with: {rule: "${data.rule.name}"}}
  Sensor:
    action:
      emit: {flow: boundary/emit-events.yaml, with: {events: "${data.events}"}}
runs:
  satisfied:
    steps:
      1: App.action.create
      2: HC.action.watch
      3: Sensor.action.emit
      4: HC.expect.triggered
    cleanup:
      1: App.action.remove
```

OR, NGẮT QUÃNG, TUẦN TỰ dùng dữ liệu/thứ tự sự kiện tương ứng. Thử đảo thứ tự, thiếu điều kiện, xen sự kiện, disable Rule. Không được kích hoạt dùng expect absence ở 4.8. Input giả chỉ kiểm tra sau điểm tiêm, không chứng minh cảm biến đo đúng. Không viết rule engine sản phẩm trong Rust.

### 4.7 Rule timer và giá trị sát ngưỡng

```yaml
name: Rule timer ngưỡng 3 giây
data: {rule: timer-test, heldMs: 3200, expectedTriggered: true}
components:
  App:
    action:
      configure: {flow: app/create-timer-rule.yaml, with: {rule: "${data.rule}", thresholdMs: 3000}}
      remove: {flow: app/delete-rule.yaml, with: {rule: "${data.rule}"}}
  HC:
    action:
      watch: {flow: hc/watch-rule-output.yaml, with: {rule: "${data.rule}"}}
    expect:
      result: {flow: hc/check-timer-result.yaml, with: {rule: "${data.rule}", expected: "${data.expectedTriggered}", toleranceMs: 200}}
  Sensor:
    action:
      hold: {flow: boundary/hold-input.yaml, with: {durationMs: "${data.heldMs}"}}
runs:
  boundary:
    steps:
      1: App.action.configure
      2: HC.action.watch
      3: Sensor.action.hold
      4: HC.expect.result
    cleanup:
      1: App.action.remove
```

Dùng bản ghi dưới/trên/sát ngưỡng; chỉ rõ dung sai và mốc bắt đầu. Delay tạo khoảng giữ, observe thu nền, timer đo phía Tester. Thời điểm Tester nhận không phải clock chính xác HC. Hai snapshot đầu/cuối không chứng minh input giữ liên tục.

### 4.8 Không được có sự kiện

Flow expect tổng quát cho Rule tắt, sai điều kiện hoặc lệnh bị cấm. Session/subscription đã sẵn sàng:

```yaml
# common/no-matching-event.yaml
platform: protocol
---
- observe: {operation: start, name: absenceWindow, session: "${input.session}"}
- delay: "${input.durationMs}"
- observe:
    operation: read
    name: absenceWindow
    match: "${input.match}"
    saveAs: captured
- assertValue: {actual: "${local.captured.count}", equals: 0}
- observe: {operation: stop, name: absenceWindow}
```

Flow kiểm tra từ start tới read. Muốn kiểm tra sau stimulus thì bắt đầu observer ở flow watch trước stimulus; expect đọc observer đó sau khoảng chờ, không start muộn.

Read không withinMs lấy snapshot ngay; timeout chờ positive match không là absence pass. Overflow/disconnect phải lỗi coverage. Chỉ kết luận trong cửa sổ thu đầy đủ và nguồn khai báo, không phải sự kiện không bao giờ xảy ra.

### 4.9 Lịch 12 giờ, ngày trong tuần, mặt trời mọc/lặn

```yaml
name: Lịch bật đèn lúc 12 giờ
data:
  schedule: {device: light-01, at: "2026-12-07T12:00:00+07:00", timezone: Asia/Ho_Chi_Minh, value: true}
components:
  App:
    action:
      create: {flow: app/create-schedule.yaml, with: {schedule: "${data.schedule}"}}
      remove: {flow: app/delete-schedule.yaml, with: {schedule: "${data.schedule}"}}
  HC:
    action:
      watch: {flow: hc/watch-schedule.yaml, with: {schedule: "${data.schedule}"}}
    expect:
      onTime: {flow: hc/check-scheduled-event.yaml, with: {schedule: "${data.schedule}", toleranceMs: 5000}}
  Timing:
    action:
      awaitTarget: {flow: timing/await-timestamp.yaml, with: {at: "${data.schedule.at}"}}
runs:
  actual_scheduler:
    steps:
      1: App.action.create
      2: HC.action.watch
      3: Timing.action.awaitTarget
      4: HC.expect.onTime
    cleanup:
      1: App.action.remove
```

Mốc giờ chỉ là dữ liệu ví dụ, không yêu cầu lên lịch trong phiên này. Watch sẵn sàng trước mốc; cửa sổ đủ tới sau mốc cộng dung sai. Bắt đầu trễ phải báo lỗi theo quy tắc file. Kiểm tra kích hoạt sớm/muộn và ngày không được chạy khi spec yêu cầu.

Ngày/tuần/khoảng ngày/mặt trời mọc-lặn là dữ liệu của flow tạo lịch. Kiểm soát dependency thời tiết/vị trí hoặc đọc mốc hệ thống thật dùng. Tự gửi lệnh bật lúc 12 giờ không chứng minh scheduler đúng. Clock giả chỉ dùng khi hệ thống hỗ trợ và ghi đúng phạm vi kết luận.

Await timestamp cần cơ chế thời gian tổng quát. Delay/timer hiện có không tự tính chênh lệch UTC hoặc đổi clock HC. Giả thuyết đủ tool cho phép hiện thực flow, không xác nhận khả năng đó đã có hôm nay.

### 4.10 Lighting khi HC tắt

```yaml
name: Binding Lighting không có HC
data: {switch: switch-01, lights: [light-01, light-02]}
components:
  Lab:
    action:
      stopHC: {flow: lab/power-off-hc.yaml}
      restoreHC: {flow: lab/power-on-hc.yaml}
      pressSwitch: {flow: lab/press-switch.yaml, with: {device: "${data.switch}"}}
  Device:
    expect:
      isOn: {flow: device/check-many-on.yaml, with: {devices: "${data.lights}", expected: true}}
runs:
  direct_binding:
    steps:
      1: Lab.action.stopHC
      2: Lab.action.pressSwitch
      3: Device.expect.isOn
    cleanup:
      1: Lab.action.restoreHC
```

Precondition nhóm/binding đã cấu hình. Nguồn quan sát còn hoạt động khi HC tắt, không query HC vừa tắt. Nhóm thường cần HC, binding Lighting có thể không cần HC theo tài liệu. Membership, giới hạn số lượng, xóa thành viên/disable nhóm dùng dữ liệu/flow khác, không đổi khung.

### 4.11 Chuyển đổi độ sáng và ưu tiên cấu hình

```yaml
name: Chuyển đổi theo cấu hình nhóm Lighting
data:
  device: light-01
  individualMs: 1000
  groupMs: 5000
  from: 20
  to: 60
  expectedMs: 2000
components:
  App:
    action:
      configure: {flow: app/configure-transition.yaml, with: {device: "${data.device}", individualMs: "${data.individualMs}", groupMs: "${data.groupMs}"}}
      change: {flow: app/change-brightness.yaml, with: {device: "${data.device}", from: "${data.from}", to: "${data.to}"}}
  Device:
    action:
      watch: {flow: device/watch-brightness.yaml, with: {device: "${data.device}"}}
    expect:
      duration: {flow: device/check-transition.yaml, with: {expectedMs: "${data.expectedMs}", toleranceMs: 300}}
runs:
  group_priority:
    steps:
      1: App.action.configure
      2: Device.action.watch
      3: App.action.change
      4: Device.expect.duration
```

Precondition mức sáng 20%. Theo ví dụ tài liệu, toàn dải mất 5 giây thì 20→60% mất 2 giây; cấu hình nhóm ưu tiên. Expected/dung sai nằm trong file. Cần dữ liệu theo thời gian/thiết bị đo, không chỉ sleep và đọc cuối. Thay cấu hình cần cleanup khôi phục lab.

### 4.12 Phân quyền và nhiều tài khoản App

```yaml
name: User bị cấm điều khiển khóa
data: {user: user-02, device: lock-01}
components:
  AdminApp:
    action:
      restrict: {flow: app/restrict-device.yaml, with: {user: "${data.user}", device: "${data.device}"}}
      restore: {flow: app/restore-permission.yaml, with: {user: "${data.user}", device: "${data.device}"}}
  UserApp:
    action:
      attempt: {flow: app/attempt-control.yaml, with: {account: "${data.user}", device: "${data.device}"}}
    expect:
      denied: {flow: app/check-denied.yaml}
  Device:
    expect:
      unchanged: {flow: device/check-unchanged.yaml, with: {device: "${data.device}"}}
runs:
  restricted:
    steps:
      1: AdminApp.action.restrict
      2: UserApp.action.attempt
      3: UserApp.expect.denied
      4: Device.expect.unchanged
    cleanup:
      1: AdminApp.action.restore
```

Hai tên App là component bình thường. Binding UI/account tường minh trong flow/môi trường: hai thiết bị hoặc chuyển tài khoản tuần tự, không tự tạo driver theo tên. Nguồn/cửa sổ state không đổi và trạng thái đầu phải xác định; UI từ chối chưa chứng minh thiết bị/API không bị tác động.

Cùng khung cho quyền theo ngày, chuyển chủ nhà, xóa thành viên, quyền chỉnh sửa và API trái phép.

### 4.13 Điều khiển chéo và thêm delay

```yaml
name: App bật rồi Cloud tắt
data: {device: light-01}
components:
  App:
    action:
      turnOn: {flow: app/set-state.yaml, with: {device: "${data.device}", value: true}}
  Cloud:
    action:
      turnOff: {flow: cloud/set-state.yaml, with: {device: "${data.device}", value: false}}
  Timing:
    action:
      pause: {flow: common/delay.yaml, with: {ms: 500}}
  Device:
    expect:
      isOff: {flow: device/check-state.yaml, with: {device: "${data.device}", expected: false}}
runs:
  cross_control:
    steps:
      1: App.action.turnOn
      2: Timing.action.pause
      3: Cloud.action.turnOff
      4: Device.expect.isOff
```

Thêm/bớt/đảo lời gọi để đổi kịch bản. Delay 500 ms là khoảng chờ của bài test; muốn đợi bật hoàn thành phải thêm expect/ACK. Hai nguồn gửi đồng thời thì flow dùng cơ chế song song tổng quát; steps này tuần tự, không phải concurrent test.

### 4.14 Mất Internet, local và phục hồi

```yaml
name: Điều khiển local khi mất WAN
data: {device: light-01}
components:
  Lab:
    action:
      blockWan: {flow: lab/block-wan.yaml}
      restoreWan: {flow: lab/restore-wan.yaml}
  App:
    action:
      useLocal: {flow: app/select-auto-connection.yaml}
      operate: {flow: app/set-state.yaml, with: {device: "${data.device}", value: true}}
  Device:
    expect:
      isOn: {flow: device/check-state.yaml, with: {device: "${data.device}", expected: true}}
runs:
  local_without_cloud:
    steps:
      1: App.action.useLocal
      2: Lab.action.blockWan
      3: App.action.operate
      4: Device.expect.isOn
    cleanup:
      1: Lab.action.restoreWan
```

App/HC cần đường local; chặn WAN không phải tắt LAN. Muốn kết luận dùng tuyến local thì kiểm tra evidence đường truyền, không chỉ đèn bật. Lab còn điều khiển/quan sát được sau chặn WAN. Reboot HC, mất broker/reconnect dùng flow tương ứng, không thêm schema theo lỗi.

### 4.15 Camera, cảnh báo và 3D

```yaml
name: Camera tạo cảnh báo
data: {camera: camera-01, event: intrusion}
components:
  Camera:
    action:
      generate: {flow: lab/generate-camera-event.yaml, with: {camera: "${data.camera}", event: "${data.event}"}}
  App:
    action:
      watch: {flow: app/prepare-security-view.yaml}
    expect:
      alarm: {flow: app/check-alarm.yaml, with: {camera: "${data.camera}"}}
      snapshot: {flow: app/check-alarm-image.yaml, with: {camera: "${data.camera}"}}
runs:
  camera_alarm:
    steps:
      1: App.action.watch
      2: Camera.action.generate
      3: App.expect.alarm
      4: App.expect.snapshot
```

Precondition Rule an ninh đã cấu hình. Event giả chỉ kiểm tra sau điểm tiêm; camera nhận người thật cần stimulus vật lý/hình ảnh. Stream đứng hình, playback đúng mốc, ảnh báo động/chất lượng cần tool media/vision phù hợp. Mở màn hình chưa chứng minh stream chạy đúng.

3D cùng khung: flow mở 3D → flow chạm đối tượng → expect ảnh/trạng thái/thiết bị. Visual selector có thể cần khi hierarchy không lộ đối tượng. Cấu hình Desktop rồi dùng mobile cần flow/binding tương ứng, không thêm schema 3D.

### 4.16 CRUD, gia nhập, dữ liệu sai, OTP và QR

Chuỗi action/expect bình thường, không thêm cấu trúc theo từng chức năng:

| Tình huống | Lời gọi flow điển hình |
| --- | --- |
| Nhà còn HC không được xóa | App thử xóa → thấy lỗi → Cloud kiểm tra nhà vẫn tồn tại |
| Tầng còn phòng không được xóa | App thử xóa → expect từ chối → kiểm tra tầng/phòng nguyên vẹn |
| HC thuộc nhà khác | App thêm HC → expect lỗi, binding nhà cũ không đổi |
| Join Zigbee/BLE | Lab reset/đưa thiết bị vào join → App mở mạng → expect xuất hiện/hoạt động |
| Sai mã đại lý/QR | Cấp dữ liệu/ảnh → App thao tác → expect lỗi, chưa activate |
| OTP xóa/chuyển quyền | App yêu cầu → flow lấy mã từ nguồn test được cấp → nhập → expect kết quả |
| Hàng loạt thiết bị | Flow lặp danh sách, kết quả định danh từng phần tử, không che lỗi |

Reset vật lý, trình QR cho camera, OTP, đo điện/ánh sáng/nút bấm cần tool/lab tương ứng. Với giả thuyết đủ tool thì thêm flow; hiện tại cần kiểm kê capability, không ghi thành công cho thao tác chưa làm.

### 4.17 Một flow dùng HTTPS login rồi WSS

Flow này có thể được bất kỳ action nào gọi bằng flow/with, không thêm loại action:

```yaml
# cloud/login-and-watch.yaml
platform: protocol
---
- request:
    adapter: http
    url: "${input.loginUrl}"
    method: POST
    body: "${input.credentials}"
    saveAs: login
- assertValue: {actual: "${local.login.status}", equals: 200}
- connect:
    adapter: websocket
    session: cloudEvents
    url: "${input.eventsUrl}"
    headers: {Authorization: "Bearer ${local.login.body.access_token}"}
- observe: {operation: start, name: cloudEvents, session: cloudEvents}
- send:
    session: cloudEvents
    json: "${input.subscription}"
```

Payload login/subscription và tên access_token chỉ minh họa. Giao thức yêu cầu ACK thì flow phải chờ/đối chiếu trước khi trả ready. Token/credentials đánh dấu bí mật trước mọi sink; không tự coi payload tùy ý là đã được che. Action/API khác nhận bộ auth riêng qua with, không tự dùng token này chỉ vì cùng Cloud.

<a id="thuc-thi"></a>
## 5. Quy tắc thực thi chung

Hoàn thiện các quy tắc này một lần, không tạo schema theo từng tính năng:

1. **Một run = một run độc lập.** Không tự chạy mọi run, không giữ session/output từ run cũ.
2. **Steps là số nguyên dương, chạy theo số tăng dần; cho phép 1, 3, 4.** Đợi flow hoàn tất; không suy luận từ tên/vị trí component. Số bị bỏ không tham chiếu bước của run khác.
3. **With là ranh giới dữ liệu.** Resolve phía gọi, truyền vào input. Flow không đọc cây data tùy ý của cha. Giữ kiểu object/bool/number, không nội suy lần hai dữ liệu ngoài.
4. **Local riêng, output tường minh.** Export header output, đọc `${outputs.<component>.<action|expect>.<name>.<key>}` sau producer thành công. Thiếu producer/key/forward ref phải lỗi. Producer output ở ví dụ chỉ gọi một lần mỗi run; cần hai kết quả thì đặt hai binding tên khác cùng flow để không ghi đè mơ hồ.
5. **Session/observer có owner.** Watch/expect HC dùng owner HC xuyên lời gọi; không nhầm session App/Cloud. Flow lồng giữ owner, có input/local riêng và export khi cần.
6. **Chỉ khởi tạo thứ được gọi.** Không dò điện thoại/resolve credential ngoài run. UI/device/account bind tường minh trong flow/môi trường, không suy luận tên App.
7. **Lỗi dừng steps; cleanup vẫn chạy khi execution đã bắt đầu.** Cleanup chịu được chuẩn bị dở; lỗi một cleanup không cản các cleanup sau. Giữ lỗi gốc, ghi lỗi dọn riêng. Không chạy cleanup cho parse/validate lỗi trước execution.
8. **Start nền xác nhận ready.** Receiver/responder/server và shutdown cần hợp đồng tool chung; observer thu nền không đồng nghĩa có responder.
9. **Evidence quyết định kết luận.** Phân biệt thật/giả, UI/API/reported state/đo vật lý; mất thu không pass. Expected do file xác định, runtime không diễn giải nghiệp vụ.
10. **Đường dẫn theo nơi khai báo.** Flow từ file tổng, flow/config lồng theo file chứa nó. Bắt file/ref/biến thiếu, sai kiểu và duplicate key trước IO khi có thể.

Loop, điều kiện, xử lý JSON, thời gian, song song, tác vụ nền và cleanup là cơ chế chung của flow/executor. Nếu thiếu thì bổ sung lớp đó một lần. Không thêm hàm Rust theo Rule, lịch, static IP hay loại thiết bị. Trong phạm vi tool hỗ trợ, đổi endpoint/auth/payload/thứ tự chỉ đổi file.

### Hiện có và chưa có

- Đã có request/connect/disconnect/send/observe/delay/timer/assertValue; client HTTPS/WSS/MQTTS; observer thu nền; canonical flow và component prototype; platform protocol.
- Khung mới dùng `data/components/flow+with/runs/cleanup`; chọn bằng `--run`. Prototype `inputs/input/steps/profile/lifecycle` được giữ tương thích riêng, không trộn hai schema. Chạy `validate/list --json`; parse YAML thông thường không đủ.
- Chưa có server Cloud giả/bộ giả lập App-Cloud-Device đầy đủ trong Tester. Lab service/peer ở ví dụ là dependency giả định, không phải service tài liệu cung cấp.
- Chưa xác định/đọc source HC project iot-v3. Hướng dẫn sử dụng không cho phép suy ra API/topic/payload/protocol nội bộ.
- Không chạy ví dụ với HC thật, không sửa runtime. Tên flow là bố cục thư viện để tác giả hiện thực, không khẳng định file đang tồn tại.

<a id="nguon"></a>
## 6. Nguồn tính năng Lumi

Ví dụ là đề xuất kiểm thử từ hướng dẫn, không xác nhận sản phẩm đã pass. Đối chiếu phiên bản/spec thực tế trước khi dùng thông số và kỳ vọng. Các tài liệu được đọc từ nguồn công khai trên docs.lumi.vn mà trang support nhúng vào.

| Nhóm | Nguồn chính thức |
| --- | --- |
| Tổng mục | [App Lumi Life Plus](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/app-lumi-life-plus-UbL1wnDoXn) |
| Mạng, thêm/xóa/reboot HC | [Cài đặt HC](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/cai-dat-hc-l4cSSHzAx2) |
| Tầng/phòng, thiết bị | [Tầng phòng](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/cau-hinh-tang-phong-k9TPihmnQT), [Thiết bị](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/cai-dat-thiet-bi-eE1mQsMKZa) |
| Logic, thứ tự, timer | [Rule](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/rule-bJLcDbt3Ro) |
| Nhiều đầu ra, độ trễ, lịch | [Cảnh](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/canh-FfojvxiF5h), [Lịch](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/lich-s3RPDOUBh1) |
| Cần HC hoặc điều khiển trực tiếp | [Nhóm thường](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/nhom-thuong-j52d3UiJtz), [Nhóm Lighting](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/nhom-chieu-sang-U2rtkoTtPB) |
| Chuyển đổi độ sáng/nhiệt độ màu | [Thời gian chuyển đổi](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/thoi-gian-chuyen-doi-Zkj1uUfLjc) |
| Tài khoản, quyền, thời hạn | [Phân quyền](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/chia-se-phan-quyen-a4EZcPQLAG) |
| Server/local, lịch sử, dashboard | [Tùy chỉnh hiển thị](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/tuy-chinh-hien-thi-9zduWsIEVA) |
| Camera, sự kiện và 3D | [Camera](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/xem-camera-tren-app-lumi-life-ZdZKRjBV8S), [Hikvision](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/camera-thong-minh-hikvision-FwWNACntF5), [3D](https://docs.lumi.vn/s/02a7ef2c-bee9-4e79-84ab-39c64be5ee79/doc/su-dung-tinh-nang-3d-tren-app-lumilife-g0jonVFJ5c) |
