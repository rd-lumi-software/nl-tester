# Spec tính năng — Automation tự tắt đèn

Trạng thái: **Bản mẫu để review**, chưa phải yêu cầu đã chốt.

Cách dùng: giữ các mục dưới đây khi viết cho tính năng khác; thay nội dung ví dụ.
Viết hành vi mong muốn bằng ngôn ngữ thông thường. Không cần viết YAML,
selector hoặc API. `[CẦN CHỐT]` là thông tin còn thiếu, AI không tự quyết định.

## 1. Mục tiêu và phạm vi

Mã yêu cầu: `AUTO-001`.

Người dùng tạo automation: khi công tắc **“đèn phòng khách” bật**, sau
**7 giây** thì tự tắt chính công tắc đó.

Phạm vi bài mẫu: tạo automation trên app và kiểm tra một lần kích hoạt.
Các biến thể như chạy lặp lại, mất mạng hoặc nhiều automation cùng tác động
chưa nằm trong bài mẫu này.

## 2. Điều kiện ban đầu

- Người dùng đã đăng nhập và có quyền tạo automation, điều khiển thiết bị.
- Có công tắc “đèn phòng khách”, online và đang tắt.
- Không có automation hoặc người khác cùng điều khiển công tắc trong lần test.

Đây là điều kiện cần chuẩn bị; cách chuẩn bị nằm trong
[tài liệu kỹ thuật](02-test-environment-and-operations.md).

## 3. Hành vi cần kiểm tra

| Thứ tự | Tác động | Kết quả mong đợi |
|---|---|---|
| 1 | Tạo và bật automation: đèn bật → đợi 7 giây → tắt đèn | Automation được lưu, ở trạng thái hoạt động, đúng thiết bị và cấu hình |
| 2 | Bật “đèn phòng khách” | Công tắc chuyển sang trạng thái bật |
| 3 | Không thao tác thêm, theo dõi kết quả | Công tắc tự chuyển sang tắt theo automation |

## 4. Tiêu chí đánh giá

| Mã | Tiêu chí |
|---|---|
| AC-01 | Automation được tạo đúng cấu hình và đang hoạt động |
| AC-02 | Đúng công tắc mục tiêu chuyển từ tắt sang bật sau thao tác kích hoạt |
| AC-03 | Công tắc tắt sau khoảng trễ 7 giây, theo quy định thời gian bên dưới |

Các quyết định còn thiếu:

- **Mốc tính 7 giây:** `[CẦN CHỐT: từ lúc thiết bị bật, hệ thống nhận sự kiện bật, hay mốc khác?]`
- **Sai số thời gian:** `[CẦN CHỐT: cho phép sớm/muộn bao nhiêu?]`
- **Mức xác nhận:** `[CẦN CHỐT: trạng thái trên app, phản hồi thiết bị, hay quan sát thiết bị thực tế?]`
- **Xác nhận nguyên nhân:** `[CẦN CHỐT: có cần lịch sử thực thi chứng minh automation đã gây ra hành động tắt?]`

Chỉ thấy đèn tắt sau khi chờ 7 giây chưa đủ để kết luận thời gian chính xác
hoặc chứng minh automation là nguyên nhân.

## 5. Kết thúc và đầu ra mong muốn

Sau bài test: xóa automation do bài test tạo; đưa công tắc về trạng thái tắt.

Testcase sinh ra phải ghi rõ: điều kiện chuẩn bị, từng bước, expected tương ứng
với AC-01 đến AC-03, bằng chứng cần thu và các bước dọn dữ liệu.
Chỗ chưa chốt được ghi là thiếu thông tin; không tự gán expected để chạy.
