//! Hand-painted surfaces (the notification card and centre, notepad's tab strip and status bar): GDI through a back buffer.
use crate::gui::*;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW};
use winrust_common::style::pal;

/// Uses Segoe Fluent Icons on Windows 11, Segoe MDL2 Assets on Windows 10.
pub fn icons_face() -> &'static str {
    winrust_common::style::icon_face()
}

pub struct Font(pub HFONT);

impl Font {
    pub fn new(face: &str, pt: i32, weight: i32) -> Self {
        let height = -px(pt) * 4 / 3;
        Font(unsafe { CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, w(face).as_ptr()) })
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0) };
    }
}

pub fn fill(dc: HDC, r: &RECT, colour: u32) {
    unsafe {
        let b = CreateSolidBrush(colour);
        FillRect(dc, r, b);
        DeleteObject(b);
    }
}

unsafe fn gp_round_path(x: f32, y: f32, w: f32, h: f32, d: f32) -> *mut windows_sys::Win32::Graphics::GdiPlus::GpPath {
    use windows_sys::Win32::Graphics::GdiPlus::*;
    let mut path = null_mut();
    unsafe {
        GdipCreatePath(FillModeAlternate, &mut path);
        let d = d.min(w).min(h);
        if d <= 0.5 {
            GdipAddPathRectangle(path, x, y, w, h);
        } else {
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
    }
    path
}

/// Anti-aliased rounded rectangle; `radius` is the corner diameter (matching GDI RoundRect convention).
pub fn round(dc: HDC, r: &RECT, radius: i32, back: u32, border: Option<u32>) {
    use windows_sys::Win32::Graphics::GdiPlus::*;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let d = if winrust_common::style::style().square() { 0.0 } else { radius.max(0) as f32 };
    unsafe {
        let mut g = null_mut();
        if GdipCreateFromHDC(dc, &mut g) == Ok && !g.is_null() {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            let mut br = null_mut();
            if GdipCreateSolidFill(winrust_common::style::argb(back, 1.0), &mut br) == Ok && !br.is_null() {
                let path = gp_round_path(r.left as f32, r.top as f32, w as f32, h as f32, d);
                GdipFillPath(g, br as *mut GpBrush, path);
                GdipDeletePath(path);
                GdipDeleteBrush(br as *mut GpBrush);
            }
            if let Some(bc) = border {
                let mut pen = null_mut();
                if GdipCreatePen1(winrust_common::style::argb(bc, 1.0), 1.0, UnitPixel, &mut pen) == Ok && !pen.is_null() {
                    let path = gp_round_path(r.left as f32 + 0.5, r.top as f32 + 0.5, (w as f32 - 1.0).max(0.5), (h as f32 - 1.0).max(0.5), (d - 1.0).max(0.0));
                    GdipDrawPath(g, pen, path);
                    GdipDeletePath(path);
                    GdipDeletePen(pen);
                }
            }
            GdipDeleteGraphics(g);
            return;
        }
        let (pen, brush) = (CreatePen(PS_SOLID, 1, border.unwrap_or(back)), CreateSolidBrush(back));
        let (op, ob) = (SelectObject(dc, pen), SelectObject(dc, brush));
        RoundRect(dc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(dc, op);
        SelectObject(dc, ob);
        DeleteObject(pen);
        DeleteObject(brush);
    }
}

/// Anti-aliased translucent rounded fill + optional hairline border (used for modern badges, pills, and cards).
pub fn round_alpha(dc: HDC, r: &RECT, diameter: i32, fill_color: u32, fill_alpha: f32, border: Option<(u32, f32)>) {
    use windows_sys::Win32::Graphics::GdiPlus::*;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let d = if winrust_common::style::style().square() { 0.0 } else { diameter.max(0) as f32 };
    unsafe {
        let mut g = null_mut();
        if GdipCreateFromHDC(dc, &mut g) == Ok && !g.is_null() {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            if fill_alpha > 0.0 {
                let mut br = null_mut();
                if GdipCreateSolidFill(winrust_common::style::argb(fill_color, fill_alpha), &mut br) == Ok && !br.is_null() {
                    let path = gp_round_path(r.left as f32, r.top as f32, w as f32, h as f32, d);
                    GdipFillPath(g, br as *mut GpBrush, path);
                    GdipDeletePath(path);
                    GdipDeleteBrush(br as *mut GpBrush);
                }
            }
            if let Some((bc, ba)) = border {
                if ba > 0.0 {
                    let mut pen = null_mut();
                    if GdipCreatePen1(winrust_common::style::argb(bc, ba), 1.0, UnitPixel, &mut pen) == Ok && !pen.is_null() {
                        let path = gp_round_path(r.left as f32 + 0.5, r.top as f32 + 0.5, (w as f32 - 1.0).max(0.5), (h as f32 - 1.0).max(0.5), (d - 1.0).max(0.0));
                        GdipDrawPath(g, pen, path);
                        GdipDeletePath(path);
                        GdipDeletePen(pen);
                    }
                }
            }
            GdipDeleteGraphics(g);
        }
    }
}

pub fn text(dc: HDC, s: &str, r: RECT, colour: u32, f: &Font, format: u32) {
    unsafe {
        let old = SelectObject(dc, f.0);
        SetBkMode(dc, TRANSPARENT as i32);
        winrust_common::dwrite::draw_text(dc, s, r, colour, format | DT_NOPREFIX);
        SelectObject(dc, old);
    }
}

/// The height `s` takes when wrapped to `width`.
pub fn height(dc: HDC, s: &str, width: i32, f: &Font, format: u32) -> i32 {
    unsafe {
        let old = SelectObject(dc, f.0);
        let (_, h) = winrust_common::dwrite::measure_text(dc, s, width, format | DT_NOPREFIX);
        SelectObject(dc, old);
        h
    }
}

pub fn width(dc: HDC, s: &str, f: &Font) -> i32 {
    unsafe {
        let old = SelectObject(dc, f.0);
        let (w, _) = winrust_common::dwrite::measure_text(dc, s, 0, DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
        w
    }
}

/// One icon-font glyph centred in `r`.
pub fn glyph(dc: HDC, g: &str, r: RECT, colour: u32, pt: i32) {
    text(dc, g, r, colour, &Font::new(icons_face(), pt, 400), DT_CENTER | DT_VCENTER | DT_SINGLELINE);
}

/// This tool's icon at `size` pixels.
pub fn icon(dc: HDC, x: i32, y: i32, size: i32) {
    let id = ICON.load(std::sync::atomic::Ordering::Relaxed);
    unsafe {
        let i = LoadImageW(GetModuleHandleW(null()), id as *const u16, IMAGE_ICON, size, size, 0);
        if !i.is_null() {
            DrawIconEx(dc, x, y, i as HICON, size, size, 0, null_mut(), DI_NORMAL);
            DestroyIcon(i as HICON);
        }
    }
}

/// Black or white, whichever reads on `c`.
pub fn on(c: u32) -> u32 {
    let (r, g, b) = (c & 255, (c >> 8) & 255, (c >> 16) & 255);
    if r * 299 + g * 587 + b * 114 > 150_000 { 0 } else { 0xFF_FFFF }
}

/// A raised surface: a card on the window background.
pub fn card() -> u32 {
    let p = pal();
    crate::anim::mix(p.bg, p.text, 0.06)
}

/// WM_PAINT of a whole window through a back buffer; `f` draws in client coordinates.
pub fn paint(h: HWND, f: impl FnOnce(HDC, RECT)) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(h, &mut ps);
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(h, &mut r);
        buffered(dc, r, f);
        EndPaint(h, &ps);
    }
}

/// Draws `r` of `dc` off screen first, so nothing flickers.
pub fn buffered(dc: HDC, r: RECT, f: impl FnOnce(HDC, RECT)) {
    let (cx, cy) = (r.right - r.left, r.bottom - r.top);
    if cx <= 0 || cy <= 0 {
        return;
    }
    unsafe {
        let mem = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, cx, cy);
        let old = SelectObject(mem, bmp);
        SetViewportOrgEx(mem, -r.left, -r.top, null_mut());
        f(mem, r);
        SetViewportOrgEx(mem, 0, 0, null_mut());
        BitBlt(dc, r.left, r.top, cx, cy, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
    }
}

pub fn point(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xffff) as i16 as i32, ((lp >> 16) & 0xffff) as i16 as i32)
}

pub fn inside(r: &RECT, (x, y): (i32, i32)) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Asks for WM_MOUSELEAVE once the pointer leaves `h`.
pub fn track_leave(h: HWND) {
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
    unsafe { TrackMouseEvent(&mut t) };
}

pub fn hand() {
    unsafe { SetCursor(LoadCursorW(null_mut(), IDC_HAND)) };
}
