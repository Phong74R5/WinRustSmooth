//! 40-language world localization for rs-snip, synced with WinRustSmooth (WinRust + Smooth + Windows).
use std::path::PathBuf;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UiLang {
    En,
    Vi,
    Ar,
    Bg,
    Bn,
    Ca,
    Cs,
    Da,
    De,
    El,
    Es,
    Et,
    Fa,
    Fi,
    Fr,
    Hi,
    Hr,
    Hu,
    Id,
    It,
    Ja,
    Kk,
    Ko,
    Lt,
    Lv,
    Nb,
    Nl,
    Pl,
    Pt,
    Ro,
    Ru,
    Sk,
    Sl,
    Sr,
    Sv,
    Th,
    Tr,
    Uk,
    ZhCn,
    ZhTw,
}

impl UiLang {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 40] = [
        Self::En, Self::Vi, Self::Ar, Self::Bg, Self::Bn, Self::Ca, Self::Cs, Self::Da,
        Self::De, Self::El, Self::Es, Self::Et, Self::Fa, Self::Fi, Self::Fr, Self::Hi,
        Self::Hr, Self::Hu, Self::Id, Self::It, Self::Ja, Self::Kk, Self::Ko, Self::Lt,
        Self::Lv, Self::Nb, Self::Nl, Self::Pl, Self::Pt, Self::Ro, Self::Ru, Self::Sk,
        Self::Sl, Self::Sr, Self::Sv, Self::Th, Self::Tr, Self::Uk, Self::ZhCn, Self::ZhTw,
    ];

    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let s = raw.strip_prefix('\u{feff}').unwrap_or(raw).trim().to_ascii_lowercase().replace('_', "-");
        if s.is_empty() || s == "auto" {
            return None;
        }
        if ["zh-tw", "zh-hk", "zh-mo", "zh-hant"].iter().any(|p| s.starts_with(p)) {
            return Some(Self::ZhTw);
        }
        Some(match s.get(..2) {
            Some("vi") => Self::Vi,
            Some("ar") => Self::Ar,
            Some("bg") => Self::Bg,
            Some("bn") => Self::Bn,
            Some("ca") => Self::Ca,
            Some("cs") => Self::Cs,
            Some("da") => Self::Da,
            Some("de") => Self::De,
            Some("el") => Self::El,
            Some("es") => Self::Es,
            Some("et") => Self::Et,
            Some("fa") => Self::Fa,
            Some("fi") => Self::Fi,
            Some("fr") => Self::Fr,
            Some("hi") => Self::Hi,
            Some("hr") => Self::Hr,
            Some("hu") => Self::Hu,
            Some("id") => Self::Id,
            Some("it") => Self::It,
            Some("ja") => Self::Ja,
            Some("kk") => Self::Kk,
            Some("ko") => Self::Ko,
            Some("lt") => Self::Lt,
            Some("lv") => Self::Lv,
            Some("nb") | Some("no") | Some("nn") => Self::Nb,
            Some("nl") => Self::Nl,
            Some("pl") => Self::Pl,
            Some("pt") => Self::Pt,
            Some("ro") => Self::Ro,
            Some("ru") => Self::Ru,
            Some("sk") => Self::Sk,
            Some("sl") => Self::Sl,
            Some("sr") => Self::Sr,
            Some("sv") => Self::Sv,
            Some("th") => Self::Th,
            Some("tr") => Self::Tr,
            Some("uk") => Self::Uk,
            Some("zh") => Self::ZhCn,
            _ => Self::En,
        })
    }

    pub(crate) fn from_langid(id: u16) -> Self {
        match id & 0x3FF {
            0x2A => Self::Vi,
            0x01 => Self::Ar,
            0x02 => Self::Bg,
            0x45 => Self::Bn,
            0x03 => Self::Ca,
            0x05 => Self::Cs,
            0x06 => Self::Da,
            0x07 => Self::De,
            0x08 => Self::El,
            0x0A => Self::Es,
            0x25 => Self::Et,
            0x29 => Self::Fa,
            0x0B => Self::Fi,
            0x0C => Self::Fr,
            0x39 => Self::Hi,
            0x1A if (id >> 10) == 1 || (id >> 10) == 4 => Self::Hr,
            0x1A => Self::Sr,
            0x0E => Self::Hu,
            0x21 => Self::Id,
            0x10 => Self::It,
            0x11 => Self::Ja,
            0x3F => Self::Kk,
            0x12 => Self::Ko,
            0x27 => Self::Lt,
            0x26 => Self::Lv,
            0x14 => Self::Nb,
            0x13 => Self::Nl,
            0x15 => Self::Pl,
            0x16 => Self::Pt,
            0x18 => Self::Ro,
            0x19 => Self::Ru,
            0x1B => Self::Sk,
            0x24 => Self::Sl,
            0x1D => Self::Sv,
            0x1E => Self::Th,
            0x1F => Self::Tr,
            0x22 => Self::Uk,
            0x04 if matches!(id >> 10, 1 | 3 | 5) => Self::ZhTw,
            0x04 => Self::ZhCn,
            _ => Self::En,
        }
    }

    pub(crate) fn toolbar_labels(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::En => ("Region", "Window", "Fullscreen"),
            Self::Vi => ("Vùng", "Cửa sổ", "Toàn màn"),
            Self::Ar => ("منطقة", "نافذة", "ملء الشاشة"),
            Self::Bg => ("Област", "Прозорец", "Цял екран"),
            Self::Bn => ("অঞ্চল", "উইন্ডো", "পূর্ণ পর্দা"),
            Self::Ca => ("Regió", "Finestra", "Pantalla"),
            Self::Cs => ("Oblast", "Okno", "Obrazovka"),
            Self::Da => ("Område", "Vindue", "Fuld skærm"),
            Self::De => ("Bereich", "Fenster", "Vollbild"),
            Self::El => ("Περιοχή", "Παράθυρο", "Πλήρης"),
            Self::Es => ("Región", "Ventana", "Pantalla"),
            Self::Et => ("Ala", "Aken", "Täisekraan"),
            Self::Fa => ("ناحیه", "پنجره", "تمام‌صفحه"),
            Self::Fi => ("Alue", "Ikkuna", "Koko näyttö"),
            Self::Fr => ("Zone", "Fenêtre", "Plein écran"),
            Self::Hi => ("क्षेत्र", "विंडो", "पूर्ण स्क्रीन"),
            Self::Hr => ("Područje", "Prozor", "Cijeli zaslon"),
            Self::Hu => ("Terület", "Ablak", "Teljes képernyő"),
            Self::Id => ("Area", "Jendela", "Layar penuh"),
            Self::It => ("Area", "Finestra", "Schermo intero"),
            Self::Ja => ("範囲", "ウィンドウ", "全画面"),
            Self::Kk => ("Аймақ", "Терезе", "Толық экран"),
            Self::Ko => ("영역", "창", "전체 화면"),
            Self::Lt => ("Sritis", "Langas", "Visas ekranas"),
            Self::Lv => ("Apgabals", "Logs", "Pilnekrāns"),
            Self::Nb => ("Område", "Vindu", "Fullskjerm"),
            Self::Nl => ("Gebied", "Venster", "Volledig scherm"),
            Self::Pl => ("Obszar", "Okno", "Pełny ekran"),
            Self::Pt => ("Região", "Janela", "Tela cheia"),
            Self::Ro => ("Zonă", "Fereastră", "Ecran complet"),
            Self::Ru => ("Область", "Окно", "Весь экран"),
            Self::Sk => ("Oblasť", "Okno", "Celá obrazovka"),
            Self::Sl => ("Območje", "Okno", "Celoten zaslon"),
            Self::Sr => ("Област", "Прозор", "Цео екран"),
            Self::Sv => ("Område", "Fönster", "Helskärm"),
            Self::Th => ("พื้นที่", "หน้าต่าง", "เต็มจอ"),
            Self::Tr => ("Bölge", "Pencere", "Tam ekran"),
            Self::Uk => ("Область", "Вікно", "Весь екран"),
            Self::ZhCn => ("区域", "窗口", "全屏"),
            Self::ZhTw => ("區域", "視窗", "全螢幕"),
        }
    }
}

pub(crate) fn parse_smooth_general_language(toml: &str) -> Option<String> {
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

pub(crate) fn resolve_ui_lang() -> UiLang {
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
