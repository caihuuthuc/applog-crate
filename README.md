# applog

Ghi log ra file, mỗi lần gọi một dòng. Mỗi chỗ gọi có một id cố định, nên từ một dòng log tìm ngược ra được đúng dòng code.

## Cài đặt

```toml
[dependencies]
applog = { git = "https://github.com/caihuuthuc/applog-crate.git" }
# hoặc: applog = { path = "D:/GitHub/applog-crate" }
```

App không cần tự thêm `tracing` hay `tracing-subscriber`, và không cần code khởi tạo.

## Cách gọi

```rust
use applog::applog;

applog!(info, "APP-0001", "started");
applog!(error, "PAY-0012", "charge failed",
    P1("retry later"), P1(3),
    P2("order_id", 981), P2("items", vec!["A1", "B2"]));
```

- **Level:** `trace`, `debug`, `info`, `warn`, `error`.
- **Id:** chuỗi viết trực tiếp, chỉ gồm chữ cái không dấu, chữ số, `-`, `_`, `.`. Nên theo dạng `KHUVUC-0001`.
- **`P1(value)`:** ghi một giá trị, cần `Display`.
- **`P2(key, value)`:** ghi `{"key":value}`, `value` cần `serde::Serialize`.
- Số lượng và thứ tự `P1`/`P2` tuỳ ý, không cần import.
- Khi level bị tắt, `msg` và các tham số không được tính.

Gọi được trong `async fn`, không cần `.await`. Mỗi dòng được ghi xong xuống file rồi code mới chạy tiếp, nên không mất các dòng cuối khi app crash.

Gọi `applog::init()` ở đầu `main` nếu muốn có log của thư viện từ lúc app khởi động.

## Cấu hình: `applog.conf`

Đặt trong thư mục làm việc của app. Không có file thì dùng các giá trị mặc định sau:

```text
# trace | debug | info | warn | error | off
level=info
# level cho log của thư viện khác
lib_level=warn
file=logs/app.log
# daily | hourly
rotation=daily
# số file log giữ lại, 0 là giữ tất cả
keep=14
```

- `level` và `lib_level` có hiệu lực sau khoảng 1 giây, không cần restart. Các key khác cần restart.
- File lưu dạng UTF-8. Giá trị sai bị bỏ qua và báo ra stderr.
- App mở từ shortcut có thể chạy ở thư mục khác. Khi đó hãy đặt "Start in" cho shortcut.

## Dòng log

```text
ts=2026-12-17T14:03:22.123+07:00, ERROR, id=PAY-0012, "charge failed", "retry later", 3, {"order_id":981}, {"items":["A1","B2"]}
```

- Thứ tự: giờ địa phương, level, id, `msg`, rồi `P1`/`P2` theo đúng thứ tự gọi.
- Phần sau `id=..., ` bọc trong `[` `]` là một mảng JSON hợp lệ.
- `P1` là số hoặc `true`/`false` thì không có dấu nháy. `P1("3")` và `P1(3)` ghi ra giống nhau; cần phân biệt thì dùng `P2`.
- Log của thư viện dùng `tracing` có `target` thay cho `id`:

```text
ts=2026-12-17T14:03:22.123+07:00, WARN, target=hyper::client, "connection closed", {"retries":3}
```

## Rotation

- `file=logs/app.log` tạo ra `logs/app.2026-12-17.log`, hoặc `logs/app.2026-12-17-14.log` với `hourly`.
- Ngày giờ trong tên file theo **UTC**. Ở Việt Nam, `daily` sang file mới lúc 07:00 sáng.
- Không giới hạn dung lượng của một file.
- **Mỗi app nên có thư mục log riêng.** Khi quá `keep` file, các file cũ nhất có tên bắt đầu bằng `app` và kết thúc bằng `log` trong thư mục đó bị xoá, kể cả file không do applog tạo.

## App đã có subscriber `tracing` riêng

Thêm `applog::layer()` và cài subscriber đó trước lần gọi `applog!` đầu tiên:

```rust
let subscriber = tracing_subscriber::registry().with(applog::layer());
tracing::subscriber::set_global_default(subscriber).unwrap();
```

Các layer khác của app vẫn nhận đủ log của thư viện. Riêng dòng `applog!` bị tắt bởi `level` thì không tới layer nào.

## Kiểm tra id trùng

Thêm vào project dùng crate, rồi chạy `cargo test`:

```rust
#[test]
fn log_ids_are_unique() {
    applog::assert_unique_ids("src");
}
```

Project nhiều crate thì truyền thư mục gốc chung. Id truyền qua một macro khác bọc `applog!` thì không được kiểm tra.

## Cho AI agent

Dán đoạn này vào `AGENTS.md` hoặc `CLAUDE.md` của project dùng crate:

```markdown
## Log
- File log: `logs/app.<ngày UTC>.log`, mỗi dòng một sự kiện:
  `ts=<giờ địa phương>, LEVEL, id=<id>, "msg", <P1 hoặc {"key":value}>, ...`
- Phần sau `id=<id>, ` bọc trong `[ ]` là một mảng JSON.
- `id` là duy nhất cho từng chỗ gọi. Từ một dòng log, tìm chuỗi id trong source để ra đúng chỗ gọi.
- Dòng có `target` thay cho `id` là log của thư viện.
- Cần chi tiết hơn: đặt `level=debug` trong `applog.conf`, có hiệu lực sau khoảng 1 giây, không cần restart.
- Thêm log: `applog!(level, "KHUVUC-0001", "msg", P1(value), P2("key", value))`, dùng id mới chưa có trong source. `cargo test` báo id trùng.
```
