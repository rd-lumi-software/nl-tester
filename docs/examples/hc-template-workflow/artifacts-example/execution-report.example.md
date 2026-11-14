# Ví dụ báo cáo bàn giao của agent thực thi

**Dữ liệu hư cấu để minh họa. Không có lượt chạy HC thật.**

- Config được giao: `configs/hc-only.run.yaml`.
- Run ID công cụ trả về: `EXAMPLE-NOT-A-REAL-RUN`.
- Trạng thái tiến trình minh họa: hoàn thành, exit code khác 0 vì có case FAILED.
- Result công cụ trả về: `result.example.json`.
- Vị trí raw evidence của run thật: theo output directory do Lumi Tester trả về.
- Nội dung tóm tắt do công cụ trả về: 4 case thực thi, 3 PASS, 1 FAILED.
- Danh sách template tiếp theo: tiếp tục theo config được giao, không retry.

Agent bàn giao nguyên trạng thông tin trên. Agent không mở raw evidence để giải
thích timeout, không sửa verdict, không đánh giá thiết bị hỏng hay bình thường.

Model cao review sau chạy sẽ nhận báo cáo thực thi, result và raw evidence thật;
event đến sau timeout có thể được phân tích nhưng verdict gốc vẫn giữ FAILED.
