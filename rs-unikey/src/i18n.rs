//! 40-language world localization for rs-unikey, synced with WinRustSmooth (WinRust + Smooth + Windows).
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

pub(crate) struct Strings {
    pub(crate) mode_vi: &'static str,
    pub(crate) mode_en: &'static str,
    pub(crate) enable_vi: &'static str,
    pub(crate) method_telex: &'static str,
    pub(crate) method_vni: &'static str,
    pub(crate) modern_tone: &'static str,
    pub(crate) auto_restore: &'static str,
    pub(crate) hk_ctrl_shift: &'static str,
    pub(crate) hk_alt_z: &'static str,
    pub(crate) exit: &'static str,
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

    pub(crate) fn strings(self) -> Strings {
        match self {
            Self::En => Strings {
                mode_vi: "Vietnamese",
                mode_en: "English",
                enable_vi: "Enable Vietnamese input",
                method_telex: "Input method: Telex",
                method_vni: "Input method: VNI",
                modern_tone: "Modern tone placement (oà, uý)",
                auto_restore: "Auto-restore English words",
                hk_ctrl_shift: "Switch hotkey: Ctrl + Shift",
                hk_alt_z: "Switch hotkey: Alt + Z",
                exit: "Exit WinRust UniKey",
            },
            Self::Vi => Strings {
                mode_vi: "Tiếng Việt",
                mode_en: "Tiếng Anh",
                enable_vi: "Bật gõ Tiếng Việt",
                method_telex: "Kiểu gõ: Telex",
                method_vni: "Kiểu gõ: VNI",
                modern_tone: "Bỏ dấu kiểu mới (oà, uý)",
                auto_restore: "Tự khôi phục từ tiếng Anh",
                hk_ctrl_shift: "Phím chuyển: Ctrl + Shift",
                hk_alt_z: "Phím chuyển: Alt + Z",
                exit: "Thoát WinRust UniKey",
            },
            Self::Ar => Strings {
                mode_vi: "الفيتنامية",
                mode_en: "الإنجليزية",
                enable_vi: "تفعيل الكتابة الفيتنامية",
                method_telex: "طريقة الإدخال: Telex",
                method_vni: "طريقة الإدخال: VNI",
                modern_tone: "وضع النبرة الحديث (oà, uý)",
                auto_restore: "استعادة الكلمات الإنجليزية تلقائيًا",
                hk_ctrl_shift: "مفتاح التبديل: Ctrl + Shift",
                hk_alt_z: "مفتاح التبديل: Alt + Z",
                exit: "إنهاء WinRust UniKey",
            },
            Self::Bg => Strings {
                mode_vi: "Виетнамски",
                mode_en: "Английски",
                enable_vi: "Включи виетнамски ввод",
                method_telex: "Метод на въвеждане: Telex",
                method_vni: "Метод на въвеждане: VNI",
                modern_tone: "Модерно поставяне на ударения (oà, uý)",
                auto_restore: "Автоматично възстановяване на английски думи",
                hk_ctrl_shift: "Клавиш за смяна: Ctrl + Shift",
                hk_alt_z: "Клавиш за смяна: Alt + Z",
                exit: "Изход от WinRust UniKey",
            },
            Self::Bn => Strings {
                mode_vi: "ভিয়েতনামী",
                mode_en: "ইংরেজি",
                enable_vi: "ভিয়েতনামী টাইপিং চালু করুন",
                method_telex: "ইনপুট পদ্ধতি: Telex",
                method_vni: "ইনপুট পদ্ধতি: VNI",
                modern_tone: "আধুনিক স্বরচিহ্ন (oà, uý)",
                auto_restore: "ইংরেজি শব্দ স্বয়ংক্রিয় পুনরুদ্ধার",
                hk_ctrl_shift: "পরিবর্তন শর্টকাট: Ctrl + Shift",
                hk_alt_z: "পরিবর্তন শর্টকাট: Alt + Z",
                exit: "WinRust UniKey বন্ধ করুন",
            },
            Self::Ca => Strings {
                mode_vi: "Vietnamita",
                mode_en: "Anglès",
                enable_vi: "Activa l'entrada en vietnamita",
                method_telex: "Mètode d'entrada: Telex",
                method_vni: "Mètode d'entrada: VNI",
                modern_tone: "Accentació moderna (oà, uý)",
                auto_restore: "Restaura paraules en anglès automàticament",
                hk_ctrl_shift: "Drecera de canvi: Ctrl + Shift",
                hk_alt_z: "Drecera de canvi: Alt + Z",
                exit: "Surt de WinRust UniKey",
            },
            Self::Cs => Strings {
                mode_vi: "Vietnamština",
                mode_en: "Angličtina",
                enable_vi: "Zapnout vietnamské psaní",
                method_telex: "Metoda vstupu: Telex",
                method_vni: "Metoda vstupu: VNI",
                modern_tone: "Moderní umístění diakritiky (oà, uý)",
                auto_restore: "Automaticky obnovovat anglická slova",
                hk_ctrl_shift: "Přepínací zkratka: Ctrl + Shift",
                hk_alt_z: "Přepínací zkratka: Alt + Z",
                exit: "Ukončit WinRust UniKey",
            },
            Self::Da => Strings {
                mode_vi: "Vietnamesisk",
                mode_en: "Engelsk",
                enable_vi: "Aktiver vietnamesisk indtastning",
                method_telex: "Indtastningsmetode: Telex",
                method_vni: "Indtastningsmetode: VNI",
                modern_tone: "Moderne accentplacering (oà, uý)",
                auto_restore: "Gendan engelske ord automatisk",
                hk_ctrl_shift: "Skiftegenvej: Ctrl + Shift",
                hk_alt_z: "Skiftegenvej: Alt + Z",
                exit: "Afslut WinRust UniKey",
            },
            Self::De => Strings {
                mode_vi: "Vietnamesisch",
                mode_en: "Englisch",
                enable_vi: "Vietnamesische Eingabe aktivieren",
                method_telex: "Eingabemethode: Telex",
                method_vni: "Eingabemethode: VNI",
                modern_tone: "Moderne Tonsetzung (oà, uý)",
                auto_restore: "Englische Wörter automatisch wiederherstellen",
                hk_ctrl_shift: "Umschalttaste: Strg + Umschalt",
                hk_alt_z: "Umschalttaste: Alt + Z",
                exit: "WinRust UniKey beenden",
            },
            Self::El => Strings {
                mode_vi: "Βιετναμέζικα",
                mode_en: "Αγγλικά",
                enable_vi: "Ενεργοποίηση βιετναμέζικης γραφής",
                method_telex: "Μέθοδος εισαγωγής: Telex",
                method_vni: "Μέθοδος εισαγωγής: VNI",
                modern_tone: "Σύγχρονος τονισμός (oà, uý)",
                auto_restore: "Αυτόματη επαναφορά αγγλικών λέξεων",
                hk_ctrl_shift: "Συντόμευση εναλλαγής: Ctrl + Shift",
                hk_alt_z: "Συντόμευση εναλλαγής: Alt + Z",
                exit: "Έξοδος από WinRust UniKey",
            },
            Self::Es => Strings {
                mode_vi: "Vietnamita",
                mode_en: "Inglés",
                enable_vi: "Activar escritura en vietnamita",
                method_telex: "Método de entrada: Telex",
                method_vni: "Método de entrada: VNI",
                modern_tone: "Acentuación moderna (oà, uý)",
                auto_restore: "Restaurar palabras en inglés automáticamente",
                hk_ctrl_shift: "Atajo de cambio: Ctrl + Shift",
                hk_alt_z: "Atajo de cambio: Alt + Z",
                exit: "Salir de WinRust UniKey",
            },
            Self::Et => Strings {
                mode_vi: "Vietnami",
                mode_en: "Inglise",
                enable_vi: "Luba vietnami sisestus",
                method_telex: "Sisestusmeetod: Telex",
                method_vni: "Sisestusmeetod: VNI",
                modern_tone: "Kaasaegne rõhumärkide asetus (oà, uý)",
                auto_restore: "Taasta ingliskeelsed sõnad automaatselt",
                hk_ctrl_shift: "Vahetamise kiirklahv: Ctrl + Shift",
                hk_alt_z: "Vahetamise kiirklahv: Alt + Z",
                exit: "Sulge WinRust UniKey",
            },
            Self::Fa => Strings {
                mode_vi: "ویتنامی",
                mode_en: "انگلیسی",
                enable_vi: "فعال‌سازی تایپ ویتنامی",
                method_telex: "روش ورودی: Telex",
                method_vni: "روش ورودی: VNI",
                modern_tone: "نشانه‌گذاری مدرن (oà, uý)",
                auto_restore: "بازیابی خودکار واژگان انگلیسی",
                hk_ctrl_shift: "کلید تغییر زبان: Ctrl + Shift",
                hk_alt_z: "کلید تغییر زبان: Alt + Z",
                exit: "خروج از WinRust UniKey",
            },
            Self::Fi => Strings {
                mode_vi: "Vietnam",
                mode_en: "Englanti",
                enable_vi: "Ota vietnamin syöttö käyttöön",
                method_telex: "Syöttötapa: Telex",
                method_vni: "Syöttötapa: VNI",
                modern_tone: "Nykyaikainen sävelmerkki (oà, uý)",
                auto_restore: "Palauta englannin sanat automaattisesti",
                hk_ctrl_shift: "Vaihtonäppäin: Ctrl + Shift",
                hk_alt_z: "Vaihtonäppäin: Alt + Z",
                exit: "Sulje WinRust UniKey",
            },
            Self::Fr => Strings {
                mode_vi: "Vietnamien",
                mode_en: "Anglais",
                enable_vi: "Activer la saisie vietnamienne",
                method_telex: "Méthode de saisie : Telex",
                method_vni: "Méthode de saisie : VNI",
                modern_tone: "Placement moderne des tons (oà, uý)",
                auto_restore: "Restaurer automatiquement les mots anglais",
                hk_ctrl_shift: "Raccourci : Ctrl + Shift",
                hk_alt_z: "Raccourci : Alt + Z",
                exit: "Quitter WinRust UniKey",
            },
            Self::Hi => Strings {
                mode_vi: "वियतनामी",
                mode_en: "अंग्रेज़ी",
                enable_vi: "वियतनामी टाइपिंग सक्षम करें",
                method_telex: "इनपुट विधि: Telex",
                method_vni: "इनपुट विधि: VNI",
                modern_tone: "आधुनिक स्वर चिह्न (oà, uý)",
                auto_restore: "अंग्रेज़ी शब्द स्वतः पुनर्स्थापित करें",
                hk_ctrl_shift: "बदलने की कुंजी: Ctrl + Shift",
                hk_alt_z: "बदलने की कुंजी: Alt + Z",
                exit: "WinRust UniKey से बाहर निकलें",
            },
            Self::Hr => Strings {
                mode_vi: "Vijetnamski",
                mode_en: "Engleski",
                enable_vi: "Omogući vijetnamski unos",
                method_telex: "Način unosa: Telex",
                method_vni: "Način unosa: VNI",
                modern_tone: "Moderno postavljanje naglaska (oà, uý)",
                auto_restore: "Automatski vrati engleske riječi",
                hk_ctrl_shift: "Prečac za promjenu: Ctrl + Shift",
                hk_alt_z: "Prečac za promjenu: Alt + Z",
                exit: "Izlaz iz WinRust UniKey",
            },
            Self::Hu => Strings {
                mode_vi: "Vietnámi",
                mode_en: "Angol",
                enable_vi: "Vietnámi bevitel engedélyezése",
                method_telex: "Beviteli mód: Telex",
                method_vni: "Beviteli mód: VNI",
                modern_tone: "Modern ékezet-elhelyezés (oà, uý)",
                auto_restore: "Angol szavak automatikus visszaállítása",
                hk_ctrl_shift: "Váltó billentyű: Ctrl + Shift",
                hk_alt_z: "Váltó billentyű: Alt + Z",
                exit: "Kilépés: WinRust UniKey",
            },
            Self::Id => Strings {
                mode_vi: "Vietnam",
                mode_en: "Inggris",
                enable_vi: "Aktifkan ketikan bahasa Vietnam",
                method_telex: "Metode input: Telex",
                method_vni: "Metode input: VNI",
                modern_tone: "Penempatan nada modern (oà, uý)",
                auto_restore: "Pulihkan kata bahasa Inggris otomatis",
                hk_ctrl_shift: "Pintasan beralih: Ctrl + Shift",
                hk_alt_z: "Pintasan beralih: Alt + Z",
                exit: "Keluar dari WinRust UniKey",
            },
            Self::It => Strings {
                mode_vi: "Vietnamita",
                mode_en: "Inglese",
                enable_vi: "Attiva scrittura vietnamita",
                method_telex: "Metodo di input: Telex",
                method_vni: "Metodo di input: VNI",
                modern_tone: "Accenti moderni (oà, uý)",
                auto_restore: "Ripristina automaticamente parole inglesi",
                hk_ctrl_shift: "Scorciatoia: Ctrl + Shift",
                hk_alt_z: "Scorciatoia: Alt + Z",
                exit: "Esci da WinRust UniKey",
            },
            Self::Ja => Strings {
                mode_vi: "ベトナム語",
                mode_en: "英語",
                enable_vi: "ベトナム語入力を有効にする",
                method_telex: "入力方式: Telex",
                method_vni: "入力方式: VNI",
                modern_tone: "現代的な声調配置 (oà, uý)",
                auto_restore: "英単語を自動復元する",
                hk_ctrl_shift: "切替キー: Ctrl + Shift",
                hk_alt_z: "切替キー: Alt + Z",
                exit: "WinRust UniKey を終了",
            },
            Self::Kk => Strings {
                mode_vi: "Вьетнамша",
                mode_en: "Ағылшынша",
                enable_vi: "Вьетнамша енгізуді қосу",
                method_telex: "Енгізу әдісі: Telex",
                method_vni: "Енгізу әдісі: VNI",
                modern_tone: "Заманауи екпін қою (oà, uý)",
                auto_restore: "Ағылшын сөздерін авто-қалпына келтіру",
                hk_ctrl_shift: "Ауыстыру пернесі: Ctrl + Shift",
                hk_alt_z: "Ауыстыру пернесі: Alt + Z",
                exit: "WinRust UniKey бағдарламасынан шығу",
            },
            Self::Ko => Strings {
                mode_vi: "베트남어",
                mode_en: "영어",
                enable_vi: "베트남어 입력 사용",
                method_telex: "입력 방식: Telex",
                method_vni: "입력 방식: VNI",
                modern_tone: "현대식 성조 배치 (oà, uý)",
                auto_restore: "영어 단어 자동 복원",
                hk_ctrl_shift: "전환 단축키: Ctrl + Shift",
                hk_alt_z: "전환 단축키: Alt + Z",
                exit: "WinRust UniKey 종료",
            },
            Self::Lt => Strings {
                mode_vi: "Vietnamiečių",
                mode_en: "Anglų",
                enable_vi: "Įjungti vietnamiečių įvestį",
                method_telex: "Įvesties metodas: Telex",
                method_vni: "Įvesties metodas: VNI",
                modern_tone: "Šiuolaikinis kirčiavimas (oà, uý)",
                auto_restore: "Automatiškai atkurti anglų žodžius",
                hk_ctrl_shift: "Perjungimo klavišai: Ctrl + Shift",
                hk_alt_z: "Perjungimo klavišai: Alt + Z",
                exit: "Išeiti iš WinRust UniKey",
            },
            Self::Lv => Strings {
                mode_vi: "Vjetnamiešu",
                mode_en: "Angļu",
                enable_vi: "Iespējot vjetnamiešu ievadi",
                method_telex: "Ievades metode: Telex",
                method_vni: "Ievades metode: VNI",
                modern_tone: "Mūsdienīga diakritika (oà, uý)",
                auto_restore: "Automātiski atjaunot angļu vārdus",
                hk_ctrl_shift: "Pārslēgšanas taustiņi: Ctrl + Shift",
                hk_alt_z: "Pārslēgšanas taustiņi: Alt + Z",
                exit: "Iziet no WinRust UniKey",
            },
            Self::Nb => Strings {
                mode_vi: "Vietnamesisk",
                mode_en: "Engelsk",
                enable_vi: "Aktiver vietnamesisk skriving",
                method_telex: "Inndatametode: Telex",
                method_vni: "Inndatametode: VNI",
                modern_tone: "Moderne toneplassering (oà, uý)",
                auto_restore: "Gjenopprett engelske ord automatisk",
                hk_ctrl_shift: "Byttesnarvei: Ctrl + Shift",
                hk_alt_z: "Byttesnarvei: Alt + Z",
                exit: "Avslutt WinRust UniKey",
            },
            Self::Nl => Strings {
                mode_vi: "Vietnamees",
                mode_en: "Engels",
                enable_vi: "Vietnamese invoer inschakelen",
                method_telex: "Invoermethode: Telex",
                method_vni: "Invoermethode: VNI",
                modern_tone: "Moderne toontekens (oà, uý)",
                auto_restore: "Engelse woorden automatisch herstellen",
                hk_ctrl_shift: "Sneltoets: Ctrl + Shift",
                hk_alt_z: "Sneltoets: Alt + Z",
                exit: "WinRust UniKey afsluiten",
            },
            Self::Pl => Strings {
                mode_vi: "Wietnamski",
                mode_en: "Angielski",
                enable_vi: "Włącz wpisywanie po wietnamsku",
                method_telex: "Metoda wprowadzania: Telex",
                method_vni: "Metoda wprowadzania: VNI",
                modern_tone: "Nowoczesne stawianie tonów (oà, uý)",
                auto_restore: "Automatycznie przywracaj angielskie słowa",
                hk_ctrl_shift: "Skrót przełączania: Ctrl + Shift",
                hk_alt_z: "Skrót przełączania: Alt + Z",
                exit: "Zamknij WinRust UniKey",
            },
            Self::Pt => Strings {
                mode_vi: "Vietnamita",
                mode_en: "Inglês",
                enable_vi: "Ativar digitação em vietnamita",
                method_telex: "Método de entrada: Telex",
                method_vni: "Método de entrada: VNI",
                modern_tone: "Acentuação moderna (oà, uý)",
                auto_restore: "Restaurar palavras em inglês automaticamente",
                hk_ctrl_shift: "Atalho de troca: Ctrl + Shift",
                hk_alt_z: "Atalho de troca: Alt + Z",
                exit: "Sair do WinRust UniKey",
            },
            Self::Ro => Strings {
                mode_vi: "Vietnameză",
                mode_en: "Engleză",
                enable_vi: "Activează tastarea în vietnameză",
                method_telex: "Metodă de introducere: Telex",
                method_vni: "Metodă de introducere: VNI",
                modern_tone: "Plasare modernă a tonurilor (oà, uý)",
                auto_restore: "Restaurează automat cuvintele engleze",
                hk_ctrl_shift: "Scurtătură comutare: Ctrl + Shift",
                hk_alt_z: "Scurtătură comutare: Alt + Z",
                exit: "Ieșire din WinRust UniKey",
            },
            Self::Ru => Strings {
                mode_vi: "Вьетнамский",
                mode_en: "Английский",
                enable_vi: "Включить вьетнамский ввод",
                method_telex: "Метод ввода: Telex",
                method_vni: "Метод ввода: VNI",
                modern_tone: "Современная расстановка тонов (oà, uý)",
                auto_restore: "Автовосстановление английских слов",
                hk_ctrl_shift: "Клавиша переключения: Ctrl + Shift",
                hk_alt_z: "Клавиша переключения: Alt + Z",
                exit: "Выйти из WinRust UniKey",
            },
            Self::Sk => Strings {
                mode_vi: "Vietnamčina",
                mode_en: "Angličtina",
                enable_vi: "Povoliť vietnamské písanie",
                method_telex: "Metóda vstupu: Telex",
                method_vni: "Metóda vstupu: VNI",
                modern_tone: "Moderné umiestnenie tónov (oà, uý)",
                auto_restore: "Automaticky obnovovať anglické slová",
                hk_ctrl_shift: "Prepínacia skratka: Ctrl + Shift",
                hk_alt_z: "Prepínacia skratka: Alt + Z",
                exit: "Ukončiť WinRust UniKey",
            },
            Self::Sl => Strings {
                mode_vi: "Vietnamščina",
                mode_en: "Angleščina",
                enable_vi: "Omogoči vietnamski vnos",
                method_telex: "Način vnosa: Telex",
                method_vni: "Način vnosa: VNI",
                modern_tone: "Sodobno postavljanje tonov (oà, uý)",
                auto_restore: "Samodejno obnovi angleške besede",
                hk_ctrl_shift: "Preklopna bližnjica: Ctrl + Shift",
                hk_alt_z: "Preklopna bližnjica: Alt + Z",
                exit: "Izhod iz WinRust UniKey",
            },
            Self::Sr => Strings {
                mode_vi: "Вијетнамски",
                mode_en: "Енглески",
                enable_vi: "Укључи вијетнамски унос",
                method_telex: "Начин уноса: Telex",
                method_vni: "Начин уноса: VNI",
                modern_tone: "Модерно постављање тонова (oà, uý)",
                auto_restore: "Аутоматски врати енглеске речи",
                hk_ctrl_shift: "Пречица за промену: Ctrl + Shift",
                hk_alt_z: "Пречица за промену: Alt + Z",
                exit: "Изађи из WinRust UniKey",
            },
            Self::Sv => Strings {
                mode_vi: "Vietnamesiska",
                mode_en: "Engelska",
                enable_vi: "Aktivera vietnamesisk inmatning",
                method_telex: "Inmatningsmetod: Telex",
                method_vni: "Inmatningsmetod: VNI",
                modern_tone: "Modern tonplacering (oà, uý)",
                auto_restore: "Återställ engelska ord automatiskt",
                hk_ctrl_shift: "Växlingsgenväg: Ctrl + Shift",
                hk_alt_z: "Växlingsgenväg: Alt + Z",
                exit: "Avsluta WinRust UniKey",
            },
            Self::Th => Strings {
                mode_vi: "เวียดนาม",
                mode_en: "อังกฤษ",
                enable_vi: "เปิดการพิมพ์ภาษาเวียดนาม",
                method_telex: "วิธีพิมพ์: Telex",
                method_vni: "วิธีพิมพ์: VNI",
                modern_tone: "วางวรรณยุกต์แบบใหม่ (oà, uý)",
                auto_restore: "คืนค่าคำภาษาอังกฤษอัตโนมัติ",
                hk_ctrl_shift: "ปุ่มสลับภาษา: Ctrl + Shift",
                hk_alt_z: "ปุ่มสลับภาษา: Alt + Z",
                exit: "ออกจาก WinRust UniKey",
            },
            Self::Tr => Strings {
                mode_vi: "Vietnamca",
                mode_en: "İngilizce",
                enable_vi: "Vietnamca girişi etkinleştir",
                method_telex: "Giriş yöntemi: Telex",
                method_vni: "Giriş yöntemi: VNI",
                modern_tone: "Modern ton yerleşimi (oà, uý)",
                auto_restore: "İngilizce kelimeleri otomatik geri yükle",
                hk_ctrl_shift: "Geçiş kısayolu: Ctrl + Shift",
                hk_alt_z: "Geçiş kısayolu: Alt + Z",
                exit: "WinRust UniKey'den çık",
            },
            Self::Uk => Strings {
                mode_vi: "В'єтнамська",
                mode_en: "Англійська",
                enable_vi: "Увімкнути в'єтнамський ввід",
                method_telex: "Метод введення: Telex",
                method_vni: "Метод введення: VNI",
                modern_tone: "Сучасна розстановка тонів (oà, uý)",
                auto_restore: "Автовідновлення англійських слів",
                hk_ctrl_shift: "Клавіша перемикання: Ctrl + Shift",
                hk_alt_z: "Клавіша перемикання: Alt + Z",
                exit: "Вийти з WinRust UniKey",
            },
            Self::ZhCn => Strings {
                mode_vi: "越南语",
                mode_en: "英语",
                enable_vi: "启用越南语输入",
                method_telex: "输入法：Telex",
                method_vni: "输入法：VNI",
                modern_tone: "现代声调位置 (oà, uý)",
                auto_restore: "自动还原英文单词",
                hk_ctrl_shift: "切换快捷键：Ctrl + Shift",
                hk_alt_z: "切换快捷键：Alt + Z",
                exit: "退出 WinRust UniKey",
            },
            Self::ZhTw => Strings {
                mode_vi: "越南文",
                mode_en: "英文",
                enable_vi: "啟用越南文輸入",
                method_telex: "輸入法：Telex",
                method_vni: "輸入法：VNI",
                modern_tone: "現代聲調位置 (oà, uý)",
                auto_restore: "自動還原英文單字",
                hk_ctrl_shift: "切換快速鍵：Ctrl + Shift",
                hk_alt_z: "切換快速鍵：Alt + Z",
                exit: "結束 WinRust UniKey",
            },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_40_world_languages_have_non_empty_strings() {
        assert_eq!(UiLang::ALL.len(), 40);
        for lang in UiLang::ALL {
            let s = lang.strings();
            assert!(!s.mode_vi.is_empty());
            assert!(!s.mode_en.is_empty());
            assert!(!s.enable_vi.is_empty());
            assert!(!s.method_telex.is_empty());
            assert!(!s.method_vni.is_empty());
            assert!(!s.modern_tone.is_empty());
            assert!(!s.auto_restore.is_empty());
            assert!(!s.hk_ctrl_shift.is_empty());
            assert!(!s.hk_alt_z.is_empty());
            assert!(!s.exit.is_empty());
        }
    }

    #[test]
    fn parses_codes_and_langids_cleanly() {
        assert_eq!(UiLang::parse("auto"), None);
        assert_eq!(UiLang::parse("vi-VN"), Some(UiLang::Vi));
        assert_eq!(UiLang::parse("zh-TW"), Some(UiLang::ZhTw));
        assert_eq!(UiLang::parse("zh-cn"), Some(UiLang::ZhCn));
        assert_eq!(UiLang::parse("th"), Some(UiLang::Th));
        assert_eq!(UiLang::parse("hi-IN"), Some(UiLang::Hi));
        assert_eq!(UiLang::parse("nb-NO"), Some(UiLang::Nb));
        assert_eq!(UiLang::from_langid(0x0409), UiLang::En);
        assert_eq!(UiLang::from_langid(0x042A), UiLang::Vi);
        assert_eq!(UiLang::from_langid(0x041E), UiLang::Th);
        assert_eq!(UiLang::from_langid(0x0411), UiLang::Ja);
        assert_eq!(
            parse_smooth_general_language("[general]\nlanguage = \"ja\"\n").as_deref(),
            Some("ja")
        );
    }
}
