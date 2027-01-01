#![windows_subsystem = "windows"]
//! rs-snip: instant (~25ms) native Win32 Rust screenshot overlay for WinRustSmooth.
//! Supports Region drag, Window hover-click, and Fullscreen capture across multi-monitor DPI setups.
//! Copies directly to Clipboard (CF_DIB) and saves PNG to `%USERPROFILE%\Pictures\Screenshots\`.

use std::cell::RefCell;
use std::mem::size_of;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SYSTEMTIME, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CAPTUREBLT, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER,
    DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint, FW_SEMIBOLD, GetDC,
    GetMonitorInfoW, HBITMAP, HDC, HFONT, HMONITOR, InvalidateRect, MONITOR_DEFAULTTOPRIMARY,
    MONITORINFO, MonitorFromPoint, PAINTSTRUCT, PS_SOLID, ReleaseDC, RoundRect, SRCCOPY,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromScan0, GdipDisposeImage, GdipSaveImageToFile, GdiplusShutdown,
    GdiplusStartup, GdiplusStartupInput,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, GetCursorPos,
    GetMessageW, GetSystemMetrics, GetWindowLongW, GetWindowRect, GWL_EXSTYLE, IDC_ARROW,
    IDC_CROSS, IsIconic, IsWindowVisible, LoadCursorW, MSG, PostQuitMessage, RegisterClassW,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOW,
    SetCursor, SetForegroundWindow, ShowWindow, TranslateMessage, WM_DESTROY, WM_ERASEBKGND,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONDOWN,
    WM_SETCURSOR, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

const CF_DIB: u32 = 8;
const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;
const PNG_CLSID: GUID = GUID {
    data1: 0x557C_F406,
    data2: 0x1A04,
    data3: 0x11D3,
    data4: [0x9A, 0x73, 0x00, 0x00, 0xF8, 0x1E, 0xF3, 0x2E],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Region,
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BoxRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl BoxRect {
    fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }
    fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }
    fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    fn to_win(self) -> RECT {
        RECT {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

fn normalize_drag(ax: i32, ay: i32, bx: i32, by: i32, max_w: i32, max_h: i32) -> BoxRect {
    BoxRect {
        left: ax.min(bx).clamp(0, max_w),
        top: ay.min(by).clamp(0, max_h),
        right: ax.max(bx).clamp(0, max_w),
        bottom: ay.max(by).clamp(0, max_h),
    }
}

fn hit_window(windows: &[BoxRect], x: i32, y: i32) -> Option<BoxRect> {
    windows.iter().copied().find(|r| r.contains(x, y))
}

fn dim_bgra_pixels(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        d[0] = ((s[0] as u16 * 122) >> 8) as u8;
        d[1] = ((s[1] as u16 * 122) >> 8) as u8;
        d[2] = ((s[2] as u16 * 122) >> 8) as u8;
        d[3] = 255;
    }
}

#[derive(Clone, Copy)]
struct ToolbarButton {
    rect: BoxRect,
    label: &'static str,
    kind: BtnKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnKind {
    Region,
    Window,
    Fullscreen,
    Cancel,
}

struct SnipState {
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    primary_rect: BoxRect, // relative to (vx, vy)
    orig_dc: HDC,
    orig_bmp: HBITMAP,
    orig_pixels: Vec<u8>,
    dim_dc: HDC,
    dim_bmp: HBITMAP,
    back_dc: HDC,
    back_bmp: HBITMAP,
    font: HFONT,
    mode: Mode,
    dragging: bool,
    start_x: i32,
    start_y: i32,
    cur_x: i32,
    cur_y: i32,
    windows: Vec<BoxRect>, // Z-ordered, relative to (vx, vy)
    hover_win: Option<BoxRect>,
    toolbar_rect: BoxRect,
    buttons: [ToolbarButton; 4],
    hover_btn: Option<usize>,
    result_rect: Option<BoxRect>,
}

thread_local! {
    static STATE: RefCell<Option<SnipState>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn build_toolbar(primary: BoxRect) -> (BoxRect, [ToolbarButton; 4]) {
    let bw = [118, 100, 128, 86];
    let gap = 6;
    let pad_x = 10;
    let pad_y = 8;
    let bh = 34;
    let total_w: i32 = bw.iter().sum::<i32>() + gap * 3 + pad_x * 2;
    let total_h = bh + pad_y * 2;
    let left = primary.left + (primary.width() - total_w) / 2;
    let top = primary.top + 18;
    let bar = BoxRect {
        left,
        top,
        right: left + total_w,
        bottom: top + total_h,
    };

    let mut x = left + pad_x;
    let y = top + pad_y;
    let mut mk = |w: i32, label: &'static str, kind: BtnKind| {
        let r = BoxRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + bh,
        };
        x += w + gap;
        ToolbarButton { rect: r, label, kind }
    };
    let btns = [
        mk(bw[0], "Vùng chọn (1)", BtnKind::Region),
        mk(bw[1], "Cửa sổ (2)", BtnKind::Window),
        mk(bw[2], "Toàn màn (3)", BtnKind::Fullscreen),
        mk(bw[3], "Hủy (Esc)", BtnKind::Cancel),
    ];
    (bar, btns)
}

unsafe fn enumerate_visible_windows(vx: i32, vy: i32, vw: i32, vh: i32) -> Vec<BoxRect> {
    struct Ctx {
        vx: i32,
        vy: i32,
        vw: i32,
        vh: i32,
        out: Vec<BoxRect>,
    }
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
                return 1;
            }
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW) != 0 {
                return 1;
            }
            let mut cloaked: u32 = 0;
            if DwmGetWindowAttribute(
                h,
                DWMWA_CLOAKED as u32,
                &mut cloaked as *mut _ as *mut _,
                size_of::<u32>() as u32,
            ) == 0
                && cloaked != 0
            {
                return 1;
            }
            let mut rc: RECT = std::mem::zeroed();
            if DwmGetWindowAttribute(
                h,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                &mut rc as *mut _ as *mut _,
                size_of::<RECT>() as u32,
            ) != 0
                && GetWindowRect(h, &mut rc) == 0
            {
                return 1;
            }
            let ctx = &mut *(lp as *mut Ctx);
            let r = BoxRect {
                left: (rc.left - ctx.vx).clamp(0, ctx.vw),
                top: (rc.top - ctx.vy).clamp(0, ctx.vh),
                right: (rc.right - ctx.vx).clamp(0, ctx.vw),
                bottom: (rc.bottom - ctx.vy).clamp(0, ctx.vh),
            };
            if r.width() >= 40 && r.height() >= 40 && !(r.width() == ctx.vw && r.height() == ctx.vh)
            {
                ctx.out.push(r);
            }
            1
        }
    }
    let mut ctx = Ctx {
        vx,
        vy,
        vw,
        vh,
        out: Vec::with_capacity(32),
    };
    unsafe {
        EnumWindows(Some(cb), &mut ctx as *mut _ as isize);
    }
    ctx.out
}

unsafe fn create_topdown_dib(screen_dc: HDC, w: i32, h: i32) -> (HDC, HBITMAP, *mut u8) {
    unsafe {
        let dc = CreateCompatibleDC(screen_dc);
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down BGRA
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        SelectObject(dc, bmp as _);
        (dc, bmp, bits as *mut u8)
    }
}

fn active_selection(st: &SnipState) -> Option<BoxRect> {
    match st.mode {
        Mode::Region if st.dragging => {
            let r = normalize_drag(st.start_x, st.start_y, st.cur_x, st.cur_y, st.vw, st.vh);
            (r.width() >= 2 && r.height() >= 2).then_some(r)
        }
        Mode::Window => st.hover_win,
        _ => None,
    }
}

unsafe fn paint_overlay(hwnd: HWND, st: &SnipState) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);

        // 1. Blit pre-darkened desktop to offscreen back buffer
        BitBlt(st.back_dc, 0, 0, st.vw, st.vh, st.dim_dc, 0, 0, SRCCOPY);

        // 2. Cut out bright original selection + crisp accent border + WxH badge
        if let Some(sel) = active_selection(st) {
            BitBlt(
                st.back_dc,
                sel.left,
                sel.top,
                sel.width(),
                sel.height(),
                st.orig_dc,
                sel.left,
                sel.top,
                SRCCOPY,
            );
            let pen = CreatePen(PS_SOLID, 2, 0x00F6_823B); // BGR: crisp blue #3B82F6
            let null_brush = windows_sys::Win32::Graphics::Gdi::GetStockObject(5); // NULL_BRUSH
            let old_p = SelectObject(st.back_dc, pen as _);
            let old_b = SelectObject(st.back_dc, null_brush);
            windows_sys::Win32::Graphics::Gdi::Rectangle(
                st.back_dc,
                sel.left,
                sel.top,
                sel.right,
                sel.bottom,
            );
            SelectObject(st.back_dc, old_p);
            SelectObject(st.back_dc, old_b);
            DeleteObject(pen as _);

            // Size badge
            let badge_txt = format!("{} × {}", sel.width(), sel.height());
            let bw = 88;
            let bh = 24;
            let bx = sel.left.clamp(8, (st.vw - bw - 8).max(8));
            let by = if sel.top >= bh + 10 {
                sel.top - bh - 6
            } else {
                sel.top + 8
            };
            let brc = BoxRect {
                left: bx,
                top: by,
                right: bx + bw,
                bottom: by + bh,
            };
            let bg = CreateSolidBrush(0x0022_1F1E);
            let bp = CreatePen(PS_SOLID, 1, 0x0052_4D4A);
            let op = SelectObject(st.back_dc, bp as _);
            let ob = SelectObject(st.back_dc, bg as _);
            RoundRect(st.back_dc, brc.left, brc.top, brc.right, brc.bottom, 8, 8);
            SelectObject(st.back_dc, op);
            SelectObject(st.back_dc, ob);
            DeleteObject(bg as _);
            DeleteObject(bp as _);

            let of = SelectObject(st.back_dc, st.font as _);
            SetBkMode(st.back_dc, TRANSPARENT as i32);
            SetTextColor(st.back_dc, 0x00FF_FFFF);
            let mut wr = brc.to_win();
            let wtxt = wide(&badge_txt);
            DrawTextW(
                st.back_dc,
                wtxt.as_ptr(),
                -1,
                &mut wr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            SelectObject(st.back_dc, of);
        }

        // 3. Draw top floating mode toolbar (hidden while actively dragging a region)
        if !st.dragging {
            let bar_bg = CreateSolidBrush(0x0020_1E1D);
            let bar_pen = CreatePen(PS_SOLID, 1, 0x004B_4644);
            let op = SelectObject(st.back_dc, bar_pen as _);
            let ob = SelectObject(st.back_dc, bar_bg as _);
            RoundRect(
                st.back_dc,
                st.toolbar_rect.left,
                st.toolbar_rect.top,
                st.toolbar_rect.right,
                st.toolbar_rect.bottom,
                14,
                14,
            );
            SelectObject(st.back_dc, op);
            SelectObject(st.back_dc, ob);
            DeleteObject(bar_bg as _);
            DeleteObject(bar_pen as _);

            let of = SelectObject(st.back_dc, st.font as _);
            SetBkMode(st.back_dc, TRANSPARENT as i32);
            for (idx, b) in st.buttons.iter().enumerate() {
                let active = matches!(
                    (b.kind, st.mode),
                    (BtnKind::Region, Mode::Region) | (BtnKind::Window, Mode::Window)
                );
                let hovered = st.hover_btn == Some(idx);
                let fill_rgb = if active {
                    0x00EB_6325 // BGR: #2563EB
                } else if b.kind == BtnKind::Cancel && hovered {
                    0x003B_3BD9 // BGR: #D93B3B
                } else if hovered {
                    0x003D_3937
                } else {
                    0x002B_2826
                };
                let br = CreateSolidBrush(fill_rgb);
                let pn = CreatePen(PS_SOLID, 1, fill_rgb);
                let op2 = SelectObject(st.back_dc, pn as _);
                let ob2 = SelectObject(st.back_dc, br as _);
                RoundRect(
                    st.back_dc,
                    b.rect.left,
                    b.rect.top,
                    b.rect.right,
                    b.rect.bottom,
                    9,
                    9,
                );
                SelectObject(st.back_dc, op2);
                SelectObject(st.back_dc, ob2);
                DeleteObject(br as _);
                DeleteObject(pn as _);

                SetTextColor(st.back_dc, 0x00FF_FFFF);
                let mut wr = b.rect.to_win();
                let txt = wide(b.label);
                DrawTextW(
                    st.back_dc,
                    txt.as_ptr(),
                    -1,
                    &mut wr,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }
            SelectObject(st.back_dc, of);
        }

        // 4. Present double buffer atomically
        BitBlt(hdc, 0, 0, st.vw, st.vh, st.back_dc, 0, 0, SRCCOPY);
        EndPaint(hwnd, &ps);
    }
}

fn monitor_rect_at_cursor(vx: i32, vy: i32, vw: i32, vh: i32) -> BoxRect {
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);
        let hmon: HMONITOR = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) != 0 {
            BoxRect {
                left: (mi.rcMonitor.left - vx).clamp(0, vw),
                top: (mi.rcMonitor.top - vy).clamp(0, vh),
                right: (mi.rcMonitor.right - vx).clamp(0, vw),
                bottom: (mi.rcMonitor.bottom - vy).clamp(0, vh),
            }
        } else {
            BoxRect {
                left: 0,
                top: 0,
                right: vw,
                bottom: vh,
            }
        }
    }
}

/// Copies the cropped region `(sel)` to Clipboard as `CF_DIB` and saves PNG to `%USERPROFILE%\Pictures\Screenshots\`.
fn export_capture(src_pixels: &[u8], full_w: i32, sel: BoxRect) {
    let w = sel.width() as usize;
    let h = sel.height() as usize;
    if w == 0 || h == 0 {
        return;
    }

    // 1. Copy to Windows Clipboard as bottom-up 32-bit CF_DIB (instant Ctrl+V everywhere)
    let row_bytes = w * 4;
    let dib_size = size_of::<BITMAPINFOHEADER>() + row_bytes * h;
    unsafe {
        if OpenClipboard(null_mut()) != 0 {
            EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, dib_size);
            if !hmem.is_null() {
                let ptr = GlobalLock(hmem) as *mut u8;
                if !ptr.is_null() {
                    let hdr = BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w as i32,
                        biHeight: h as i32, // positive = bottom-up DIB for max app compatibility
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        biSizeImage: (row_bytes * h) as u32,
                        ..std::mem::zeroed()
                    };
                    std::ptr::copy_nonoverlapping(
                        &hdr as *const _ as *const u8,
                        ptr,
                        size_of::<BITMAPINFOHEADER>(),
                    );
                    let dst_pixels = ptr.add(size_of::<BITMAPINFOHEADER>());
                    for y in 0..h {
                        let src_y = sel.top as usize + (h - 1 - y);
                        let src_off = (src_y * full_w as usize + sel.left as usize) * 4;
                        let dst_off = y * row_bytes;
                        std::ptr::copy_nonoverlapping(
                            src_pixels.as_ptr().add(src_off),
                            dst_pixels.add(dst_off),
                            row_bytes,
                        );
                    }
                    GlobalUnlock(hmem);
                    SetClipboardData(CF_DIB, hmem as _);
                }
            }
            CloseClipboard();
        }
    }

    // 2. Save PNG to %USERPROFILE%\Pictures\Screenshots\ (triggers Smooth's Screenshot Pill!)
    let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return;
    };
    let shot_dir = profile.join("Pictures").join("Screenshots");
    if std::fs::create_dir_all(&shot_dir).is_err() {
        return;
    }
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let file = shot_dir.join(format!(
        "Screenshot_{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}.png",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
    ));

    // Build contiguous top-down BGRA buffer with alpha=255 for GDI+ PNG encoder
    let mut topdown = vec![0u8; row_bytes * h];
    for y in 0..h {
        let src_y = sel.top as usize + y;
        let src_off = (src_y * full_w as usize + sel.left as usize) * 4;
        let dst_off = y * row_bytes;
        topdown[dst_off..dst_off + row_bytes]
            .copy_from_slice(&src_pixels[src_off..src_off + row_bytes]);
        for px in topdown[dst_off..dst_off + row_bytes].chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    unsafe {
        let mut token: usize = 0;
        let mut input: GdiplusStartupInput = std::mem::zeroed();
        input.GdiplusVersion = 1;
        if GdiplusStartup(&mut token, &input, null_mut()) == 0 {
            let mut bmp = null_mut();
            if GdipCreateBitmapFromScan0(
                w as i32,
                h as i32,
                row_bytes as i32,
                PIXEL_FORMAT_32BPP_ARGB,
                topdown.as_mut_ptr(),
                &mut bmp,
            ) == 0
                && !bmp.is_null()
            {
                let wpath = wide(&file.to_string_lossy());
                GdipSaveImageToFile(bmp as _, wpath.as_ptr(), &PNG_CLSID, null());
                GdipDisposeImage(bmp as _);
            }
            GdiplusShutdown(token);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_SETCURSOR => {
            let over_toolbar = STATE.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .is_some_and(|st| !st.dragging && st.toolbar_rect.contains(st.cur_x, st.cur_y))
            });
            let cur = if over_toolbar { IDC_ARROW } else { IDC_CROSS };
            unsafe { SetCursor(LoadCursorW(null_mut(), cur)) };
            1
        }
        WM_PAINT => {
            STATE.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    unsafe { paint_overlay(hwnd, st) };
                }
            });
            0
        }
        WM_KEYDOWN => {
            let vk = wparam as u16;
            let mut close = false;
            STATE.with(|cell| {
                let mut g = cell.borrow_mut();
                let Some(st) = g.as_mut() else { return };
                match vk {
                    x if x == VK_ESCAPE => close = true,
                    0x31 => {
                        st.mode = Mode::Region;
                        st.dragging = false;
                    }
                    0x32 => {
                        st.mode = Mode::Window;
                        st.dragging = false;
                        st.hover_win = hit_window(&st.windows, st.cur_x, st.cur_y);
                    }
                    0x33 => {
                        st.result_rect = Some(monitor_rect_at_cursor(st.vx, st.vy, st.vw, st.vh));
                        close = true;
                    }
                    x if x == VK_RETURN => {
                        st.result_rect = active_selection(st)
                            .or_else(|| Some(monitor_rect_at_cursor(st.vx, st.vy, st.vw, st.vh)));
                        close = true;
                    }
                    _ => return,
                }
            });
            if close {
                unsafe { DestroyWindow(hwnd) };
            } else {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_RBUTTONDOWN => {
            unsafe { DestroyWindow(hwnd) };
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut redraw = false;
            STATE.with(|cell| {
                let mut g = cell.borrow_mut();
                let Some(st) = g.as_mut() else { return };
                st.cur_x = x;
                st.cur_y = y;
                if st.dragging {
                    redraw = true;
                } else {
                    let prev_btn = st.hover_btn;
                    st.hover_btn = st.buttons.iter().position(|b| b.rect.contains(x, y));
                    if st.hover_btn != prev_btn {
                        redraw = true;
                    }
                    if st.mode == Mode::Window {
                        let prev_w = st.hover_win;
                        st.hover_win = if st.toolbar_rect.contains(x, y) {
                            None
                        } else {
                            hit_window(&st.windows, x, y)
                        };
                        if st.hover_win != prev_w {
                            redraw = true;
                        }
                    }
                }
            });
            if redraw {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut close = false;
            let mut capture_mouse = false;
            STATE.with(|cell| {
                let mut g = cell.borrow_mut();
                let Some(st) = g.as_mut() else { return };
                st.cur_x = x;
                st.cur_y = y;
                // Check toolbar button click first
                if let Some(btn) = st.buttons.iter().find(|b| b.rect.contains(x, y)).copied() {
                    match btn.kind {
                        BtnKind::Region => {
                            st.mode = Mode::Region;
                            st.dragging = false;
                        }
                        BtnKind::Window => {
                            st.mode = Mode::Window;
                            st.dragging = false;
                        }
                        BtnKind::Fullscreen => {
                            st.result_rect = Some(monitor_rect_at_cursor(st.vx, st.vy, st.vw, st.vh));
                            close = true;
                        }
                        BtnKind::Cancel => {
                            close = true;
                        }
                    }
                    return;
                }
                match st.mode {
                    Mode::Region => {
                        st.dragging = true;
                        st.start_x = x;
                        st.start_y = y;
                        capture_mouse = true;
                    }
                    Mode::Window => {
                        if let Some(r) = hit_window(&st.windows, x, y) {
                            st.result_rect = Some(r);
                            close = true;
                        }
                    }
                }
            });
            if capture_mouse {
                unsafe { SetCapture(hwnd) };
            }
            if close {
                unsafe { DestroyWindow(hwnd) };
            } else {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut close = false;
            STATE.with(|cell| {
                let mut g = cell.borrow_mut();
                let Some(st) = g.as_mut() else { return };
                if st.dragging {
                    st.dragging = false;
                    st.cur_x = x;
                    st.cur_y = y;
                    let r = normalize_drag(st.start_x, st.start_y, x, y, st.vw, st.vh);
                    if r.width() >= 4 && r.height() >= 4 {
                        st.result_rect = Some(r);
                        close = true;
                    }
                }
            });
            unsafe { ReleaseCapture() };
            if close {
                unsafe { DestroyWindow(hwnd) };
            } else {
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("rs-snip {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let mutex = CreateMutexW(null(), 1, wide(r"Local\WinRustSnipActive").as_ptr());
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw <= 0 || vh <= 0 {
            return;
        }

        let windows = enumerate_visible_windows(vx, vy, vw, vh);
        let primary_rect = monitor_rect_at_cursor(vx, vy, vw, vh);

        // Capture virtual desktop immediately (~15ms)
        let screen_dc = GetDC(null_mut());
        let (orig_dc, orig_bmp, orig_ptr) = create_topdown_dib(screen_dc, vw, vh);
        BitBlt(orig_dc, 0, 0, vw, vh, screen_dc, vx, vy, SRCCOPY | CAPTUREBLT);

        let byte_len = (vw as usize) * (vh as usize) * 4;
        let orig_pixels = std::slice::from_raw_parts(orig_ptr, byte_len).to_vec();

        let (dim_dc, dim_bmp, dim_ptr) = create_topdown_dib(screen_dc, vw, vh);
        let dim_slice = std::slice::from_raw_parts_mut(dim_ptr, byte_len);
        dim_bgra_pixels(&orig_pixels, dim_slice);

        let (back_dc, back_bmp, _) = create_topdown_dib(screen_dc, vw, vh);
        ReleaseDC(null_mut(), screen_dc);

        let font = CreateFontW(
            -15,
            0,
            0,
            0,
            FW_SEMIBOLD as i32,
            0,
            0,
            0,
            0,
            0,
            0,
            5,
            0,
            wide("Segoe UI").as_ptr(),
        );

        let (toolbar_rect, buttons) = build_toolbar(primary_rect);
        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);

        STATE.with(|cell| {
            *cell.borrow_mut() = Some(SnipState {
                vx,
                vy,
                vw,
                vh,
                primary_rect,
                orig_dc,
                orig_bmp,
                orig_pixels,
                dim_dc,
                dim_bmp,
                back_dc,
                back_bmp,
                font,
                mode: Mode::Region,
                dragging: false,
                start_x: 0,
                start_y: 0,
                cur_x: pt.x - vx,
                cur_y: pt.y - vy,
                windows,
                hover_win: None,
                toolbar_rect,
                buttons,
                hover_btn: None,
                result_rect: None,
            });
        });

        let hinst = GetModuleHandleW(null());
        let cls = wide("WinRustSnipOverlay");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_CROSS),
            lpszClassName: cls.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            wide("WinRust Snip").as_ptr(),
            WS_POPUP | WS_VISIBLE,
            vx,
            vy,
            vw,
            vh,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        InvalidateRect(hwnd, null(), 0);

        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }

        // Export after overlay window is gone, then free GDI objects
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().take() {
                if let Some(sel) = st.result_rect {
                    export_capture(&st.orig_pixels, st.vw, sel);
                }
                DeleteObject(st.font as _);
                DeleteObject(st.orig_bmp as _);
                DeleteObject(st.dim_bmp as _);
                DeleteObject(st.back_bmp as _);
                DeleteDC(st.orig_dc);
                DeleteDC(st.dim_dc);
                DeleteDC(st.back_dc);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_drag_handles_reversed_and_out_of_bounds_coords() {
        let r = normalize_drag(500, 400, 120, 80, 1920, 1080);
        assert_eq!(r, BoxRect { left: 120, top: 80, right: 500, bottom: 400 });
        let clamped = normalize_drag(-50, -10, 2500, 1200, 1920, 1080);
        assert_eq!(clamped, BoxRect { left: 0, top: 0, right: 1920, bottom: 1080 });
    }

    #[test]
    fn hit_window_picks_frontmost_z_order_window() {
        let front = BoxRect { left: 100, top: 100, right: 400, bottom: 400 };
        let back = BoxRect { left: 50, top: 50, right: 600, bottom: 600 };
        assert_eq!(hit_window(&[front, back], 200, 200), Some(front));
        assert_eq!(hit_window(&[front, back], 70, 70), Some(back));
        assert_eq!(hit_window(&[front, back], 10, 10), None);
    }

    #[test]
    fn dim_pixels_darkens_rgb_and_keeps_opaque_alpha() {
        let src = [200u8, 100, 50, 0];
        let mut dst = [0u8; 4];
        dim_bgra_pixels(&src, &mut dst);
        assert!(dst[0] < 100 && dst[0] > 90);
        assert!(dst[1] < 50 && dst[1] > 45);
        assert_eq!(dst[3], 255);
    }
}
