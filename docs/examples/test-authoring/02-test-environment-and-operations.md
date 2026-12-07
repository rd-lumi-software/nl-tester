# Môi trường và thao tác kỹ thuật — Automation tự tắt đèn

Trạng thái: **Bản mẫu để điền và review**, chưa đủ dữ liệu để thực thi.

Cách dùng: tài liệu này mô tả cách thao tác và quan sát sản phẩm thực tế.
Thông tin dùng chung được tái sử dụng giữa các testcase. Có thể dẫn link tới
hướng dẫn, API docs hoặc flow đã có, không phải chép lại tất cả.
`[CẦN ĐIỀN]` là dữ liệu chưa được cung cấp hoặc kiểm tra; không phải giá trị mẫu để chạy.

Yêu cầu liên quan: [AUTO-001 và các tiêu chí AC-01 đến AC-03](01-feature-spec.md).
Spec quyết định điều gì là đúng; tài liệu này cung cấp cách thực hiện và lấy bằng chứng.

## 1. Môi trường dùng chung

| Thông tin | Giá trị hoặc tài liệu tham chiếu |
|---|---|
| App, phiên bản/build, nền tảng | `[CẦN ĐIỀN]` |
| Môi trường backend | `[CẦN ĐIỀN]` |
| Tài khoản test và quyền | `[CẦN ĐIỀN: tham chiếu nơi cấp tài khoản/secret; không ghi mật khẩu tại đây]` |
| Nhà/phòng dùng để test | `[CẦN ĐIỀN]` |
| Công tắc mục tiêu | Tên hiển thị: “đèn phòng khách”; ID duy nhất: `[CẦN ĐIỀN]` |
| Cách khởi động app và đăng nhập | `[CẦN ĐIỀN: hướng dẫn hoặc flow hiện có]` |

Tên hiển thị giúp người đọc hiểu; ID hoặc thông tin định danh tương đương
giúp chọn đúng thiết bị nếu tên bị trùng.

## 2. Các thao tác có thể dùng lại

Tên trong bảng chỉ là tên mô tả; không phải command hoặc cú pháp runtime mới.
Mỗi thao tác cần có hướng dẫn thực tế hoặc liên kết tới flow đã kiểm tra.

| Thao tác | Đầu vào | Cách thực hiện thực tế | Đầu ra / cách xác nhận |
|---|---|---|---|
| Chuẩn bị thiết bị | Nhà, thiết bị | `[CẦN ĐIỀN: cách kiểm tra online và đưa về tắt]` | Đúng thiết bị online, đang tắt |
| Tạo automation | Tên riêng cho lần chạy, thiết bị, điều kiện bật, trễ 7 giây, hành động tắt | `[CẦN ĐIỀN: đường đi màn hình và các trường cần nhập]` | ID hoặc tên duy nhất của automation; cách đọc lại cấu hình và trạng thái hoạt động |
| Bật công tắc | Thiết bị | `[CẦN ĐIỀN: cách tìm thiết bị và thao tác bật]` | Bằng chứng thiết bị nhận trạng thái bật |
| Theo dõi trạng thái | Thiết bị, khoảng theo dõi | `[CẦN ĐIỀN: nguồn trạng thái và cách đọc liên tục]` | Chuỗi trạng thái bật/tắt kèm thời điểm |
| Đọc lịch sử automation, nếu spec yêu cầu | Automation | `[CẦN ĐIỀN: UI/API/log thực tế]` | Bản ghi liên quan đúng lần kích hoạt |
| Dọn dữ liệu | Automation và thiết bị của lần chạy | `[CẦN ĐIỀN: cách xóa automation và đưa thiết bị về tắt]` | Automation đã xóa, công tắc đang tắt |

Người viết tài liệu có thể mô tả đường đi UI bằng lời hoặc cung cấp ảnh.
AI khám phá UI để chọn selector và viết flow; không tự đoán endpoint hay payload.
Nếu dùng API/event thì dẫn tài liệu giao thức, authentication, payload và mapping
trạng thái thực tế tại hàng tương ứng.

## 3. Thu bằng chứng cho bài 7 giây

- Nguồn xác nhận trạng thái: `[CẦN ĐIỀN, phù hợp mức xác nhận đã chốt trong spec]`.
- Cách nhận biết đúng thiết bị, automation và lần chạy: `[CẦN ĐIỀN]`.
- Mốc bật và mốc tắt được lấy từ đâu: `[CẦN ĐIỀN]`.
- Ý nghĩa timestamp, độ phân giải và cách so sánh nếu khác đồng hồ: `[CẦN ĐIỀN]`.
- Cách xác nhận bộ theo dõi đã sẵn sàng: `[CẦN ĐIỀN]`.
- Cách phát hiện mất kết nối hoặc thiếu dữ liệu trong lúc theo dõi: `[CẦN ĐIỀN]`.

Bắt đầu thu trước khi bật công tắc, tiếp tục thu trong lúc app thao tác,
và kết thúc sau khi đã có kết quả hoặc hết thời hạn quan sát.
Thời hạn quan sát phải được xác định sau khi chốt mốc và sai số trong spec.
Đo tại thời điểm nhận event chỉ được dùng nếu phù hợp độ chính xác yêu cầu.

## 4. Kiểm tra trước khi sinh file chạy

- Mỗi bước testcase đã có cách thực hiện và nguồn xác nhận tương ứng.
- Các hướng dẫn/flow tham chiếu đã được kiểm tra trên đúng môi trường.
- Đã phân biệt thông tin còn thiếu với khả năng runtime còn thiếu.
- Nếu thiếu bằng chứng thì ghi rõ chưa thể kết luận; không báo pass dựa trên việc chờ đủ thời gian.
- Chỉ dọn automation do lần test tạo; vẫn thực hiện dọn dữ liệu khi bài test lỗi.

Hiện mẫu chưa có thông tin môi trường thực tế, flow thao tác đã xác minh,
nguồn trạng thái và hợp đồng thời gian đã chốt. Sau khi điền, cần đối chiếu
khả năng của runner trước khi khẳng định bài test có thể chạy.
