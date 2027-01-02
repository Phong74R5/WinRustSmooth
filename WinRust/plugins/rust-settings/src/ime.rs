//! Multi-language Input Method (WinRust UniKey) settings integrated into WinRust Settings.
//! Reads/writes `%APPDATA%\WinRust\unikey.ini` and notifies `rs-unikey.exe` live via broadcast.

use crate::{Op, Row};
use std::path::PathBuf;
use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, PostMessageW, RegisterWindowMessageW};

pub(crate) const METHODS: [(&str, &str); 13] = [
    ("telex", "Tiếng Việt — Telex"),
    ("vni", "Tiếng Việt — VNI"),
    ("ja_hiragana", "日本語 — Romaji → ひらがな (Hiragana)"),
    ("ja_katakana", "日本語 — Romaji → カタカナ (Katakana)"),
    ("ko_hangul", "한국어 — 2-Beolsik 한글 (Hangul)"),
    ("zh_pinyin", "中文 — Pinyin Tones (拼音声调)"),
    ("ru_phonetic", "Русский — Phonetic (ЯВЕРТЫ)"),
    ("uk_phonetic", "Українська — Phonetic"),
    ("eu_compose", "European — Accents (FR/DE/ES/PT/PL/CS/TR)"),
    ("el_phonetic", "Ελληνικά — Greek Phonetic"),
    ("ar_phonetic", "العربية — Arabic Phonetic"),
    ("th_kedmanee", "ไทย — Kedmanee (เกษมณี)"),
    ("hi_phonetic", "हिन्दी — Devanagari Phonetic (देवनागरी)"),
];

pub(crate) const HOTKEYS: [(&str, &str); 2] = [
    ("ctrl_shift", "Ctrl + Shift"),
    ("alt_z", "Alt + Z"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct ImeConfig {
    enabled: bool,
    method: String,
    modern_tone: bool,
    auto_restore_english: bool,
    hotkey: String,
    keycaster: bool,
}

impl Default for ImeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            method: "telex".into(),
            modern_tone: true,
            auto_restore_english: true,
            hotkey: "ctrl_shift".into(),
            keycaster: true,
        }
    }
}

impl ImeConfig {
    fn path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("WinRust").join("unikey.ini")
    }

    fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        for line in text.lines() {
            let Some((k, v)) = line.trim().split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "enabled" => cfg.enabled = v != "0" && !v.eq_ignore_ascii_case("false"),
                "method" => {
                    let lo = v.to_ascii_lowercase();
                    if METHODS.iter().any(|(id, _)| *id == lo) {
                        cfg.method = lo;
                    }
                }
                "modern_tone" => cfg.modern_tone = v != "0" && !v.eq_ignore_ascii_case("false"),
                "auto_restore_english" => {
                    cfg.auto_restore_english = v != "0" && !v.eq_ignore_ascii_case("false");
                }
                "hotkey" => {
                    cfg.hotkey = if v.eq_ignore_ascii_case("alt_z") {
                        "alt_z".into()
                    } else {
                        "ctrl_shift".into()
                    };
                }
                "keycaster" => {
                    cfg.keycaster = v != "0" && !v.eq_ignore_ascii_case("false");
                }
                _ => {}
            }
        }
        cfg
    }

    fn format(&self) -> String {
        format!(
            "enabled={}\nmethod={}\nmodern_tone={}\nauto_restore_english={}\nhotkey={}\nkeycaster={}\n",
            u8::from(self.enabled),
            self.method,
            u8::from(self.modern_tone),
            u8::from(self.auto_restore_english),
            self.hotkey,
            u8::from(self.keycaster),
        )
    }

    fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .map(|s| Self::parse(&s))
            .unwrap_or_default()
    }

    fn save_and_notify(&self) {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = winrust_common::style::write_atomic_bytes(&path, self.format().as_bytes());
        if self.enabled {
            ensure_running();
        }
        broadcast_reload();
    }
}

fn reload_msg() -> u32 {
    static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MSG.get_or_init(|| {
        let name: Vec<u16> = "WinRustUniKeyReload\0".encode_utf16().collect();
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

fn broadcast_reload() {
    let m = reload_msg();
    if m != 0 {
        unsafe { PostMessageW(HWND_BROADCAST, m, 0, 0) };
    }
}

fn ensure_running() {
    if !winrust_common::proc::pids("rs-unikey.exe").is_empty() {
        return;
    }
    let Some(exe) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("rs-unikey.exe")))
        .filter(|p| p.is_file())
    else {
        return;
    };
    let _ = winrust_common::launch::executable_args(&exe, &[]);
}

pub(crate) fn enabled() -> Option<bool> {
    Some(ImeConfig::load().enabled)
}

pub(crate) fn modern_tone() -> Option<bool> {
    Some(ImeConfig::load().modern_tone)
}

pub(crate) fn auto_restore() -> Option<bool> {
    Some(ImeConfig::load().auto_restore_english)
}

pub(crate) fn keycaster() -> Option<bool> {
    Some(ImeConfig::load().keycaster)
}

pub(crate) fn method_text() -> String {
    let cfg = ImeConfig::load();
    METHODS
        .iter()
        .find(|(id, _)| *id == cfg.method)
        .map_or(METHODS[0].1, |(_, name)| *name)
        .to_string()
}

pub(crate) fn hotkey_text() -> String {
    let cfg = ImeConfig::load();
    HOTKEYS
        .iter()
        .find(|(id, _)| *id == cfg.hotkey)
        .map_or(HOTKEYS[0].1, |(_, name)| *name)
        .to_string()
}

pub(crate) fn method_choices() -> (Vec<String>, Option<usize>) {
    let cfg = ImeConfig::load();
    let idx = METHODS.iter().position(|(id, _)| *id == cfg.method);
    (METHODS.iter().map(|(_, n)| (*n).to_string()).collect(), idx)
}

pub(crate) fn hotkey_choices() -> (Vec<String>, Option<usize>) {
    let cfg = ImeConfig::load();
    let idx = HOTKEYS.iter().position(|(id, _)| *id == cfg.hotkey);
    (HOTKEYS.iter().map(|(_, n)| (*n).to_string()).collect(), idx)
}

pub(crate) fn choose_method(i: usize) {
    let Some(&(id, _)) = METHODS.get(i) else { return };
    let mut cfg = ImeConfig::load();
    cfg.method = id.to_string();
    cfg.enabled = true;
    cfg.save_and_notify();
}

pub(crate) fn choose_hotkey(i: usize) {
    let Some(&(id, _)) = HOTKEYS.get(i) else { return };
    let mut cfg = ImeConfig::load();
    cfg.hotkey = id.to_string();
    cfg.save_and_notify();
}

pub(crate) fn toggle(op: Op) {
    let mut cfg = ImeConfig::load();
    match op {
        Op::ImeEnabled => cfg.enabled = !cfg.enabled,
        Op::ImeModernTone => cfg.modern_tone = !cfg.modern_tone,
        Op::ImeAutoRestore => cfg.auto_restore_english = !cfg.auto_restore_english,
        Op::ImeKeycaster => cfg.keycaster = !cfg.keycaster,
        _ => return,
    }
    cfg.save_and_notify();
}

pub(crate) fn rows() -> Vec<Row> {
    let hinted = |r: Row, h: &str| Row::Hint(Box::new(r), h.into());
    vec![
        hinted(
            Row::Switch(
                t!("Ввод на других языках (WinRust UniKey)", "Multi-language input (WinRust UniKey)", vi: "Bật bộ gõ đa ngôn ngữ (WinRust UniKey)", ja: "多言語入力エンジン (WinRust UniKey)", zh: "多语言输入法 (WinRust UniKey)", ko: "다국어 입력기 (WinRust UniKey)").into(),
                enabled,
                Op::ImeEnabled,
            ),
            t!("Встроенный движок ввода для 13 мировых раскладок без установки языковых пакетов", "Built-in input engine for 13 world scripts without Windows Language Packs", vi: "Bộ gõ tích hợp sẵn cho 13 kiểu gõ toàn cầu (Việt, Nhật, Hàn, Trung, Nga, Châu Âu, Thái, Ấn…)", ja: "言語パック不要で13種類の文字入力に対応", zh: "内置13种全球输入法，无需安装系统语言包"),
        ),
        hinted(
            Row::Cycle(
                t!("Раскладка / метод ввода", "Input method", vi: "Kiểu gõ / Ngôn ngữ nhập", ja: "入力方式", zh: "输入方式", ko: "입력 방식").into(),
                method_text,
                Op::ImeMethod,
            ),
            t!("Вьетнамский, японский, корейский, китайский, русский, европейские, греческий, арабский, тайский, хинди", "Vietnamese, Japanese, Korean, Chinese Pinyin, Russian, Ukrainian, European, Greek, Arabic, Thai, Hindi", vi: "Telex, VNI, Hiragana, Katakana, Hangul 2-Beolsik, Pinyin, Nga, Ukraina, Châu Âu, Hy Lạp, Ả Rập, Thái, Hindi"),
        ),
        Row::Cycle(
            t!("Клавиша переключения ввода", "Input switch hotkey", vi: "Phím tắt chuyển bộ gõ", ja: "入力切替キー", zh: "输入切换快捷键", ko: "입력 전환 단축키").into(),
            hotkey_text,
            Op::ImeHotkey,
        ),
        Row::Switch(
            t!("Современная расстановка тонов (oà, uý)", "Modern Vietnamese tone placement (oà, uý)", vi: "Bỏ dấu kiểu mới (oà, uý)", ja: "現代的な声調配置 (oà, uý)", zh: "现代越南语声调位置 (oà, uý)").into(),
            modern_tone,
            Op::ImeModernTone,
        ),
        Row::Switch(
            t!("Автовосстановление английских слов", "Auto-restore English words", vi: "Tự khôi phục từ tiếng Anh khi gõ Telex", ja: "英単語を自動復元", zh: "自动还原英文单词").into(),
            auto_restore,
            Op::ImeAutoRestore,
        ),
        hinted(
            Row::Switch(
                t!("Показывать нажатые клавиши на панели задач", "Show pressed keys on taskbar (Keycaster)", vi: "Hiển thị phím đang gõ trên thanh taskbar", ja: "タスクバーに入力キーを表示 (Keycaster)", zh: "在任务栏显示实时按键 (Keycaster)", ko: "작업 표시줄에 입력 키 표시 (Keycaster)").into(),
                keycaster,
                Op::ImeKeycaster,
            ),
            t!("Отображает клавиши и сочетания на панели Smooth; автоматически скрывает ввод паролей", "Shows live keys and shortcuts on the Smooth bar; auto-masks password fields", vi: "Hiển thị trực tiếp phím và tổ hợp phím đang đánh trên thanh Smooth; tự động che mật khẩu", ja: "Smoothバーにキーとショートカットを表示（パスワード入力は自動マスク）", zh: "在 Smooth 任务栏显示实时按键与快捷键（自动隐藏密码）"),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_config_round_trips_every_world_method() {
        for &(id, _) in &METHODS {
            let cfg = ImeConfig {
                enabled: true,
                method: id.to_string(),
                modern_tone: false,
                auto_restore_english: true,
                hotkey: "alt_z".into(),
                keycaster: false,
            };
            assert_eq!(ImeConfig::parse(&cfg.format()), cfg);
        }
    }
}
