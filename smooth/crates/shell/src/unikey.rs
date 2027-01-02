//! WinRust UniKey status bridge + live taskbar Keycaster engine for Smooth.
//! Reads/writes `%APPDATA%\WinRust\unikey.ini`, syncs with `rs-unikey.exe` and WinRust Settings
//! via registered window messages, and formats live keystrokes safely (auto-masking passwords).

use smooth_platform::keys::{MOD_ALT, MOD_CAPS, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW, GetWindowTextW,
    GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW, GUITHREADINFO, GWL_STYLE,
    HWND_BROADCAST,
};

#[derive(Clone, Copy, Debug)]
pub struct MethodInfo {
    pub id: &'static str,
    pub badge: &'static str,
    pub display_name: &'static str,
}

pub const METHODS: [MethodInfo; 13] = [
    MethodInfo { id: "telex", badge: "V", display_name: "Tiếng Việt — Telex" },
    MethodInfo { id: "vni", badge: "V", display_name: "Tiếng Việt — VNI" },
    MethodInfo { id: "ja_hiragana", badge: "あ", display_name: "日本語 — Romaji → ひらがな" },
    MethodInfo { id: "ja_katakana", badge: "ア", display_name: "日本語 — Romaji → カタカナ" },
    MethodInfo { id: "ko_hangul", badge: "한", display_name: "한국어 — 2-Beolsik 한글" },
    MethodInfo { id: "zh_pinyin", badge: "拼", display_name: "中文 — Pinyin Tones (拼音)" },
    MethodInfo { id: "ru_phonetic", badge: "RU", display_name: "Русский — Phonetic" },
    MethodInfo { id: "uk_phonetic", badge: "UK", display_name: "Українська — Phonetic" },
    MethodInfo { id: "eu_compose", badge: "EU", display_name: "European — Accents" },
    MethodInfo { id: "el_phonetic", badge: "EL", display_name: "Ελληνικά — Greek Phonetic" },
    MethodInfo { id: "ar_phonetic", badge: "ع", display_name: "العربية — Arabic Phonetic" },
    MethodInfo { id: "th_kedmanee", badge: "ท", display_name: "ไทย — Kedmanee" },
    MethodInfo { id: "hi_phonetic", badge: "हि", display_name: "हिन्दी — Devanagari" },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnikeyState {
    pub available: bool,
    pub enabled: bool,
    pub method: usize,
    pub modern_tone: bool,
    pub auto_restore_english: bool,
    pub hotkey_alt_z: bool,
    pub keycaster: bool,
}

impl Default for UnikeyState {
    fn default() -> Self {
        Self {
            available: false,
            enabled: true,
            method: 0,
            modern_tone: true,
            auto_restore_english: true,
            hotkey_alt_z: false,
            keycaster: false,
        }
    }
}

impl UnikeyState {
    pub fn ini_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("WinRust").join("unikey.ini")
    }

    fn companion_exe() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("rs-unikey.exe")))
            .filter(|p| p.is_file())
    }

    pub fn parse(text: &str) -> Self {
        let mut s = Self {
            available: true,
            enabled: true,
            method: 0,
            modern_tone: true,
            auto_restore_english: true,
            hotkey_alt_z: false,
            keycaster: true,
        };
        for line in text.lines() {
            let Some((k, v)) = line.trim().split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "enabled" => s.enabled = v != "0" && !v.eq_ignore_ascii_case("false"),
                "method" => {
                    let lo = v.to_ascii_lowercase();
                    if let Some(i) = METHODS.iter().position(|m| m.id == lo) {
                        s.method = i;
                    }
                }
                "modern_tone" => s.modern_tone = v != "0" && !v.eq_ignore_ascii_case("false"),
                "auto_restore_english" => {
                    s.auto_restore_english = v != "0" && !v.eq_ignore_ascii_case("false");
                }
                "hotkey" => s.hotkey_alt_z = v.eq_ignore_ascii_case("alt_z"),
                "keycaster" => s.keycaster = v != "0" && !v.eq_ignore_ascii_case("false"),
                _ => {}
            }
        }
        s
    }

    pub fn format(&self) -> String {
        format!(
            "enabled={}\nmethod={}\nmodern_tone={}\nauto_restore_english={}\nhotkey={}\nkeycaster={}\n",
            u8::from(self.enabled),
            self.method_info().id,
            u8::from(self.modern_tone),
            u8::from(self.auto_restore_english),
            if self.hotkey_alt_z { "alt_z" } else { "ctrl_shift" },
            u8::from(self.keycaster),
        )
    }

    /// Loads live state from `%APPDATA%\WinRust\unikey.ini`. Returns `(changed, ime_changed)`.
    pub fn reload(&mut self) -> (bool, bool) {
        let path = Self::ini_path();
        let has_exe = Self::companion_exe().is_some();
        let next = match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(_) if has_exe => Self {
                available: true,
                enabled: true,
                method: 0,
                modern_tone: true,
                auto_restore_english: true,
                hotkey_alt_z: false,
                keycaster: true,
            },
            Err(_) => Self::default(),
        };
        let ime_changed = self.available && next.available && (self.enabled != next.enabled || self.method != next.method);
        let changed = *self != next;
        *self = next;
        (changed, ime_changed)
    }

    pub fn save_and_notify(&self) {
        let path = Self::ini_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("ini.tmp");
        if std::fs::write(&tmp, self.format()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        } else {
            let _ = std::fs::write(&path, self.format());
        }
        if self.enabled {
            Self::ensure_running();
        }
        broadcast_reload();
    }

    fn ensure_running() {
        // rs-unikey holds Local\WinRustUniKeySingle; launch only if absent.
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
        let running = unsafe {
            match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\WinRustUniKeySingle")) {
                Ok(h) => {
                    let _ = CloseHandle(h);
                    true
                }
                Err(_) => false,
            }
        };
        if running {
            return;
        }
        if let Some(exe) = Self::companion_exe() {
            smooth_platform::util::open(&exe.to_string_lossy());
        }
    }

    pub fn method_info(&self) -> MethodInfo {
        METHODS.get(self.method).copied().unwrap_or(METHODS[0])
    }

    pub fn badge(&self) -> &'static str {
        if self.enabled {
            self.method_info().badge
        } else {
            "E"
        }
    }

    pub fn mode_name(&self) -> &'static str {
        if self.enabled {
            self.method_info().display_name
        } else {
            "English"
        }
    }

    pub fn hotkey_label(&self) -> &'static str {
        if self.hotkey_alt_z {
            "Alt+Z"
        } else {
            "Ctrl+Shift"
        }
    }

    pub fn tooltip(&self) -> String {
        format!("WinRust UniKey · {} ({})", self.mode_name(), self.hotkey_label())
    }
}

fn broadcast_reload() {
    let msg = unsafe { RegisterWindowMessageW(w!("WinRustUniKeyReload")) };
    if msg != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// One visual keycap chip rendered on Smooth's Status island.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyChip {
    pub label: String,
    /// True for modifier shortcuts (`Ctrl+C`) and special keys (`Enter`, `Esc`).
    pub accent: bool,
    /// True for rolling plain typed characters (`hello`).
    pub text: bool,
}

/// Rolling keystroke buffer displayed live on the taskbar and auto-cleared after inactivity.
#[derive(Clone, Debug, Default)]
pub struct Keycaster {
    chips: Vec<KeyChip>,
    until: Option<Instant>,
}

impl Keycaster {
    pub const HOLD: Duration = Duration::from_millis(1800);
    const MAX_CHIPS: usize = 3;
    const MAX_TEXT_CHARS: usize = 12;

    pub fn is_empty(&self) -> bool {
        self.chips.is_empty()
    }

    pub fn chips(&self) -> &[KeyChip] {
        &self.chips
    }

    pub fn clear(&mut self) -> bool {
        let had = !self.chips.is_empty() || self.until.is_some();
        self.chips.clear();
        self.until = None;
        had
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        if self.until.is_some_and(|t| t <= now) {
            return self.clear();
        }
        false
    }

    pub fn push(&mut self, vk: u16, mods: u8, now: Instant, password: bool) -> bool {
        if self.until.is_some_and(|t| t <= now) {
            self.chips.clear();
        }

        let ctrl = mods & MOD_CTRL != 0;
        let alt = mods & MOD_ALT != 0;
        let shift = mods & MOD_SHIFT != 0;
        let win = mods & MOD_WIN != 0;
        let caps = mods & MOD_CAPS != 0;

        if ctrl || alt || win {
            let Some(name) = vk_combo_name(vk) else {
                return false;
            };
            let mut parts: Vec<&str> = Vec::with_capacity(5);
            if ctrl { parts.push("Ctrl"); }
            if alt { parts.push("Alt"); }
            if shift { parts.push("Shift"); }
            if win { parts.push("Win"); }
            parts.push(name);
            let label = parts.join("+");
            self.push_chip(KeyChip { label, accent: true, text: false });
            self.until = Some(now + Self::HOLD);
            return true;
        }

        // Backspace: trim current text buffer if present, else show crisp ⌫ chip.
        if vk == 0x08 {
            if password {
                self.set_password_mask();
            } else if let Some(last) = self.chips.last_mut().filter(|c| c.text) {
                last.label.pop();
                if last.label.is_empty() {
                    self.chips.pop();
                    self.push_chip(KeyChip { label: "⌫".into(), accent: true, text: false });
                }
            } else {
                self.push_chip(KeyChip { label: "⌫".into(), accent: true, text: false });
            }
            self.until = Some(now + Self::HOLD);
            return true;
        }

        // Printable characters (letters, digits, punctuation, space inside text)
        if let Some(ch) = vk_to_char(vk, shift, caps) {
            if password {
                self.set_password_mask();
            } else if let Some(last) = self.chips.last_mut().filter(|c| c.text) {
                last.label.push(ch);
                let count = last.label.chars().count();
                if count > Self::MAX_TEXT_CHARS {
                    let drop = count - Self::MAX_TEXT_CHARS;
                    last.label = last.label.chars().skip(drop).collect();
                }
            } else {
                self.push_chip(KeyChip { label: ch.to_string(), accent: false, text: true });
            }
            self.until = Some(now + Self::HOLD);
            return true;
        }

        // Special keys (Enter, Esc, Tab, Space, F-keys, Arrows, etc.)
        if let Some(name) = vk_special_name(vk) {
            if vk == 0x20 && !password {
                // Append space into active typing buffer if we're mid-word, else show Space chip.
                if let Some(last) = self.chips.last_mut().filter(|c| c.text) {
                    if !last.label.ends_with(' ') {
                        last.label.push(' ');
                        let count = last.label.chars().count();
                        if count > Self::MAX_TEXT_CHARS {
                            let drop = count - Self::MAX_TEXT_CHARS;
                            last.label = last.label.chars().skip(drop).collect();
                        }
                        self.until = Some(now + Self::HOLD);
                        return true;
                    }
                }
            }
            let label = if shift && matches!(vk, 0x09 | 0x0D | 0x25..=0x28 | 0x2E) {
                format!("Shift+{name}")
            } else {
                name.to_string()
            };
            self.push_chip(KeyChip { label, accent: true, text: false });
            self.until = Some(now + Self::HOLD);
            return true;
        }

        false
    }

    fn set_password_mask(&mut self) {
        self.chips.clear();
        self.chips.push(KeyChip { label: "•••".into(), accent: false, text: true });
    }

    fn push_chip(&mut self, chip: KeyChip) {
        self.chips.push(chip);
        while self.chips.len() > Self::MAX_CHIPS {
            self.chips.remove(0);
        }
    }
}

fn vk_to_char(vk: u16, shift: bool, caps: bool) -> Option<char> {
    match vk {
        0x41..=0x5A => {
            let upper = shift ^ caps;
            let base = (vk as u8 - 0x41) + if upper { b'A' } else { b'a' };
            Some(base as char)
        }
        0x30..=0x39 => {
            const SHIFTED: [u8; 10] = *b")!@#$%^&*(";
            let i = (vk - 0x30) as usize;
            Some(if shift { SHIFTED[i] as char } else { (b'0' + i as u8) as char })
        }
        0x60..=0x69 => Some((b'0' + (vk - 0x60) as u8) as char),
        0x6A => Some('*'),
        0x6B => Some('+'),
        0x6D => Some('-'),
        0x6E => Some('.'),
        0x6F => Some('/'),
        0xBA => Some(if shift { ':' } else { ';' }),
        0xBB => Some(if shift { '+' } else { '=' }),
        0xBC => Some(if shift { '<' } else { ',' }),
        0xBD => Some(if shift { '_' } else { '-' }),
        0xBE => Some(if shift { '>' } else { '.' }),
        0xBF => Some(if shift { '?' } else { '/' }),
        0xC0 => Some(if shift { '~' } else { '`' }),
        0xDB => Some(if shift { '{' } else { '[' }),
        0xDC => Some(if shift { '|' } else { '\\' }),
        0xDD => Some(if shift { '}' } else { ']' }),
        0xDE => Some(if shift { '"' } else { '\'' }),
        _ => None,
    }
}

fn vk_special_name(vk: u16) -> Option<&'static str> {
    Some(match vk {
        0x09 => "Tab",
        0x0D => "Enter",
        0x14 => "Caps",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2C => "PrtSc",
        0x2D => "Ins",
        0x2E => "Del",
        0x70 => "F1",
        0x71 => "F2",
        0x72 => "F3",
        0x73 => "F4",
        0x74 => "F5",
        0x75 => "F6",
        0x76 => "F7",
        0x77 => "F8",
        0x78 => "F9",
        0x79 => "F10",
        0x7A => "F11",
        0x7B => "F12",
        0x90 => "Num",
        _ => return None,
    })
}

fn vk_combo_name(vk: u16) -> Option<&'static str> {
    if let Some(s) = vk_special_name(vk) {
        return Some(s);
    }
    Some(match vk {
        0x08 => "Bksp",
        0x30 => "0",
        0x31 => "1",
        0x32 => "2",
        0x33 => "3",
        0x34 => "4",
        0x35 => "5",
        0x36 => "6",
        0x37 => "7",
        0x38 => "8",
        0x39 => "9",
        0x41 => "A",
        0x42 => "B",
        0x43 => "C",
        0x44 => "D",
        0x45 => "E",
        0x46 => "F",
        0x47 => "G",
        0x48 => "H",
        0x49 => "I",
        0x4A => "J",
        0x4B => "K",
        0x4C => "L",
        0x4D => "M",
        0x4E => "N",
        0x4F => "O",
        0x50 => "P",
        0x51 => "Q",
        0x52 => "R",
        0x53 => "S",
        0x54 => "T",
        0x55 => "U",
        0x56 => "V",
        0x57 => "W",
        0x58 => "X",
        0x59 => "Y",
        0x5A => "Z",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        _ => return None,
    })
}

/// Fast privacy guard: masks plain typed text when focus is in a password box or credential window.
pub fn focus_is_password() -> bool {
    const ES_PASSWORD: i32 = 0x0020;
    unsafe {
        let fg: HWND = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let tid = GetWindowThreadProcessId(fg, None);
        if tid != 0 {
            let mut gti = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(tid, &mut gti).is_ok() && !gti.hwndFocus.0.is_null() {
                let style = GetWindowLongW(gti.hwndFocus, GWL_STYLE);
                if (style & ES_PASSWORD) != 0 {
                    return true;
                }
            }
        }
        let mut buf = [0u16; 160];
        let n = GetClassNameW(fg, &mut buf);
        if n > 0 {
            let cls = String::from_utf16_lossy(&buf[..n as usize]).to_ascii_lowercase();
            if cls.contains("credential") {
                return true;
            }
        }
        let n = GetWindowTextW(fg, &mut buf);
        if n > 0 {
            let title = String::from_utf16_lossy(&buf[..n as usize]).to_lowercase();
            if [
                "password",
                "mật khẩu",
                "windows security",
                "credential",
                "bitwarden",
                "1password",
                "keepass",
                "lastpass",
                "sign in",
                "đăng nhập",
            ]
            .iter()
            .any(|kw| title.contains(kw))
            {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unikey_state_round_trips_ini() {
        let s = UnikeyState {
            available: true,
            enabled: false,
            method: 4, // ko_hangul
            modern_tone: false,
            auto_restore_english: false,
            hotkey_alt_z: true,
            keycaster: false,
        };
        assert_eq!(UnikeyState::parse(&s.format()), s);
        assert_eq!(s.badge(), "E");
        let on = UnikeyState { enabled: true, ..s };
        assert_eq!(on.badge(), "한");
    }

    #[test]
    fn keycaster_merges_text_and_highlights_shortcuts() {
        let mut kc = Keycaster::default();
        let t0 = Instant::now();
        assert!(kc.push(0x48, MOD_SHIFT, t0, false)); // H
        assert!(kc.push(0x49, 0, t0, false)); // i
        assert_eq!(kc.chips().len(), 1);
        assert_eq!(kc.chips()[0].label, "Hi");
        assert!(!kc.chips()[0].accent);

        assert!(kc.push(0x43, MOD_CTRL, t0, false)); // Ctrl+C
        assert_eq!(kc.chips().len(), 2);
        assert_eq!(kc.chips()[1].label, "Ctrl+C");
        assert!(kc.chips()[1].accent);

        assert!(kc.push(0x0D, 0, t0, false)); // Enter
        assert_eq!(kc.chips().len(), 3);
        assert_eq!(kc.chips()[2].label, "Enter");

        assert!(kc.expire(t0 + Keycaster::HOLD + Duration::from_millis(1)));
        assert!(kc.is_empty());
    }

    #[test]
    fn keycaster_masks_passwords() {
        let mut kc = Keycaster::default();
        let t0 = Instant::now();
        assert!(kc.push(0x53, 0, t0, true)); // s
        assert!(kc.push(0x45, 0, t0, true)); // e
        assert_eq!(kc.chips().len(), 1);
        assert_eq!(kc.chips()[0].label, "•••");
    }

    #[test]
    fn keycaster_backspace_edits_text_buffer() {
        let mut kc = Keycaster::default();
        let t0 = Instant::now();
        kc.push(0x41, 0, t0, false); // a
        kc.push(0x42, 0, t0, false); // b
        kc.push(0x08, 0, t0, false); // backspace
        assert_eq!(kc.chips()[0].label, "a");
        kc.push(0x08, 0, t0, false); // backspace -> ⌫
        assert_eq!(kc.chips()[0].label, "⌫");
        assert!(kc.chips()[0].accent);
    }
}
