//! Core Vietnamese input engine (Telex & VNI, Unicode NFC precomposed).
//! Supports modern/classic tone placement, `qu`/`gi` rules, `ươ` auto-pairing,
//! double-key undo, case preservation, and automatic English word restoration.

use crate::config::{Config, InputMethod};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Plain,
    Circumflex, // â, ê, ô
    Breve,      // ă
    Horn,       // ơ, ư
    Stroke,     // đ
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    None,
    Acute, // sắc
    Grave, // huyền
    Hook,  // hỏi
    Tilde, // ngã
    Dot,   // nặng
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    base: char, // lowercase ASCII 'a'..'z' or other printable ASCII
    upper: bool,
    shape: Shape,
    tone: Tone,
}

impl Cell {
    fn plain(ch: char) -> Self {
        Self {
            base: ch.to_ascii_lowercase(),
            upper: ch.is_ascii_uppercase(),
            shape: Shape::Plain,
            tone: Tone::None,
        }
    }

    fn is_modified(self) -> bool {
        self.shape != Shape::Plain || self.tone != Tone::None
    }

    fn is_vowel(self) -> bool {
        matches!(self.base, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
    }

    fn to_char(self) -> char {
        let lower = compose_lower(self.base, self.shape, self.tone);
        if self.upper {
            to_viet_upper(lower)
        } else {
            lower
        }
    }
}

/// Differential edit instruction to send to the active window via `SendInput`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub backspaces: usize,
    pub insert: String,
}

#[derive(Debug, Default)]
pub struct Engine {
    raw: Vec<char>,
    cells: Vec<Cell>,
    restored: bool,
    /// True right after `ư` + `o` auto-paired into `ươ`, so a habit-typed redundant `w`/`7`
    /// (`nguwowif`, `d9u7o7c5`) confirms `ươ` instead of undoing it.
    auto_paired_o: bool,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.raw.clear();
        self.cells.clear();
        self.restored = false;
        self.auto_paired_o = false;
    }

    pub fn text(&self) -> String {
        self.cells.iter().map(|c| c.to_char()).collect()
    }

    /// Handles Backspace from the user; keeps internal buffer synchronized with screen.
    pub fn backspace(&mut self) {
        if self.cells.pop().is_some() {
            self.raw.pop();
        }
        if self.cells.is_empty() {
            self.raw.clear();
            self.restored = false;
        }
    }

    /// Feeds one printable ASCII character.
    /// Returns `Some(Edit)` when the hook should swallow this keystroke and inject `Edit`;
    /// returns `None` when the keystroke should pass straight through to Windows untouched.
    pub fn feed(&mut self, ch: char, cfg: &Config) -> Option<Edit> {
        if !ch.is_ascii() || ch.is_ascii_control() {
            self.reset();
            return None;
        }

        // Word-breaking punctuation resets the syllable buffer and passes through untouched.
        let is_vni_mod = cfg.method == InputMethod::Vni && matches!(ch, '0'..='9');
        if !ch.is_ascii_alphabetic() && !is_vni_mod {
            self.reset();
            return None;
        }

        if !cfg.enabled {
            return None;
        }

        // If already restored/undone in this word, just append literally and pass through.
        if self.restored {
            self.raw.push(ch);
            self.cells.push(Cell::plain(ch));
            return None;
        }

        // Prevent unbounded buffer growth on very long pasted/typed tokens.
        if self.cells.len() >= 16 {
            self.reset();
            return None;
        }

        let before = self.text();
        let low = ch.to_ascii_lowercase();
        let was_auto_paired_o = self.auto_paired_o;
        self.auto_paired_o = false;

        let transformed = match cfg.method {
            InputMethod::Telex => self.try_telex(ch, low, was_auto_paired_o, cfg),
            InputMethod::Vni => self.try_vni(ch, was_auto_paired_o, cfg),
            _ => false,
        };

        if transformed {
            self.raw.push(ch);
            let after = self.text();
            // Even when `before == after` (redundant `w`/`7` confirming auto-paired `ươ`),
            // swallow the keystroke by returning an empty Edit instead of letting `w`/`7` leak.
            return Some(make_edit(&before, &after).unwrap_or(Edit {
                backspaces: 0,
                insert: String::new(),
            }));
        }

        // Not a modifier (or modifier didn't apply): append character literally.
        self.raw.push(ch);
        self.cells.push(Cell::plain(ch));

        // Auto-pair `ư` + `o` -> `ươ` (e.g. typing `duwong` -> `dương`, `nuwoc` -> `nước`).
        if low == 'o' && self.try_pair_uo(cfg) {
            let after = self.text();
            return make_edit(&before, &after);
        }

        // Re-place existing tone when more vowels/codas arrive (e.g. `toas` + `n` -> `toán`, `hoas` -> `hoá`).
        if self.has_any_tone() {
            if self.is_valid_viet_syllable(true) {
                self.reposition_tone(cfg.modern_tone);
                let after = self.text();
                if let Some(edit) = make_edit(&before, &after) {
                    // Only intercept if something BEFORE the newly appended key changed;
                    // if only the last char was appended unchanged, pass through natively!
                    if edit.backspaces > 0 || edit.insert != ch.to_string() {
                        return Some(edit);
                    }
                }
                return None;
            }
        }

        // Auto-restore English words when a previously modified syllable stops being valid Vietnamese.
        if cfg.auto_restore_english && self.has_any_modification() && !self.is_valid_viet_syllable(true) {
            self.restore_to_raw();
            let after = self.text();
            return make_edit(&before, &after);
        }

        None
    }

    fn has_any_modification(&self) -> bool {
        self.cells.iter().any(|c| c.is_modified())
    }

    fn has_any_tone(&self) -> bool {
        self.cells.iter().any(|c| c.tone != Tone::None)
    }

    fn current_tone(&self) -> Tone {
        self.cells
            .iter()
            .find_map(|c| (c.tone != Tone::None).then_some(c.tone))
            .unwrap_or(Tone::None)
    }

    fn clear_tone(&mut self) {
        for c in &mut self.cells {
            c.tone = Tone::None;
        }
    }

    fn restore_to_raw(&mut self) {
        self.cells = self.raw.iter().map(|&c| Cell::plain(c)).collect();
        self.restored = true;
    }

    fn try_telex(&mut self, ch: char, low: char, was_auto_paired_o: bool, cfg: &Config) -> bool {
        match low {
            's' => self.apply_tone(Tone::Acute, ch, cfg),
            'f' => self.apply_tone(Tone::Grave, ch, cfg),
            'r' => self.apply_tone(Tone::Hook, ch, cfg),
            'x' => self.apply_tone(Tone::Tilde, ch, cfg),
            'j' => self.apply_tone(Tone::Dot, ch, cfg),
            'z' => {
                if self.has_any_tone() {
                    self.clear_tone();
                    true
                } else {
                    false
                }
            }
            'd' => self.apply_stroke(ch),
            'a' | 'e' | 'o' => self.apply_circumflex(low, ch, cfg),
            'w' => self.apply_w(ch, was_auto_paired_o, cfg),
            _ => false,
        }
    }

    fn try_vni(&mut self, ch: char, was_auto_paired_o: bool, cfg: &Config) -> bool {
        match ch {
            '1' => self.apply_tone(Tone::Acute, ch, cfg),
            '2' => self.apply_tone(Tone::Grave, ch, cfg),
            '3' => self.apply_tone(Tone::Hook, ch, cfg),
            '4' => self.apply_tone(Tone::Tilde, ch, cfg),
            '5' => self.apply_tone(Tone::Dot, ch, cfg),
            '0' => {
                if self.has_any_tone() {
                    self.clear_tone();
                    true
                } else {
                    false
                }
            }
            '6' => self.apply_circumflex_any(ch, cfg),
            '7' => self.apply_horn_vni(ch, was_auto_paired_o, cfg),
            '8' => self.apply_breve_vni(ch, cfg),
            '9' => self.apply_stroke(ch),
            _ => false,
        }
    }

    fn apply_stroke(&mut self, raw_ch: char) -> bool {
        if self.cells.is_empty() || self.cells[0].base != 'd' {
            return false;
        }
        // Only apply stroke if current prefix is valid Vietnamese (e.g. avoid turning `dead` into `đea`).
        if self.cells.len() > 1 && !self.is_valid_viet_syllable(true) {
            return false;
        }
        if self.cells[0].shape == Shape::Stroke {
            // Double-key undo: `đ` + `d` -> `dd`
            self.cells[0].shape = Shape::Plain;
            self.cells.push(Cell::plain(raw_ch));
            self.restored = true;
            return true;
        }
        // Avoid turning `did` (if user didn't start with `dd` and already has vowels) only if invalid;
        // in Vietnamese `d` is never a coda, so `dd` or delayed `dod`/`dad` is always intended as `đ`.
        self.cells[0].shape = Shape::Stroke;
        true
    }

    fn apply_tone(&mut self, tone: Tone, raw_ch: char, cfg: &Config) -> bool {
        let Some((vs, ve)) = self.vowel_span() else {
            return false;
        };
        if vs >= ve || !self.is_valid_viet_syllable(true) {
            return false;
        }
        // Check coda tone constraint: codas c/ch/p/t ONLY permit Acute (sắc) or Dot (nặng).
        let coda = self.coda_str(ve);
        if is_stop_coda(&coda) && !matches!(tone, Tone::Acute | Tone::Dot) {
            return false;
        }

        let cur = self.current_tone();
        if cur == tone {
            // Double-key undo: e.g. `ass` -> `as`, `off` -> `of`, `boxx` -> `box`
            self.clear_tone();
            self.cells.push(Cell::plain(raw_ch));
            self.restored = true;
            return true;
        }

        self.clear_tone();
        let target = self.pick_tone_index(vs, ve, cfg.modern_tone);
        self.cells[target].tone = tone;
        true
    }

    fn apply_circumflex(&mut self, target_base: char, raw_ch: char, cfg: &Config) -> bool {
        let Some((vs, ve)) = self.vowel_span() else {
            return false;
        };
        // Find matching vowel in the vowel nucleus (from the right).
        let Some(idx) = (vs..ve).rev().find(|&i| self.cells[i].base == target_base) else {
            return false;
        };
        if !self.is_valid_viet_syllable(true) {
            return false;
        }

        if self.cells[idx].shape == Shape::Circumflex {
            // Double-key undo: `aaa` -> `aa`, `eee` -> `ee`, `ooo` -> `oo`
            self.cells[idx].shape = Shape::Plain;
            self.cells.push(Cell::plain(raw_ch));
            self.restored = true;
            return true;
        }

        // Reject if changing this vowel produces an invalid Vietnamese vowel cluster (e.g. `hoa` + `a` -> `oâ`).
        let saved = self.cells[idx].shape;
        self.cells[idx].shape = Shape::Circumflex;
        if !self.is_valid_viet_syllable(true) {
            self.cells[idx].shape = saved;
            return false;
        }
        if self.has_any_tone() {
            self.reposition_tone(cfg.modern_tone);
        }
        true
    }

    fn apply_circumflex_any(&mut self, raw_ch: char, cfg: &Config) -> bool {
        let Some((vs, ve)) = self.vowel_span() else {
            return false;
        };
        if !self.is_valid_viet_syllable(true) {
            return false;
        }
        // Check undo first if any vowel already has circumflex.
        if let Some(idx) = (vs..ve).rev().find(|&i| self.cells[i].shape == Shape::Circumflex) {
            self.cells[idx].shape = Shape::Plain;
            self.cells.push(Cell::plain(raw_ch));
            self.restored = true;
            return true;
        }
        // Try a, e, o from right to left.
        for i in (vs..ve).rev() {
            if matches!(self.cells[i].base, 'a' | 'e' | 'o') {
                let saved = self.cells[i].shape;
                self.cells[i].shape = Shape::Circumflex;
                if self.is_valid_viet_syllable(true) {
                    if self.has_any_tone() {
                        self.reposition_tone(cfg.modern_tone);
                    }
                    return true;
                }
                self.cells[i].shape = saved;
            }
        }
        false
    }

    fn apply_w(&mut self, raw_ch: char, was_auto_paired_o: bool, cfg: &Config) -> bool {
        if was_auto_paired_o {
            return true;
        }
        // Case 1: No vowel yet -> standalone `w` -> `ư` if onset is valid (or empty).
        if self.vowel_span().is_none() {
            let onset: String = self.cells.iter().map(|c| c.base).collect();
            if is_valid_onset_for_uw(&onset) {
                self.cells.push(Cell {
                    base: 'u',
                    upper: raw_ch.is_ascii_uppercase(),
                    shape: Shape::Horn,
                    tone: Tone::None,
                });
                return true;
            }
            return false;
        }

        let (vs, ve) = self.vowel_span().unwrap();
        if !self.is_valid_viet_syllable(true) {
            return false;
        }

        // Case 2: Double-key undo when Horn/Breve already present.
        if (vs..ve).any(|i| matches!(self.cells[i].shape, Shape::Horn | Shape::Breve)) {
            // Special case: `ww` when single standalone `ư` was produced from `w` -> restore to `w`.
            if self.raw.last().is_some_and(|c| c.eq_ignore_ascii_case(&'w'))
                && self.cells.len() == vs + 1
                && self.cells[vs].base == 'u'
                && self.cells[vs].shape == Shape::Horn
            {
                self.cells[vs] = Cell::plain(raw_ch);
                self.restored = true;
                return true;
            }
            for i in vs..ve {
                if matches!(self.cells[i].shape, Shape::Horn | Shape::Breve) {
                    self.cells[i].shape = Shape::Plain;
                }
            }
            self.cells.push(Cell::plain(raw_ch));
            self.restored = true;
            return true;
        }

        // Case 3: `uo` pair inside vowel nucleus -> `ươ` (e.g. `duong` + `w` -> `dương`, `nguo` + `w` -> `ngươ`).
        for i in vs..ve.saturating_sub(1) {
            if self.cells[i].base == 'u' && self.cells[i + 1].base == 'o' {
                let s0 = self.cells[i].shape;
                let s1 = self.cells[i + 1].shape;
                self.cells[i].shape = Shape::Horn;
                self.cells[i + 1].shape = Shape::Horn;
                if self.is_valid_viet_syllable(true) {
                    if self.has_any_tone() {
                        self.reposition_tone(cfg.modern_tone);
                    }
                    return true;
                }
                self.cells[i].shape = s0;
                self.cells[i + 1].shape = s1;
            }
        }

        // Case 4: `uu` -> `ưu` (only first `u` gets horn, e.g. `cuuw` -> `cưu`, `luuw` -> `lưu`).
        if ve - vs == 2 && self.cells[vs].base == 'u' && self.cells[vs + 1].base == 'u' {
            self.cells[vs].shape = Shape::Horn;
            if self.has_any_tone() {
                self.reposition_tone(cfg.modern_tone);
            }
            return true;
        }

        // Case 5: Single `u` -> `ư`, `o` -> `ơ`, or `a` -> `ă` (prefer `u`/`o` before `a`, right to left).
        for i in (vs..ve).rev() {
            let new_shape = match self.cells[i].base {
                'u' | 'o' => Some(Shape::Horn),
                'a' => Some(Shape::Breve),
                _ => None,
            };
            if let Some(sh) = new_shape {
                let saved = self.cells[i].shape;
                self.cells[i].shape = sh;
                if self.is_valid_viet_syllable(true) {
                    if self.has_any_tone() {
                        self.reposition_tone(cfg.modern_tone);
                    }
                    return true;
                }
                self.cells[i].shape = saved;
            }
        }

        false
    }

    fn apply_horn_vni(&mut self, raw_ch: char, was_auto_paired_o: bool, cfg: &Config) -> bool {
        if was_auto_paired_o {
            return true;
        }
        let Some((vs, ve)) = self.vowel_span() else {
            return false;
        };
        if !self.is_valid_viet_syllable(true) {
            return false;
        }
        if (vs..ve).any(|i| self.cells[i].shape == Shape::Horn) {
            for i in vs..ve {
                if self.cells[i].shape == Shape::Horn {
                    self.cells[i].shape = Shape::Plain;
                }
            }
            self.cells.push(Cell::plain(raw_ch));
            self.restored = true;
            return true;
        }
        // `uo` -> `ươ`
        for i in vs..ve.saturating_sub(1) {
            if self.cells[i].base == 'u' && self.cells[i + 1].base == 'o' {
                self.cells[i].shape = Shape::Horn;
                self.cells[i + 1].shape = Shape::Horn;
                if self.is_valid_viet_syllable(true) {
                    if self.has_any_tone() {
                        self.reposition_tone(cfg.modern_tone);
                    }
                    return true;
                }
                self.cells[i].shape = Shape::Plain;
                self.cells[i + 1].shape = Shape::Plain;
            }
        }
        if ve - vs == 2 && self.cells[vs].base == 'u' && self.cells[vs + 1].base == 'u' {
            self.cells[vs].shape = Shape::Horn;
            if self.has_any_tone() {
                self.reposition_tone(cfg.modern_tone);
            }
            return true;
        }
        for i in (vs..ve).rev() {
            if matches!(self.cells[i].base, 'u' | 'o') {
                let saved = self.cells[i].shape;
                self.cells[i].shape = Shape::Horn;
                if self.is_valid_viet_syllable(true) {
                    if self.has_any_tone() {
                        self.reposition_tone(cfg.modern_tone);
                    }
                    return true;
                }
                self.cells[i].shape = saved;
            }
        }
        false
    }

    fn apply_breve_vni(&mut self, raw_ch: char, cfg: &Config) -> bool {
        let Some((vs, ve)) = self.vowel_span() else {
            return false;
        };
        if !self.is_valid_viet_syllable(true) {
            return false;
        }
        if let Some(i) = (vs..ve).rev().find(|&i| self.cells[i].shape == Shape::Breve) {
            self.cells[i].shape = Shape::Plain;
            self.cells.push(Cell::plain(raw_ch));
            self.restored = true;
            return true;
        }
        for i in (vs..ve).rev() {
            if self.cells[i].base == 'a' {
                let saved = self.cells[i].shape;
                self.cells[i].shape = Shape::Breve;
                if self.is_valid_viet_syllable(true) {
                    if self.has_any_tone() {
                        self.reposition_tone(cfg.modern_tone);
                    }
                    return true;
                }
                self.cells[i].shape = saved;
            }
        }
        false
    }

    /// Auto-pairs `ư` + newly typed `o` into `ươ` (e.g. `duwong` -> `dương`, `thuow` -> `thươ`).
    fn try_pair_uo(&mut self, cfg: &Config) -> bool {
        let n = self.cells.len();
        if n >= 2
            && self.cells[n - 1].base == 'o'
            && self.cells[n - 2].base == 'u'
            && self.cells[n - 2].shape == Shape::Horn
        {
            self.cells[n - 1].shape = Shape::Horn;
            self.auto_paired_o = true;
            if self.has_any_tone() {
                self.reposition_tone(cfg.modern_tone);
            }
            return true;
        }
        false
    }

    /// Returns `(vowel_start, vowel_end)` excluding `u` of `qu` and `i` of `gi` (when followed by a vowel).
    fn vowel_span(&self) -> Option<(usize, usize)> {
        let first_v = self.cells.iter().position(|c| c.is_vowel())?;
        let mut vs = first_v;

        // `qu` + vowel: `u` belongs to onset `qu`.
        if vs >= 1
            && self.cells[vs - 1].base == 'q'
            && self.cells[vs].base == 'u'
            && self.cells.get(vs + 1).is_some_and(|c| c.is_vowel())
        {
            vs += 1;
        }
        // `gi` + vowel: `i` belongs to onset `gi` (e.g. `giá`, `giữa`, `giếng`),
        // EXCEPT when `i` is the only vowel (`gì`, `gìn`).
        else if vs == 1
            && self.cells[0].base == 'g'
            && self.cells[1].base == 'i'
            && self.cells.get(2).is_some_and(|c| c.is_vowel())
        {
            vs += 1;
        }

        let mut ve = vs;
        while ve < self.cells.len() && self.cells[ve].is_vowel() {
            ve += 1;
        }
        (ve > vs).then_some((vs, ve))
    }

    fn coda_str(&self, ve: usize) -> String {
        self.cells[ve..].iter().map(|c| c.base).collect()
    }

    fn pick_tone_index(&self, vs: usize, ve: usize, modern_tone: bool) -> usize {
        let len = ve - vs;
        if len == 1 {
            return vs;
        }

        // Priority 1: A vowel with Circumflex/Breve/Horn (e.g. `tiếng`, `tươi`, `nước`, `khuyến`).
        // For `ươ` (both Horn), tone goes on `ơ` (the second one).
        if len >= 2
            && self.cells[vs].base == 'u'
            && self.cells[vs].shape == Shape::Horn
            && self.cells[vs + 1].base == 'o'
            && self.cells[vs + 1].shape == Shape::Horn
        {
            return vs + 1;
        }
        if let Some(mod_idx) = (vs..ve).rev().find(|&i| {
            matches!(
                self.cells[i].shape,
                Shape::Circumflex | Shape::Breve | Shape::Horn
            )
        }) {
            return mod_idx;
        }

        // Priority 2: Three vowels -> middle vowel (`ngoài`, `cuối`, `khuya`, `hiểu`).
        if len >= 3 {
            return vs + 1;
        }

        // Priority 3: Two plain vowels.
        let has_coda = ve < self.cells.len();
        if has_coda {
            // With coda: tone goes on the second vowel (`toán`, `hoàng`, `loạn`, `tiền`).
            return vs + 1;
        }

        let pair = (self.cells[vs].base, self.cells[vs + 1].base);
        if modern_tone && matches!(pair, ('o', 'a') | ('o', 'e') | ('u', 'y')) {
            // Modern rule: `hoà`, `toà`, `oè`, `thuý`, `uỷ`.
            vs + 1
        } else {
            // Classic rule or closing diphthongs (`ai`, `ao`, `au`, `ay`, `ia`, `iu`, `oi`, `ua`, `ui`): 1st vowel.
            vs
        }
    }

    fn reposition_tone(&mut self, modern_tone: bool) {
        let tone = self.current_tone();
        if tone == Tone::None {
            return;
        }
        if let Some((vs, ve)) = self.vowel_span() {
            self.clear_tone();
            let target = self.pick_tone_index(vs, ve, modern_tone);
            self.cells[target].tone = tone;
        }
    }

    /// Validates whether `self.cells` is a valid Vietnamese syllable (or valid in-progress prefix).
    fn is_valid_viet_syllable(&self, allow_prefix: bool) -> bool {
        if self.cells.is_empty() {
            return true;
        }
        let Some((vs, ve)) = self.vowel_span() else {
            // Consonants only so far: check onset prefix.
            let onset: String = self.cells.iter().map(|c| c.base).collect();
            return is_valid_onset(&onset, allow_prefix);
        };

        // Any vowel appearing after a coda consonant means it's not a single Vietnamese syllable (e.g. `config`, `normal`).
        if self.cells[ve..].iter().any(|c| c.is_vowel()) {
            return false;
        }

        // Check onset
        let onset: String = self.cells[..vs].iter().map(|c| c.base).collect();
        let has_stroke = self.cells[0].shape == Shape::Stroke;
        if has_stroke && onset != "d" {
            return false;
        }
        if !is_valid_onset(&onset, false) {
            return false;
        }
        // `gh`/`ngh` only precede e, ê, i; `q` must be `qu`.
        if matches!(onset.as_str(), "gh" | "ngh")
            && !matches!(self.cells[vs].base, 'e' | 'i')
        {
            return false;
        }

        // Check vowel cluster
        let vowels: String = self.cells[vs..ve]
            .iter()
            .map(|c| compose_lower(c.base, c.shape, Tone::None))
            .collect();
        if !is_valid_vowel_cluster(&vowels) {
            return false;
        }

        // Check coda
        let coda = self.coda_str(ve);
        if !is_valid_coda(&coda) {
            return false;
        }

        // Closing diphthongs/triphthongs ending in i/y/o/u cannot take a coda consonant (e.g. `windows` -> `ưi` + `n`!).
        if !coda.is_empty() && !vowel_cluster_allows_coda(&vowels) {
            return false;
        }

        // Stop codas c/ch/p/t cannot carry Grave (huyền), Hook (hỏi), or Tilde (ngã) tones (e.g. `gift` -> `gì` + `t`).
        if is_stop_coda(&coda)
            && matches!(self.current_tone(), Tone::Grave | Tone::Hook | Tone::Tilde)
        {
            return false;
        }

        true
    }
}

fn is_valid_onset(s: &str, allow_prefix: bool) -> bool {
    const ONSETS: &[&str] = &[
        "", "b", "c", "ch", "d", "g", "gh", "gi", "h", "k", "kh", "l", "m", "n", "ng", "ngh", "nh",
        "p", "ph", "qu", "r", "s", "t", "th", "tr", "v", "x",
    ];
    if ONSETS.contains(&s) {
        return true;
    }
    allow_prefix && s == "q"
}

fn is_valid_onset_for_uw(onset: &str) -> bool {
    // Standalone `w` -> `ư` allowed after empty onset or any valid onset except `gh`/`ngh`/`qu`/`q`/`k`.
    is_valid_onset(onset, false) && !matches!(onset, "gh" | "ngh" | "qu" | "q" | "k")
}

fn is_valid_coda(s: &str) -> bool {
    matches!(s, "" | "c" | "ch" | "m" | "n" | "ng" | "nh" | "p" | "t")
}

fn is_stop_coda(s: &str) -> bool {
    matches!(s, "c" | "ch" | "p" | "t")
}

fn is_valid_vowel_cluster(v: &str) -> bool {
    matches!(
        v,
        // 1 vowel
        "a" | "ă" | "â" | "e" | "ê" | "i" | "o" | "ô" | "ơ" | "u" | "ư" | "y"
        // 2 vowels
        | "ai" | "ao" | "au" | "ay" | "âu" | "ây"
        | "eo" | "êu"
        | "ia" | "iê" | "ie" | "iu"
        | "oa" | "oă" | "oe" | "oi" | "ôi" | "ơi" | "oo"
        | "ua" | "uă" | "uâ" | "uê" | "ue" | "ui" | "uo" | "uô" | "uu" | "uy"
        | "ưa" | "ưi" | "ươ" | "ưu"
        | "yê" | "ye"
        // 3 vowels
        | "iêu" | "ieu" | "oai" | "oao" | "oay" | "oeo"
        | "uai" | "uao" | "uay" | "uây" | "uôi" | "uoi" | "uya" | "uyê" | "uye" | "uyu"
        | "ươi" | "ươu" | "yêu" | "yeu"
    )
}

fn vowel_cluster_allows_coda(v: &str) -> bool {
    matches!(
        v,
        "a" | "ă" | "â" | "e" | "ê" | "i" | "o" | "ô" | "ơ" | "u" | "ư" | "y"
        | "iê" | "ie" | "oa" | "oă" | "oe" | "oo"
        | "uâ" | "uê" | "ue" | "uo" | "uô" | "uy" | "ươ" | "yê" | "ye" | "uyê" | "uye"
    )
}

/// Computes minimal `(backspaces, insert)` to transform `before` into `after`.
fn make_edit(before: &str, after: &str) -> Option<Edit> {
    let b_chars: Vec<char> = before.chars().collect();
    let a_chars: Vec<char> = after.chars().collect();
    let common = b_chars
        .iter()
        .zip(a_chars.iter())
        .take_while(|(x, y)| x == y)
        .count();
    let backspaces = b_chars.len() - common;
    let insert: String = a_chars[common..].iter().collect();
    if backspaces == 0 && insert.is_empty() {
        None
    } else {
        Some(Edit { backspaces, insert })
    }
}

fn compose_lower(base: char, shape: Shape, tone: Tone) -> char {
    let t = match tone {
        Tone::None => 0,
        Tone::Acute => 1,
        Tone::Grave => 2,
        Tone::Hook => 3,
        Tone::Tilde => 4,
        Tone::Dot => 5,
    };
    const A_PLAIN: [char; 6] = ['a', 'á', 'à', 'ả', 'ã', 'ạ'];
    const A_BREVE: [char; 6] = ['ă', 'ắ', 'ằ', 'ẳ', 'ẵ', 'ặ'];
    const A_CIRC: [char; 6]  = ['â', 'ấ', 'ầ', 'ẩ', 'ẫ', 'ậ'];
    const E_PLAIN: [char; 6] = ['e', 'é', 'è', 'ẻ', 'ẽ', 'ẹ'];
    const E_CIRC: [char; 6]  = ['ê', 'ế', 'ề', 'ể', 'ễ', 'ệ'];
    const I_PLAIN: [char; 6] = ['i', 'í', 'ì', 'ỉ', 'ĩ', 'ị'];
    const O_PLAIN: [char; 6] = ['o', 'ó', 'ò', 'ỏ', 'õ', 'ọ'];
    const O_CIRC: [char; 6]  = ['ô', 'ố', 'ồ', 'ổ', 'ỗ', 'ộ'];
    const O_HORN: [char; 6]  = ['ơ', 'ớ', 'ờ', 'ở', 'ỡ', 'ợ'];
    const U_PLAIN: [char; 6] = ['u', 'ú', 'ù', 'ủ', 'ũ', 'ụ'];
    const U_HORN: [char; 6]  = ['ư', 'ứ', 'ừ', 'ử', 'ữ', 'ự'];
    const Y_PLAIN: [char; 6] = ['y', 'ý', 'ỳ', 'ỷ', 'ỹ', 'ỵ'];

    match (base, shape) {
        ('d', Shape::Stroke) => 'đ',
        ('a', Shape::Plain) => A_PLAIN[t],
        ('a', Shape::Breve) => A_BREVE[t],
        ('a', Shape::Circumflex) => A_CIRC[t],
        ('e', Shape::Plain) => E_PLAIN[t],
        ('e', Shape::Circumflex) => E_CIRC[t],
        ('i', Shape::Plain) => I_PLAIN[t],
        ('o', Shape::Plain) => O_PLAIN[t],
        ('o', Shape::Circumflex) => O_CIRC[t],
        ('o', Shape::Horn) => O_HORN[t],
        ('u', Shape::Plain) => U_PLAIN[t],
        ('u', Shape::Horn) => U_HORN[t],
        ('y', Shape::Plain) => Y_PLAIN[t],
        _ => base,
    }
}

fn to_viet_upper(ch: char) -> char {
    ch.to_uppercase().next().unwrap_or(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_str(input: &str, cfg: &Config) -> String {
        let mut eng = Engine::new();
        let mut screen: Vec<char> = Vec::new();
        for ch in input.chars() {
            if ch == '\x08' {
                screen.pop();
                eng.backspace();
                continue;
            }
            match eng.feed(ch, cfg) {
                Some(edit) => {
                    let keep = screen.len().saturating_sub(edit.backspaces);
                    screen.truncate(keep);
                    screen.extend(edit.insert.chars());
                }
                None => screen.push(ch),
            }
        }
        screen.into_iter().collect()
    }

    #[test]
    fn telex_common_vietnamese_words_and_sentences() {
        let cfg = Config::default();
        assert_eq!(type_str("tieengs Vieetj", &cfg), "tiếng Việt");
        assert_eq!(type_str("dduowcj dduwowcj nguwowif nguoifw duowng", &cfg), "được được người người dương");
        assert_eq!(type_str("toiso vietej khongos cuwowif", &cfg), "tối việt khống cười");
        assert_eq!(type_str("casi hinfh nhuw caif tichs xoas", &cfg), "cái hình như cài tích xoá");
        assert_eq!(type_str("duwong nuwocs tuwoi", &cfg), "dương nước tươi");
        assert_eq!(type_str("khoong nhuwng nhuwngx", &cfg), "không nhưng những");
        assert_eq!(type_str("quas quar quys queen quyeets", &cfg), "quá quả quý quên quyết");
        assert_eq!(type_str("quyeets taam", &cfg), "quyết tâm");
        assert_eq!(type_str("gias giaf giuwax gieengs gif ginf", &cfg), "giá già giữa giếng gì gìn");
        assert_eq!(type_str("toans hoangf loanj tieenf kieemr", &cfg), "toán hoàng loạn tiền kiểm");
        assert_eq!(type_str("cuwus luwus huwou", &cfg), "cứu lứu hươu");
        assert_eq!(type_str("cuuw luuw huowu", &cfg), "cưu lưu hươu");
        assert_eq!(type_str("batws sapws", &cfg), "bắt sắp");
        assert_eq!(type_str("w tw ngw chw", &cfg), "ư tư ngư chư");
        assert_eq!(type_str("VIEETJ DD Dd dd DUOWNG", &cfg), "VIỆT Đ Đ đ DƯƠNG");
    }

    #[test]
    fn modern_vs_classic_tone_placement() {
        let modern = Config { modern_tone: true, ..Config::default() };
        let classic = Config { modern_tone: false, ..Config::default() };
        assert_eq!(type_str("hoaf toaf oef thuys uyr", &modern), "hoà toà oè thuý uỷ");
        assert_eq!(type_str("hoaf toaf oef thuys uyr", &classic), "hòa tòa òe thúy ủy");
    }

    #[test]
    fn vni_input_method() {
        let vni = Config { method: InputMethod::Vni, ..Config::default() };
        assert_eq!(type_str("tie6ng1 Vie6t5", &vni), "tiếng Việt");
        assert_eq!(type_str("d9u7o7c5 ngu7o7i2 du7o7ng", &vni), "được người dương");
        assert_eq!(type_str("ba8t1 sa8p1", &vni), "bắt sắp");
        assert_eq!(type_str("hoa2 thuy1", &vni), "hoà thuý");
    }

    #[test]
    fn double_key_undo_and_english_auto_restore() {
        let cfg = Config::default();
        assert_eq!(type_str("ass off err boxx ww ddd", &cfg), "as of er box w dd");
        assert_eq!(
            type_str("class print string cargo book mouse sound windows winrust config normal server gift dead about", &cfg),
            "class print string cargo book mouse sound windows winrust config normal server gift dead about"
        );
    }

    #[test]
    fn backspace_and_remove_tone_z() {
        let cfg = Config::default();
        assert_eq!(type_str("vieets\x08tj", &cfg), "việt");
        assert_eq!(type_str("vieets\x08\x08eetj", &cfg), "việt");
        assert_eq!(type_str("tieengsz", &cfg), "tiêng");
    }

    #[test]
    fn differential_edit_is_minimal() {
        let cfg = Config::default();
        let mut eng = Engine::new();
        assert_eq!(eng.feed('v', &cfg), None);
        assert_eq!(eng.feed('i', &cfg), None);
        assert_eq!(eng.feed('e', &cfg), None);
        // `vie` + `e` -> only 1 backspace for `e`, insert `ê`
        assert_eq!(eng.feed('e', &cfg), Some(Edit { backspaces: 1, insert: "ê".into() }));
        assert_eq!(eng.feed('t', &cfg), None);
        // `viêt` + `j` -> only 2 backspaces for `êt`, insert `ệt` (NOT 4 backspaces!)
        assert_eq!(eng.feed('j', &cfg), Some(Edit { backspaces: 2, insert: "ệt".into() }));
    }
}
