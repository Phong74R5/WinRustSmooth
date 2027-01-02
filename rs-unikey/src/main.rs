#![windows_subsystem = "windows"]
//! rs-unikey: lightweight native Rust multi-language IME for WinRustSmooth.
//! Supports Vietnamese (Telex & VNI), Japanese (Hiragana & Katakana), Korean (2-Beolsik Hangul),
//! Chinese (Pinyin tones), Russian & Ukrainian Phonetic, European Accents, Greek, Arabic, Thai
//! Kedmanee, and Hindi Devanagari, with 40-language UI localization synced with WinRustSmooth.

mod config;
mod conflict;
mod engine;
mod i18n;
mod world;

use config::{Config, InputMethod, ToggleHotkey};
use conflict::{ConflictGuard, LayoutGuard};
use engine::{Edit, Engine};
use world::WorldEngine;
use std::cell::RefCell;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, FW_BOLD, HBITMAP, PS_SOLID, RoundRect, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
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
    GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, HHOOK, HICON,
    HWND_BROADCAST, ICONINFO,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
    MSGFLT_ALLOW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, SetWindowsHookExW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY,
    TPM_RETURNCMD, TrackPopupMenu, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_NULL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

const INJECT_TAG: usize = 0x5253_564E; // "RSVN"
const WM_TRAY: u32 = WM_APP + 1;
const WM_OPEN_MENU: u32 = WM_APP + 2;
const TRAY_ID: u32 = 1;

const IDM_TOGGLE: usize = 1001;
const IDM_MODERN: usize = 1004;
const IDM_AUTORESTORE: usize = 1005;
const IDM_HK_CTRLSHIFT: usize = 1006;
const IDM_HK_ALTZ: usize = 1007;
const IDM_EXIT: usize = 1009;
const IDM_METHOD_BASE: usize = 1100; // 1100..1100+InputMethod::ALL.len()

struct AppState {
    cfg: Config,
    engine: Engine,
    world: WorldEngine,
    hwnd: HWND,
    icon_active_method: InputMethod,
    icon_active: HICON,
    icon_en: HICON,
    last_fg: HWND,
    last_fg_browser: bool,
    conflict: ConflictGuard,
    taskbar_msg: u32,
    style_msg: u32,
    reload_msg: u32,
    state_msg: u32,
    // Ctrl+Shift clean chord state
    ctrl_down: bool,
    shift_down: bool,
    combo_armed: bool,
    combo_dirtied: bool,
}

impl AppState {
    fn reset_engines(&mut self) {
        self.engine.reset();
        self.world.reset();
    }

    fn sync_active_icon(&mut self) {
        if self.icon_active_method != self.cfg.method {
            let (badge, color) = self.cfg.method.badge();
            let new_icon = create_badge_icon(badge, color);
            if !self.icon_active.is_null() {
                unsafe { DestroyIcon(self.icon_active) };
            }
            self.icon_active = new_icon;
            self.icon_active_method = self.cfg.method;
        }
    }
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

const EMPTY_CHAR: u16 = 0x202F; // Narrow No-Break Space: cancels Chrome/Edge Omnibox inline autocomplete selection before backspacing.
const VK_BACK_SCAN: u16 = 0x0E;

fn is_browser_exe_name(exe_name: &str) -> bool {
    matches!(
        exe_name.to_ascii_lowercase().as_str(),
        "chrome.exe"
            | "msedge.exe"
            | "brave.exe"
            | "coccoc.exe"
            | "browser.exe"
            | "opera.exe"
            | "opera_gx.exe"
            | "vivaldi.exe"
            | "firefox.exe"
            | "zen.exe"
            | "waterfox.exe"
            | "floorp.exe"
            | "librewolf.exe"
            | "arc.exe"
            | "chromium.exe"
            | "thorium.exe"
            | "comet.exe"
            | "dia.exe"
            | "yandex.exe"
            | "excel.exe"
    )
}

fn is_browser_autocomplete_host(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return false;
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc.is_null() {
            return false;
        }
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(proc);
        if !ok || len == 0 {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let name = path.rsplit(['\\', '/']).next().unwrap_or("");
        is_browser_exe_name(name)
    }
}

fn push_unicode(inputs: &mut Vec<INPUT>, unit: u16) {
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

fn push_backspace(inputs: &mut Vec<INPUT>) {
    inputs.push(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_BACK,
                wScan: VK_BACK_SCAN,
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
                wScan: VK_BACK_SCAN,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: INJECT_TAG,
            },
        },
    });
}

fn build_edit_inputs(edit: &Edit, browser_autocomplete_fix: bool) -> Vec<INPUT> {
    let utf16: Vec<u16> = edit.insert.encode_utf16().collect();
    let fix = browser_autocomplete_fix && edit.backspaces > 0;
    let total_bs = edit.backspaces + usize::from(fix);
    let mut inputs: Vec<INPUT> =
        Vec::with_capacity((usize::from(fix) + total_bs + utf16.len()) * 2);

    // On Chrome/Edge/Brave/Firefox/Excel address & cell bars, inline autocomplete highlights
    // suggested text (e.g. `le[velup.com]`). Sending an empty char first replaces that highlight
    // so the extra Backspace clears it cleanly and the remaining Backspaces delete the real char.
    if fix {
        push_unicode(&mut inputs, EMPTY_CHAR);
    }

    for _ in 0..total_bs {
        push_backspace(&mut inputs);
    }

    for unit in utf16 {
        push_unicode(&mut inputs, unit);
    }

    inputs
}

fn send_edit(edit: &Edit, browser_autocomplete_fix: bool) {
    let inputs = build_edit_inputs(edit, browser_autocomplete_fix);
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

fn vk_to_ascii(vk: u32, shift: bool, caps: bool, include_punct: bool) -> Option<char> {
    match vk {
        0x41..=0x5A => {
            let upper = shift ^ caps;
            let base = (vk as u8 - 0x41) + if upper { b'A' } else { b'a' };
            Some(base as char)
        }
        0x30..=0x39 if !shift => Some((b'0' + (vk as u8 - 0x30)) as char),
        0x33 if shift && include_punct => Some('#'),
        0x36 if shift && include_punct => Some('^'),
        0xBA if include_punct => Some(if shift { ':' } else { ';' }),
        0xBB if include_punct => Some(if shift { '+' } else { '=' }),
        0xBC if include_punct => Some(if shift { '<' } else { ',' }),
        0xBD if include_punct => Some(if shift { '_' } else { '-' }),
        0xBE if include_punct => Some(if shift { '>' } else { '.' }),
        0xBF if include_punct => Some(if shift { '?' } else { '/' }),
        0xC0 if include_punct => Some(if shift { '~' } else { '`' }),
        0xDB if include_punct => Some(if shift { '{' } else { '[' }),
        0xDD if include_punct => Some(if shift { '}' } else { ']' }),
        0xDE if include_punct => Some(if shift { '"' } else { '\'' }),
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
                    st.reset_engines();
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
    let mut browser_fix = false;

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
            st.reset_engines();
            return;
        }

        // Reset buffer when foreground window changes and cache browser-autocomplete detection.
        let fg = unsafe { GetForegroundWindow() };
        if fg != st.last_fg {
            st.last_fg = fg;
            st.last_fg_browser = is_browser_autocomplete_host(fg);
            st.reset_engines();
        }
        browser_fix = st.last_fg_browser;

        if !st.cfg.enabled {
            return;
        }

        // Yield cleanly if a third-party hook IME (UniKey/EVKey/OpenKey) is running alongside us.
        let (competing, conflict_changed) = st.conflict.check_competing();
        let has_competing = competing.is_some();
        if conflict_changed {
            update_tray(st, NIM_MODIFY);
        }
        if has_competing {
            st.reset_engines();
            return;
        }

        // Prevent double-transformation with Windows' built-in Vietnamese Telex/VNI or CJK IMEs:
        // auto-switch the foreground window back to English (US) when installed, or yield cleanly.
        if conflict::guard_windows_layout(fg) != LayoutGuard::Clear {
            st.reset_engines();
            return;
        }

        if vk == VK_BACK as u32 {
            if st.cfg.method.is_vietnamese() {
                st.engine.backspace();
            } else if let Some(edit) = st.world.backspace(st.cfg.method) {
                pending_edit = Some(edit);
                swallow = true;
            }
            return;
        }

        if is_word_reset_vk(vk) {
            st.reset_engines();
            return;
        }

        let want_punct = !st.cfg.method.is_vietnamese();
        if let Some(ch) = vk_to_ascii(vk, shift, is_caps_on(), want_punct) {
            let edit = if st.cfg.method.is_vietnamese() {
                st.engine.feed(ch, &st.cfg)
            } else {
                st.world.feed(ch, &st.cfg)
            };
            if let Some(edit) = edit {
                pending_edit = Some(edit);
                swallow = true;
            }
        } else {
            // Punctuation or unknown printable key breaks the word.
            st.reset_engines();
        }
    });

    if let Some(edit) = pending_edit {
        send_edit(&edit, browser_fix);
    }

    if swallow {
        1
    } else {
        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }
}

fn notify_state(st: &AppState) {
    if st.state_msg != 0 {
        let method_idx = InputMethod::ALL
            .iter()
            .position(|m| *m == st.cfg.method)
            .unwrap_or(0);
        unsafe {
            PostMessageW(
                HWND_BROADCAST,
                st.state_msg,
                usize::from(st.cfg.enabled),
                method_idx as isize,
            );
        }
    }
}

fn toggle_enabled(st: &mut AppState) {
    st.cfg.enabled = !st.cfg.enabled;
    st.reset_engines();
    st.conflict.refresh_now();
    if st.cfg.enabled {
        let fg = unsafe { GetForegroundWindow() };
        let _ = conflict::guard_windows_layout(fg);
    }
    st.cfg.save();
    update_tray(st, NIM_MODIFY);
    notify_state(st);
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

        let font_h = if letter.chars().count() > 1 { -15 } else { -22 };
        let face = wide("Segoe UI");
        let font = CreateFontW(
            font_h,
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
    let competing = st.conflict.competing_name();
    nid.hIcon = if st.cfg.enabled && competing.is_none() {
        st.icon_active
    } else {
        st.icon_en
    };
    let hk = match st.cfg.hotkey {
        ToggleHotkey::CtrlShift => "Ctrl+Shift",
        ToggleHotkey::AltZ => "Alt+Z",
    };
    let s = i18n::resolve_ui_lang().strings();
    let mode_label = if !st.cfg.enabled {
        s.mode_en
    } else if st.cfg.method.is_vietnamese() {
        s.mode_vi
    } else {
        st.cfg.method.short_name()
    };
    let tip = if let Some(other) = competing {
        format!("WinRust UniKey: Paused ({other} active)")
    } else {
        format!(
            "WinRust UniKey: {} ({} | {})",
            mode_label,
            st.cfg.method.short_name(),
            hk
        )
    };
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

/// Displays the popup menu WITHOUT holding any RefCell borrow on `STATE` (TrackPopupMenu runs a modal loop).
fn show_tray_menu(hwnd: HWND, cfg: &Config) -> usize {
    unsafe {
        let menu = CreatePopupMenu();
        let chk = |on: bool| MF_STRING | if on { MF_CHECKED } else { MF_UNCHECKED };
        let hk_str = match cfg.hotkey {
            ToggleHotkey::CtrlShift => "Ctrl+Shift",
            ToggleHotkey::AltZ => "Alt+Z",
        };
        let s = i18n::resolve_ui_lang().strings();
        let toggle_label = if cfg.method.is_vietnamese() {
            format!("{} ({hk_str})", s.enable_vi)
        } else {
            format!("{} ({hk_str})", cfg.method.short_name())
        };
        let t_toggle = wide(&toggle_label);
        let t_telex = wide(s.method_telex);
        let t_vni = wide(s.method_vni);
        let t_modern = wide(s.modern_tone);
        let t_restore = wide(s.auto_restore);
        let t_hk1 = wide(s.hk_ctrl_shift);
        let t_hk2 = wide(s.hk_alt_z);
        let t_exit = wide(s.exit);

        AppendMenuW(menu, chk(cfg.enabled), IDM_TOGGLE, t_toggle.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());

        // Vietnamese input methods (top section)
        AppendMenuW(menu, chk(cfg.method == InputMethod::Telex), IDM_METHOD_BASE, t_telex.as_ptr());
        AppendMenuW(menu, chk(cfg.method == InputMethod::Vni), IDM_METHOD_BASE + 1, t_vni.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());

        // World input methods (East Asia, Cyrillic, Europe, Greek, Arabic, Thai, Hindi)
        for (idx, method) in InputMethod::ALL.iter().enumerate().skip(2) {
            if matches!(
                method,
                InputMethod::RussianPhonetic | InputMethod::ArabicPhonetic
            ) {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
            let lbl = wide(method.display_name());
            AppendMenuW(menu, chk(cfg.method == *method), IDM_METHOD_BASE + idx, lbl.as_ptr());
        }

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
        if id >= IDM_METHOD_BASE && id < IDM_METHOD_BASE + InputMethod::ALL.len() {
            let method = InputMethod::ALL[id - IDM_METHOD_BASE];
            st.cfg.method = method;
            st.cfg.enabled = true;
            st.reset_engines();
            st.sync_active_icon();
            st.cfg.save();
            update_tray(st, NIM_MODIFY);
            notify_state(st);
            return;
        }
        match id {
            IDM_TOGGLE => toggle_enabled(st),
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
                notify_state(st);
            }
            IDM_HK_ALTZ => {
                st.cfg.hotkey = ToggleHotkey::AltZ;
                st.cfg.save();
                update_tray(st, NIM_MODIFY);
                notify_state(st);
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

    // Re-add tray icon on shell restart, refresh tooltip on language broadcast, or reload config live from WinRust Settings.
    let (readd, refresh_lang, reload_cfg) = STATE.with(|cell| {
        cell.borrow().as_ref().map_or((false, false, false), |st| {
            (
                st.taskbar_msg != 0 && msg == st.taskbar_msg,
                st.style_msg != 0 && msg == st.style_msg,
                st.reload_msg != 0 && msg == st.reload_msg,
            )
        })
    });
    if reload_cfg {
        STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                if let Some(st) = guard.as_mut() {
                    st.cfg = Config::load();
                    st.reset_engines();
                    st.conflict.refresh_now();
                    if st.cfg.enabled {
                        let fg = unsafe { GetForegroundWindow() };
                        let _ = conflict::guard_windows_layout(fg);
                    }
                    st.sync_active_icon();
                    update_tray(st, NIM_MODIFY);
                }
            }
        });
        return 0;
    }
    if readd || refresh_lang {
        STATE.with(|cell| {
            if let Some(st) = cell.borrow().as_ref() {
                update_tray(st, if readd { NIM_ADD } else { NIM_MODIFY });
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

        let cfg = Config::load();
        let (badge, badge_color) = cfg.method.badge();
        let icon_active = create_badge_icon(badge, badge_color);
        let icon_en = create_badge_icon("E", 0x00B8_6E_2E); // BGR: calm steel blue
        let taskbar_msg = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        let style_msg = RegisterWindowMessageW(wide("WinRustStyleChanged").as_ptr());
        let reload_msg = RegisterWindowMessageW(wide("WinRustUniKeyReload").as_ptr());
        let state_msg = RegisterWindowMessageW(wide("WinRustUniKeyState").as_ptr());

        // Allow Limited-privilege Smooth tray, Settings & Start Menu to deliver messages across UIPI.
        ChangeWindowMessageFilterEx(hwnd, WM_TRAY, MSGFLT_ALLOW, null_mut());
        ChangeWindowMessageFilterEx(hwnd, WM_OPEN_MENU, MSGFLT_ALLOW, null_mut());
        if taskbar_msg != 0 {
            ChangeWindowMessageFilterEx(hwnd, taskbar_msg, MSGFLT_ALLOW, null_mut());
        }
        if style_msg != 0 {
            ChangeWindowMessageFilterEx(hwnd, style_msg, MSGFLT_ALLOW, null_mut());
        }
        if reload_msg != 0 {
            ChangeWindowMessageFilterEx(hwnd, reload_msg, MSGFLT_ALLOW, null_mut());
        }

        let state = AppState {
            icon_active_method: cfg.method,
            cfg,
            engine: Engine::new(),
            world: WorldEngine::new(),
            hwnd,
            icon_active,
            icon_en,
            last_fg: null_mut(),
            last_fg_browser: false,
            conflict: ConflictGuard::new(),
            taskbar_msg,
            style_msg,
            reload_msg,
            state_msg,
            ctrl_down: false,
            shift_down: false,
            combo_armed: false,
            combo_dirtied: false,
        };
        update_tray(&state, NIM_ADD);
        notify_state(&state);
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
                DestroyIcon(st.icon_active);
                DestroyIcon(st.icon_en);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_autocomplete_hosts_are_detected() {
        for exe in ["chrome.exe", "CHROME.EXE", "msedge.exe", "brave.exe", "coccoc.exe", "firefox.exe", "opera.exe", "vivaldi.exe", "arc.exe", "zen.exe", "EXCEL.EXE"] {
            assert!(is_browser_exe_name(exe), "{exe} should enable autocomplete fix");
        }
        for exe in ["notepad.exe", "WINWORD.EXE", "Code.exe", "WindowsTerminal.exe"] {
            assert!(!is_browser_exe_name(exe), "{exe} should not enable autocomplete fix");
        }
    }

    #[test]
    fn chrome_autocomplete_fix_prepends_empty_char_and_extra_backspace() {
        let edit = Edit {
            backspaces: 1,
            insert: "ê".into(),
        };
        let normal = build_edit_inputs(&edit, false);
        assert_eq!(normal.len(), 4); // 1 BS (down/up) + 1 char (down/up)

        let chrome = build_edit_inputs(&edit, true);
        assert_eq!(chrome.len(), 8); // 0x202F (down/up) + 2 BS (down/up) + 'ê' (down/up)
        unsafe {
            assert_eq!(chrome[0].Anonymous.ki.wScan, EMPTY_CHAR);
            assert_eq!(chrome[2].Anonymous.ki.wVk, VK_BACK);
            assert_eq!(chrome[2].Anonymous.ki.wScan, VK_BACK_SCAN);
            assert_eq!(chrome[4].Anonymous.ki.wVk, VK_BACK);
            assert_eq!(chrome[6].Anonymous.ki.wScan, 'ê' as u16);
        }

        // Zero-backspace edits never send EMPTY_CHAR or extra backspaces.
        let no_bs = Edit {
            backspaces: 0,
            insert: "あ".into(),
        };
        assert_eq!(build_edit_inputs(&no_bs, true).len(), 2);
    }
}
