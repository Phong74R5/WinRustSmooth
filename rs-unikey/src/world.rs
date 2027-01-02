//! Built-in native multi-language input engines for WinRust UniKey:
//! - Japanese Romaji -> Hiragana / Katakana
//! - Korean 2-Beolsik Hangul (full Jamo composition + jongseong splitting + step backspace)
//! - Chinese Pinyin tone marks (a1->ā .. v->ü)
//! - Russian & Ukrainian Phonetic (ЯВЕРТЫ)
//! - European International Compose (FR/DE/ES/PT/IT/PL/CS/TR/SV)
//! - Greek Phonetic (with automatic final sigma ς)
//! - Arabic Phonetic
//! - Thai Kedmanee layout
//! - Hindi Devanagari Phonetic

use crate::config::{Config, InputMethod};
use crate::engine::Edit;

const MAX_WORD: usize = 48;

pub struct WorldEngine {
    raw: Vec<char>,
    emitted: String,
    hangul: HangulState,
}

impl WorldEngine {
    pub fn new() -> Self {
        Self {
            raw: Vec::with_capacity(MAX_WORD),
            emitted: String::new(),
            hangul: HangulState::default(),
        }
    }

    pub fn reset(&mut self) {
        self.raw.clear();
        self.emitted.clear();
        self.hangul.reset();
    }

    /// Returns `Some(Edit)` if backspace needs custom decomposition (e.g. Korean Hangul Jamo),
    /// or `None` to let Windows process normal backspace while keeping internal buffers synced.
    pub fn backspace(&mut self, method: InputMethod) -> Option<Edit> {
        if method == InputMethod::KoreanHangul {
            return self.hangul.backspace();
        }
        if !self.raw.is_empty() {
            self.raw.pop();
            self.emitted = render_word(method, &self.raw);
        } else {
            self.emitted.clear();
        }
        None
    }

    /// Feeds one typed ASCII character into the active world input method.
    /// Returns `Some(Edit)` when the keystroke should be swallowed and replaced via `SendInput`.
    pub fn feed(&mut self, ch: char, cfg: &Config) -> Option<Edit> {
        match cfg.method {
            InputMethod::Telex | InputMethod::Vni => None,
            InputMethod::KoreanHangul => self.hangul.feed(ch),
            InputMethod::ThaiKedmanee => {
                let mapped = thai_kedmanee(ch)?;
                Some(Edit {
                    backspaces: 0,
                    insert: mapped.to_string(),
                })
            }
            method => {
                if !accepts_char(method, ch) {
                    self.reset();
                    return None;
                }
                if self.raw.len() >= MAX_WORD {
                    self.raw.clear();
                    self.emitted.clear();
                }
                self.raw.push(ch);
                let next = render_word(method, &self.raw);
                let edit = diff_edit(&self.emitted, &next);
                self.emitted = next;
                Some(edit)
            }
        }
    }
}

fn accepts_char(method: InputMethod, ch: char) -> bool {
    match method {
        InputMethod::JapaneseHiragana | InputMethod::JapaneseKatakana => {
            ch.is_ascii_alphabetic() || matches!(ch, '\'' | '-' | '.' | ',' | '[' | ']')
        }
        InputMethod::ChinesePinyin => ch.is_ascii_alphanumeric() || ch == '\'',
        InputMethod::RussianPhonetic | InputMethod::UkrainianPhonetic => {
            ch.is_ascii_alphabetic() || matches!(ch, '\'' | '#')
        }
        InputMethod::EuropeanCompose => {
            ch.is_ascii_alphabetic() || matches!(ch, '\'' | '`' | '^' | '~' | '"' | ',' | ':' | '/' | '.')
        }
        InputMethod::GreekPhonetic => ch.is_ascii_alphabetic() || matches!(ch, '\'' | ';' | ':'),
        InputMethod::ArabicPhonetic => ch.is_ascii_alphabetic() || matches!(ch, '\'' | ',' | '?' | ';'),
        InputMethod::HindiPhonetic => ch.is_ascii_alphabetic() || matches!(ch, '.' | '~' | '^'),
        _ => false,
    }
}

fn diff_edit(old: &str, new: &str) -> Edit {
    let old_chars: Vec<char> = old.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();
    let common = old_chars
        .iter()
        .zip(new_chars.iter())
        .take_while(|(a, b)| a == b)
        .count();
    Edit {
        backspaces: old_chars.len() - common,
        insert: new_chars[common..].iter().collect(),
    }
}

fn render_word(method: InputMethod, raw: &[char]) -> String {
    match method {
        InputMethod::JapaneseHiragana => render_japanese(raw, false),
        InputMethod::JapaneseKatakana => render_japanese(raw, true),
        InputMethod::ChinesePinyin => render_pinyin(raw),
        InputMethod::RussianPhonetic => render_phonetic(raw, RU_RULES),
        InputMethod::UkrainianPhonetic => render_phonetic(raw, UK_RULES),
        InputMethod::EuropeanCompose => render_european(raw),
        InputMethod::GreekPhonetic => render_greek(raw),
        InputMethod::ArabicPhonetic => render_arabic(raw),
        InputMethod::HindiPhonetic => render_hindi(raw),
        _ => raw.iter().collect(),
    }
}

// ---------------------------------------------------------------------------
// 1. Japanese Romaji -> Hiragana / Katakana
// ---------------------------------------------------------------------------

fn to_katakana(s: &str) -> String {
    s.chars()
        .map(|c| {
            let u = c as u32;
            if (0x3041..=0x3096).contains(&u) {
                char::from_u32(u + 0x60).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

fn render_japanese(raw: &[char], katakana: bool) -> String {
    let lower: String = raw.iter().map(|c| c.to_ascii_lowercase()).collect();
    let b = lower.as_bytes();
    let mut out = String::new();
    let mut i = 0;

    while i < b.len() {
        let rest = &lower[i..];

        // Punctuation
        match b[i] {
            b'-' => { out.push('ー'); i += 1; continue; }
            b'.' => { out.push('。'); i += 1; continue; }
            b',' => { out.push('、'); i += 1; continue; }
            b'[' => { out.push('「'); i += 1; continue; }
            b']' => { out.push('」'); i += 1; continue; }
            b'\'' => { i += 1; continue; }
            _ => {}
        }

        // Handle "n'" -> ん (always consumes 2), and "nn":
        // If "nn" is followed by a vowel or 'y' (e.g. konnichiha -> こんにちは, minna -> みんな),
        // emit ん and consume only 1 'n' so the second 'n' pairs with the vowel!
        if rest.starts_with("n'") {
            out.push('ん');
            i += 2;
            continue;
        }
        if rest.starts_with("nn") {
            let third = b.get(i + 2).copied();
            out.push('ん');
            i += if matches!(third, Some(b'a' | b'e' | b'i' | b'o' | b'u' | b'y')) { 1 } else { 2 };
            continue;
        }

        // Double consonant (sokuon っ): kk, tt, pp, ss, cc, etc. (except n, a, e, i, o, u)
        if i + 1 < b.len()
            && b[i] == b[i + 1]
            && b[i].is_ascii_alphabetic()
            && !matches!(b[i], b'a' | b'e' | b'i' | b'o' | b'u' | b'n')
        {
            out.push('っ');
            i += 1;
            continue;
        }

        // 3-char romaji matches
        if let Some((kana, len)) = match_jp_romaji(rest) {
            out.push_str(kana);
            i += len;
            continue;
        }

        // Lone 'n' followed by a consonant (not vowel, not y, not n, not ')
        if b[i] == b'n' && i + 1 < b.len() {
            let nxt = b[i + 1];
            if !matches!(nxt, b'a' | b'e' | b'i' | b'o' | b'u' | b'y' | b'n' | b'\'') {
                out.push('ん');
                i += 1;
                continue;
            }
        }

        // Unfinished romaji prefix stays visible until completed
        out.push(raw[i]);
        i += 1;
    }

    if katakana { to_katakana(&out) } else { out }
}

fn match_jp_romaji(s: &str) -> Option<(&'static str, usize)> {
    const TABLE: &[(&str, &str)] = &[
        // 3-letter combos
        ("sha", "しゃ"), ("shi", "し"), ("shu", "しゅ"), ("she", "しぇ"), ("sho", "しょ"),
        ("cha", "ちゃ"), ("chi", "ち"), ("chu", "ちゅ"), ("che", "ちぇ"), ("cho", "ちょ"),
        ("tsu", "つ"), ("ltsu", "っ"), ("xtu", "っ"), ("xtsu", "っ"),
        ("kya", "きゃ"), ("kyu", "きゅ"), ("kyo", "きょ"),
        ("gya", "ぎゃ"), ("gyu", "ぎゅ"), ("gyo", "ぎょ"),
        ("sya", "しゃ"), ("syu", "しゅ"), ("syo", "しょ"),
        ("zya", "じゃ"), ("zyu", "じゅ"), ("zyo", "じょ"),
        ("jya", "じゃ"), ("jyu", "じゅ"), ("jyo", "じょ"),
        ("tya", "ちゃ"), ("tyu", "ちゅ"), ("tyo", "ちょ"),
        ("nya", "にゃ"), ("nyu", "にゅ"), ("nyo", "にょ"),
        ("hya", "ひゃ"), ("hyu", "ひゅ"), ("hyo", "ひょ"),
        ("bya", "びゃ"), ("byu", "びゅ"), ("byo", "びょ"),
        ("pya", "ぴゃ"), ("pyu", "ぴゅ"), ("pyo", "ぴょ"),
        ("mya", "みゃ"), ("myu", "みゅ"), ("myo", "みょ"),
        ("rya", "りゃ"), ("ryu", "りゅ"), ("ryo", "りょ"),
        // 2-letter combos
        ("ka", "か"), ("ki", "き"), ("ku", "く"), ("ke", "け"), ("ko", "こ"),
        ("ga", "が"), ("gi", "ぎ"), ("gu", "ぐ"), ("ge", "げ"), ("go", "ご"),
        ("sa", "さ"), ("si", "し"), ("su", "す"), ("se", "せ"), ("so", "そ"),
        ("za", "ざ"), ("zi", "じ"), ("zu", "ず"), ("ze", "ぜ"), ("zo", "ぞ"),
        ("ja", "じゃ"), ("ji", "じ"), ("ju", "じゅ"), ("je", "じぇ"), ("jo", "じょ"),
        ("ta", "た"), ("ti", "ち"), ("tu", "つ"), ("te", "て"), ("to", "と"),
        ("da", "だ"), ("di", "ぢ"), ("du", "づ"), ("de", "で"), ("do", "ど"),
        ("na", "な"), ("ni", "に"), ("nu", "ぬ"), ("ne", "ね"), ("no", "の"),
        ("ha", "は"), ("hi", "ひ"), ("fu", "ふ"), ("hu", "ふ"), ("he", "へ"), ("ho", "ほ"),
        ("fa", "ふぁ"), ("fi", "ふぃ"), ("fe", "ふぇ"), ("fo", "ふぉ"),
        ("ba", "ば"), ("bi", "び"), ("bu", "ぶ"), ("be", "べ"), ("bo", "ぼ"),
        ("pa", "ぱ"), ("pi", "ぴ"), ("pu", "ぷ"), ("pe", "ぺ"), ("po", "ぽ"),
        ("ma", "ま"), ("mi", "み"), ("mu", "む"), ("me", "め"), ("mo", "も"),
        ("ya", "や"), ("yu", "ゆ"), ("yo", "よ"),
        ("ra", "ら"), ("ri", "り"), ("ru", "る"), ("re", "れ"), ("ro", "ろ"),
        ("wa", "わ"), ("wi", "うぃ"), ("we", "うぇ"), ("wo", "を"),
        ("va", "ゔぁ"), ("vi", "ゔぃ"), ("vu", "ゔ"), ("ve", "ゔぇ"), ("vo", "ゔぉ"),
        ("xa", "ぁ"), ("xi", "ぃ"), ("xu", "ぅ"), ("xe", "ぇ"), ("xo", "ぉ"),
        ("la", "ぁ"), ("li", "ぃ"), ("lu", "ぅ"), ("le", "ぇ"), ("lo", "ぉ"),
        // 1-letter vowels
        ("a", "あ"), ("i", "い"), ("u", "う"), ("e", "え"), ("o", "お"),
    ];
    for &(pat, kana) in TABLE {
        if s.starts_with(pat) {
            return Some((kana, pat.len()));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 2. Korean 2-Beolsik Hangul (두벌식 한글)
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Copy)]
struct HangulState {
    cho: Option<u8>,  // 0..19
    jung: Option<u8>, // 0..21
    jong: Option<u8>, // 1..28
}

// Compatibility Jamo for standalone choseong (0..19)
const CHO_COMPAT: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ',
    'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];

// Compatibility Jamo for standalone jungseong (0..21)
const JUNG_COMPAT: [char; 21] = [
    'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ',
    'ㅙ', 'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ', 'ㅞ', 'ㅟ', 'ㅠ', 'ㅡ', 'ㅢ', 'ㅣ',
];

// Convert choseong index -> jongseong index (None for ㄸ, ㅃ, ㅉ which cannot be finals)
fn cho_to_jong(cho: u8) -> Option<u8> {
    match cho {
        0 => Some(1),   // ㄱ
        1 => Some(2),   // ㄲ
        2 => Some(4),   // ㄴ
        3 => Some(7),   // ㄷ
        5 => Some(8),   // ㄹ
        6 => Some(16),  // ㅁ
        7 => Some(17),  // ㅂ
        9 => Some(19),  // ㅅ
        10 => Some(20), // ㅆ
        11 => Some(21), // ㅇ
        12 => Some(22), // ㅈ
        14 => Some(23), // ㅊ
        15 => Some(24), // ㅋ
        16 => Some(25), // ㅌ
        17 => Some(26), // ㅍ
        18 => Some(27), // ㅎ
        _ => None,
    }
}

// Convert single jongseong index -> choseong index
fn jong_to_cho(jong: u8) -> Option<u8> {
    match jong {
        1 => Some(0),   // ㄱ
        2 => Some(1),   // ㄲ
        4 => Some(2),   // ㄴ
        7 => Some(3),   // ㄷ
        8 => Some(5),   // ㄹ
        16 => Some(6),  // ㅁ
        17 => Some(7),  // ㅂ
        19 => Some(9),  // ㅅ
        20 => Some(10), // ㅆ
        21 => Some(11), // ㅇ
        22 => Some(12), // ㅈ
        23 => Some(14), // ㅊ
        24 => Some(15), // ㅋ
        25 => Some(16), // ㅌ
        26 => Some(17), // ㅍ
        27 => Some(18), // ㅎ
        _ => None,
    }
}

fn combine_jung(a: u8, b: u8) -> Option<u8> {
    match (a, b) {
        (8, 0) => Some(9),   // ㅗ + ㅏ = ㅘ
        (8, 1) => Some(10),  // ㅗ + ㅐ = ㅙ
        (8, 20) => Some(11), // ㅗ + ㅣ = ㅚ
        (13, 4) => Some(14), // ㅜ + ㅓ = ㅝ
        (13, 5) => Some(15), // ㅜ + ㅔ = ㅞ
        (13, 20) => Some(16),// ㅜ + ㅣ = ㅟ
        (18, 20) => Some(19),// ㅡ + ㅣ = ㅢ
        _ => None,
    }
}

fn split_jung(v: u8) -> Option<u8> {
    match v {
        9 | 10 | 11 => Some(8),
        14 | 15 | 16 => Some(13),
        19 => Some(18),
        _ => None,
    }
}

fn combine_jong(a: u8, cho_b: u8) -> Option<u8> {
    match (a, cho_b) {
        (1, 9) => Some(3),   // ㄱ + ㅅ = ㄳ
        (4, 12) => Some(5),  // ㄴ + ㅈ = ㄵ
        (4, 18) => Some(6),  // ㄴ + ㅎ = ㄶ
        (8, 0) => Some(9),   // ㄹ + ㄱ = ㄺ
        (8, 6) => Some(10),  // ㄹ + ㅁ = ㄻ
        (8, 7) => Some(11),  // ㄹ + ㅂ = ㄼ
        (8, 9) => Some(12),  // ㄹ + ㅅ = ㄽ
        (8, 16) => Some(13), // ㄹ + ㅌ = ㄾ
        (8, 17) => Some(14), // ㄹ + ㅍ = ㄿ
        (8, 18) => Some(15), // ㄹ + ㅎ = ㅀ
        (17, 9) => Some(18), // ㅂ + ㅅ = ㅄ
        _ => None,
    }
}

// Split compound jongseong -> (remaining jongseong, split-off choseong)
fn split_jong(j: u8) -> Option<(u8, u8)> {
    match j {
        3 => Some((1, 9)),
        5 => Some((4, 12)),
        6 => Some((4, 18)),
        9 => Some((8, 0)),
        10 => Some((8, 6)),
        11 => Some((8, 7)),
        12 => Some((8, 9)),
        13 => Some((8, 16)),
        14 => Some((8, 17)),
        15 => Some((8, 18)),
        18 => Some((17, 9)),
        _ => None,
    }
}

fn map_2beolsik(ch: char) -> Option<Result<u8, u8>> {
    // Ok(cho) = consonant, Err(jung) = vowel
    match ch {
        'r' => Some(Ok(0)),  'R' => Some(Ok(1)),  // ㄱ, ㄲ
        's' | 'S' => Some(Ok(2)),                 // ㄴ
        'e' => Some(Ok(3)),  'E' => Some(Ok(4)),  // ㄷ, ㄸ
        'f' | 'F' => Some(Ok(5)),                 // ㄹ
        'a' | 'A' => Some(Ok(6)),                 // ㅁ
        'q' => Some(Ok(7)),  'Q' => Some(Ok(8)),  // ㅂ, ㅃ
        't' => Some(Ok(9)),  'T' => Some(Ok(10)), // ㅅ, ㅆ
        'd' | 'D' => Some(Ok(11)),                // ㅇ
        'w' => Some(Ok(12)), 'W' => Some(Ok(13)), // ㅈ, ㅉ
        'c' | 'C' => Some(Ok(14)),                // ㅊ
        'z' | 'Z' => Some(Ok(15)),                // ㅋ
        'x' | 'X' => Some(Ok(16)),                // ㅌ
        'v' | 'V' => Some(Ok(17)),                // ㅍ
        'g' | 'G' => Some(Ok(18)),                // ㅎ
        'k' | 'K' => Some(Err(0)),                // ㅏ
        'o' => Some(Err(1)),  'O' => Some(Err(3)),// ㅐ, ㅒ
        'i' | 'I' => Some(Err(2)),                // ㅑ
        'j' | 'J' => Some(Err(4)),                // ㅓ
        'p' => Some(Err(5)),  'P' => Some(Err(7)),// ㅔ, ㅖ
        'u' | 'U' => Some(Err(6)),                // ㅕ
        'h' | 'H' => Some(Err(8)),                // ㅗ
        'y' | 'Y' => Some(Err(12)),               // ㅛ
        'n' | 'N' => Some(Err(13)),               // ㅜ
        'b' | 'B' => Some(Err(17)),               // ㅠ
        'm' | 'M' => Some(Err(18)),               // ㅡ
        'l' | 'L' => Some(Err(20)),               // ㅣ
        _ => None,
    }
}

impl HangulState {
    fn reset(&mut self) {
        self.cho = None;
        self.jung = None;
        self.jong = None;
    }

    fn current_char(self) -> Option<char> {
        match (self.cho, self.jung, self.jong) {
            (Some(c), Some(v), j) => {
                let code = 0xAC00 + (c as u32 * 21 + v as u32) * 28 + j.unwrap_or(0) as u32;
                char::from_u32(code)
            }
            (Some(c), None, _) => Some(CHO_COMPAT[c as usize]),
            (None, Some(v), _) => Some(JUNG_COMPAT[v as usize]),
            (None, None, _) => None,
        }
    }

    fn backspace(&mut self) -> Option<Edit> {
        if let Some(j) = self.jong {
            self.jong = split_jong(j).map(|(left, _)| left);
            return self.current_char().map(|c| Edit { backspaces: 1, insert: c.to_string() });
        }
        if let Some(v) = self.jung {
            if let Some(base) = split_jung(v) {
                self.jung = Some(base);
            } else {
                self.jung = None;
            }
            if let Some(c) = self.current_char() {
                return Some(Edit { backspaces: 1, insert: c.to_string() });
            }
            return None;
        }
        if self.cho.is_some() {
            self.cho = None;
        }
        None
    }

    fn feed(&mut self, ch: char) -> Option<Edit> {
        let Some(jamo) = map_2beolsik(ch) else {
            self.reset();
            return None;
        };

        match jamo {
            Ok(cons) => match (self.cho, self.jung, self.jong) {
                (None, None, _) => {
                    self.cho = Some(cons);
                    Some(Edit { backspaces: 0, insert: CHO_COMPAT[cons as usize].to_string() })
                }
                (Some(_), None, _) | (None, Some(_), _) => {
                    self.reset();
                    self.cho = Some(cons);
                    Some(Edit { backspaces: 0, insert: CHO_COMPAT[cons as usize].to_string() })
                }
                (Some(_), Some(_), None) => {
                    if let Some(j) = cho_to_jong(cons) {
                        self.jong = Some(j);
                        let c = self.current_char()?;
                        Some(Edit { backspaces: 1, insert: c.to_string() })
                    } else {
                        self.reset();
                        self.cho = Some(cons);
                        Some(Edit { backspaces: 0, insert: CHO_COMPAT[cons as usize].to_string() })
                    }
                }
                (Some(_), Some(_), Some(j)) => {
                    if let Some(comb) = combine_jong(j, cons) {
                        self.jong = Some(comb);
                        let c = self.current_char()?;
                        Some(Edit { backspaces: 1, insert: c.to_string() })
                    } else {
                        self.reset();
                        self.cho = Some(cons);
                        Some(Edit { backspaces: 0, insert: CHO_COMPAT[cons as usize].to_string() })
                    }
                }
            },
            Err(vowel) => match (self.cho, self.jung, self.jong) {
                (None, None, _) => {
                    self.jung = Some(vowel);
                    Some(Edit { backspaces: 0, insert: JUNG_COMPAT[vowel as usize].to_string() })
                }
                (None, Some(v), _) => {
                    if let Some(comb) = combine_jung(v, vowel) {
                        self.jung = Some(comb);
                        Some(Edit { backspaces: 1, insert: JUNG_COMPAT[comb as usize].to_string() })
                    } else {
                        self.reset();
                        self.jung = Some(vowel);
                        Some(Edit { backspaces: 0, insert: JUNG_COMPAT[vowel as usize].to_string() })
                    }
                }
                (Some(_), None, _) => {
                    self.jung = Some(vowel);
                    let c = self.current_char()?;
                    Some(Edit { backspaces: 1, insert: c.to_string() })
                }
                (Some(_), Some(v), None) => {
                    if let Some(comb) = combine_jung(v, vowel) {
                        self.jung = Some(comb);
                        let c = self.current_char()?;
                        Some(Edit { backspaces: 1, insert: c.to_string() })
                    } else {
                        self.reset();
                        self.jung = Some(vowel);
                        Some(Edit { backspaces: 0, insert: JUNG_COMPAT[vowel as usize].to_string() })
                    }
                }
                (Some(c), Some(v), Some(j)) => {
                    // Split final consonant into the initial of the next syllable!
                    let (prev_jong, next_cho) = if let Some((left_j, right_c)) = split_jong(j) {
                        (Some(left_j), right_c)
                    } else if let Some(single_c) = jong_to_cho(j) {
                        (None, single_c)
                    } else {
                        self.reset();
                        self.jung = Some(vowel);
                        return Some(Edit { backspaces: 0, insert: JUNG_COMPAT[vowel as usize].to_string() });
                    };
                    let prev_char = HangulState { cho: Some(c), jung: Some(v), jong: prev_jong }.current_char()?;
                    self.cho = Some(next_cho);
                    self.jung = Some(vowel);
                    self.jong = None;
                    let next_char = self.current_char()?;
                    let mut insert = String::with_capacity(6);
                    insert.push(prev_char);
                    insert.push(next_char);
                    Some(Edit { backspaces: 1, insert })
                }
            },
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Chinese Pinyin Tone Marks (汉语拼音声调)
// ---------------------------------------------------------------------------

fn render_pinyin(raw: &[char]) -> String {
    let mut out = String::new();
    let mut syl = String::new();

    let flush = |syl: &mut String, tone: u8, out: &mut String| {
        if syl.is_empty() {
            return;
        }
        let mut chars: Vec<char> = syl
            .chars()
            .map(|c| match c {
                'v' => 'ü',
                'V' => 'Ü',
                _ => c,
            })
            .collect();
        if (1..=4).contains(&tone) {
            let target = find_pinyin_tone_vowel(&chars);
            if let Some(idx) = target {
                chars[idx] = apply_pinyin_tone(chars[idx], tone);
            }
        }
        out.extend(chars);
        syl.clear();
    };

    for &ch in raw {
        if matches!(ch, '1'..='5') && !syl.is_empty() {
            let tone = (ch as u8) - b'0';
            flush(&mut syl, if tone == 5 { 0 } else { tone }, &mut out);
        } else if ch == '\'' {
            flush(&mut syl, 0, &mut out);
            out.push('\'');
        } else {
            syl.push(ch);
        }
    }
    flush(&mut syl, 0, &mut out);
    out
}

fn find_pinyin_tone_vowel(chars: &[char]) -> Option<usize> {
    let low = |c: char| match c {
        'A' | 'a' => 'a',
        'E' | 'e' => 'e',
        'I' | 'i' => 'i',
        'O' | 'o' => 'o',
        'U' | 'u' => 'u',
        'Ü' | 'ü' => 'ü',
        _ => '\0',
    };
    // Rule 1: 'a' or 'e' always takes the tone mark
    if let Some(i) = chars.iter().position(|&c| matches!(low(c), 'a' | 'e')) {
        return Some(i);
    }
    // Rule 2: in 'ou', 'o' takes the mark
    for i in 0..chars.len().saturating_sub(1) {
        if low(chars[i]) == 'o' && low(chars[i + 1]) == 'u' {
            return Some(i);
        }
    }
    // Rule 3: otherwise the last vowel takes the mark
    chars.iter().rposition(|&c| low(c) != '\0')
}

fn apply_pinyin_tone(ch: char, tone: u8) -> char {
    let t = (tone.clamp(1, 4) - 1) as usize;
    match ch {
        'a' => ['ā', 'á', 'ǎ', 'à'][t],
        'A' => ['Ā', 'Á', 'Ǎ', 'À'][t],
        'e' => ['ē', 'é', 'ě', 'è'][t],
        'E' => ['Ē', 'É', 'Ě', 'È'][t],
        'i' => ['ī', 'í', 'ǐ', 'ì'][t],
        'I' => ['Ī', 'Í', 'Ǐ', 'Ì'][t],
        'o' => ['ō', 'ó', 'ǒ', 'ò'][t],
        'O' => ['Ō', 'Ó', 'Ǒ', 'Ò'][t],
        'u' => ['ū', 'ú', 'ǔ', 'ù'][t],
        'U' => ['Ū', 'Ú', 'Ǔ', 'Ù'][t],
        'ü' => ['ǖ', 'ǘ', 'ǚ', 'ǜ'][t],
        'Ü' => ['Ǖ', 'Ǘ', 'Ǚ', 'Ǜ'][t],
        _ => ch,
    }
}

// ---------------------------------------------------------------------------
// 4. Russian & Ukrainian Phonetic (ЯВЕРТЫ)
// ---------------------------------------------------------------------------

const RU_RULES: &[(&str, &str, &str)] = &[
    ("shch", "щ", "Щ"),
    ("zh", "ж", "Ж"),
    ("kh", "х", "Х"),
    ("ts", "ц", "Ц"),
    ("ch", "ч", "Ч"),
    ("sh", "ш", "Ш"),
    ("yu", "ю", "Ю"),
    ("ju", "ю", "Ю"),
    ("ya", "я", "Я"),
    ("ja", "я", "Я"),
    ("yo", "ё", "Ё"),
    ("jo", "ё", "Ё"),
    ("je", "э", "Э"),
    ("a", "а", "А"),
    ("b", "б", "Б"),
    ("v", "в", "В"),
    ("w", "в", "В"),
    ("g", "г", "Г"),
    ("d", "д", "Д"),
    ("e", "е", "Е"),
    ("z", "з", "З"),
    ("i", "и", "И"),
    ("j", "й", "Й"),
    ("k", "к", "К"),
    ("l", "л", "Л"),
    ("m", "м", "М"),
    ("n", "н", "Н"),
    ("o", "о", "О"),
    ("p", "п", "П"),
    ("r", "р", "Р"),
    ("s", "с", "С"),
    ("t", "т", "Т"),
    ("u", "у", "У"),
    ("f", "ф", "Ф"),
    ("h", "х", "Х"),
    ("c", "ц", "Ц"),
    ("y", "ы", "Ы"),
    ("'", "ь", "Ь"),
    ("#", "ъ", "Ъ"),
];

const UK_RULES: &[(&str, &str, &str)] = &[
    ("shch", "щ", "Щ"),
    ("zh", "ж", "Ж"),
    ("kh", "х", "Х"),
    ("ts", "ц", "Ц"),
    ("ch", "ч", "Ч"),
    ("sh", "ш", "Ш"),
    ("yu", "ю", "Ю"),
    ("ju", "ю", "Ю"),
    ("ya", "я", "Я"),
    ("ja", "я", "Я"),
    ("ye", "є", "Є"),
    ("je", "є", "Є"),
    ("yi", "ї", "Ї"),
    ("ji", "ї", "Ї"),
    ("a", "а", "А"),
    ("b", "б", "Б"),
    ("v", "в", "В"),
    ("w", "в", "В"),
    ("h", "г", "Г"),
    ("g", "ґ", "Ґ"),
    ("d", "д", "Д"),
    ("e", "е", "Е"),
    ("z", "з", "З"),
    ("y", "и", "И"),
    ("i", "і", "І"),
    ("j", "й", "Й"),
    ("k", "к", "К"),
    ("l", "л", "Л"),
    ("m", "м", "М"),
    ("n", "н", "Н"),
    ("o", "о", "О"),
    ("p", "п", "П"),
    ("r", "р", "Р"),
    ("s", "с", "С"),
    ("t", "т", "Т"),
    ("u", "у", "У"),
    ("f", "ф", "Ф"),
    ("c", "ц", "Ц"),
    ("'", "ь", "Ь"),
];

fn render_phonetic(raw: &[char], rules: &[(&str, &str, &str)]) -> String {
    let lower: String = raw.iter().map(|c| c.to_ascii_lowercase()).collect();
    let mut out = String::new();
    let mut i = 0;
    while i < raw.len() {
        let rest = &lower[i..];
        let mut matched = false;
        for &(pat, lo, hi) in rules {
            if rest.starts_with(pat) {
                out.push_str(if raw[i].is_ascii_uppercase() { hi } else { lo });
                i += pat.len();
                matched = true;
                break;
            }
        }
        if !matched {
            out.push(raw[i]);
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 5. European International Compose (FR / DE / ES / PT / IT / PL / CS / TR / SV)
// ---------------------------------------------------------------------------

fn render_european(raw: &[char]) -> String {
    const PAIRS: &[(char, char, char, char)] = &[
        ('\'', 'a', 'á', 'Á'), ('`', 'a', 'à', 'À'), ('^', 'a', 'â', 'Â'), ('~', 'a', 'ã', 'Ã'), ('"', 'a', 'ä', 'Ä'), (':', 'a', 'ä', 'Ä'),
        ('\'', 'e', 'é', 'É'), ('`', 'e', 'è', 'È'), ('^', 'e', 'ê', 'Ê'), ('"', 'e', 'ë', 'Ë'), (':', 'e', 'ë', 'Ë'),
        ('\'', 'i', 'í', 'Í'), ('`', 'i', 'ì', 'Ì'), ('^', 'i', 'î', 'Î'), ('"', 'i', 'ï', 'Ï'), (':', 'i', 'ï', 'Ï'),
        ('\'', 'o', 'ó', 'Ó'), ('`', 'o', 'ò', 'Ò'), ('^', 'o', 'ô', 'Ô'), ('~', 'o', 'õ', 'Õ'), ('"', 'o', 'ö', 'Ö'), (':', 'o', 'ö', 'Ö'), ('/', 'o', 'ø', 'Ø'),
        ('\'', 'u', 'ú', 'Ú'), ('`', 'u', 'ù', 'Ù'), ('^', 'u', 'û', 'Û'), ('"', 'u', 'ü', 'Ü'), (':', 'u', 'ü', 'Ü'),
        ('\'', 'y', 'ý', 'Ý'), ('"', 'y', 'ÿ', 'Ÿ'),
        ('~', 'n', 'ñ', 'Ñ'), ('\'', 'n', 'ń', 'Ń'),
        (',', 'c', 'ç', 'Ç'), ('\'', 'c', 'ć', 'Ć'), ('^', 'c', 'č', 'Č'),
        ('"', 's', 'ß', 'ẞ'), ('\'', 's', 'ś', 'Ś'), (',', 's', 'ş', 'Ş'), ('^', 's', 'š', 'Š'),
        ('\'', 'z', 'ź', 'Ź'), ('.', 'z', 'ż', 'Ż'), ('^', 'z', 'ž', 'Ž'),
        ('/', 'l', 'ł', 'Ł'), (',', 'g', 'ğ', 'Ğ'), ('^', 'r', 'ř', 'Ř'),
    ];
    let mut out = String::new();
    let mut i = 0;
    while i < raw.len() {
        if i + 1 < raw.len() {
            let (a, b) = (raw[i], raw[i + 1]);
            let bl = b.to_ascii_lowercase();
            if let Some(&(_, _, lo, hi)) = PAIRS.iter().find(|&&(p, c, _, _)| p == a && c == bl) {
                out.push(if b.is_ascii_uppercase() { hi } else { lo });
                i += 2;
                continue;
            }
        }
        out.push(raw[i]);
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// 6. Greek Phonetic (Ελληνικά) with automatic final sigma ς
// ---------------------------------------------------------------------------

fn render_greek(raw: &[char]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < raw.len() {
        if (raw[i] == '\'' || raw[i] == ';') && i + 1 < raw.len() {
            let b = raw[i + 1];
            let acc = match b {
                'a' => Some('ά'), 'A' => Some('Ά'),
                'e' => Some('έ'), 'E' => Some('Έ'),
                'h' => Some('ή'), 'H' => Some('Ή'),
                'i' => Some('ί'), 'I' => Some('Ί'),
                'o' => Some('ό'), 'O' => Some('Ό'),
                'y' | 'u' => Some('ύ'), 'Y' | 'U' => Some('Ύ'),
                'w' => Some('ώ'), 'W' => Some('Ώ'),
                _ => None,
            };
            if let Some(ch) = acc {
                out.push(ch);
                i += 2;
                continue;
            }
        }
        let ch = raw[i];
        let is_last = i + 1 == raw.len();
        let mapped = match ch {
            'a' => 'α', 'A' => 'Α',
            'b' => 'β', 'B' => 'Β',
            'g' => 'γ', 'G' => 'Γ',
            'd' => 'δ', 'D' => 'Δ',
            'e' => 'ε', 'E' => 'Ε',
            'z' => 'ζ', 'Z' => 'Ζ',
            'h' => 'η', 'H' => 'Η',
            'q' => 'θ', 'Q' => 'Θ',
            'i' => 'ι', 'I' => 'Ι',
            'k' => 'κ', 'K' => 'Κ',
            'l' => 'λ', 'L' => 'Λ',
            'm' => 'μ', 'M' => 'Μ',
            'n' => 'ν', 'N' => 'Ν',
            'x' => 'ξ', 'X' => 'Ξ',
            'o' => 'ο', 'O' => 'Ο',
            'p' => 'π', 'P' => 'Π',
            'r' => 'ρ', 'R' => 'Ρ',
            's' => if is_last { 'ς' } else { 'σ' }, 'S' => 'Σ',
            't' => 'τ', 'T' => 'Τ',
            'y' | 'u' => 'υ', 'Y' | 'U' => 'Υ',
            'f' => 'φ', 'F' => 'Φ',
            'c' => 'χ', 'C' => 'Χ',
            'v' => 'ψ', 'V' => 'Ψ',
            'w' => 'ω', 'W' => 'Ω',
            _ => ch,
        };
        out.push(mapped);
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// 7. Arabic Phonetic (العربية)
// ---------------------------------------------------------------------------

fn render_arabic(raw: &[char]) -> String {
    let s: String = raw.iter().collect();
    let mut out = String::new();
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        let rest = &s[i..];
        let dig = if rest.len() >= 2 {
            match &rest[..2] {
                "th" | "Th" => Some('ث'),
                "kh" | "Kh" => Some('خ'),
                "dh" | "Dh" => Some('ذ'),
                "sh" | "Sh" => Some('ش'),
                "gh" | "Gh" => Some('غ'),
                _ => None,
            }
        } else {
            None
        };
        if let Some(c) = dig {
            out.push(c);
            i += 2;
            continue;
        }
        let ch = raw[i];
        let mapped = match ch {
            'a' => 'ا', 'A' => 'أ',
            'b' | 'B' => 'ب',
            't' => 'ت', 'T' => 'ط',
            'j' | 'J' => 'ج',
            'H' => 'ح', 'h' => 'ه',
            'd' => 'د', 'D' => 'ض',
            'r' | 'R' => 'ر',
            'z' => 'ز', 'Z' => 'ظ',
            's' => 'س', 'S' => 'ص',
            'E' | 'e' => 'ع',
            'f' | 'F' => 'ف',
            'q' | 'Q' => 'ق',
            'k' | 'K' => 'ك',
            'l' | 'L' => 'ل',
            'm' | 'M' => 'م',
            'n' | 'N' => 'ن',
            'w' | 'W' | 'u' | 'o' => 'و',
            'y' | 'Y' | 'i' => 'ي',
            '\'' => 'ء',
            ',' => '،',
            '?' => '؟',
            ';' => '؛',
            _ => ch,
        };
        out.push(mapped);
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// 8. Thai Kedmanee (เกษมณี)
// ---------------------------------------------------------------------------

fn thai_kedmanee(ch: char) -> Option<char> {
    Some(match ch {
        // Unshifted letters
        'q' => 'ๆ', 'w' => 'ไ', 'e' => 'ำ', 'r' => 'พ', 't' => 'ะ',
        'y' => 'ั', 'u' => 'ี', 'i' => 'ร', 'o' => 'น', 'p' => 'ย',
        'a' => 'ฟ', 's' => 'ห', 'd' => 'ก', 'f' => 'ด', 'g' => 'เ',
        'h' => '้', 'j' => '่', 'k' => 'า', 'l' => 'ส', ';' => 'ว', '\'' => 'ง',
        'z' => 'ผ', 'x' => 'ป', 'c' => 'แ', 'v' => 'อ', 'b' => 'ิ',
        'n' => 'ื', 'm' => 'ท', ',' => 'ม', '.' => 'ใ', '/' => 'ฝ',
        '[' => 'บ', ']' => 'ล', '-' => 'ข', '=' => 'ช',
        // Shifted letters
        'Q' => '๐', 'W' => '"', 'E' => 'ฎ', 'R' => 'ฑ', 'T' => 'ธ',
        'Y' => 'ํ', 'U' => '๊', 'I' => 'ณ', 'O' => 'ฯ', 'P' => 'ญ',
        'A' => 'ฤ', 'S' => 'ฆ', 'D' => 'ฏ', 'F' => 'โ', 'G' => 'ฌ',
        'H' => '็', 'J' => '๋', 'K' => 'ษ', 'L' => 'ศ', ':' => 'ซ', '"' => '.',
        'Z' => '(', 'X' => ')', 'C' => 'ฉ', 'V' => 'ฮ', 'B' => 'ฺ',
        'N' => '์', 'M' => '?',
        // Digits
        '1' => 'ๅ', '2' => '/', '3' => '-', '4' => 'ภ', '5' => 'ถ',
        '6' => 'ุ', '7' => 'ึ', '8' => 'ค', '9' => 'ต', '0' => 'จ',
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// 9. Hindi Devanagari Phonetic (देवनागरी)
// ---------------------------------------------------------------------------

fn render_hindi(raw: &[char]) -> String {
    const CONS: &[(&str, char)] = &[
        ("chh", 'छ'), ("kh", 'ख'), ("gh", 'घ'), ("ch", 'च'), ("jh", 'झ'),
        ("th", 'थ'), ("dh", 'ध'), ("ph", 'फ'), ("bh", 'भ'), ("sh", 'श'),
        ("Th", 'ठ'), ("Dh", 'ढ'), ("Sh", 'ष'),
        ("k", 'क'), ("g", 'ग'), ("j", 'ज'), ("T", 'ट'), ("D", 'ड'),
        ("N", 'ण'), ("t", 'त'), ("d", 'द'), ("n", 'न'), ("p", 'प'),
        ("f", 'फ'), ("b", 'ब'), ("m", 'म'), ("y", 'य'), ("r", 'र'),
        ("l", 'ल'), ("v", 'व'), ("w", 'व'), ("s", 'स'), ("h", 'ह'),
    ];
    const VOWELS: &[(&str, char, &'static str)] = &[
        ("aa", 'आ', "ा"), ("ee", 'ई', "ी"), ("ii", 'ई', "ी"),
        ("oo", 'ऊ', "ू"), ("uu", 'ऊ', "ू"), ("ai", 'ऐ', "ै"),
        ("au", 'औ', "ौ"), ("ri", 'ऋ', "ृ"),
        ("a", 'अ', ""), ("i", 'इ', "ि"), ("u", 'उ', "ु"),
        ("e", 'ए', "े"), ("o", 'ओ', "ो"),
    ];

    let s: String = raw.iter().collect();
    let mut out = String::new();
    let mut i = 0;

    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with('.') {
            out.push('।');
            i += 1;
            continue;
        }
        if rest.starts_with('M') || rest.starts_with('~') {
            out.push('ं');
            i += 1;
            continue;
        }
        // Try consonant
        if let Some(&(pat, cons_ch)) = CONS.iter().find(|&&(p, _)| rest.starts_with(p)) {
            out.push(cons_ch);
            i += pat.len();
            let after = &s[i..];
            if let Some(&(vpat, _, matra)) = VOWELS.iter().find(|&&(p, _, _)| after.starts_with(p)) {
                out.push_str(matra);
                i += vpat.len();
            } else if i < s.len() && CONS.iter().any(|&(p, _)| after.starts_with(p)) {
                // Consonant cluster: add virama (halant)
                out.push('्');
            }
            continue;
        }
        // Try standalone vowel
        if let Some(&(vpat, indep, _)) = VOWELS.iter().find(|&&(p, _, _)| rest.starts_with(p)) {
            out.push(indep);
            i += vpat.len();
            continue;
        }
        if let Some(ch) = rest.chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_word(method: InputMethod, keys: &str) -> String {
        let cfg = Config { method, ..Config::default() };
        let mut eng = WorldEngine::new();
        let mut doc: Vec<char> = Vec::new();
        for ch in keys.chars() {
            if ch == '\x08' {
                if let Some(edit) = eng.backspace(method) {
                    for _ in 0..edit.backspaces { doc.pop(); }
                    doc.extend(edit.insert.chars());
                } else {
                    doc.pop();
                }
            } else if let Some(edit) = eng.feed(ch, &cfg) {
                for _ in 0..edit.backspaces { doc.pop(); }
                doc.extend(edit.insert.chars());
            } else {
                doc.push(ch);
            }
        }
        doc.into_iter().collect()
    }

    #[test]
    fn japanese_hiragana_and_katakana_romaji() {
        assert_eq!(type_word(InputMethod::JapaneseHiragana, "konnichiha"), "こんにちは");
        assert_eq!(type_word(InputMethod::JapaneseHiragana, "minna"), "みんな");
        assert_eq!(type_word(InputMethod::JapaneseHiragana, "nihonn"), "にほん");
        assert_eq!(type_word(InputMethod::JapaneseHiragana, "arigatou"), "ありがとう");
        assert_eq!(type_word(InputMethod::JapaneseHiragana, "gakkou"), "がっこう");
        assert_eq!(type_word(InputMethod::JapaneseKatakana, "konpyu-ta-"), "コンピューター");
        assert_eq!(type_word(InputMethod::JapaneseKatakana, "tokyo"), "トキョ");
    }

    #[test]
    fn korean_2beolsik_hangul_and_jongseong_splitting() {
        assert_eq!(type_word(InputMethod::KoreanHangul, "gksrmf"), "한글");
        assert_eq!(type_word(InputMethod::KoreanHangul, "dkssud"), "안녕");
        // Splitting single jongseong: 한 + ㅏ -> 하나
        assert_eq!(type_word(InputMethod::KoreanHangul, "gks" ), "한");
        assert_eq!(type_word(InputMethod::KoreanHangul, "gksk"), "하나");
        // Compound vowel ㅘ + backspace decomposition
        assert_eq!(type_word(InputMethod::KoreanHangul, "ghk"), "화");
        assert_eq!(type_word(InputMethod::KoreanHangul, "ghk\x08"), "호");
    }

    #[test]
    fn chinese_pinyin_tone_marks() {
        assert_eq!(type_word(InputMethod::ChinesePinyin, "ni3hao3"), "nǐhǎo");
        assert_eq!(type_word(InputMethod::ChinesePinyin, "zhong1guo2"), "zhōngguó");
        assert_eq!(type_word(InputMethod::ChinesePinyin, "nv3"), "nǚ");
    }

    #[test]
    fn russian_and_ukrainian_phonetic() {
        assert_eq!(type_word(InputMethod::RussianPhonetic, "Privet"), "Привет");
        assert_eq!(type_word(InputMethod::RussianPhonetic, "shchuka"), "щука");
        assert_eq!(type_word(InputMethod::UkrainianPhonetic, "Pryvit"), "Привіт");
        assert_eq!(type_word(InputMethod::UkrainianPhonetic, "Kyyiv"), "Київ");
    }

    #[test]
    fn european_greek_arabic_thai_hindi() {
        assert_eq!(type_word(InputMethod::EuropeanCompose, "caf'e"), "café");
        assert_eq!(type_word(InputMethod::EuropeanCompose, "Espa~na"), "España");
        assert_eq!(type_word(InputMethod::EuropeanCompose, "gro\"s"), "groß");
        assert_eq!(type_word(InputMethod::GreekPhonetic, "logos"), "λογος");
        assert_eq!(type_word(InputMethod::GreekPhonetic, "sa"), "σα");
        assert_eq!(type_word(InputMethod::ArabicPhonetic, "salam"), "سالام");
        assert_eq!(type_word(InputMethod::ThaiKedmanee, "l;ylf"), "สวัสด");
        assert_eq!(type_word(InputMethod::HindiPhonetic, "namaste"), "नमस्ते");
    }
}
