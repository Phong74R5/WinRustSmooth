#![windows_subsystem = "windows"]
//! rs-unikey: lightweight native Rust Vietnamese IME (Telex & VNI) for WinRustSmooth.
//! Runs cleanly at Highest or Limited privilege, works across normal and Admin windows,
//! uses differential SendInput (KEYEVENTF_UNICODE), and exposes a minimal V/E tray icon.

mod config;
mod engine;

use config::{Config, InputMethod, ToggleHotkey};
use engine::{Edit, Engine};
use std::cell::RefCell;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, FW_BOLD, HBITMAP, PS_SOLID, RoundRect, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    SendInput, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
    VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR, VK_RCONTROL,
    VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, ChangeWindowMessageFilterEx, CreateIconIndirect, CreatePopupMenu,
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DispatchMessageW, FindWindowW,
    GetCursorPos, GetForegroundWindow, GetMessageW, HHOOK, HICON, ICONINFO, KBDLLHOOKSTRUCT,
    LLKHF_INJECTED, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MSGFLT_ALLOW,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    SetWindowsHookExW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu,
    TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_COMMAND,
    WM_CONTEXTMENU, WM_DESTROY, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_POPUP,
};

const INJECT_TAG: usize = 0x5253_564E; // "RSVN"
const WM_TRAY: u32 = WM_APP + 1;
const WM_OPEN_MENU: u32 = WM_APP + 2;
const TRAY_ID: u32 = 1;

const IDM_TOGGLE: usize = 1001;
const IDM_TELEX: usize = 1002;
const IDM_VNI: usize = 1003;
const IDM_MODERN: usize = 1004;
const IDM_AUTORESTORE: usize = 1005;
const IDM_HK_CTRLSHIFT: usize = 1006;
const IDM_HK_ALTZ: usize = 1007;
const IDM_EXIT: usize = 1009;

struct AppState {
    cfg: Config,
    engine: Engine,
    hwnd: HWND,
    icon_vn: HICON,
    icon_en: HICON,
    last_fg: HWND,
    taskbar_msg: u32,
    // Ctrl+Shift clean chord state
    ctrl_down: bool,
    shift_down: bool,
    combo_armed: bool,
    combo_dirtied: bool,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn is_key_down(vk: i32) -> bool {
    unsafe { (GetKeyState(vk) as u16 & 0x8000) != 0 }
}

fn is_caps_on() -> bool {
    unsafe { (GetKeyState(VK_CAPITAL as i32) & 1) != 0 }
}

fn send_edit(edit: &Edit) {
    let utf16: Vec<u16> = edit.insert.encode_utf16().collect();
    let mut inputs: Vec<INPUT> = Vec::with_capacity((edit.backspaces + utf16.len()) * 2);

    for _ in 0..edit.backspaces {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_BACK,
                    wScan: 0,
                    dwFlags: 0,
                    time: 0,
                    dwExtraInfo: INJECT_TAG,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_BACK,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: INJECT_TAG,
                },
            },
        });
    }

    for unit in utf16 {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: INJECT_TAG,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: unit,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: INJECT_TAG,
                },
            },
        });
    }

    if !inputs.is_empty() {
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            );
        }
    }
}

fn vk_to_ascii(vk: u32, shift: bool, caps: bool) -> Option<char> {
    match vk {
        0x41..=0x5A => {
            let upper = shift ^ caps;
            let base = (vk as u8 - 0x41) + if upper { b'A' } else { b'a' };
            Some(base as char)
        }
        0x30..=0x39 if !shift => Some((b'0' + (vk as u8 - 0x30)) as char),
        _ => None,
    }
}

fn is_word_reset_vk(vk: u32) -> bool {
    matches!(
        vk as u16,
        VK_SPACE
            | VK_RETURN
            | VK_TAB
            | VK_ESCAPE
            | VK_LEFT
            | VK_RIGHT
            | VK_UP
            | VK_DOWN
            | VK_HOME
            | VK_END
            | VK_PRIOR
            | VK_NEXT
            | VK_DELETE
    )
}

unsafe extern "system" fn ll_mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wparam as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
        STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                if let Some(st) = guard.as_mut() {
                    st.engine.reset();
                }
            }
        });
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) };
    }

    let kb = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
    if kb.dwExtraInfo == INJECT_TAG || (kb.flags & LLKHF_INJECTED) != 0 {
        return unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) };
    }

    let msg = wparam as u32;
    let is_down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
    let is_up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
    let vk = kb.vkCode;

    let mut swallow = false;
    let mut pending_edit: Option<Edit> = None;

    STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else { return };
        let Some(st) = guard.as_mut() else { return };

        // Track clean Ctrl+Shift chord without firing on Ctrl+Shift+Other (e.g. Ctrl+Shift+Esc).
        let is_ctrl = matches!(vk as u16, VK_CONTROL | VK_LCONTROL | VK_RCONTROL);
        let is_shift = matches!(vk as u16, VK_SHIFT | VK_LSHIFT | VK_RSHIFT);

        if is_ctrl {
            if is_down {
                st.ctrl_down = true;
                if st.shift_down && !st.combo_dirtied {
                    st.combo_armed = true;
                }
            } else if is_up {
                if st.cfg.hotkey == ToggleHotkey::CtrlShift
                    && st.combo_armed
                    && !st.combo_dirtied
                {
                    toggle_enabled(st);
                    st.combo_armed = false;
                }
                st.ctrl_down = false;
                if !st.shift_down {
                    st.combo_armed = false;
                    st.combo_dirtied = false;
                }
            }
            return;
        }

        if is_shift {
            if is_down {
                st.shift_down = true;
                if st.ctrl_down && !st.combo_dirtied {
                    st.combo_armed = true;
                }
            } else if is_up {
                if st.cfg.hotkey == ToggleHotkey::CtrlShift
                    && st.combo_armed
                    && !st.combo_dirtied
                {
                    toggle_enabled(st);
                    st.combo_armed = false;
                }
                st.shift_down = false;
                if !st.ctrl_down {
                    st.combo_armed = false;
                    st.combo_dirtied = false;
                }
            }
            return;
        }

        if !is_down {
            return;
        }

        // Any non-Ctrl/Shift key while Ctrl or Shift is down dirties the Ctrl+Shift chord.
        if st.ctrl_down || st.shift_down {
            st.combo_dirtied = true;
        }

        let ctrl = is_key_down(VK_CONTROL as i32) || st.ctrl_down;
        let alt = is_key_down(VK_MENU as i32)
            || is_key_down(VK_LMENU as i32)
            || is_key_down(VK_RMENU as i32);
        let win = is_key_down(VK_LWIN as i32) || is_key_down(VK_RWIN as i32);
        let shift = is_key_down(VK_SHIFT as i32) || st.shift_down;

        // Alt+Z toggle hotkey
        if st.cfg.hotkey == ToggleHotkey::AltZ && alt && !ctrl && !win && !shift && vk == 0x5A {
            toggle_enabled(st);
            swallow = true;
            return;
        }

        // Any system shortcut resets buffer and passes through untouched.
        if ctrl || alt || win {
            st.engine.reset();
            return;
        }

        // Reset buffer when foreground window changes.
        let fg = unsafe { GetForegroundWindow() };
        if fg != st.last_fg {
            st.last_fg = fg;
            st.engine.reset();
        }

        if !st.cfg.enabled {
            return;
        }

        if vk == VK_BACK as u32 {
            st.engine.backspace();
            return;
        }

        if is_word_reset_vk(vk) {
            st.engine.reset();
            return;
        }

        if let Some(ch) = vk_to_ascii(vk, shift, is_caps_on()) {
            if let Some(edit) = st.engine.feed(ch, &st.cfg) {
                pending_edit = Some(edit);
                swallow = true;
            }
        } else {
            // Punctuation or unknown printable key breaks the word.
            st.engine.reset();
        }
    });

    if let Some(edit) = pending_edit {
        send_edit(&edit);
    }

    if swallow {
        1
    } else {
        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }
}

fn toggle_enabled(st: &mut AppState) {
    st.cfg.enabled = !st.cfg.enabled;
    st.engine.reset();
    st.cfg.save();
    update_tray(st, NIM_MODIFY);
}

/// Draws a crisp 32x32 rounded badge icon ('V' red for Vietnamese, 'E' blue-slate for English).
fn create_badge_icon(letter: &str, rgb: u32) -> HICON {
    const SIZE: i32 = 32;
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE,
            biHeight: -SIZE,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut core::ffi::c_void = null_mut();
        let color_bmp: HBITMAP = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let old_bmp = SelectObject(dc, color_bmp as _);

        let brush = CreateSolidBrush(rgb);
        let pen = CreatePen(PS_SOLID, 1, rgb);
        let old_b = SelectObject(dc, brush as _);
        let old_p = SelectObject(dc, pen as _);
        RoundRect(dc, 1, 1, SIZE - 1, SIZE - 1, 9, 9);

        let face = wide("Segoe UI");
        let font = CreateFontW(
            -22,
            0,
            0,
            0,
            FW_BOLD as i32,
            0,
            0,
            0,
            0,
            0,
            0,
            5, // CLEARTYPE_QUALITY
            0,
            face.as_ptr(),
        );
        let old_f = SelectObject(dc, font as _);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0x00FF_FFFF);
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: SIZE,
            bottom: SIZE,
        };
        let txt = wide(letter);
        DrawTextW(
            dc,
            txt.as_ptr(),
            -1,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Set alpha channel to opaque on drawn pixels, transparent on rounded corners.
        if !bits.is_null() {
            let px = std::slice::from_raw_parts_mut(bits as *mut u32, (SIZE * SIZE) as usize);
            for p in px.iter_mut() {
                if *p != 0 {
                    *p |= 0xFF00_0000;
                }
            }
        }

        // Empty monochrome mask bitmap (alpha channel in color_bmp defines transparency).
        let mut mask_bits: *mut core::ffi::c_void = null_mut();
        let mask_bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut mask_bits, null_mut(), 0);

        SelectObject(dc, old_f);
        SelectObject(dc, old_b);
        SelectObject(dc, old_p);
        SelectObject(dc, old_bmp);
        DeleteObject(font as _);
        DeleteObject(brush as _);
        DeleteObject(pen as _);
        DeleteDC(dc);

        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&ii);
        DeleteObject(color_bmp as _);
        DeleteObject(mask_bmp as _);
        icon
    }
}

fn update_tray(st: &AppState, msg: u32) {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = st.hwnd;
    nid.uID = TRAY_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = if st.cfg.enabled { st.icon_vn } else { st.icon_en };
    let method = match st.cfg.method {
        InputMethod::Telex => "Telex",
        InputMethod::Vni => "VNI",
    };
    let hk = match st.cfg.hotkey {
        ToggleHotkey::CtrlShift => "Ctrl+Shift",
        ToggleHotkey::AltZ => "Alt+Z",
    };
    let tip = format!(
        "WinRust UniKey: {} ({} | {})",
        if st.cfg.enabled { "Tiếng Việt" } else { "English" },
        method,
        hk
    );
    for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *dst = src;
    }
    unsafe {
        Shell_NotifyIconW(msg, &nid);
    }
}

fn remove_tray(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn is_vietnamese_ui() -> bool {
    let parse = |raw: &str| -> Option<bool> {
        let s = raw.strip_prefix('\u{feff}').unwrap_or(raw).trim().to_ascii_lowercase();
        if s.is_empty() || s == "auto" {
            None
        } else {
            Some(s.starts_with("vi"))
        }
    };
    for root_var in ["APPDATA", "ProgramData"] {
        if let Some(root) = std::env::var_os(root_var) {
            let p = std::path::PathBuf::from(root).join("WinRust").join("lang.txt");
            if let Ok(text) = std::fs::read_to_string(p) {
                if !text.trim().is_empty() {
                    if let Some(is_vi) = parse(&text) {
                        return is_vi;
                    }
                    return (unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3FF) == 0x2A;
                }
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let cfg = std::path::PathBuf::from(local).join("Smooth").join("config.toml");
        if let Ok(text) = std::fs::read_to_string(cfg) {
            let mut in_general = false;
            for line in text.lines() {
                let t = line.trim();
                if t.starts_with('[') && t.ends_with(']') {
                    in_general = t.eq_ignore_ascii_case("[general]");
                } else if in_general {
                    if let Some((k, v)) = t.split_once('=') {
                        if k.trim() == "language" {
                            let val = v.trim().trim_matches('"').trim_matches('\'');
                            if let Some(is_vi) = parse(val) {
                                return is_vi;
                            }
                        }
                    }
                }
            }
        }
    }
    (unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3FF) == 0x2A
}

/// Displays the popup menu WITHOUT holding any RefCell borrow on `STATE` (TrackPopupMenu runs a modal loop).
fn show_tray_menu(hwnd: HWND, cfg: &Config) -> usize {
    unsafe {
        let menu = CreatePopupMenu();
        let chk = |on: bool| MF_STRING | if on { MF_CHECKED } else { MF_UNCHECKED };
        let hk_str = match cfg.hotkey {
            ToggleHotkey::CtrlShift => "Ctrl+Shift",
            ToggleHotkey::AltZ => "Alt+Z",
        };
        let vi = is_vietnamese_ui();
        let t_toggle = wide(&if vi {
            format!("Bật gõ Tiếng Việt ({hk_str})")
        } else {
            format!("Enable Vietnamese input ({hk_str})")
        });
        let t_telex = wide(if vi { "Kiểu gõ: Telex" } else { "Input method: Telex" });
        let t_vni = wide(if vi { "Kiểu gõ: VNI" } else { "Input method: VNI" });
        let t_modern = wide(if vi { "Bỏ dấu kiểu mới (oà, uý)" } else { "Modern tone placement (oà, uý)" });
        let t_restore = wide(if vi { "Tự khôi phục từ tiếng Anh" } else { "Auto-restore English words" });
        let t_hk1 = wide(if vi { "Phím chuyển: Ctrl + Shift" } else { "Switch hotkey: Ctrl + Shift" });
        let t_hk2 = wide(if vi { "Phím chuyển: Alt + Z" } else { "Switch hotkey: Alt + Z" });
        let t_exit = wide(if vi { "Thoát WinRust UniKey" } else { "Exit WinRust UniKey" });

        AppendMenuW(menu, chk(cfg.enabled), IDM_TOGGLE, t_toggle.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, chk(cfg.method == InputMethod::Telex), IDM_TELEX, t_telex.as_ptr());
        AppendMenuW(menu, chk(cfg.method == InputMethod::Vni), IDM_VNI, t_vni.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, chk(cfg.modern_tone), IDM_MODERN, t_modern.as_ptr());
        AppendMenuW(menu, chk(cfg.auto_restore_english), IDM_AUTORESTORE, t_restore.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, chk(cfg.hotkey == ToggleHotkey::CtrlShift), IDM_HK_CTRLSHIFT, t_hk1.as_ptr());
        AppendMenuW(menu, chk(cfg.hotkey == ToggleHotkey::AltZ), IDM_HK_ALTZ, t_hk2.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, IDM_EXIT, t_exit.as_ptr());

        let mut pt: POINT = std::mem::zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        ) as usize;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        cmd
    }
}

fn apply_menu_command(id: usize) {
    if id == 0 {
        return;
    }
    let mut should_quit = false;
    STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else { return };
        let Some(st) = guard.as_mut() else { return };
        match id {
            IDM_TOGGLE => toggle_enabled(st),
            IDM_TELEX => {
                st.cfg.method = InputMethod::Telex;
                st.engine.reset();
                st.cfg.save();
                update_tray(st, NIM_MODIFY);
            }
            IDM_VNI => {
                st.cfg.method = InputMethod::Vni;
                st.engine.reset();
                st.cfg.save();
                update_tray(st, NIM_MODIFY);
            }
            IDM_MODERN => {
                st.cfg.modern_tone = !st.cfg.modern_tone;
                st.cfg.save();
            }
            IDM_AUTORESTORE => {
                st.cfg.auto_restore_english = !st.cfg.auto_restore_english;
                st.cfg.save();
            }
            IDM_HK_CTRLSHIFT => {
                st.cfg.hotkey = ToggleHotkey::CtrlShift;
                st.cfg.save();
                update_tray(st, NIM_MODIFY);
            }
            IDM_HK_ALTZ => {
                st.cfg.hotkey = ToggleHotkey::AltZ;
                st.cfg.save();
                update_tray(st, NIM_MODIFY);
            }
            IDM_EXIT => should_quit = true,
            _ => {}
        }
    });
    if should_quit {
        unsafe { PostQuitMessage(0) };
    }
}

fn open_menu_safely() {
    let snapshot = STATE.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|st| (st.hwnd, st.cfg.clone())))
    });
    if let Some((hwnd, cfg)) = snapshot {
        let cmd = show_tray_menu(hwnd, &cfg);
        apply_menu_command(cmd);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_TRAY {
        let ev = (lparam & 0xFFFF) as u32;
        match ev {
            WM_LBUTTONUP => {
                STATE.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(st) = guard.as_mut() {
                            toggle_enabled(st);
                        }
                    }
                });
            }
            WM_RBUTTONUP | WM_CONTEXTMENU => open_menu_safely(),
            _ => {}
        }
        return 0;
    }

    if msg == WM_OPEN_MENU {
        open_menu_safely();
        return 0;
    }

    if msg == WM_COMMAND {
        apply_menu_command(wparam & 0xFFFF);
        return 0;
    }

    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return 0;
    }

    // Re-add tray icon automatically if Explorer/Smooth shell restarts.
    let readd = STATE.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|st| st.taskbar_msg != 0 && msg == st.taskbar_msg)
    });
    if readd {
        STATE.with(|cell| {
            if let Some(st) = cell.borrow().as_ref() {
                update_tray(st, NIM_ADD);
            }
        });
        return 0;
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn main() {
    // Handle --version quickly for smoke checks.
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("rs-unikey {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    unsafe {
        let cls = wide("WinRustUniKeyHost");
        let mutex = CreateMutexW(null(), 1, wide(r"Local\WinRustUniKeySingle").as_ptr());
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            // Launching WinRust UniKey again (e.g. from Start Menu) opens its settings menu directly.
            let existing = FindWindowW(cls.as_ptr(), null());
            if !existing.is_null() {
                PostMessageW(existing, WM_OPEN_MENU, 0, 0);
            }
            return;
        }

        let hinst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            lpszClassName: cls.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            wide("WinRust UniKey").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );

        let icon_vn = create_badge_icon("V", 0x002B_2B_D9); // BGR: crisp crimson red
        let icon_en = create_badge_icon("E", 0x00B8_6E_2E); // BGR: calm steel blue
        let taskbar_msg = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());

        // Allow Limited-privilege Smooth tray & Start Menu to deliver tray clicks/open-menu across UIPI.
        ChangeWindowMessageFilterEx(hwnd, WM_TRAY, MSGFLT_ALLOW, null_mut());
        ChangeWindowMessageFilterEx(hwnd, WM_OPEN_MENU, MSGFLT_ALLOW, null_mut());
        if taskbar_msg != 0 {
            ChangeWindowMessageFilterEx(hwnd, taskbar_msg, MSGFLT_ALLOW, null_mut());
        }

        let state = AppState {
            cfg: Config::load(),
            engine: Engine::new(),
            hwnd,
            icon_vn,
            icon_en,
            last_fg: null_mut(),
            taskbar_msg,
            ctrl_down: false,
            shift_down: false,
            combo_armed: false,
            combo_dirtied: false,
        };
        update_tray(&state, NIM_ADD);
        STATE.with(|cell| *cell.borrow_mut() = Some(state));

        let kb_hook: HHOOK = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), hinst, 0);
        let ms_hook: HHOOK = SetWindowsHookExW(WH_MOUSE_LL, Some(ll_mouse_proc), hinst, 0);

        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }

        if !kb_hook.is_null() {
            UnhookWindowsHookEx(kb_hook);
        }
        if !ms_hook.is_null() {
            UnhookWindowsHookEx(ms_hook);
        }
        remove_tray(hwnd);
        STATE.with(|cell| {
            if let Some(st) = cell.borrow_mut().take() {
                DestroyIcon(st.icon_vn);
                DestroyIcon(st.icon_en);
            }
        });
    }
}
