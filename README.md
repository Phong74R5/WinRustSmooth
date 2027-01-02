# WinRustSmooth — Unified Rust Shell Suite for Windows 10 & 11 (x64)

Một bộ Windows Shell siêu nhẹ viết hoàn toàn bằng **Rust**, kết hợp giao diện bar/pill/glass hiện đại của **[Smooth](https://github.com/fursonek/smooth)** với bộ tiện ích hệ thống & Zero-Explorer Shell của **[WinRust](https://github.com/HuhDept/WinRust)** và bộ gõ tiếng Việt native **`rs-unikey`** — đóng gói thành **1 file `.msi` duy nhất**, cài đặt 1 chạm và hỗ trợ **tự cập nhật từ xa (GitHub Releases)**.

## Tính năng chính
- **Hỗ trợ Windows 10 (1903+) & Windows 11 (64-bit).**
- **Thanh bar & giao diện Smooth:** Topbar glass, Pill, lịch âm Việt Nam, vòng đo RAM tối ưu (`%` + `used/total GB` + `in use · free`), AI usage rings (tự nhận Antigravity `agy.exe` nếu máy có cài và tự làm mới `agy-limits.json` mỗi 5 phút).
- **Zero-Explorer Shell (Mode 2):** Khởi động thẳng bằng `rs-shell.exe` + `rust-explorer.exe --desktop` + `smooth.exe` (không cần `explorer.exe`), kèm `smooth-keyhook.exe` (Admin) để `Win` / `Alt+Tab` hoạt động cả trên cửa sổ Admin.
- **Thay thế toàn bộ công cụ Windows mặc định (không trùng lặp khi Search):**
  - File Explorer -> `rust-explorer.exe`
  - Task Manager (`Ctrl+Shift+Esc`) -> `rtaskmgr-win32.exe`
  - Notepad, Calculator, Regedit, Event Viewer, Device Manager, Disk Management, Media Player -> `wintools.exe`
  - Photo Viewer -> `photoview.exe`
  - Settings -> `rust-settings.exe`
  - NTFS Instant Search -> `rs.exe` (tùy chọn trong MSI)
- **WinRust Snip (`rs-snip.exe`, ~140 KB):** Chụp màn hình siêu tốc (~25 ms, thay thế WinUI 3 Snipping Tool chậm) ngay khi bấm `Win+Shift+S` (kéo chọn vùng / click chọn cửa sổ / toàn màn hình, tự copy vào Clipboard và lưu PNG vào `Pictures\Screenshots` để hiện Screenshot Pill của Smooth).
- **WinRust UniKey (`rs-unikey.exe`, ~170 KB):** Bộ gõ tiếng Việt native bằng Rust (Telex & VNI, bỏ dấu Mới/Cũ, tự khôi phục từ tiếng Anh, `Ctrl+Shift` / `Alt+Z`), chạy quyền Admin khi đăng nhập nên gõ được cả trên app thường lẫn cửa sổ Admin.
- **Tùy chọn gỡ Microsoft OneDrive (mặc định tắt):** Có thể tích chọn ngay trong MSI nếu không dùng OneDrive (không xóa file dữ liệu trong `%USERPROFILE%\OneDrive`).
- **Cập nhật trực tiếp trong WinRust Settings (`Win+I` -> WinRust Updates) & Start Menu:** Tự kiểm tra bản mới trên GitHub Releases (`Phong74R5/WinRustSmooth`), tải `.msi`, xác thực SHA-256 và nâng cấp đè giữ nguyên mọi cài đặt người dùng.
- **Gỡ cài đặt hoàn nguyên 100%:** Gỡ trong **Installed Apps** hoặc chạy Start Menu -> **Restore Windows Explorer** để trả về Windows Explorer và mọi công cụ mặc định.

## Cài đặt nhanh
1. Tải `WinRustSmooth-Setup-<version>-x64.msi` từ mục **Releases**.
2. Nhấp đúp file `.msi`, chọn các tính năng mong muốn (mặc định bật đầy đủ, riêng *Remove OneDrive* mặc định bỏ tích) rồi bấm **Install** và xác nhận UAC.
3. Cài im lặng bằng dòng lệnh (PowerShell Admin):
   ```powershell
   msiexec /i WinRustSmooth-Setup-1.0.21-x64.msi /qn
   # Tùy chọn thêm: REMOVE_ONEDRIVE=1 OVERWRITE_PRESETS=1
   ```

## Cấu hình Remote Update cho repo GitHub của bạn
- Khi đẩy repo này lên GitHub và push tag (ví dụ `git tag v1.0.3 && git push origin v1.0.3`), GitHub Actions (`.github/workflows/release.yml`) sẽ **tự động build, test, gắn tên repo của bạn vào `update-source.json` trong `.msi` và phát hành GitHub Release**.
- Nếu build local trên máy:
  ```powershell
  powershell -ExecutionPolicy Bypass -File .\packaging\build-msi.ps1 -Rebuild -UpdateRepo "TEN_GITHUB_CUA_BAN/WinRustSmooth"
  ```
- Hoặc sửa trực tiếp file `C:\Program Files\WinRustSmooth\update-source.json` trên máy đã cài rồi chạy Start Menu -> **Check for WinRustSmooth Updates**.

## Build từ mã nguồn (Windows 10/11 x64)
Yêu cầu: Rust (`rustup`), Visual Studio 2022 Build Tools (C++ x64 + Windows 10/11 SDK), và WiX Toolset 3.14 portable đặt tại `tools\wix314\`.
```powershell
powershell -ExecutionPolicy Bypass -File .\packaging\build-msi.ps1 -Rebuild
```

## Bản quyền & Ghi nhận
- **Smooth** (`smooth/`): GNU General Public License v3.0 ([GPL-3.0](smooth/LICENSE)) — upstream: [fursonek/smooth](https://github.com/fursonek/smooth)
- **WinRust** (`WinRust/`): MIT / Apache-2.0 ([MIT](WinRust/LICENSE-MIT), [Apache-2.0](WinRust/LICENSE-APACHE)) — upstream: [HuhDept/WinRust](https://github.com/HuhDept/WinRust)
- **rs-unikey** (`rs-unikey/`), **rs-snip** (`rs-snip/`) & **packaging** (`packaging/`): MIT
