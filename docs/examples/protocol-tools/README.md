# Tool giao thức và dùng chung

Tool là thao tác thực thi, không chứa logic HC. `request`, `connect`, `send`,
`observe`, `disconnect`, `delay`, `timer`, `assertValue` dùng được trong canonical
flow và flow con của component. Adapter được chọn bằng file.

Qua MCP, dùng `run_test` với `platform: protocol`; đường chạy này không lấy
snapshot màn hình, vẫn tạo report và events như CLI.

Chạy canonical flow không cần điện thoại:

```powershell
cargo run --manifest-path lumi-tester/Cargo.toml -- validate docs/examples/protocol-tools/timer.yaml --json
cargo run --manifest-path lumi-tester/Cargo.toml -- list docs/examples/protocol-tools/timer.yaml --json
cargo run --manifest-path lumi-tester/Cargo.toml -- run docs/examples/protocol-tools/timer.yaml --report --events-jsonl --output output/protocol-timer
```

`platform: protocol` dùng report/JSONL và flow con hiện có. Lệnh UI/device không
được phép trong chế độ này. Flow app có thể dùng cùng các tool giao thức.

## Request

```yaml
- request:
    adapter: http
    url: "${API_URL}"
    method: POST
    headers: {Authorization: "Bearer ${API_TOKEN}"}
    body: {value: true}
    tls: {caFile: certs/local-ca.pem}
    timeoutMs: 5000
    saveAs: response
- assertValue: {actual: "${response.status}", equals: 200}
```

`request` trả `status`, `headers`, `body`, `text`, `base64`. JSON hợp lệ được giữ
kiểu trong body; dữ liệu khác có text hoặc base64. Tool không tự xem HTTP 4xx/5xx
là lỗi nghiệp vụ. Khai báo `assertValue` hoặc `expectedStatus: [200]` khi muốn
đối chiếu status. Không tự follow redirect/retry. `maxBytes` giới hạn response,
mặc định 16 MiB. Lỗi kết nối/timeout vẫn làm bước thực thi thất bại.

## Kết nối và gửi

```yaml
- connect:
    adapter: websocket
    session: transport
    url: "${SOCKET_URL}"
    tls: {caFile: certs/local-ca.pem}
    buffer: {maxMessages: 4096, maxBytes: 8388608}
- observe: {operation: start, name: incoming, session: transport}
- send:
    session: transport
    json: {operation: subscribe, channel: example}
```

Message subscribe phía trên chỉ minh họa. File phải dùng payload thật của hệ
thống; adapter WebSocket không tự gửi subscription hay hiểu channel nghiệp vụ.
Nếu có ACK ứng dụng, file chủ động chờ/đối chiếu trước action tiếp theo.

Thay kết nối bằng MQTT, vẫn dùng observe:

```yaml
- connect:
    adapter: mqtt
    session: transport
    url: "${BROKER_URL}"
    clientId: "${CLIENT_ID}"
    username: "${MQTT_USER}"
    password: "${MQTT_PASSWORD}"
    subscriptions: ["example/events/#"]
    qos: 1
    tls: {caFile: certs/local-ca.pem}
- observe: {operation: start, name: incoming, session: transport}
- send:
    session: transport
    topic: example/commands
    qos: 1
    retain: false
    json: {value: true}
```

URL bảo mật dùng `https://`, `wss://`, `mqtts://`. `http://`, `ws://`, `mqtt://`
cũng dùng được khi khai báo tường minh, ví dụ fixture cục bộ; không tự hạ TLS.
MQTT connect đợi CONNACK/SUBACK rồi mới hoàn thành. MQTT send xác nhận đã đưa
message vào hàng đợi client, không chứng minh broker/thiết bị đã xử lý; cần thu
response/ACK tương ứng nếu bài test yêu cầu. `text`, `json`, `base64` là ba cách
khai báo payload, mỗi send chọn đúng một. Base64 trên WS gửi binary frame.

## Observe

```yaml
- observe:
    operation: read
    name: incoming
    withinMs: 5000
    match: {"/json/value": true}
    saveAs: capture
- assertValue: {actual: "${capture.count}", min: 1}
- observe: {operation: stop, name: incoming, saveAs: allMessages}
- disconnect: {session: transport}
```

- `start` đánh dấu mốc thu sau khi session kết nối; không lấy message trước mốc.
- `read` không có withinMs trả snapshot ngay, có thể rỗng. Có withinMs thì chờ
  ít nhất một message khớp, với cửa sổ **tính từ observe start**, bao gồm thời
  gian những action khác đã chạy. Không cộng lại timeout khi gọi read lần sau.
- Match là map JSON pointer → giá trị bằng nhau. Bỏ match để lấy mọi message.
  Read không consume; nhiều lần đọc cùng cửa sổ có thể thấy cùng bản tin.
- Output: `{count, messages}`. Mỗi message có `seq`, `receivedAtMs`, `base64`,
  `text`, `json`, `metadata`. Text/JSON không giải mã được có giá trị null.
  MQTT metadata chứa topic/qos/retain/dup; WS chứa kind text/binary.
- `receivedAtMs` là thời điểm tester nhận message, đo monotonic từ đầu Tools
  trong lần chạy. Không phải timestamp bên trong HC hoặc thiết bị.
- Buffer giới hạn theo session. Mất dữ liệu sau mốc start báo coverage_error,
  kể cả khi buffer tràn sau hạn withinMs nhưng trước lúc đọc. Đứt kết nối trong
  cửa sổ cũng báo lỗi; không âm thầm xem thiếu dữ liệu là đạt.
- `stop` trả snapshot cuối và bỏ observer, session vẫn mở. Disconnect bỏ các
  observer trên session đó. Kết thúc flow chạy sẽ cleanup các kết nối còn mở.
- Không reconnect/retry âm thầm; nhận lại kết nối bằng các bước được khai báo.

## Thời gian và đối chiếu

```yaml
- timer: {operation: start, name: elapsed}
- delay: {ms: 50}
- timer: {operation: stop, name: elapsed, saveAs: duration}
- assertValue: {actual: "${duration.elapsedMs}", min: 50}
```

Timer hỗ trợ start/read/stop, trả `elapsedMs` monotonic; delay/wait không thay
clock của HC. `assertValue` hỗ trợ equals (giữ kiểu JSON), contains (string/array),
regex (string), min/max (số). Mọi điều kiện do file cung cấp, không suy diễn
nghiệp vụ hoặc tự thêm sai số. Named session/observer/timer thuộc lần chạy;
trong component còn được tách theo tên component.

## TLS và biến

Mặc định kiểm tra chứng chỉ server và hostname. CA nội bộ dùng `tls.caFile`;
mTLS thêm cả `certFile` và `keyFile` (PEM). Đường dẫn tương đối với file flow
chứa command, kể cả flow con. Không có tùy chọn bỏ xác minh TLS.

Canonical dùng `${response.body.key}` và `${capture.messages.0.json.key}`;
component dùng `${local.response.body.key}` / `${local.capture.messages.0.json.key}`.
Output nguyên giữ kiểu JSON, không nội suy lại chuỗi `${...}` nhận từ bên ngoài.
Credential và payload không được đưa vào tên command/log mặc định.

HTTP listener/callback, giao thức đồng bộ KV và bộ phân tích bản tin Lumi không
thuộc bộ tool này. Kiểm chứng với fixture giao thức không thay thế chạy HC thật.
