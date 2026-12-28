# CustomTimetable

Thời khóa biểu động gọn nhẹ trên màn hình Desktop cho Windows — bấm vào nhân vật để mở/đóng thời khóa biểu ngay trên hình nền, chỉnh lịch trực tiếp bằng Excel.

![Demo CustomTimetable](docs/demo.gif)

## Tải về

> Chỉ cần tải **1 file `.exe` duy nhất** — không cần cài thêm Python hay phần mềm phụ nào khác.

**[Tải CustomTimetable_Setup_v1.0.0.exe (~21 MB)](https://github.com/GiaHuy-2546/App_CustomTimetable/raw/main/dist/CustomTimetable_Setup_v1.0.0.exe)**

*(Hỗ trợ Windows 10 / 11 64-bit)*

---

## Cài đặt & sử dụng

1. Tải và mở file **CustomTimetable_Setup_v1.0.0.exe**.
   *(Nếu Windows hiện cảnh báo SmartScreen, chọn **More info → Run anyway**.)*
2. Bấm **Install** (có thể tích chọn tạo icon Desktop hoặc tự chạy khi mở máy).
3. **Cách dùng hằng ngày:**
   - **Click chuột trái** vào nhân vật để mở hoặc thu gọn thời khóa biểu.
   - **Click chuột phải** vào widget (hoặc icon ở khay hệ thống góc phải dưới) để:
     - Chuyển nhanh giữa các trang (học kỳ) trong file Excel.
     - Mở file `TKB.xlsx` để sửa lịch học (bấm Lưu là tự cập nhật ngay).
     - Mở **Cài đặt & Tùy chỉnh** để đổi GIF nhân vật, đổi khung viền, chỉnh độ rộng cột và vị trí.
   - Bấm **`Win + D`** về màn hình chính vẫn giữ nguyên thời khóa biểu, không bị ẩn.

### Gỡ cài đặt
Vào **Windows Settings → Apps → Installed apps**, tìm **CustomTimetable** và chọn **Uninstall**.

---

## Điểm nổi bật

- **Rất nhẹ máy:** chạy nền chỉ tốn khoảng ~11–22 MB RAM, gần như không tốn CPU (tự tạm dừng hình động khi có cửa sổ khác che khuất).
- **Dễ tùy chỉnh:** đổi GIF/ảnh nhân vật, kéo thả vị trí, đổi khung viền (hoặc chọn khung màu bo góc), đổi font và độ rộng cột có xem trước trực tiếp.
- **Sửa bằng Excel quen thuộc:** có sẵn file `TKB.xlsx` mẫu (Thứ 2 → Thứ 6, sáng/chiều 5 tiết). Hỗ trợ tạo nhiều trang (HK1, HK2...) trong cùng một file và giữ nguyên màu ô, ô gộp, đường viền.

---

## Hình ảnh giao diện

![Giao diện Cài đặt CustomTimetable](docs/preview_gui.png)

![Thời khóa biểu mẫu](docs/preview_timetable.png)

> *Ghi chú: Ảnh GIF nhân vật mặc định được tạo bằng AI từ ảnh trên mạng. Bạn có thể dễ dàng thay bằng ảnh/GIF của riêng mình trong mục Cài đặt.*

---

<details>
<summary>Dành cho lập trình viên: Tự build từ mã nguồn</summary>

Yêu cầu [Rust](https://rustup.rs/) và [Inno Setup 6](https://jrsoftware.org/isinfo.php) (tùy chọn để đóng gói bộ cài).

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1
```

File đầu ra:
- `target\release\CustomTimetable.exe`
- `dist\CustomTimetable_Setup_v1.0.0.exe`

</details>
