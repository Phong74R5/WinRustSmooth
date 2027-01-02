//! Automatic conflict prevention between `rs-unikey`, Windows' built-in IMEs
//! (Vietnamese Telex/VNI, Microsoft CJK IMEs), and third-party hook-based IMEs
//! (UniKey, EVKey, OpenKey, GoTiengViet, VietKey).

use std::mem::size_of;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, PostMessageW, WM_INPUTLANGCHANGEREQUEST,
};

/// Known hook-based Vietnamese IMEs that would fight `rs-unikey` if run simultaneously.
const COMPETING_IMES: &[&str] = &[
    "unikeynt.exe",
    "unikey.exe",
    "unikey64.exe",
    "unikey32.exe",
    "evkey.exe",
    "evkey64.exe",
    "evkey32.exe",
    "openkey.exe",
    "openkey64.exe",
    "openkey32.exe",
    "gotiengviet.exe",
    "vietkey.exe",
];

pub fn is_competing_ime_exe(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower != "rs-unikey.exe" && COMPETING_IMES.contains(&lower.as_str())
}

/// Primary language IDs where Windows' own IME / non-Latin layout would double-transform
/// keystrokes alongside `rs-unikey`.
pub fn is_conflicting_windows_lang(lang_id: u16) -> bool {
    let primary = lang_id & 0x03FF;
    matches!(
        primary,
        0x2A // Vietnamese (Windows Telex / VNI / Number Key-based)
            | 0x04 // Chinese (Microsoft Pinyin / Bopomofo / Cangjie)
            | 0x11 // Japanese (Microsoft IME)
            | 0x12 // Korean (Microsoft IME)
            | 0x19 // Russian Cyrillic
            | 0x22 // Ukrainian Cyrillic
            | 0x08 // Greek
            | 0x01 // Arabic
            | 0x1E // Thai
            | 0x39 // Hindi Devanagari
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutGuard {
    /// Foreground window uses a safe Latin base layout (e.g. `en-US`); `rs-unikey` runs normally.
    Clear,
    /// Foreground window had a conflicting Windows IME/layout and we requested switching it to `en-US`.
    SwitchedToEnglish,
    /// Foreground window uses a conflicting Windows IME/layout and no English layout is installed to switch to.
    YieldToWindowsIme,
}

/// Scans running processes for a competing third-party Vietnamese IME.
pub fn detect_competing_ime() -> Option<String> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return None;
        }
        let self_pid = GetCurrentProcessId();
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                if entry.th32ProcessID != self_pid {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if is_competing_ime_exe(&name) {
                        found = Some(name);
                        break;
                    }
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

/// Finds an installed English Windows keyboard layout (`en-US` `0x0409` preferred) to snap back to.
fn find_english_layout() -> Option<isize> {
    unsafe {
        let count = GetKeyboardLayoutList(0, null_mut());
        if count <= 0 {
            return None;
        }
        let mut list = vec![null_mut(); count as usize];
        let got = GetKeyboardLayoutList(count, list.as_mut_ptr());
        if got <= 0 {
            return None;
        }
        let mut fallback = None;
        for &hkl in &list[..got as usize] {
            let lang_id = (hkl as usize & 0xFFFF) as u16;
            if lang_id == 0x0409 {
                return Some(hkl as isize);
            }
            if (lang_id & 0x03FF) == 0x09 && fallback.is_none() {
                fallback = Some(hkl as isize);
            }
        }
        fallback
    }
}

/// Ensures the foreground window isn't simultaneously running Windows' built-in Vietnamese/CJK IME.
/// If Windows' Vietnamese/non-Latin layout is active and `en-US` is available, automatically snaps
/// the window back to `en-US` so only `rs-unikey` processes typing.
pub fn guard_windows_layout(fg: HWND) -> LayoutGuard {
    if fg.is_null() {
        return LayoutGuard::Clear;
    }
    unsafe {
        let tid = GetWindowThreadProcessId(fg, null_mut());
        if tid == 0 {
            return LayoutGuard::Clear;
        }
        let hkl = GetKeyboardLayout(tid);
        let lang_id = (hkl as usize & 0xFFFF) as u16;
        if !is_conflicting_windows_lang(lang_id) {
            return LayoutGuard::Clear;
        }
        if let Some(en_hkl) = find_english_layout() {
            PostMessageW(fg, WM_INPUTLANGCHANGEREQUEST, 0, en_hkl);
            LayoutGuard::SwitchedToEnglish
        } else {
            LayoutGuard::YieldToWindowsIme
        }
    }
}

pub struct ConflictGuard {
    competing: Option<String>,
    last_scan: Option<Instant>,
}

impl ConflictGuard {
    const SCAN_INTERVAL: Duration = Duration::from_secs(3);

    pub fn new() -> Self {
        let mut g = Self {
            competing: None,
            last_scan: None,
        };
        g.refresh_now();
        g
    }

    /// Forces an immediate process scan; returns true if competing IME status changed.
    pub fn refresh_now(&mut self) -> bool {
        let next = detect_competing_ime();
        self.last_scan = Some(Instant::now());
        let changed = self.competing != next;
        self.competing = next;
        changed
    }

    /// Throttled check safe to call on keystrokes (scans at most once every 3 seconds).
    /// Returns `(competing_name, status_changed)`.
    pub fn check_competing(&mut self) -> (Option<&str>, bool) {
        let due = self
            .last_scan
            .is_none_or(|t| t.elapsed() >= Self::SCAN_INTERVAL);
        let changed = if due { self.refresh_now() } else { false };
        (self.competing.as_deref(), changed)
    }

    pub fn competing_name(&self) -> Option<&str> {
        self.competing.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_known_competing_imes_without_matching_self() {
        for exe in [
            "UniKeyNT.exe",
            "unikey.exe",
            "EVKey64.exe",
            "evkey32.exe",
            "OpenKey64.exe",
            "GoTiengViet.exe",
            "VietKey.exe",
        ] {
            assert!(is_competing_ime_exe(exe), "{exe} should be detected");
        }
        for safe in ["rs-unikey.exe", "RS-UNIKEY.EXE", "smooth.exe", "chrome.exe", "notepad.exe"] {
            assert!(!is_competing_ime_exe(safe), "{safe} must not conflict");
        }
    }

    #[test]
    fn identifies_conflicting_windows_ime_langids() {
        assert!(is_conflicting_windows_lang(0x042A)); // Vietnamese
        assert!(is_conflicting_windows_lang(0x0411)); // Japanese
        assert!(is_conflicting_windows_lang(0x0412)); // Korean
        assert!(is_conflicting_windows_lang(0x0804)); // Chinese Simplified
        assert!(is_conflicting_windows_lang(0x0404)); // Chinese Traditional
        assert!(is_conflicting_windows_lang(0x0419)); // Russian
        assert!(!is_conflicting_windows_lang(0x0409)); // English US
        assert!(!is_conflicting_windows_lang(0x0809)); // English UK
        assert!(!is_conflicting_windows_lang(0x040C)); // French
        assert!(!is_conflicting_windows_lang(0x0407)); // German
    }
}
