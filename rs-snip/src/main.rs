#![windows_subsystem = "windows"]
//! rs-snip: instant (~25ms) native Win32/GDI+ Rust glass screenshot overlay for WinRustSmooth.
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
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CAPTUREBLT, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint, GetDC, GetMonitorInfoW,
    HBITMAP, HDC, HMONITOR, InvalidateRect, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, PAINTSTRUCT, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::Graphics::GdiPlus::{
    FillModeAlternate, FontStyleRegular, GdipAddPathArc, GdipClosePathFigure,
    GdipCreateBitmapFromScan0, GdipCreateFont, GdipCreateFontFamilyFromName, GdipCreateFromHDC,
    GdipCreatePen1, GdipCreatePath, GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush,
    GdipDeleteFont, GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen,
    GdipDeleteStringFormat, GdipDisposeImage, GdipDrawEllipse, GdipDrawLine, GdipDrawPath,
    GdipDrawRectangle, GdipDrawString, GdipFillEllipse, GdipFillPath, GdipFillRectangle,
    GdipSaveImageToFile, GdipSetPenStartCap, GdipSetPenEndCap, GdipSetSmoothingMode,
    GdipSetStringFormatAlign, GdipSetStringFormatLineAlign, GdipSetTextRenderingHint,
    GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpFont, GpFontFamily, GpGraphics,
    GpPath, GpStringFormat, LineCapRound, RectF, SmoothingModeAntiAlias, StringAlignmentCenter,
    StringAlignmentNear, TextRenderingHintClearTypeGridFit, UnitPixel,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext,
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

#[inline]
const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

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
    // 52% brightness (~48% smooth dark veil)
    for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
        d[0] = ((s[0] as u16 * 133) >> 8) as u8;
        d[1] = ((s[1] as u16 * 133) >> 8) as u8;
        d[2] = ((s[2] as u16 * 133) >> 8) as u8;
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
    scale: f32,
    orig_dc: HDC,
    orig_bmp: HBITMAP,
    orig_pixels: Vec<u8>,
    dim_dc: HDC,
    dim_bmp: HBITMAP,
    back_dc: HDC,
    back_bmp: HBITMAP,
    gp_family: *mut GpFontFamily,
    gp_font_ui: *mut GpFont,
    gp_font_badge: *mut GpFont,
    gp_fmt_center: *mut GpStringFormat,
    gp_fmt_left: *mut GpStringFormat,
    mode: Mode,
    dragging: bool,
    start_x: i32,
    start_y: i32,
    cur_x: i32,
    cur_y: i32,
    windows: Vec<BoxRect>, // Z-ordered, relative to (vx, vy)
    hover_win: Option<BoxRect>,
    toolbar_rect: BoxRect,
    divider_x: f32,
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

fn sc(v: f32, scale: f32) -> i32 {
    (v * scale).round() as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UiLang {
    En,
    Vi,
    Ru,
    Ja,
    Zh,
    ZhTw,
    Ko,
    De,
    Fr,
    Es,
    Pt,
    Pl,
    Tr,
    Uk,
    Cs,
    Ar,
}

impl UiLang {
    fn parse(raw: &str) -> Option<Self> {
        let s = raw.strip_prefix('\u{feff}').unwrap_or(raw).trim().to_ascii_lowercase().replace('_', "-");
        if s.is_empty() || s == "auto" {
            return None;
        }
        if ["zh-tw", "zh-hk", "zh-mo", "zh-hant"].iter().any(|p| s.starts_with(p)) {
            return Some(Self::ZhTw);
        }
        Some(match s.get(..2) {
            Some("vi") => Self::Vi,
            Some("ru") => Self::Ru,
            Some("ja") => Self::Ja,
            Some("zh") => Self::Zh,
            Some("ko") => Self::Ko,
            Some("de") => Self::De,
            Some("fr") => Self::Fr,
            Some("es") => Self::Es,
            Some("pt") => Self::Pt,
            Some("pl") => Self::Pl,
            Some("tr") => Self::Tr,
            Some("uk") => Self::Uk,
            Some("cs") => Self::Cs,
            Some("ar") => Self::Ar,
            _ => Self::En,
        })
    }

    fn from_langid(id: u16) -> Self {
        match id & 0x3FF {
            0x2A => Self::Vi,
            0x19 => Self::Ru,
            0x11 => Self::Ja,
            0x04 if matches!(id >> 10, 1 | 3 | 5) => Self::ZhTw,
            0x04 => Self::Zh,
            0x12 => Self::Ko,
            0x07 => Self::De,
            0x0C => Self::Fr,
            0x0A => Self::Es,
            0x16 => Self::Pt,
            0x15 => Self::Pl,
            0x1F => Self::Tr,
            0x22 => Self::Uk,
            0x05 => Self::Cs,
            0x01 => Self::Ar,
            _ => Self::En,
        }
    }

    fn toolbar_labels(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Vi => ("Vùng", "Cửa sổ", "Toàn màn"),
            Self::En => ("Region", "Window", "Fullscreen"),
            Self::Ru => ("Область", "Окно", "Весь экран"),
            Self::Ja => ("範囲", "ウィンドウ", "全画面"),
            Self::Zh => ("区域", "窗口", "全屏"),
            Self::ZhTw => ("區域", "視窗", "全螢幕"),
            Self::Ko => ("영역", "창", "전체 화면"),
            Self::De => ("Bereich", "Fenster", "Vollbild"),
            Self::Fr => ("Zone", "Fenêtre", "Plein écran"),
            Self::Es => ("Región", "Ventana", "Pantalla"),
            Self::Pt => ("Região", "Janela", "Tela cheia"),
            Self::Pl => ("Obszar", "Okno", "Pełny ekran"),
            Self::Tr => ("Bölge", "Pencere", "Tam ekran"),
            Self::Uk => ("Область", "Вікно", "Весь екран"),
            Self::Cs => ("Oblast", "Okno", "Obrazovka"),
            Self::Ar => ("منطقة", "نافذة", "ملء الشاشة"),
        }
    }
}

fn parse_smooth_general_language(toml: &str) -> Option<String> {
    let mut in_general = false;
    for raw in toml.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_general = trimmed.eq_ignore_ascii_case("[general]");
            continue;
        }
        if in_general {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == "language" {
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn read_lang_file(path: PathBuf) -> Option<Option<UiLang>> {
    let text = std::fs::read_to_string(path).ok()?;
    let trimmed = text.strip_prefix('\u{feff}').unwrap_or(&text).trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(UiLang::parse(trimmed))
}

fn resolve_ui_lang() -> UiLang {
    // 1. User WinRust language preference (%APPDATA%\WinRust\lang.txt)
    if let Some(appdata) = std::env::var_os("APPDATA") {
        if let Some(choice) = read_lang_file(PathBuf::from(appdata).join("WinRust").join("lang.txt")) {
            return choice.unwrap_or_else(|| UiLang::from_langid(unsafe { GetUserDefaultUILanguage() }));
        }
    }
    // 2. Machine WinRust language preference (%ProgramData%\WinRust\lang.txt)
    if let Some(pd) = std::env::var_os("ProgramData") {
        if let Some(choice) = read_lang_file(PathBuf::from(pd).join("WinRust").join("lang.txt")) {
            return choice.unwrap_or_else(|| UiLang::from_langid(unsafe { GetUserDefaultUILanguage() }));
        }
    }
    // 3. Smooth Topbar config (%LOCALAPPDATA%\Smooth\config.toml)
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let cfg = PathBuf::from(local).join("Smooth").join("config.toml");
        if let Ok(text) = std::fs::read_to_string(cfg) {
            if let Some(code) = parse_smooth_general_language(&text) {
                if let Some(lang) = UiLang::parse(&code) {
                    return lang;
                }
            }
        }
    }
    // 4. Windows display language fallback
    UiLang::from_langid(unsafe { GetUserDefaultUILanguage() })
}

fn btn_width_for(label: &str, min_w: f32, scale: f32) -> i32 {
    let est = 40.0 + (label.chars().count() as f32) * 7.8;
    sc(est.max(min_w), scale)
}

fn build_toolbar_for_lang(primary: BoxRect, scale: f32, lang: UiLang) -> (BoxRect, f32, [ToolbarButton; 4]) {
    let (l_region, l_window, l_full) = lang.toolbar_labels();
    let bw = [
        btn_width_for(l_region, 84.0, scale),
        btn_width_for(l_window, 94.0, scale),
        btn_width_for(l_full, 108.0, scale),
        sc(36.0, scale),
    ];
    let gap = sc(5.0, scale);
    let div_gap = sc(12.0, scale);
    let pad_x = sc(8.0, scale);
    let pad_y = sc(7.0, scale);
    let bh = sc(34.0, scale);
    let total_w = bw[0] + bw[1] + bw[2] + bw[3] + gap * 2 + div_gap + pad_x * 2;
    let total_h = bh + pad_y * 2;
    let left = primary.left + (primary.width() - total_w) / 2;
    // Place cleanly below Smooth's topbar (~36-44px logical) so it never collides
    let top = primary.top + sc(52.0, scale);
    let bar = BoxRect {
        left,
        top,
        right: left + total_w,
        bottom: top + total_h,
    };

    let y = top + pad_y;
    let mut x = left + pad_x;
    let r0 = BoxRect { left: x, top: y, right: x + bw[0], bottom: y + bh };
    x += bw[0] + gap;
    let r1 = BoxRect { left: x, top: y, right: x + bw[1], bottom: y + bh };
    x += bw[1] + gap;
    let r2 = BoxRect { left: x, top: y, right: x + bw[2], bottom: y + bh };
    x += bw[2];
    let divider_x = (x as f32) + (div_gap as f32) * 0.5;
    x += div_gap;
    let r3 = BoxRect { left: x, top: y, right: x + bw[3], bottom: y + bh };

    let btns = [
        ToolbarButton { rect: r0, label: l_region, kind: BtnKind::Region },
        ToolbarButton { rect: r1, label: l_window, kind: BtnKind::Window },
        ToolbarButton { rect: r2, label: l_full, kind: BtnKind::Fullscreen },
        ToolbarButton { rect: r3, label: "", kind: BtnKind::Cancel },
    ];
    (bar, divider_x, btns)
}

fn build_toolbar(primary: BoxRect, scale: f32) -> (BoxRect, f32, [ToolbarButton; 4]) {
    build_toolbar_for_lang(primary, scale, resolve_ui_lang())
}

unsafe fn create_rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> *mut GpPath {
    unsafe {
        let mut path = null_mut();
        GdipCreatePath(FillModeAlternate, &mut path);
        let r = radius.min(w * 0.5).min(h * 0.5).max(0.5);
        let d = r * 2.0;
        GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
        path
    }
}

unsafe fn fill_rounded_rect(g: *mut GpGraphics, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
    unsafe {
        let path = create_rounded_rect_path(x, y, w, h, r);
        let mut br = null_mut();
        GdipCreateSolidFill(color, &mut br);
        GdipFillPath(g, br as _, path);
        GdipDeleteBrush(br as _);
        GdipDeletePath(path);
    }
}

unsafe fn stroke_rounded_rect(
    g: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    color: u32,
    width: f32,
) {
    unsafe {
        let path = create_rounded_rect_path(x, y, w, h, r);
        let mut pen = null_mut();
        GdipCreatePen1(color, width, UnitPixel, &mut pen);
        GdipDrawPath(g, pen, path);
        GdipDeletePen(pen);
        GdipDeletePath(path);
    }
}

unsafe fn draw_icon(g: *mut GpGraphics, kind: BtnKind, cx: f32, cy: f32, s: f32, color: u32) {
    unsafe {
        let mut pen = null_mut();
        GdipCreatePen1(color, (1.55 * s).max(1.2), UnitPixel, &mut pen);
        GdipSetPenStartCap(pen, LineCapRound);
        GdipSetPenEndCap(pen, LineCapRound);

        match kind {
            BtnKind::Region => {
                // Sleek 4-corner crop viewfinder
                let half = 6.2 * s;
                let arm = 3.6 * s;
                let l = cx - half;
                let t = cy - half;
                let r = cx + half;
                let b = cy + half;
                // Top-left
                GdipDrawLine(g, pen, l, t + arm, l, t);
                GdipDrawLine(g, pen, l, t, l + arm, t);
                // Top-right
                GdipDrawLine(g, pen, r - arm, t, r, t);
                GdipDrawLine(g, pen, r, t, r, t + arm);
                // Bottom-right
                GdipDrawLine(g, pen, r, b - arm, r, b);
                GdipDrawLine(g, pen, r, b, r - arm, b);
                // Bottom-left
                GdipDrawLine(g, pen, l + arm, b, l, b);
                GdipDrawLine(g, pen, l, b, l, b - arm);
            }
            BtnKind::Window => {
                // Rounded app window + titlebar divider
                let w = 13.0 * s;
                let h = 11.0 * s;
                let x = cx - w * 0.5;
                let y = cy - h * 0.5;
                let p = create_rounded_rect_path(x, y, w, h, 2.5 * s);
                GdipDrawPath(g, pen, p);
                GdipDeletePath(p);
                let ty = y + 3.6 * s;
                GdipDrawLine(g, pen, x + 0.5 * s, ty, x + w - 0.5 * s, ty);
            }
            BtnKind::Fullscreen => {
                // Monitor display + sleek stand
                let w = 14.0 * s;
                let h = 9.5 * s;
                let x = cx - w * 0.5;
                let y = cy - h * 0.5 - 1.2 * s;
                let p = create_rounded_rect_path(x, y, w, h, 2.0 * s);
                GdipDrawPath(g, pen, p);
                GdipDeletePath(p);
                let base_y = y + h + 2.8 * s;
                GdipDrawLine(g, pen, cx, y + h, cx, base_y);
                GdipDrawLine(g, pen, cx - 3.6 * s, base_y, cx + 3.6 * s, base_y);
            }
            BtnKind::Cancel => {
                // Crisp '×' close icon
                let d = 4.6 * s;
                GdipDrawLine(g, pen, cx - d, cy - d, cx + d, cy + d);
                GdipDrawLine(g, pen, cx + d, cy - d, cx - d, cy + d);
            }
        }
        GdipDeletePen(pen);
    }
}

unsafe fn draw_text(
    g: *mut GpGraphics,
    text: &str,
    font: *mut GpFont,
    fmt: *mut GpStringFormat,
    rect: RectF,
    color: u32,
) {
    unsafe {
        let mut br = null_mut();
        GdipCreateSolidFill(color, &mut br);
        let w = wide(text);
        GdipDrawString(g, w.as_ptr(), (w.len() - 1) as i32, font, &rect, fmt, br as _);
        GdipDeleteBrush(br as _);
    }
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
        let s = st.scale;

        // 1. Blit pre-darkened desktop to offscreen back buffer
        BitBlt(st.back_dc, 0, 0, st.vw, st.vh, st.dim_dc, 0, 0, SRCCOPY);

        // 2. Cut out bright original selection BEFORE GDI+ draws vector overlays on top
        let sel = active_selection(st);
        if let Some(sel) = sel {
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
        }

        // 3. Anti-aliased GDI+ overlay pass (crosshair, selection frame, handles, glass badge, glass toolbar)
        let mut g: *mut GpGraphics = null_mut();
        if GdipCreateFromHDC(st.back_dc, &mut g) == 0 && !g.is_null() {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(g, TextRenderingHintClearTypeGridFit);

            // 3a. Subtle alignment hairlines in Region mode before dragging
            if st.mode == Mode::Region
                && !st.dragging
                && !st.toolbar_rect.contains(st.cur_x, st.cur_y)
            {
                let mut guide_pen = null_mut();
                GdipCreatePen1(argb(58, 255, 255, 255), 1.0, UnitPixel, &mut guide_pen);
                let cx = st.cur_x as f32 + 0.5;
                let cy = st.cur_y as f32 + 0.5;
                GdipDrawLine(g, guide_pen, 0.0, cy, st.vw as f32, cy);
                GdipDrawLine(g, guide_pen, cx, 0.0, cx, st.vh as f32);
                GdipDeletePen(guide_pen);
            }

            // 3b. Sleek selection outline + corner handles + frosted WxH pill badge
            if let Some(sel) = sel {
                let x = sel.left as f32;
                let y = sel.top as f32;
                let w = sel.width() as f32;
                let h = sel.height() as f32;

                if st.mode == Mode::Window {
                    // Subtle luminous glass tint + rounded blue accent outline for Window pick
                    let mut tint = null_mut();
                    GdipCreateSolidFill(argb(26, 59, 130, 246), &mut tint);
                    GdipFillRectangle(g, tint as _, x, y, w, h);
                    GdipDeleteBrush(tint as _);

                    stroke_rounded_rect(g, x, y, w, h, 8.0 * s, argb(110, 0, 0, 0), 4.0 * s);
                    stroke_rounded_rect(g, x, y, w, h, 8.0 * s, argb(242, 96, 165, 250), 2.2 * s);
                } else {
                    // Region drag: outer dark halo + razor-sharp white inner border + 4 crisp handles
                    let mut halo = null_mut();
                    GdipCreatePen1(argb(120, 0, 0, 0), 3.0, UnitPixel, &mut halo);
                    GdipDrawRectangle(g, halo, x, y, w, h);
                    GdipDeletePen(halo);

                    let mut rim = null_mut();
                    GdipCreatePen1(argb(248, 255, 255, 255), 1.5, UnitPixel, &mut rim);
                    GdipDrawRectangle(g, rim, x, y, w, h);
                    GdipDeletePen(rim);

                    if w >= 24.0 * s && h >= 24.0 * s {
                        let hr = 3.8 * s;
                        let hd = hr * 2.0;
                        let mut h_fill = null_mut();
                        let mut h_rim = null_mut();
                        GdipCreateSolidFill(argb(255, 255, 255, 255), &mut h_fill);
                        GdipCreatePen1(argb(240, 59, 130, 246), (1.5 * s).max(1.2), UnitPixel, &mut h_rim);
                        for (px, py) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
                            GdipFillEllipse(g, h_fill as _, px - hr, py - hr, hd, hd);
                            GdipDrawEllipse(g, h_rim, px - hr, py - hr, hd, hd);
                        }
                        GdipDeleteBrush(h_fill as _);
                        GdipDeletePen(h_rim);
                    }
                }

                // Frosted glass W × H pill badge
                let badge_txt = format!("{} × {}", sel.width(), sel.height());
                let bw = ((badge_txt.len() as f32) * 7.6 + 20.0) * s;
                let bh = 24.0 * s;
                let margin = 8.0 * s;
                let bx = x.clamp(margin, (st.vw as f32 - bw - margin).max(margin));
                let by = if y >= bh + 10.0 * s {
                    y - bh - 7.0 * s
                } else {
                    y + 8.0 * s
                };
                let br = bh * 0.5;
                fill_rounded_rect(g, bx, by + 2.0 * s, bw, bh, br, argb(70, 0, 0, 0));
                fill_rounded_rect(g, bx, by, bw, bh, br, argb(218, 18, 20, 26));
                stroke_rounded_rect(g, bx, by, bw, bh, br, argb(52, 255, 255, 255), 1.0);
                draw_text(
                    g,
                    &badge_txt,
                    st.gp_font_badge,
                    st.gp_fmt_center,
                    RectF { X: bx, Y: by, Width: bw, Height: bh },
                    argb(245, 248, 250, 252),
                );
            }

            // 3c. Floating Smooth-style frosted glass pill toolbar (hidden while dragging)
            if !st.dragging {
                let bx = st.toolbar_rect.left as f32;
                let by = st.toolbar_rect.top as f32;
                let bw = st.toolbar_rect.width() as f32;
                let bh = st.toolbar_rect.height() as f32;
                let radius = bh * 0.5;

                // Soft multi-layer ambient drop shadow
                fill_rounded_rect(g, bx - 2.0 * s, by + 5.0 * s, bw + 4.0 * s, bh + 2.0 * s, radius + 2.0 * s, argb(28, 0, 0, 0));
                fill_rounded_rect(g, bx - 0.5 * s, by + 2.5 * s, bw + 1.0 * s, bh + 1.0 * s, radius + 0.5 * s, argb(52, 0, 0, 0));

                // Frosted dark glass pill body + luminous 1px rim
                fill_rounded_rect(g, bx, by, bw, bh, radius, argb(216, 20, 22, 28));
                stroke_rounded_rect(g, bx, by, bw, bh, radius, argb(54, 255, 255, 255), 1.0);

                // Subtle vertical divider before Close button
                let mut div_pen = null_mut();
                GdipCreatePen1(argb(40, 255, 255, 255), 1.0, UnitPixel, &mut div_pen);
                GdipDrawLine(
                    g,
                    div_pen,
                    st.divider_x,
                    by + 12.0 * s,
                    st.divider_x,
                    by + bh - 12.0 * s,
                );
                GdipDeletePen(div_pen);

                for (idx, b) in st.buttons.iter().enumerate() {
                    let active = matches!(
                        (b.kind, st.mode),
                        (BtnKind::Region, Mode::Region) | (BtnKind::Window, Mode::Window)
                    );
                    let hovered = st.hover_btn == Some(idx);
                    let rx = b.rect.left as f32;
                    let ry = b.rect.top as f32;
                    let rw = b.rect.width() as f32;
                    let rh = b.rect.height() as f32;
                    let btn_r = rh * 0.5;

                    if active {
                        fill_rounded_rect(g, rx, ry, rw, rh, btn_r, argb(236, 59, 130, 246));
                        stroke_rounded_rect(g, rx, ry, rw, rh, btn_r, argb(72, 255, 255, 255), 1.0);
                    } else if b.kind == BtnKind::Cancel && hovered {
                        fill_rounded_rect(g, rx, ry, rw, rh, btn_r, argb(220, 225, 62, 62));
                    } else if hovered {
                        fill_rounded_rect(g, rx, ry, rw, rh, btn_r, argb(34, 255, 255, 255));
                    }

                    let fg = if active || hovered {
                        argb(255, 255, 255, 255)
                    } else {
                        argb(220, 226, 232, 240)
                    };

                    if b.kind == BtnKind::Cancel {
                        draw_icon(g, b.kind, rx + rw * 0.5, ry + rh * 0.5, s, fg);
                    } else {
                        let icon_cx = rx + 18.0 * s;
                        let cy = ry + rh * 0.5;
                        draw_icon(g, b.kind, icon_cx, cy, s, fg);
                        let text_x = rx + 31.0 * s;
                        draw_text(
                            g,
                            b.label,
                            st.gp_font_ui,
                            st.gp_fmt_left,
                            RectF { X: text_x, Y: ry, Width: (rw - 36.0 * s).max(10.0), Height: rh },
                            fg,
                        );
                    }
                }
            }

            GdipDeleteGraphics(g);
        }

        // 4. Present double buffer atomically (zero flicker)
        BitBlt(hdc, 0, 0, st.vw, st.vh, st.back_dc, 0, 0, SRCCOPY);
        EndPaint(hwnd, &ps);
    }
}

fn monitor_info_at_cursor(vx: i32, vy: i32, vw: i32, vh: i32) -> (BoxRect, f32) {
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);
        let hmon: HMONITOR = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut dx: u32 = 96;
        let mut dy: u32 = 96;
        let scale = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 && dx >= 96
        {
            (dx as f32 / 96.0).clamp(1.0, 3.0)
        } else {
            1.0
        };
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let rect = if GetMonitorInfoW(hmon, &mut mi) != 0 {
            BoxRect {
                left: (mi.rcMonitor.left - vx).clamp(0, vw),
                top: (mi.rcMonitor.top - vy).clamp(0, vh),
                right: (mi.rcMonitor.right - vx).clamp(0, vw),
                bottom: (mi.rcMonitor.bottom - vy).clamp(0, vh),
            }
        } else {
            BoxRect { left: 0, top: 0, right: vw, bottom: vh }
        };
        (rect, scale)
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
                        st.result_rect = Some(monitor_info_at_cursor(st.vx, st.vy, st.vw, st.vh).0);
                        close = true;
                    }
                    x if x == VK_RETURN => {
                        st.result_rect = active_selection(st)
                            .or_else(|| Some(monitor_info_at_cursor(st.vx, st.vy, st.vw, st.vh).0));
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
                let moved = st.cur_x != x || st.cur_y != y;
                st.cur_x = x;
                st.cur_y = y;
                if st.dragging {
                    redraw = moved;
                } else {
                    let prev_btn = st.hover_btn;
                    st.hover_btn = st.buttons.iter().position(|b| b.rect.contains(x, y));
                    if st.hover_btn != prev_btn {
                        redraw = true;
                    }
                    if st.mode == Mode::Region && moved {
                        redraw = true;
                    } else if st.mode == Mode::Window {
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
                            st.result_rect =
                                Some(monitor_info_at_cursor(st.vx, st.vy, st.vw, st.vh).0);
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

        let mut gp_token: usize = 0;
        let mut gp_in: GdiplusStartupInput = std::mem::zeroed();
        gp_in.GdiplusVersion = 1;
        let gp_ok = GdiplusStartup(&mut gp_token, &gp_in, null_mut()) == 0;

        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw <= 0 || vh <= 0 {
            if gp_ok {
                GdiplusShutdown(gp_token);
            }
            return;
        }

        let windows = enumerate_visible_windows(vx, vy, vw, vh);
        let (primary_rect, scale) = monitor_info_at_cursor(vx, vy, vw, vh);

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

        // Prepare crisp GDI+ font & formats once
        let mut gp_family = null_mut();
        let fam_name = wide("Segoe UI Semibold");
        if GdipCreateFontFamilyFromName(fam_name.as_ptr(), null_mut(), &mut gp_family) != 0
            || gp_family.is_null()
        {
            let fallback = wide("Segoe UI");
            GdipCreateFontFamilyFromName(fallback.as_ptr(), null_mut(), &mut gp_family);
        }
        let mut gp_font_ui = null_mut();
        let mut gp_font_badge = null_mut();
        GdipCreateFont(gp_family, 13.0 * scale, FontStyleRegular, UnitPixel, &mut gp_font_ui);
        GdipCreateFont(gp_family, 12.0 * scale, FontStyleRegular, UnitPixel, &mut gp_font_badge);

        let mut gp_fmt_center = null_mut();
        let mut gp_fmt_left = null_mut();
        GdipCreateStringFormat(0, 0, &mut gp_fmt_center);
        GdipSetStringFormatAlign(gp_fmt_center, StringAlignmentCenter);
        GdipSetStringFormatLineAlign(gp_fmt_center, StringAlignmentCenter);

        GdipCreateStringFormat(0, 0, &mut gp_fmt_left);
        GdipSetStringFormatAlign(gp_fmt_left, StringAlignmentNear);
        GdipSetStringFormatLineAlign(gp_fmt_left, StringAlignmentCenter);

        let (toolbar_rect, divider_x, buttons) = build_toolbar(primary_rect, scale);
        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);

        STATE.with(|cell| {
            *cell.borrow_mut() = Some(SnipState {
                vx,
                vy,
                vw,
                vh,
                scale,
                orig_dc,
                orig_bmp,
                orig_pixels,
                dim_dc,
                dim_bmp,
                back_dc,
                back_bmp,
                gp_family,
                gp_font_ui,
                gp_font_badge,
                gp_fmt_center,
                gp_fmt_left,
                mode: Mode::Region,
                dragging: false,
                start_x: 0,
                start_y: 0,
                cur_x: pt.x - vx,
                cur_y: pt.y - vy,
                windows,
                hover_win: None,
                toolbar_rect,
                divider_x,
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

        // Export after overlay window is gone, then free GDI & GDI+ objects cleanly
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().take() {
                if let Some(sel) = st.result_rect {
                    export_capture(&st.orig_pixels, st.vw, sel);
                }
                if !st.gp_fmt_center.is_null() {
                    GdipDeleteStringFormat(st.gp_fmt_center);
                }
                if !st.gp_fmt_left.is_null() {
                    GdipDeleteStringFormat(st.gp_fmt_left);
                }
                if !st.gp_font_ui.is_null() {
                    GdipDeleteFont(st.gp_font_ui);
                }
                if !st.gp_font_badge.is_null() {
                    GdipDeleteFont(st.gp_font_badge);
                }
                if !st.gp_family.is_null() {
                    GdipDeleteFontFamily(st.gp_family);
                }
                DeleteObject(st.orig_bmp as _);
                DeleteObject(st.dim_bmp as _);
                DeleteObject(st.back_bmp as _);
                DeleteDC(st.orig_dc);
                DeleteDC(st.dim_dc);
                DeleteDC(st.back_dc);
            }
        });
        if gp_ok {
            GdiplusShutdown(gp_token);
        }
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
        assert!(dst[0] < 110 && dst[0] > 98);
        assert!(dst[1] < 56 && dst[1] > 48);
        assert_eq!(dst[3], 255);
    }

    #[test]
    fn toolbar_scales_cleanly_for_hidpi_and_stays_centered() {
        let mon = BoxRect { left: 0, top: 0, right: 2560, bottom: 1440 };
        let (bar1, _, btns1) = build_toolbar(mon, 1.0);
        let (bar2, _, btns2) = build_toolbar(mon, 1.5);
        assert!(bar2.width() > bar1.width());
        assert!(bar2.top > bar1.top);
        assert!((bar2.left + bar2.right - 2560).abs() <= 2);
        assert!(btns2[3].rect.right <= bar2.right);
        assert!(btns1[0].rect.left >= bar1.left);
    }

    #[test]
    fn toolbar_follows_selected_ui_language() {
        let mon = BoxRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let (_, _, en) = build_toolbar_for_lang(mon, 1.0, UiLang::En);
        assert_eq!((en[0].label, en[1].label, en[2].label), ("Region", "Window", "Fullscreen"));
        let (_, _, vi) = build_toolbar_for_lang(mon, 1.0, UiLang::Vi);
        assert_eq!((vi[0].label, vi[1].label, vi[2].label), ("Vùng", "Cửa sổ", "Toàn màn"));
        assert_eq!(UiLang::parse("auto"), None);
        assert_eq!(UiLang::parse("en"), Some(UiLang::En));
        assert_eq!(UiLang::parse("vi-VN"), Some(UiLang::Vi));
        assert_eq!(UiLang::from_langid(0x0409), UiLang::En);
        assert_eq!(UiLang::from_langid(0x042A), UiLang::Vi);
        assert_eq!(
            parse_smooth_general_language("[general]\nlanguage = \"en\"\n[look]\ntheme = \"dark\"\n").as_deref(),
            Some("en")
        );
    }
}
