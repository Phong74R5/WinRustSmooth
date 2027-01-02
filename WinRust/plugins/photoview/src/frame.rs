use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::{
        Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_TEXT_COLOR,
            DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
            DWMWCP_ROUND, DwmSetWindowAttribute,
        },
        Gdi::{RDW_FRAME, RDW_INVALIDATE, RedrawWindow},
    },
};

/// The viewer keeps a neutral canvas for photos; the native frame follows WinRustSmooth.
pub(super) fn apply(hwnd: HWND) {
    let (dark, caption, text, border) = if winrust_common::style::high_contrast() {
        // Leave the caption and its buttons to Windows when a contrast theme is active.
        (false, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_DEFAULT)
    } else {
        let p = winrust_common::style::pal();
        (!winrust_common::style::style().light(), p.bg, p.text, p.line)
    };
    let corner = if winrust_common::style::style().square() { DWMWCP_DONOTROUND } else { DWMWCP_ROUND } as u32;
    let set = |attr: i32, value: u32| unsafe { DwmSetWindowAttribute(hwnd, attr as u32, (&raw const value).cast(), size_of::<u32>() as u32) };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(dark));
    set(DWMWA_WINDOW_CORNER_PREFERENCE, corner);
    // The immersive flag alone can keep a light caption when Windows uses Light.
    // Older Windows without explicit caption colors retains its own native frame.
    set(DWMWA_CAPTION_COLOR, caption);
    set(DWMWA_TEXT_COLOR, text);
    set(DWMWA_BORDER_COLOR, border);
    winrust_common::style::menus(); // the right-click menu follows too
}

pub(super) fn refresh(hwnd: HWND) {
    winrust_common::style::reload();
    apply(hwnd);
    unsafe { RedrawWindow(hwnd, std::ptr::null(), std::ptr::null_mut(), RDW_FRAME | RDW_INVALIDATE) };
}
