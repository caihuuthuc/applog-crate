# Thiết kế crate `applog`

Ngày: 2026-12-17. Trạng thái: chờ duyệt.

Mục đánh dấu **(đề xuất)** là chi tiết người viết tự chọn, chưa được bàn trong trao đổi.

## Mục đích

Một crate Rust dùng chung cho nhiều dự án. Mỗi lần gọi `applog!` ghi một dòng vào file. Mỗi chỗ gọi có một cặp tag và id cố định, nên người hoặc AI agent đọc log có thể tìm cặp đó trong source và ra đúng chỗ gọi.

## Mục tiêu

- Dùng được ngay, không cần code khởi tạo.
- Đổi level khi app đang chạy, không cần restart.
- Tự sang file log mới theo thời gian và xoá file cũ.
- Gọi được trong code sync và trong `async fn` của tokio, không cần `.await`.
- Mỗi lần gọi luôn là đúng một dòng, dễ lọc và dễ parse.
- Phát hiện cặp tag và id trùng bằng `cargo test`.

## Không làm trong bản này

- Rotation theo dung lượng, nén file log cũ.
- Ghi nền: mọi dòng được ghi đồng bộ.
- Level `fatal`.
- Ghi span của `tracing`, và bắt log từ thư viện dùng crate `log`.
- Đăng lên crates.io.

## Điều phải tránh

- Log làm app panic hoặc dừng.
- Mất dữ liệu log mà không báo.
- Một lần gọi sinh ra nhiều dòng.

## Các hướng đã cân nhắc

| Hướng | Được | Mất |
|---|---|---|
| **A. Trên `tracing` (đã chọn)** | Hợp với hệ sinh thái tokio; gom được log của thư viện dùng `tracing` | Phải tự viết phần đổi level bằng file và rotation theo thời gian |
| B. Trên `flexi_logger` | Có sẵn rotation theo dung lượng và thời gian, đổi level bằng file | Không nhận trực tiếp log của `tracing` |
| C. Crate độc lập, tự ghi file | Ít dependency, có `fatal` | Phải tự viết rotation |

Người dùng chọn A. `fatal` không còn cần, nên `tracing` đáp ứng đủ các level.

## Cách gọi

```rust
use applog::applog;

applog!(info, APP, 1, "started");
applog!(error, PAY, 12, "charge failed",
    P1("retry later"), P1(3),
    P2("order_id", 981), P2("items", vec!["A1", "B2"]));
```

- `level`: `trace`, `debug`, `info`, `warn`, `error`. Level khác, kể cả `off`, là lỗi biên dịch.
- `tag`: khu vực trong code, viết không có ngoặc kép. Bắt đầu bằng chữ in hoa ASCII, sau đó chỉ gồm chữ in hoa, chữ số và `_`. Sai thì là lỗi biên dịch. Xem `2026-12-17-log-tag-design.md`.
- `id`: số lớn hơn 0, chỉ gồm chữ số, ghi vào log đúng như viết trong code. Sai thì là lỗi biên dịch. Cặp tag và id là duy nhất cho mỗi chỗ gọi.
- `msg`: giá trị có `Display`, nên dùng được cả `format!(...)`.
- `P1(value)`: giá trị có `Display`.
- `P2(key, value)`: `key` có `Display`, `value` có `serde::Serialize`.
- Số lượng `P1`/`P2` tuỳ ý, trộn thứ tự tuỳ ý. Không cần import `P1`/`P2`.
- Khi level bị tắt, `msg` và các tham số không được tính **(đề xuất)**.

## Dòng log

```text
ts=2026-12-17T14:03:22.123+07:00, ERROR, tag=PAY, id=12, "charge failed", "retry later", 3, {"order_id":981}, {"items":["A1","B2"]}
```

- Các phần cách nhau bằng `, `. Thứ tự cố định: `ts`, level viết hoa, `tag`, `id`, `msg`, rồi `P1`/`P2` theo đúng thứ tự gọi.
- `ts`: giờ địa phương của máy, đến ms, kèm múi giờ. Lấy ngay trước khi ghi, trong lúc giữ khoá ghi.
- Phần sau `id`, khi bọc trong `[` `]`, luôn là một mảng JSON hợp lệ. Nhờ vậy parse được bằng thư viện JSON có sẵn.
- Kết thúc bằng `\n`, mã hoá UTF-8. Chữ tiếng Việt giữ nguyên.

**Giá trị**

- `msg`: chuỗi JSON, luôn có dấu nháy.
- `P1`: số hợp lệ theo JSON và `true`/`false` ghi trần; còn lại là chuỗi JSON.
- `P2`: mỗi `P2` là một object JSON riêng có đúng một key. Giá trị giữ kiểu và cấu trúc lồng nhau. Key không bị đổi tên, kể cả khi hai `P2` trùng key: `{"order_id":981}, {"order_id":982}`.
- Chuỗi được escape theo JSON, nên xuống dòng thành `\n`. U+0085, U+2028 và U+2029 cũng được escape, vì một số công cụ coi chúng là xuống dòng.
- `P2` không serialize được thì giá trị là chuỗi `<serialize error: ...>`, không panic **(đề xuất)**.

**Log của thư viện khác**

```text
ts=2026-12-17T14:03:22.123+07:00, WARN, target=hyper::client, "connection closed", {"retries":3}
```

- `target=` thay cho `tag=` và `id=`, cho biết module đã ghi dòng đó. Khoảng trắng, dấu phẩy và ký tự điều khiển trong `target` đổi thành `_`.
- Mỗi field còn lại là một object riêng như `P2`. Không có message thì `msg` là `""`.

**Giới hạn:** `P1("3")` và `P1(3)` ghi ra giống nhau, vì `P1` chỉ có dạng chữ. Cần phân biệt kiểu thì dùng `P2`.

## Cấu hình

File `applog.conf` trong thư mục làm việc của app:

```text
# trace | debug | info | warn | error | off
level=debug
# level cho log của thư viện khác
lib_level=warn
file=logs/app.log
# daily | hourly
rotation=daily
# số file log giữ lại, 0 là giữ tất cả
keep=14
```

- Không có file hoặc thiếu key thì dùng mặc định: `level=info`, `lib_level=warn`, `file=logs/app.log`, `rotation=daily`, `keep=14` **(đề xuất)**.
- Level được ghi khi từ mức đã chọn trở lên: `trace < debug < info < warn < error`. `off` tắt hết.
- `lib_level` tách riêng vì thư viện như `hyper` ghi rất nhiều ở mức `debug` **(đề xuất)**.
- Bỏ qua dòng trống, dòng bắt đầu bằng `#`, khoảng trắng hai đầu, và BOM. Level không phân biệt hoa thường **(đề xuất)**.
- Đường dẫn của `applog.conf` và `file` được tính theo thư mục làm việc lúc khởi tạo, rồi giữ nguyên.

**Nạp lại**

- `level` và `lib_level` đổi được khi app đang chạy. `file`, `rotation`, `keep` cần restart.
- Khi có log mới, kể cả log bị tắt, nếu đã qua 1 giây từ lần kiểm tra trước thì đọc lại `applog.conf` trước khi xét level. Không có thread nền.
- File được tạo sau khi app chạy cũng được nhận.
- Key bị xoá khỏi file thì về mặc định. File bị xoá, file rỗng, hoặc giá trị sai thì giữ level hiện tại. Lúc khởi động, giá trị sai thì dùng mặc định.
- Giá trị sai, key lạ, hoặc file không đọc được thì báo ra stderr, một lần cho mỗi nội dung hoặc lỗi mới.

## Khởi tạo

- Lần gọi `applog!` đầu tiên tự cài subscriber của `applog` làm subscriber chung của app, nếu app chưa có subscriber chung.
- Gọi `applog::init()` ở đầu `main` nếu muốn có log của thư viện từ lúc app khởi động. Gọi nhiều lần không sao.
- App đã có subscriber riêng thì thêm `applog::layer()` vào subscriber đó. Bộ lọc level chỉ áp dụng cho layer này, không chặn các layer khác của app.
- App đã có subscriber riêng mà không thêm `applog::layer()` thì log không vào file. `applog` báo việc này ra stderr một lần. Subscriber chỉ cài cho một thread (`set_default`) cũng được kiểm tra như vậy.

## Ghi file và rotation

- `file=logs/app.log` tạo ra `logs/app.2026-12-17.log`; `hourly` tạo ra `logs/app.2026-12-17-14.log`. Thư mục cha được tự tạo.
- Ngày giờ trong tên file theo giờ địa phương, cùng thời điểm với `ts` của dòng log.
- `applog` tự mở file và tự xoá file cũ. Không dùng `tracing-appender`: nó chỉ tính giờ UTC, xoá thừa một file khi restart trong ngày, xoá cả file có tên gần giống, và có thể panic khi stderr đã đóng.
- Lúc mở file, file cũ nhất bị xoá để còn tối đa `keep` file. Chỉ tính file có tên đúng mẫu `app.<ngày>.log`, và không bao giờ xoá file đang ghi.
- Mỗi giây có ghi log, file được mở lại một lần, nên file bị xoá hoặc bị thay chỉ làm mất tối đa khoảng 1 giây log. File còn đó mà không mở lại được thì ghi tiếp vào file đang mở, báo một lần, và ghi thêm mỗi dòng ra stderr.
- File kết thúc bằng một dòng dở thì thêm xuống dòng trước khi ghi tiếp.
- Rotation không giới hạn dung lượng: một ngày ghi nhiều thì file của ngày đó vẫn lớn.
- Dòng log được ghép xong trước, rồi ghi một lần dưới khoá. Nhiều thread không trộn dòng của nhau.
- Ghi đồng bộ, không có buffer trong app: dòng đã ghi không mất khi app crash. Mất điện thì không đảm bảo. Đổi lại, thread của tokio phải chờ lần ghi đó.
- Tham số được chuyển thành chuỗi trước khi gửi vào `tracing` và trước khi lấy khoá, nên `Display` hoặc `Serialize` có gọi `applog!` cũng không treo, không mất dòng.
- Không mở hoặc không ghi được file thì in dòng log ra stderr, và thử mở lại sau 1 giây **(đề xuất)**. App vẫn chạy tiếp.

## Kiểm tra cặp tag và id trùng

```rust
#[test]
fn log_ids_are_unique() {
    applog::assert_unique_ids("src");
}
```

- Quét đệ quy các file `.rs`, bỏ qua thư mục build (`target` nằm cạnh `Cargo.toml`, hoặc có file `CACHEDIR.TAG`) và thư mục ẩn.
- Bỏ qua lời gọi nằm trong comment và chuỗi.
- Có cặp tag và id trùng thì test fail và liệt kê từng cặp kèm `file:dòng`. Số 0 ở đầu không tính: `PAY, 5` và `PAY, 005` là trùng.
- Không đọc được thư mục hoặc file thì test fail.
- Project nhiều crate thì truyền thư mục gốc chung.
- Giới hạn: không thấy tag và id truyền qua một macro khác bọc `applog!`.

## Vị trí và dependency

- Nằm ở thư mục gốc của repo `D:\GitHub\applog-crate` (remote `https://github.com/caihuuthuc/applog-crate.git`). Tên package là `applog`, edition 2024, `publish = false`.
- Dependency: `tracing`, `tracing-subscriber`, `serde`, `serde_json`, `chrono`. Project dùng `applog` không phải tự thêm `tracing`. Phần quét source tự viết, không thêm dependency.
- Project khác dùng `applog = { git = "https://github.com/caihuuthuc/applog-crate.git" }`, hoặc `path` trỏ tới thư mục trên.

## Tài liệu cho AI agent

`README.md` gồm cách gọi, cấu hình, quy tắc của dòng log, và một đoạn ngắn để dán vào `AGENTS.md`/`CLAUDE.md` của project dùng crate: log nằm ở đâu, tìm cặp tag và id trong source thế nào, đặt id mới ra sao.

## Điều kiện hoàn thành

Test tự động chứng minh được:

1. Ví dụ trong mục "Dòng log" ra đúng như mẫu, trừ giá trị `ts`.
2. Xuống dòng, dấu nháy, tiếng Việt và `P2` trùng key theo đúng quy tắc; phần sau `id` parse được thành mảng JSON.
3. Tham số không được tính khi level bị tắt.
4. Sửa `applog.conf` từ `info` sang `debug` khi app đang chạy thì `debug` được ghi sau tối đa 1 giây. Level sai và xoá file đều giữ level cũ.
5. Nhiều thread cùng ghi: đủ số dòng, không dòng nào bị trộn.
6. Rotation tạo tên file đúng mẫu và `keep` được áp dụng.
7. Log của thư viện qua `tracing` có `target`, không có `tag` và `id`, và theo `lib_level`.
8. `applog::layer()` chạy cùng layer khác mà không chặn layer đó; app có subscriber riêng nhưng thiếu layer thì có cảnh báo.
9. Gọi được từ nhiều task tokio (tokio chỉ là dev-dependency).
10. Không ghi được file thì app không panic và dòng log ra stderr.
11. `assert_unique_ids` báo đúng vị trí cặp tag và id trùng, và bỏ qua comment, chuỗi.

## Để người triển khai quyết định

Chia module, cấu trúc bên trong macro, kiểu khoá và atomic, cách viết bộ quét source.
