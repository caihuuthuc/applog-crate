# applog: tách id thành tag và số

## Mục đích

Thay id dạng chuỗi `"PAY-0012"` bằng hai phần: tag (chữ, chỉ khu vực trong code) và id (chỉ là số). Lọc log theo khu vực bằng tag, đánh số tiếp trong một tag mà không phải gõ lại tiền tố.

## Đã quyết

- Gọi: `applog!(error, PAY, 12, "charge failed", P1(..), P2(..))`.
- Dòng log: `ts=..., ERROR, tag=PAY, id=12, "charge failed", ...`. Log thư viện giữ nguyên `target=`.
- Tag viết không có ngoặc kép, chỉ gồm chữ in hoa, số và `_`, bắt đầu bằng chữ. Sai thì không biên dịch được.
- Id là số nguyên dương, chỉ gồm chữ số. In đúng như viết trong code: `005` in `005`.
- Duy nhất theo cặp tag và số. `PAY, 12` và `APP, 12` cùng tồn tại được.
- Không giữ kiểu cũ `"PAY-0012"`: code cũ phải sửa.
- Agent tìm trong source bằng `rg -U '\bPAY,\s*0*12\b'` để ra dòng đã ghi `tag=PAY, id=12`. Không tìm chuỗi `PAY, 12` vì rustfmt có thể tách tag và số ra hai dòng.

## Cách làm đã cân nhắc

- **In `tag=PAY, id=12` (đã chọn):** lọc theo tag hoặc số đều dễ, chuỗi trên dòng log gần với source.
- **In `id=PAY-12`:** giữ dạng dòng cũ, nhưng chuỗi trên dòng log khác source, agent phải tự đổi trước khi tìm.

## Quyết định của tôi (người viết có thể sửa)

- Kiểm tra trùng so theo giá trị số: `PAY, 5` và `PAY, 005` bị báo trùng, vì đọc log thì đó là cùng một id.
- Số không được có dấu `_`, hậu tố kiểu `5u8`, dạng hex, hay dấu âm: chỉ chữ số, để tìm trong source luôn khớp với dòng log.
- Tăng version lên `0.2.0`, vì cách gọi macro không tương thích với bản cũ.
- Cập nhật README, đoạn cho AI agent và bản thiết kế chính `2026-12-17-applog-design.md` theo cách gọi mới.

## Không làm

- Không cấp số tự động, không giới hạn danh sách tag.
- Không đổi định dạng phần sau message.
