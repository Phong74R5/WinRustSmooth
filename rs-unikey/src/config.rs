//! Persistent INI configuration stored in `%APPDATA%\WinRust\unikey.ini`.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMethod {
    Telex,
    Vni,
    JapaneseHiragana,
    JapaneseKatakana,
    KoreanHangul,
    ChinesePinyin,
    RussianPhonetic,
    UkrainianPhonetic,
    EuropeanCompose,
    GreekPhonetic,
    ArabicPhonetic,
    ThaiKedmanee,
    HindiPhonetic,
}

impl InputMethod {
    pub const ALL: [Self; 13] = [
        Self::Telex,
        Self::Vni,
        Self::JapaneseHiragana,
        Self::JapaneseKatakana,
        Self::KoreanHangul,
        Self::ChinesePinyin,
        Self::RussianPhonetic,
        Self::UkrainianPhonetic,
        Self::EuropeanCompose,
        Self::GreekPhonetic,
        Self::ArabicPhonetic,
        Self::ThaiKedmanee,
        Self::HindiPhonetic,
    ];

    pub fn is_vietnamese(self) -> bool {
        matches!(self, Self::Telex | Self::Vni)
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Telex => "telex",
            Self::Vni => "vni",
            Self::JapaneseHiragana => "ja_hiragana",
            Self::JapaneseKatakana => "ja_katakana",
            Self::KoreanHangul => "ko_hangul",
            Self::ChinesePinyin => "zh_pinyin",
            Self::RussianPhonetic => "ru_phonetic",
            Self::UkrainianPhonetic => "uk_phonetic",
            Self::EuropeanCompose => "eu_compose",
            Self::GreekPhonetic => "el_phonetic",
            Self::ArabicPhonetic => "ar_phonetic",
            Self::ThaiKedmanee => "th_kedmanee",
            Self::HindiPhonetic => "hi_phonetic",
        }
    }

    pub fn from_id(s: &str) -> Self {
        let lower = s.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|m| m.id() == lower)
            .unwrap_or(Self::Telex)
    }

    /// Short 1-2 character badge drawn on the tray icon + BGR accent color.
    pub fn badge(self) -> (&'static str, u32) {
        match self {
            Self::Telex | Self::Vni => ("V", 0x002B_2B_D9),       // Crimson red
            Self::JapaneseHiragana => ("あ", 0x008A_52_E0),        // Sakura pink
            Self::JapaneseKatakana => ("ア", 0x0076_3E_C7),        // Deep sakura
            Self::KoreanHangul => ("한", 0x00ED_6B_4F),            // Royal indigo
            Self::ChinesePinyin => ("拼", 0x003B_44_D4),           // Vermilion
            Self::RussianPhonetic => ("RU", 0x00D0_74_2E),         // Cobalt blue
            Self::UkrainianPhonetic => ("UK", 0x00D8_88_28),       // Azure
            Self::EuropeanCompose => ("EU", 0x007A_9D_1F),         // Emerald teal
            Self::GreekPhonetic => ("EL", 0x00B8_8C_1A),           // Aegean cyan
            Self::ArabicPhonetic => ("ع", 0x0022_8A_C7),           // Amber gold
            Self::ThaiKedmanee => ("ท", 0x00FF_4D_7C),             // Royal violet
            Self::HindiPhonetic => ("हि", 0x0024_78_E0),           // Saffron orange
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Telex => "Tiếng Việt — Telex",
            Self::Vni => "Tiếng Việt — VNI",
            Self::JapaneseHiragana => "日本語 — Romaji → ひらがな (Hiragana)",
            Self::JapaneseKatakana => "日本語 — Romaji → カタカナ (Katakana)",
            Self::KoreanHangul => "한국어 — 2-Beolsik 한글 (Hangul)",
            Self::ChinesePinyin => "中文 — Pinyin Tones (拼音声调)",
            Self::RussianPhonetic => "Русский — Phonetic (ЯВЕРТЫ)",
            Self::UkrainianPhonetic => "Українська — Phonetic",
            Self::EuropeanCompose => "European — Accents (FR/DE/ES/PT/PL/CS/TR)",
            Self::GreekPhonetic => "Ελληνικά — Greek Phonetic",
            Self::ArabicPhonetic => "العربية — Arabic Phonetic",
            Self::ThaiKedmanee => "ไทย — Kedmanee (เกษมณี)",
            Self::HindiPhonetic => "हिन्दी — Devanagari Phonetic (देवनागरी)",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Telex => "Telex",
            Self::Vni => "VNI",
            Self::JapaneseHiragana => "日本語 ひらがな",
            Self::JapaneseKatakana => "日本語 カタカナ",
            Self::KoreanHangul => "한국어 한글",
            Self::ChinesePinyin => "中文 Pinyin",
            Self::RussianPhonetic => "Русский",
            Self::UkrainianPhonetic => "Українська",
            Self::EuropeanCompose => "European",
            Self::GreekPhonetic => "Ελληνικά",
            Self::ArabicPhonetic => "العربية",
            Self::ThaiKedmanee => "ไทย",
            Self::HindiPhonetic => "हिन्दी",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleHotkey {
    CtrlShift,
    AltZ,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    pub method: InputMethod,
    pub modern_tone: bool,
    pub auto_restore_english: bool,
    pub hotkey: ToggleHotkey,
    pub keycaster: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            method: InputMethod::Telex,
            modern_tone: true,
            auto_restore_english: true,
            hotkey: ToggleHotkey::CtrlShift,
            keycaster: true,
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("WinRust").join("unikey.ini")
    }

    pub fn load() -> Self {
        let Ok(text) = std::fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        for line in text.lines() {
            let line = line.trim();
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "enabled" => cfg.enabled = v != "0" && !v.eq_ignore_ascii_case("false"),
                "method" => {
                    cfg.method = InputMethod::from_id(v);
                }
                "modern_tone" => cfg.modern_tone = v != "0" && !v.eq_ignore_ascii_case("false"),
                "auto_restore_english" => {
                    cfg.auto_restore_english = v != "0" && !v.eq_ignore_ascii_case("false")
                }
                "hotkey" => {
                    cfg.hotkey = if v.eq_ignore_ascii_case("alt_z") {
                        ToggleHotkey::AltZ
                    } else {
                        ToggleHotkey::CtrlShift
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

    pub fn format(&self) -> String {
        format!(
            "enabled={}\nmethod={}\nmodern_tone={}\nauto_restore_english={}\nhotkey={}\nkeycaster={}\n",
            if self.enabled { 1 } else { 0 },
            self.method.id(),
            if self.modern_tone { 1 } else { 0 },
            if self.auto_restore_english { 1 } else { 0 },
            match self.hotkey {
                ToggleHotkey::CtrlShift => "ctrl_shift",
                ToggleHotkey::AltZ => "alt_z",
            },
            if self.keycaster { 1 } else { 0 },
        )
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.format());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips_all_fields() {
        let cfg = Config {
            enabled: false,
            method: InputMethod::Vni,
            modern_tone: false,
            auto_restore_english: false,
            hotkey: ToggleHotkey::AltZ,
            keycaster: false,
        };
        assert_eq!(Config::parse(&cfg.format()), cfg);
        assert_eq!(Config::parse(""), Config::default());
        for m in InputMethod::ALL {
            let c = Config { method: m, ..Config::default() };
            assert_eq!(Config::parse(&c.format()).method, m);
        }
    }
}
