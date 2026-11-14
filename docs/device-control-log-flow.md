# Luồng log điều khiển thiết bị BLE

Tài liệu này mô tả luồng xử lý của một lệnh `Set` tới thiết bị BLE dựa trên log hiện có của `home-controller`.

Phạm vi của tài liệu chỉ dừng ở việc theo dõi lệnh đi qua các module. Chưa dùng các log này để kết luận cuối cùng rằng thiết bị đã thực thi thành công.

## Luồng tổng quan

```text
HTTP request
    -> Hub domain
    -> Runtime nhận input
    -> DeviceCell tạo task
    -> BLE provider tạo command
    -> DeviceManager encode command
    -> Serial TX
    -> BLE device phản hồi
    -> Serial RX
    -> BLE decoder/router
    -> EventRouter chuyển event về runtime
    -> Runtime persist/observer
```

Do các module chạy bất đồng bộ, thứ tự log thực tế có thể xen kẽ. Một số log chỉ xuất hiện khi bật log level phù hợp hoặc khi có lỗi.

## Sơ đồ flow log chi tiết

```mermaid
flowchart TD
    subgraph MAIN["Luồng chính"]
        direction TB
        H["1. HTTP/home-controller<br/>POST /devices/{id}/control → 200<br/><i>Không có log success riêng</i>"]
        D["2. Hub domain<br/>DeviceController nhận request<br/><i>Thường không có log success</i>"]
        R["3. Runtime<br/>DEBUG [Runtime] received input for cell ...: Set(...)"]
        C["4. DeviceCell / BLE Provider<br/>Tạo BleCommand::DeviceSet"]
        M["5. BLE DeviceManager<br/>DEBUG Set for device ...<br/>INFO Mesh Sending: [device-id] → [...]"]
        S["6. Serial layer<br/>INFO [BLE:Serial] TX → ..."]
        B["7. BLE phản hồi<br/>INFO [BLE:Serial] RX ← ...<br/>TRACE [BLE:Router] RX raw packet: ..."]
        E["8. EventRouter<br/>Chuyển response về runtime"]
        P["9. Runtime persist state/config"]
        O["Runtime output<br/>StateChanged / ConfigChanged"]
        A["App qua WebSocket<br/>CellRuntimeData"]
        V["DeviceObserver<br/>CellRequestStatus::Completed / Timeout"]
        L["Server qua log_transport<br/>POST CellRequestData"]

        H --> D --> R --> C --> M --> S --> B --> E --> P --> O
        O --> A
        O --> V --> L
    end

    subgraph ERRORS["Log phụ / nhánh lỗi"]
        direction TB
        D_ERR["[DeviceController] Failed to get provider ..."]
        R_ERR["[Runtime] ... error ...<br/>[RuntimeController] failed ..."]
        C_ERR["[BleDeviceProvider] Failed to send DeviceSet: ..."]
        M_ERR["warning/error lookup hoặc encode"]
        S_ERR["Retained / Failed"]
        B_ERR["[BLE:Router] Ignored mesh response: ..."]
        E_ERR["[EventRouter] ... delivery failed ..."]
        P_ERR["Save error / RequestTimeout / request timeout"]

        D_ERR ~~~ R_ERR ~~~ C_ERR ~~~ M_ERR ~~~ S_ERR ~~~ B_ERR ~~~ E_ERR ~~~ P_ERR
    end

    D -. "lỗi provider" .-> D_ERR
    R -. "cell/input/queue lỗi" .-> R_ERR
    C -. "gửi BLE thất bại" .-> C_ERR
    M -. "encode/profile lỗi" .-> M_ERR
    S -. "retry/fail" .-> S_ERR
    B -. "decode/parse lỗi" .-> B_ERR
    E -. "delivery lỗi" .-> E_ERR
    P -. "persist lỗi" .-> P_ERR
    V -. "observer timeout" .-> V_ERR["[DeviceObserverService] request timeout ..."]

    classDef main fill:#e8f1ff,stroke:#3973ac,color:#111;
    classDef error fill:#ffe8e8,stroke:#c0392b,color:#111;

    class H,D,R,C,M,S,B,E,P,O,A,V,L main;
    class D_ERR,R_ERR,C_ERR,M_ERR,S_ERR,B_ERR,E_ERR,P_ERR,V_ERR error;
```

Trong sơ đồ:

- Mũi tên liền là flow chính.
- Mũi tên nét đứt là log phụ hoặc nhánh lỗi/cảnh báo.
- Màu xanh là các bước chính.
- Màu đỏ là lỗi hoặc timeout.

## Flow chi tiết và log phụ

### 1. HTTP/home-controller nhận lệnh

Request đi vào endpoint điều khiển thiết bị:

```text
POST /devices/{device_id}/control -> 200
```

Response thường có dạng:

```json
{"status":true}
```

Handler hiện không có log success riêng cho từng lệnh. HTTP `200` chỉ cho biết request đã được handler tiếp nhận và controller trả về thành công ở tầng API.

Request ID được lấy từ header `x-request-id`; nếu thiếu thì hệ thống tạo ID mới.

### 2. Hub domain chuyển request vào runtime

`DeviceController` tạo input cho cell rồi gửi vào runtime.

Thông thường không có log success riêng ở bước này.

Các log phụ có thể xuất hiện khi có lỗi:

```text
[DeviceController] Failed to get provider for protocol ...
```

Hoặc các cảnh báo liên quan đến device/provider không hợp lệ.

### 3. Runtime nhận input

Khi runtime lấy được input từ queue, log debug có thể là:

```text
[Runtime] received input for cell ...: Set(...)
```

Các nhánh lỗi:

```text
[RuntimeController] failed to send cell input: ...
```

Ý nghĩa: request không được đưa vào runtime queue thành công.

```text
[Runtime] cell not found will boardcast to other hub
```

Ý nghĩa: runtime local không tìm thấy cell và chuyển input sang nhánh remote.

```text
[Runtime] error processing input for cell ...: ...
```

Ý nghĩa: cell nhận input nhưng xử lý input bị lỗi.

Log debug của runtime chỉ xuất hiện nếu log level cho phép `debug`.

### 4. DeviceCell và BLE provider tạo command

Với lệnh state, runtime tạo task `DeviceSetTask` và gọi BLE provider.

Các log lỗi có thể xuất hiện:

```text
[BleDeviceProvider] Failed to send DeviceSet: ...
```

Ý nghĩa: BLE provider không đưa được command vào channel của BLE bridge.

Provider cũng có thể lỗi khi không tìm thấy device/profile hoặc không encode được command. Khi đó thường có log `warning` hoặc `error` ở BLE provider/device manager.

Trong code hiện tại, provider còn có thể route một `StateUpdate` nội bộ có cùng `request_id` ngay sau khi đưa command vào queue. Nhánh này thường không có log success riêng.

### 5. BLE DeviceManager chuẩn bị và gửi command

Các log thường gặp:

```text
Set for device ...
```

Đây là log debug cho biết DeviceManager đang xử lý lệnh Set.

Sau khi encode packet:

```text
Mesh Sending: [device-01] --> [01, 02, 03, ...]
```

Ý nghĩa: DeviceManager đã tạo packet và bắt đầu gửi command tới thiết bị/gateway.

Các lỗi có thể xuất hiện trước hoặc quanh bước này:

```text
Device not found ...
```

```text
Could not encode ...
```

```text
Failed to send ...
```

Đối với execute command, log tương ứng có thể là:

```text
Sending ExecCmd '...' to node ...
```

### 6. Serial TX

Khi frame được đưa xuống serial codec, log info có thể là:

```text
[BLE:Serial] TX --> 01 02 03 ...
```

Ý nghĩa: frame đã tới lớp serial để truyền ra gateway/adapter.

Đây chưa phải xác nhận thiết bị đã nhận hoặc thực thi command.

Các nhánh delivery khác có thể sinh log cảnh báo/lỗi liên quan tới queue:

```text
Retained ...
```

Ý nghĩa: command chưa gửi được ngay và được giữ lại để retry.

```text
Failed ...
```

Ý nghĩa: delivery tới serial queue thất bại.

Nếu queue gửi thành công thì hiện không có log `Sent` rõ ràng tương ứng với từng request.

### 7. Serial RX và BLE decoder

Khi có frame đi ngược từ BLE gateway:

```text
[BLE:Serial] RX <-- 01 02 03 ...
```

Sau đó decoder/router có thể in raw packet ở log trace:

```text
[BLE:Router] RX raw packet: src=0x1234, opcode=0x..., params=..., data=...
```

Log này thường cho biết source address, opcode, params và payload của frame.

Nếu decode được profile/device value, có thể thấy log tương tự:

```text
[BLE:Router] [device-id/mac-endpoint] --> cellref, decoded
```

Với response command/config, có thể có:

```text
--> Command result: ...
```

Các lỗi có thể xuất hiện:

```text
[BLE:Router] Ignored mesh response: ...
```

Ý nghĩa: frame nhận được nhưng không parse hoặc không xử lý được.

Một số log liveness cũng có thể xuất hiện:

```text
[BLE:Liveness] Device MAC=... came ONLINE
```

Đây là trạng thái liveness của thiết bị, không phải log hoàn tất command.

Log raw packet ở trên là `trace`, nên có thể không có trong file log nếu production chỉ bật `info` hoặc `debug`.

### 8. EventRouter chuyển response về runtime

Nếu event được chuyển tới handler thành công, thường không có log success rõ ràng.

Các lỗi/cảnh báo có thể xuất hiện:

```text
[EventRouter] handler rejected event for device_id=...: ...
```

```text
[EventRouter] retained control event for device_id=... until receiver drains
```

Ý nghĩa: queue đích đang đầy, event control được giữ lại để retry.

```text
[EventRouter] control event delivery failed for device_id=...: retry queue full
```

```text
[EventRouter] control event delivery failed for device_id=...: receiver closed
```

Ý nghĩa: event control không thể chuyển tiếp tới runtime.

Event telemetry không phải control có thể bị drop và chỉ có log debug:

```text
[EventRouter] telemetry event dropped for device_id=...: channel full
```

### 9. Runtime persist và observer

Sau khi runtime nhận data, task có thể chuyển sang lưu state/config.

Nếu lưu thất bại:

```text
[set] failed to save data for cell ...: ...
```

Nếu chờ phản hồi hoặc chờ persist quá thời gian, task tạo lỗi timeout. Lỗi này không phải lúc nào cũng xuất hiện thành một dòng log stdout rõ ràng.

Nếu `DeviceObserverService` được bật thông qua cấu hình `log_transport`, request được theo dõi và gửi sang log transport dưới dạng `CellRequestData`.

Khi observer hết thời gian chờ, stdout có thể có:

```text
[DeviceObserverService] request timeout: ...
```

Observer giữ trạng thái `Pending` trong bộ nhớ nội bộ. Khi request hoàn tất hoặc timeout, record `Completed` hoặc `Timeout` mới được publish qua HTTP tới `log_transport.endpoint`, không nhất thiết được in thành một dòng log text trong file stdout.

### 10. Trả trạng thái về App và Server

Sau khi runtime phát ra `StateChanged`, `ConfigChanged` hoặc `Error`, `home-controller` xử lý output ở vòng lặp serve.

#### Nhánh trả về App qua WebSocket

Với `StateChanged`, `ConfigChanged` hoặc event hợp lệ, PubSub tạo realtime event và có thể in:

```text
[serve] Cell ... emitted event: ...
```

Event sau đó được publish vào channel của cell và gửi tới các WebSocket client đã subscribe.

App nhận message dạng realtime, ví dụ về mặt ý nghĩa:

```text
CellRuntimeData {
    cell_id: ...,
    content: CellStateChanged(...) hoặc CellConfigChanged(...)
}
```

Nếu gửi message ra WebSocket thất bại, có thể có:

```text
[WS] Failed to send message: ...
```

Nếu runtime output là `CellV2Output::Error`, PubSub hiện bỏ qua output này nên App không nhận được một message lỗi tương ứng qua WebSocket.

#### Nhánh gửi trạng thái về Server qua log transport

`DeviceObserverService` nhận event state/config có cùng metadata ID, cập nhật request thành:

```text
CellRequestStatus::Completed
```

Hoặc khi hết thời gian:

```text
CellRequestStatus::Timeout
```

Record được publish vào `TimeseriesPublisher`. Các log phụ có thể xuất hiện khi queue hoặc HTTP transport gặp lỗi:

```text
[TimeseriesPublisher] failed to publish data error: ...
```

```text
[TimeseriesProcessor] buffer full (capacity=...), dropping oldest data point
```

```text
[TimeseriesProcessor] send batch failed, will retry: ...
```

```text
[TimeseriesProcessor] send error: ...
```

Nếu gửi được, `LogService` thực hiện HTTP POST batch `CellRequestData` tới `log_transport.endpoint` với header `X-API-KEY`. Hiện không có log success riêng cho HTTP POST này.

Nếu HTTP endpoint trả lỗi hoặc không kết nối được, lỗi được đưa về `TimeseriesProcessor` để retry hoặc ghi log error; trạng thái request trong runtime không tự biến thành một response lỗi HTTP cho request điều khiển ban đầu.

#### Điểm cần phân biệt

```text
HTTP response ban đầu
    = API đã nhận/enqueue lệnh

WebSocket CellRuntimeData
    = App nhận state/config/event từ runtime

CellRequestData qua log_transport
    = Server nhận Completed/Timeout của observer
```

Ba đường này độc lập về thời điểm và semantics. HTTP caller không giữ connection để chờ `Completed`; WebSocket không nhận `CellV2Output::Error`; còn `log_transport` là đường gửi record theo dõi request về Server.

## Flow log rút gọn

### Ví dụ một flow log đầy đủ

Đây là các dòng logger có thể xuất hiện khi một lệnh Set BLE đi qua pipeline. Chỉ liệt kê log thực tế; payload WebSocket, `CellRequestData` và HTTP request nội bộ không phải log stdout nên không đưa vào đây.

```text
# Runtime nhận input
DEBUG [Runtime] received input for cell ...: Set(...)

# BLE bridge chuẩn bị và gửi command
DEBUG Set for device ...
INFO  Mesh Sending: [device-01] --> [01, 02, 03, ...]

# Serial gửi frame xuống BLE gateway
INFO  [BLE:Serial] TX --> 01 02 03 ...

# BLE gateway/device trả frame về
INFO  [BLE:Serial] RX <-- 04 05 06 ...
TRACE [BLE:Router] RX raw packet: src=0x1234, opcode=0x..., params=..., data=...
INFO  [BLE:Router] [device-01/mac-endpoint] --> cellref, decoded
INFO  --> Command result: ...

# Runtime phát state/config output
DEBUG [serve] Cell ... emitted event: CellStateChanged(...)

# Chỉ xuất hiện khi gửi WebSocket thất bại:
[WS] Failed to send message: ...

# Chỉ xuất hiện khi gửi log transport thất bại:
[TimeseriesProcessor] send batch failed, will retry: ...
[TimeseriesProcessor] send error: ...

# Các log lỗi có thể chen vào tại stage tương ứng
[RuntimeController] failed to send cell input: ...
[BleDeviceProvider] Failed to send DeviceSet: ...
Retained / Failed
[BLE:Router] Ignored mesh response: ...
[EventRouter] control event delivery failed ...
[set] failed to save data for cell ...: ...
[DeviceObserverService] request timeout: ...
[TimeseriesProcessor] send batch failed, will retry: ...
```

Lưu ý: do các module chạy bất đồng bộ, thứ tự log có thể xen kẽ. `CellRequestStatus::Completed`, payload WebSocket và HTTP `CellRequestData` vẫn có thể xảy ra nhưng không được in thành log stdout trong flow này.

```mermaid
flowchart LR
    R["Runtime<br/>DEBUG [Runtime] received input: Set(...)"]
    M["BLE DeviceManager<br/>DEBUG Set for device ...<br/>INFO Mesh Sending: [device-01] → [...]"]
    S["Serial<br/>INFO [BLE:Serial] TX → ..."]
    B["BLE response<br/>INFO [BLE:Serial] RX ← ...<br/>TRACE RX raw packet<br/>INFO decoded / Command result"]
    O["Runtime output<br/>DEBUG [serve] Cell ... emitted event: ..."]

    R --> M --> S --> B --> O

    R -. "enqueue lỗi" .-> E1["[RuntimeController] failed to send cell input ..."]
    M -. "send/encode lỗi" .-> E2["[BleDeviceProvider] Failed to send DeviceSet ..."]
    S -. "retry/fail" .-> E3["Retained / Failed"]
    B -. "parse/delivery lỗi" .-> E4["[EventRouter] ... delivery failed ..."]
    O -. "WebSocket lỗi" .-> E5["[WS] Failed to send message: ..."]
    O -. "log transport lỗi" .-> E6["[TimeseriesProcessor] send batch failed ..."]
    O -. "observer timeout" .-> E7["[DeviceObserverService] request timeout ..."]

    classDef main fill:#e8f1ff,stroke:#3973ac,color:#111;
    classDef error fill:#ffe8e8,stroke:#c0392b,color:#111;
    class R,M,S,B,O main;
    class E1,E2,E3,E4,E5,E6,E7 error;
```

## Lưu ý khi đọc file log

- Log của các module chạy bất đồng bộ nên có thể không nằm đúng thứ tự tuyệt đối.
- Log `debug` và `trace` phụ thuộc vào log level lúc chạy.
- Log thành công thường ít hơn log lỗi; nhiều bước success không có dòng log riêng.
- Không thấy log không đồng nghĩa chắc chắn bước đó không xảy ra; có thể log level không bật, output bị redirect hoặc event bị xử lý nội bộ.
- `Mesh Sending` và `Serial TX` chỉ thể hiện tiến trình gửi tới gateway/serial.
- `Serial RX` và `Command result` thể hiện có response được nhận/decode, nhưng chưa thể hiện chắc chắn response đó thuộc request nào.
- `Completed` của observer có thể nằm trong dữ liệu gửi tới log transport thay vì file stdout.
