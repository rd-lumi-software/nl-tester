# Lumi Tester MCP — kết nối và sử dụng

## 1. Kết nối đang dùng

```text
Ứng dụng AI trên máy người dùng
  → SSH/stdio → 10.10.0.203
  → MCP → Lumi Tester → API / broker / thiết bị cần test
```

MCP chạy qua SSH, không có URL HTTP để nhập vào ứng dụng.
Máy người dùng cần `ssh`, kết nối được server và có SSH key được cấp quyền.

Kiểm tra SSH trước:

```powershell
ssh -i C:/Users/wuno9/.ssh/id_ed25519 root@10.10.0.203 hostname
```

Trong ứng dụng AI, thêm MCP server **kiểu stdio**, tên `lumi-tester`, với cấu hình lệnh sau. Cách bọc cấu hình tùy ứng dụng:

```json
{
  "command": "ssh",
  "args": [
    "-T", "-o", "BatchMode=yes",
    "-i", "C:/Users/wuno9/.ssh/id_ed25519",
    "root@10.10.0.203",
    "/usr/local/bin/lumi-tester-mcp-stdio"
  ]
}
```

Máy khác thay đường dẫn key/user theo quyền được cấp. Reconnect MCP sau khi lưu cấu hình hoặc cập nhật server.
Kiểm tra danh sách tool có `get_authoring_guide`; nếu báo `Transport closed`, reconnect rồi thử lại.

## 2. Người dùng và agent làm gì, ở đâu?

```mermaid
flowchart TD
    subgraph local[Máy người dùng]
        U[Người dùng: đưa yêu cầu và review kết quả]
        A[Agent trong ứng dụng AI]
        F[Workspace: testcase tổng và flow con]
        U -->|Yêu cầu test| A
        A -->|Tạo mới hoặc tái sử dụng| F
        A -->|Báo kết quả và bằng chứng| U
    end
    subgraph remote[Server 10.10.0.203]
        M[MCP: hướng dẫn, validate, chạy, đọc kết quả]
        Y[Thư mục YAML trên server]
        R[Lumi Tester: thực thi và ghi báo cáo]
        M -->|Gọi CLI| R
        R -->|Đọc testcase và flow con| Y
    end
    F -->|Agent hoặc người dùng upload bằng SSH/SFTP| Y
    A -->|Gọi tool MCP qua SSH/stdio| M
    M -->|Hướng dẫn, lỗi kiểm tra, kết quả| A
    R -->|Thực hiện thao tác đã khai báo| T[API / broker / thiết bị cần test]
```

| Bước | Ai làm | Làm gì, ở đâu |
| --- | --- | --- |
| 1 | Người dùng | Trong chat: đưa yêu cầu tính năng, môi trường, đối tượng cần test và kết quả mong đợi. Cung cấp tài liệu API/topic/payload/auth hoặc source khi cần. |
| 2 | Agent | Qua MCP: đọc `get_authoring_guide` và `schema` để biết format và các lệnh runtime hỗ trợ. |
| 3 | Agent | Trong workspace: tìm flow có sẵn; nếu chưa có thì tạo cả testcase tổng và flow con bằng công cụ ghi file của ứng dụng AI. |
| 4 | Agent hoặc người dùng | Upload thư mục testcase lên `/srv/lumi-tester/<ten-bai-test>/` bằng SSH/SFTP. Giữ nguyên đường dẫn tương đối giữa các file. |
| 5 | Agent | Qua MCP: `validate_yaml` → `list_tests`. File được đọc và kiểm tra trên server. Sửa lỗi rồi upload lại nếu cần. |
| 6 | Agent | Khi người dùng yêu cầu thực thi: gọi `run_test`, chọn tên `run`. Lumi Tester chạy trên server. |
| 7 | Agent và người dùng | Agent đọc `run.json`/events qua MCP, báo kết quả và bằng chứng; người dùng review kết quả trong chat. |

**Đường dẫn truyền cho MCP là đường dẫn trên server**, không phải đường dẫn `D:\...` trên máy người dùng.
MCP hiện cung cấp hướng dẫn/kiểm tra/thực thi/đọc kết quả; việc ghi và upload YAML cần công cụ filesystem/SSH của agent hoặc người dùng.

## 3. File test hiện tại

```text
my-test/
├── case.yaml          # data + components + runs
└── flows/
    ├── send.yaml      # input/output + các lệnh kỹ thuật
    └── check.yaml
```

Testcase tổng sắp xếp các bước gọi flow con qua `components` và `runs`.
Binding dùng `flow` + `with`; flow con nhận `input`, có thể trả `output` cho bước sau.
Flow con dùng format `header --- commands`. Tên component/action/expect và nội dung giao tiếp do người tạo test khai báo.

Ví dụ người dùng yêu cầu trong chat:

> Tạo và chạy bài test API theo hợp đồng đính kèm. Dùng môi trường lab, kiểm tra HTTP status và nội dung trả về. Nếu chưa có flow con thì tạo mới, validate trước khi chạy.

Agent lần lượt gọi các tool sau; đây là lời gọi MCP, không phải YAML:

```text
get_authoring_guide({"topic":"overview"})
get_authoring_guide({"topic":"examples"})
schema({})
# Agent tạo file và upload trước các bước dưới.
validate_yaml({"path":"/srv/lumi-tester/my-test/case.yaml","run":"full"})
list_tests({"path":"/srv/lumi-tester/my-test/case.yaml","run":"full"})
run_test({"path":"/srv/lumi-tester/my-test/case.yaml","run":"full","output":"/srv/lumi-tester/my-test/output"})
read_report({"outputDir":"/srv/lumi-tester/my-test/output","file":"run.json"})
```

Nếu chỉ yêu cầu tạo testcase, dừng ở bước validate/list.
Skill `lumi-tester-agent` giúp agent theo đúng quy trình; không bắt buộc cài skill để kết nối MCP. Hướng dẫn authoring cũng được cung cấp qua MCP.

Protocol test cần server truy cập được API/broker. UI test cần môi trường UI và thiết bị/browser trên máy thực thi.
Giả lập được viết bằng flow và tool có sẵn hoặc dùng dịch vụ giả bên ngoài; client WSS/MQTT không tự trở thành Cloud server hay bộ giả lập hoàn chỉnh.

## 4. Cần thêm ví dụ hay có thể hỏi qua MCP?

Sau khi kết nối, người dùng hỏi trực tiếp trong chat; agent đọc hướng dẫn qua MCP rồi trả lời. Ví dụ:

- “Giải thích cách tổ chức testcase tổng và flow con.” → `get_authoring_guide`, topic `testcase` và `flow`.
- “Cho một ví dụ đầy đủ, chưa cần chạy.” → topic `examples`, có cả testcase tổng và hai flow con.
- “Hiện hỗ trợ những lệnh nào, tham số ra sao?” → topic `commands` và `schema`.

Tài liệu ngắn này chỉ cần một ví dụ bắt đầu như mục 3; các ví dụ chi tiết lấy qua MCP để theo cùng bản hướng dẫn đang được cài. Thông tin riêng của hệ thống như API, auth, topic, payload và kết quả mong đợi vẫn cần người dùng cung cấp hoặc cho agent đọc từ tài liệu/source.
