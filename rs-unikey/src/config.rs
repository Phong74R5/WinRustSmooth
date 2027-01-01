//! Persistent INI configuration stored in `%APPDATA%\WinRust\unikey.ini`.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMethod {
    Telex,
    Vni,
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
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            method: InputMethod::Telex,
            modern_tone: true,
            auto_restore_english: true,
            hotkey: ToggleHotkey::CtrlShift,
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
                    cfg.method = if v.eq_ignore_ascii_case("vni") {
                        InputMethod::Vni
                    } else {
                        InputMethod::Telex
                    };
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
                _ => {}
            }
        }
        cfg
    }

    pub fn format(&self) -> String {
        format!(
            "enabled={}\nmethod={}\nmodern_tone={}\nauto_restore_english={}\nhotkey={}\n",
            if self.enabled { 1 } else { 0 },
            match self.method {
                InputMethod::Telex => "telex",
                InputMethod::Vni => "vni",
            },
            if self.modern_tone { 1 } else { 0 },
            if self.auto_restore_english { 1 } else { 0 },
            match self.hotkey {
                ToggleHotkey::CtrlShift => "ctrl_shift",
                ToggleHotkey::AltZ => "alt_z",
            },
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
        };
        assert_eq!(Config::parse(&cfg.format()), cfg);
        assert_eq!(Config::parse(""), Config::default());
    }
}
