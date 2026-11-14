# User case: điều khiển công tắc, test HC độc lập

Trạng thái: đặc tả Phase 1–2; schema/runtime Phase 3 có thể validate/list và chạy
local bằng --simulate. Chưa chạy HC thật. File profile mẫu đã đổi sang loopback và
credential references giả để không trỏ vào credential trong project.

## Thông tin môi trường

- HC 10.10.61.237, HTTP 8080, SSH 22 là đầu vào thiết kế của user case.
- Profile hiện hành trong ví dụ chỉ dùng loopback, key/passphrase placeholder và
  log giả lập. Không lấy cấu hình này làm profile chạy HC.
- Flow nghiệp vụ: App yêu cầu → HC nhận/gửi → thiết bị phản hồi → HC nhận/phát state
  → App cập nhật. Chưa đo tác động vật lý; device không có request ID phản hồi.

## Bộ ba file

1. `templates/switch-power.template.yaml`, version 0.5.0-draft: core chung.
2. `configs/hc-switch-independent.scenario.yaml`: scope HC-only, 3 variant chức năng.
3. `profiles/hc-lab.profile.yaml`: profile mô phỏng, không có binding riêng.

Scenario minh họa 3 case/7 lệnh workload mỗi target (cycles=1), restore sau mỗi
case. Timing 80s gửi–gửi, observe 75s, request 15s chỉ là cấu hình mẫu từ tình huống
35–60s đã thảo luận. Chưa là kết quả đo hoặc quyền chạy all-target ở Phase 4.

## Scope và evidence

App action được adapter thay bằng một control tại input HC; không gửi thêm ở
từng hop. App/Device expectation OUTSIDE_SCOPE. HC API readback độc lập với feedback
và thực hiện tại deadline; collector mở trước dispatch. Read-before xác định
operation thực sự là transition/repeat hay unknown, không suy từ lệnh trước.

HTTP response chứng minh mức API acceptance khi đáp ứng hợp đồng. WS state chỉ
chứng minh HC phát state. Dispatch xuống thiết bị và device-origin feedback chưa
có semantic source xác minh trong adapter: expectation tương ứng MISSING, raw log
vẫn thu để model cao phân tích sau. Không lấy POST/state/file log làm bằng chứng
đã xác minh toàn bộ đường đi. Same-state không bắt buộc phát event mới.

## Result và hành vi lỗi

Kết quả từng expectation: PASS/FAILED/MISSING/NOT_RUN/OUTSIDE_SCOPE; evidence:
CAPTURED/MISSING/ERROR. Không có PASS/FAILED tổng case/run. Bước độc lập vẫn chạy
sau lỗi; thiếu prerequisite thì không gửi lệnh phụ thuộc. Restore lỗi không retry,
không cách ly, tiếp tục kể cả target đó; baseline case mới đọc live, targetInitial
giữ nguyên. Timeout có nguồn quan sát đầy đủ là FAILED; thiếu capture là MISSING;
frame muộn không đổi kết quả đã chốt. Không resume invocation bị hủy.

Chi tiết hợp đồng: [PHASE-1-CONTRACT.md](PHASE-1-CONTRACT.md).
Nguồn/giới hạn: [CAPABILITY-GAPS.md](CAPABILITY-GAPS.md).
Ma trận và các fixture nghiệm thu: [PHASE-2-ON-OFF.md](PHASE-2-ON-OFF.md).

Tiếp theo là Phase 3 sửa runtime/test local; agent thực thi Phase 4 chỉ gọi CLI
đã hoàn thiện rồi bàn giao run ID/exit code/artifact refs. Model cao review Phase 5.
