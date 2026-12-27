# CustomTimetable — Thời khóa biểu động Desktop (Rust)

Ứng dụng **Thời khóa biểu động gắn màn hình Desktop** cho Windows, viết hoàn toàn bằng **Rust + Win32 API**, tối ưu cực nhẹ RAM và CPU, tích hợp giao diện tùy chỉnh trực quan (Live Preview) và đọc trực tiếp file Excel (`.xlsx`).

## Tải về (Windows 10 / 11 64-bit)

> **Chỉ cần tải duy nhất 1 file cài đặt `.exe` bên dưới — không cần tải kèm thư mục mã nguồn hay cài thêm Python/Excel.**

- **[Tải CustomTimetable_Setup_v1.0.0.exe (~21 MB)](https://github.com/GiaHuy-2546/App_CustomTimetable/raw/main/dist/CustomTimetable_Setup_v1.0.0.exe)**

---

## Hình ảnh minh họa

### Giao diện Cài đặt & Xem trước trực tiếp (Live Preview)
![Giao diện Cài đặt CustomTimetable](docs/preview_gui.png)

### Thời khóa biểu mẫu (render trực tiếp từ Excel + khung viền)
![Thời khóa biểu mẫu](docs/preview_timetable.png)

> **Lưu ý về tài nguyên GIF:** Các ảnh GIF nhân vật mặc định trong ứng dụng được tạo bằng AI từ hình ảnh trên mạng. Bạn có thể tự thay đổi bằng bất kỳ file `.gif`, `.png`, `.jpg` hoặc `.webp` nào trong mục **3. Nhân vật & Vị trí**.

---

## Tính năng nổi bật

- **Siêu nhẹ RAM & CPU:**
  - Chạy nền chỉ tốn khoảng **~11 MB Private RAM** (~21 MB Working Set) và **~0.3% CPU** ngay cả khi phát GIF động 234 frame (800×599).
  - **0.00% CPU** khi có cửa sổ khác (trình duyệt, game, IDE...) che khuất.
  - Cửa sổ Cài đặt chạy tiến trình riêng (`--settings`), đóng xong giải phóng hoàn toàn RAM đồ họa.
- **Gắn chặt lớp Desktop, không mất khi bấm `Win + D`:**
  - Sử dụng `UpdateLayeredWindow` (hỗ trợ nền trong suốt per-pixel, tự động xuyên chuột ở vùng trống).
  - Gắn trực tiếp vào lớp Desktop (`Progman` / `WorkerW` chứa `SHELLDLL_DefView`) nên luôn nằm dưới các ứng dụng khác và **không bị ẩn khi bấm `Win + D`**.
- **Đọc & render trực tiếp file Excel (`.xlsx`) bằng Rust:**
  - Không cần `excel2img` hay mở Excel ngầm.
  - Đi kèm sẵn file `TKB.xlsx` mẫu trống (Thứ 2 → Thứ 6, sáng 5 tiết & chiều 5 tiết). Hỗ trợ tạo nhiều Sheet trong cùng 1 file Excel và **chuyển nhanh Sheet** ngay từ menu chuột phải hoặc giao diện Cài đặt.
  - Giữ nguyên màu nền, màu theme Excel, ô gộp (merge), đường viền, chữ đậm và font tiếng Việt (`Calibri`, `Segoe UI`, `Arial`, `Tahoma`).
  - Tự động tải lại khi bạn bấm lưu (`Ctrl + S`) trong Excel.
- **Giao diện Cài đặt & Xem trước trực tiếp (Live Preview):**
  - Chỉnh độ rộng từng cột, chiều cao dòng, cỡ chữ, font chữ, độ dày viền bảng.
  - Thay đổi ảnh khung viền (JPG/PNG trong suốt) hoặc tự tạo khung màu/gradient bo góc.
  - Thay đổi GIF/PNG nhân vật cho 2 trạng thái **Đóng (ngủ/chờ)** và **Mở (hoạt động)**, kéo thả trực tiếp nhân vật trên khung Preview để đặt vị trí X/Y, chỉnh kích thước, tốc độ GIF, lật ngang, cạnh gắn (Trái/Phải), độ cao màn hình, thời gian trượt, độ mờ, Always on Top.
  - Xuất ảnh TKB hiện tại ra file `.png` chất lượng cao.

---

## Hướng dẫn cài đặt

1. Tải file **[CustomTimetable_Setup_v1.0.0.exe](https://github.com/GiaHuy-2546/App_CustomTimetable/raw/main/dist/CustomTimetable_Setup_v1.0.0.exe)**.
2. Mở file vừa tải để chạy trình cài đặt (nếu Windows SmartScreen hiện cảnh báo ứng dụng chưa ký số, chọn **More info → Run anyway**).
3. Chọn các tùy chọn mong muốn (tạo icon Desktop, **Tự động khởi động cùng Windows**) và nhấn **Install**.
4. Sau khi cài xong, ứng dụng sẽ tự chạy trên màn hình Desktop và xuất hiện biểu tượng dưới **System Tray** (khay hệ thống góc dưới bên phải).

### Hướng dẫn sử dụng nhanh

- **Click chuột trái** vào nhân vật / thời khóa biểu: trượt mở ra hoặc thu gọn lại.
- **Click chuột phải** vào widget hoặc biểu tượng ở **System Tray**:
  - **Chọn trang (Sheet):** chuyển nhanh giữa các học kỳ trong file Excel.
  - **Mở file Excel:** mở nhanh file `TKB.xlsx` để chỉnh sửa (lưu lại là widget tự cập nhật).
  - **Cài đặt & Tùy chỉnh...:** mở giao diện chỉnh cột, đổi khung viền, đổi GIF nhân vật, xem trước trực tiếp (hoặc nhấp đúp vào biểu tượng System Tray).
  - **Khởi động cùng Windows:** bật/tắt tự chạy khi mở máy.
- Dữ liệu cấu hình và tài nguyên cá nhân được lưu tại `%APPDATA%\CustomTimetable`.

### Gỡ cài đặt

- Mở **Windows Settings → Apps → Installed apps** (hoặc **Control Panel → Programs and Features**), tìm **CustomTimetable** và chọn **Uninstall** (hoặc mở shortcut **Gỡ cài đặt CustomTimetable** trong Start Menu).

---

## Tự build từ mã nguồn (Dành cho lập trình viên)

Yêu cầu:
- [Rust](https://rustup.rs/) (`stable-x86_64-pc-windows-gnu` hoặc `msvc`)
- [Inno Setup 6](https://jrsoftware.org/isinfo.php) (tùy chọn, dùng để đóng gói file `Setup.exe`)

Chạy lệnh sau trong PowerShell tại thư mục gốc dự án:

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1
```

Kết quả build:
- File thực thi: `target\release\CustomTimetable.exe`
- Bộ cài đặt Windows: `dist\CustomTimetable_Setup_v1.0.0.exe`
