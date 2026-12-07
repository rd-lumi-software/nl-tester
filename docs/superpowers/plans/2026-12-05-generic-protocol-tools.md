# Generic protocol tools implementation plan

> For agentic workers: use subagent-driven-development; execute and verify all tasks in this session. No commit or deployment is requested.

**Goal:** Cung cấp request, connect/disconnect, send, observe, delay, timer và assertValue dùng chung trong Lumi Tester. HTTPS, WSS và MQTTS là transport/adapter; không có command nghiệp vụ HC.

**Architecture:** Một engine `protocols::Tools` dùng chung cho canonical executor và component runner. File khai báo chọn adapter và toàn bộ payload. Observer giữ buffer giới hạn, thời gian monotonic, báo lỗi khi có khoảng trống thu. Legacy WS commands được giữ tương thích. Canonical `platform: protocol` chạy không cần UI/device; MCP run_test truyền được platform này và bỏ snapshot màn hình.

**Tech stack:** Rust/Tokio, reqwest, tokio-tungstenite/rustls, rumqttc.

## Hợp đồng triển khai

- `request`: adapter `http`, url/method/headers/body/tls/timeoutMs/saveAs; output status/headers/body. Không suy diễn HTTP success thành nghiệp vụ thành công; assertValue đối chiếu tường minh.
- `connect`: adapter `websocket` hoặc `mqtt`, session/url/headers hoặc username/password/clientId/subscriptions/qos, tls/timeoutMs/buffer. Chỉ trả khi handshake/subscription transport hoàn thành; subscription ứng dụng WS vẫn gửi bằng send theo file.
- `send`: session, text/json/base64; MQTT thêm topic/qos/retain. Không tự sinh bản tin Lumi.
- `disconnect`: session; tự giải phóng kết nối còn lại khi kết thúc hoặc lỗi.
- `observe`: operation start/read/stop, name; start chọn session. read trả messages/count, có match JSON pointer tùy chọn và withinMs để chờ. Thu nền không consume message. Stop trả snapshot cuối và ngừng observer, không đóng session. Buffer có seq, receivedAtMs; giữ bytes ở base64, text/json nếu giải mã được. Báo coverage_error khi mất dữ liệu.
- `delay`: số ms hoặc `{ms: ...}`; giữ wait cũ.
- `timer`: operation start/read/stop, name, saveAs; output elapsedMs, đo monotonic phía tester, không thay clock HC.
- `assertValue`: actual và equals/contains/regex/min/max, chỉ phép đối chiếu tổng quát do file chỉ định.
- TLS: CA và client cert/key bằng đường dẫn tương đối flow; mặc định xác minh server, không bật insecure.
- Canonical lưu output JSON trong biến; component giữ kiểu JSON. Không ghi credential hoặc raw message vào log mặc định.

## Tasks và kiểm chứng

- [x] 1. Viết regression integration cho command mới: canonical validate/list và component delay/timer/assertValue. Chạy và xác nhận fail vì chưa có command.
- [x] 2. Tạo `src/protocols/{mod,buffer,tls,websocket,mqtt}.rs`, engine chung, validation và cleanup. Kiểm thử observer buffer/timeout/gap và timer trước implementation từng khả năng.
- [x] 3. MQTT/MQTTS adapter: connect/CONNACK, SUBACK, publish và nhận bytes/metadata; timeout, lỗi, close. Kiểm thử qua broker fixture loopback, không phụ thuộc lab.
- [x] 4. Tích hợp parser/types/executor/platform protocol và component runner/model. Chạy cùng engine; canonical flow con dùng được tool, report và JSONL sẵn có.
- [x] 5. Kiểm chứng HTTPS/WSS/MQTTS bằng TLS fixture CA tạm; CA đúng pass, CA sai fail, không làm lộ credential. Chạy CLI validate/list/run và đọc artifacts.
- [x] 6. Cập nhật schema/command reference và ví dụ YAML chạy được; chạy test regression phù hợp, pipeline pre-commit, kiểm tra diff. Ghi rõ giới hạn kiểm chứng thực tế.

Phạm vi không gồm HTTP listener, giao thức KV, logic rule/cảnh/lịch hoặc tự sinh authentication nghiệp vụ. Các adapter mới có thể bổ sung mà không đổi vai trò observe.

## Kết quả kiểm chứng 2026-12-05

- Protocol unit: 10/10; integration canonical/component/TLS/tools: 34/34.
- Rust regression: 226 passed khi bỏ đúng hai test lỗi đường dẫn Windows có sẵn: `camera::launcher::tests::discovers_env_profile_and_camera_yaml_from_workspace` và `tests::collect_test_files_includes_nested_subflows`. Đã chạy riêng để xác nhận cả hai lỗi, chưa sửa ngoài phạm vi.
- Cả bốn ví dụ HTTPS/WSS/MQTTS/timer qua CLI validate/list. Timer chạy thật 4/4 commands; đọc được run.json, test-results.json, 13 JSONL events và có JUnit/HTML report. Artifact: `%TEMP%/lumi-protocol-final-smoke`.
- HTTPS/WSS/MQTTS chạy với server/broker fixture loopback, có xác minh CA và client certificate cho HTTPS/WSS; chưa kết nối HC thật.
- Pre-commit: shell syntax, AI references/schema và package manifests pass; dừng ở MCP vì không có Node/npm. Dùng wrapper `python3() { python.exe "$@"; }` riêng trong tiến trình Git Bash để chạy checker bằng Python Windows. JavaScript MCP/VS Code chưa chạy test.
- Review độc lập đã kiểm tra sửa lỗi kiểu biến, giữ nguyên credential, container interpolation, flow con và TLS path. `git diff --check` pass. Chưa commit.
