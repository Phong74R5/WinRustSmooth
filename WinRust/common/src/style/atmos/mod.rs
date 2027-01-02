//! Optional, per-user palettes for the Normal shell. Never overwrite style.txt,
//! custom colours, UI font, bar geometry or an app's own style.
use super::{Pal, Style, rgb};
use std::{cell::RefCell, io, path::PathBuf, sync::{OnceLock, atomic::{AtomicU32, Ordering::Relaxed}}};
use windows_sys::Win32::{Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Storage::FileSystem::{FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification},
    System::Threading::WaitForSingleObject};
mod paper;
mod bitmap;
mod scenery;
pub use paper::fill;
pub use scenery::scene;

pub const NAMES: [&str; 11] = [
    "Matrix",
    "Glacier",
    "Amber",
    "Iris",
    "Clay",
    "Obsidian",
    "Tokyo Night",
    "Catppuccin",
    "Nord",
    "Rose Pine",
    "Emerald",
];
pub const MAX_TRANSPARENCY: u8 = 35;
pub const ONLINE_TINT: f32 = 0.09;
pub const MAX_GRAIN: u16 = 500;
const NO_ACCENT: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Config {
    pub preset: u8,
    pub scenery: bool,
    /// Percent of the desktop showing through, 0 means fully opaque.
    pub transparency: u8,
    /// Percent of the original texture amplitude. Stored in the high 16 bits.
    pub grain: u16,
}
impl Default for Config {
    fn default() -> Self {
        Self { preset: 0, scenery: true, transparency: 0, grain: 25 }
    }
}

impl Config {
    fn pack(self) -> u32 {
        u32::from(self.preset) | (u32::from(self.scenery) << 7)
            | (u32::from(self.transparency) << 8) | (u32::from(self.grain) << 16)
    }
    fn unpack(v: u32) -> Self {
        Self { preset: (v & 63) as u8, scenery: v & 128 != 0,
            transparency: (v >> 8) as u8, grain: (v >> 16) as u16 }
    }
    fn valid(self) -> bool {
        self.preset as usize <= NAMES.len() && self.transparency <= MAX_TRANSPARENCY && self.grain <= MAX_GRAIN
    }
    #[cfg(test)]
    fn text(self) -> String {
        self.text_with_extras(accent_override(), smooth_sync_enabled())
    }
    fn text_with_extras(self, accent: Option<u32>, sync_smooth: bool) -> String {
        let mut s = format!(
            "theme={}\nscenery={}\ntransparency={}\ngrain={}\n",
            self.preset, self.scenery, self.transparency, self.grain
        );
        if let Some(c) = accent {
            let [r, g, b, _] = c.to_le_bytes();
            s.push_str(&format!("accent={r:02X}{g:02X}{b:02X}\n"));
        }
        if !sync_smooth {
            s.push_str("sync_smooth=false\n");
        }
        s
    }
    #[cfg(test)]
    fn parse(s: &str) -> Option<Self> {
        Self::parse_full(s).map(|(c, _, _)| c)
    }
    fn parse_full(s: &str) -> Option<(Self, Option<u32>, bool)> {
        let mut c = Self::default();
        let mut accent: Option<u32> = None;
        let mut sync_smooth = true;
        for line in s.trim_start_matches('\u{feff}').lines().filter(|l| !l.trim().is_empty()) {
            let (key, val) = line.trim().split_once('=')?;
            match key {
                "theme" => c.preset = val.parse().ok()?,
                "scenery" => c.scenery = val.parse().ok()?,
                "transparency" => c.transparency = val.parse().ok()?,
                "grain" => c.grain = val.parse().ok()?,
                "accent" => {
                    let v = val.trim().trim_start_matches('#');
                    if let Ok(n) = u32::from_str_radix(v, 16) {
                        if n <= 0xFFFFFF {
                            accent = Some(hex(n));
                        }
                    }
                }
                "sync_smooth" => {
                    if let Ok(b) = val.parse() {
                        sync_smooth = b;
                    }
                }
                _ => {}
            }
        }
        c.valid().then_some((c, accent, sync_smooth))
    }
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub pal: Pal,
    pub surface: u32,
    pub good: u32,
    pub online: u32,
    pub warn: u32,
    pub bad: u32,
    pub exit: u32,
}

const fn hex(v: u32) -> u32 { rgb((v >> 16) as u8, (v >> 8) as u8, v as u8) }
const fn theme(online: u32, cs: [u32;9]) -> Theme {
    let [base, surface, ink, accent, line, hover, active, dim, exit] = cs;
    Theme {
        pal: Pal { bg: hex(base), text: hex(ink), accent: hex(accent), line: hex(line),
            hover: hex(hover), active: hex(active), dim: hex(dim) },
        online: hex(online), surface: hex(surface), good: hex(0x84E7AB), warn: hex(0xFFD284),
        bad: hex(0xFF948C), exit: hex(exit),
    }
}
static THEMES: [Theme; 11] = [
    theme(0x76FF72, [0x2B2B2B,0x323232,0xB8FFCA,0x53B559,0x465048,0x384139,0x405344,0x90BB9B,0xE99C94]),
    theme(0x71E8FF, [0x1A222C,0x222D39,0xC1E8FF,0x66B7EE,0x394857,0x293D4F,0x34536B,0x92B4C9,0xF59F9B]),
    theme(0xFFE066, [0x2B2521,0x352E27,0xFFE0A6,0xE9A94C,0x524535,0x463929,0x5D452B,0xCAB08B,0xFF9C82]),
    theme(0xEBBBFF, [0x25222F,0x302A3B,0xE6D7FF,0xB192EE,0x494257,0x3D344D,0x504366,0xB7A9CE,0xFFA3B9]),
    theme(0x7EDC8C, [0x191919,0x202020,0xEFEFEF,0xD97757,0x303030,0x2A2A2A,0x404040,0x9C9C9C,0xF0A08C]),
    // Obsidian: pitch graphite with crisp sky-cyan accent
    theme(0x7CE8A8, [0x141417,0x1D1D22,0xF2F4F8,0x52A8FF,0x2F313A,0x262830,0x333642,0xA2A8B4,0xFF9C98]),
    // Tokyo Night: deep indigo with electric blue-violet accent
    theme(0x9ECE6A, [0x1A1B26,0x24283B,0xC0CAF5,0x7AA2F7,0x3B4261,0x2E344D,0x39405E,0xA9B1D6,0xFF94A8]),
    // Catppuccin Mocha: velvety slate with mauve lavender accent
    theme(0xA6E3A1, [0x1E1E2E,0x28283C,0xCDD6F4,0xCBA6F7,0x3F405A,0x313244,0x3E3F57,0xB4BEFE,0xF5A3B7]),
    // Nord: arctic charcoal with frost cyan accent
    theme(0xA3E4A1, [0x1F242E,0x282F3C,0xECEFF4,0x88C0D0,0x3C4556,0x313949,0x3B4558,0xB4C0D2,0xF5A39E]),
    // Rose Pine: deep plum night with rose gold accent
    theme(0x9CCFD8, [0x191724,0x232136,0xE0DEF4,0xEBBCBA,0x393552,0x2B2840,0x36324E,0xB4AECB,0xF49FB0]),
    // Emerald: deep forest slate with emerald mint accent
    theme(0x6EE7B7, [0x131D1B,0x1B2926,0xE6F7F2,0x34D399,0x2E433E,0x233531,0x2D453F,0x9CC4B8,0xFCA5A5]),
];

fn path() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("APPDATA")?);
    root.is_absolute().then(|| root.join("WinRust").join("atmosphere.txt"))
}
fn read_full() -> (Config, Option<u32>, bool) {
    use std::io::Read;
    let load = || {
        let mut s = String::new();
        std::fs::File::open(path()?).ok()?.take(1025).read_to_string(&mut s).ok()?;
        if s.len() > 1024 { return None; }
        Config::parse_full(&s)
    };
    load().unwrap_or((Config::default(), None, true))
}
fn read() -> Config { read_full().0 }
fn slot() -> &'static AtomicU32 {
    static CONFIG: OnceLock<AtomicU32> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let (c, accent, sync) = read_full();
        ACCENT_SLOT.store(accent.unwrap_or(NO_ACCENT), Relaxed);
        SYNC_SMOOTH_SLOT.store(u32::from(sync), Relaxed);
        AtomicU32::new(c.pack())
    })
}
static ACCENT_SLOT: AtomicU32 = AtomicU32::new(NO_ACCENT);
static SYNC_SMOOTH_SLOT: AtomicU32 = AtomicU32::new(1);

pub fn config() -> Config { Config::unpack(slot().load(Relaxed)) }
pub fn accent_override() -> Option<u32> {
    let _ = slot();
    let v = ACCENT_SLOT.load(Relaxed);
    (v != NO_ACCENT).then_some(v)
}
pub fn smooth_sync_enabled() -> bool {
    let _ = slot();
    SYNC_SMOOTH_SLOT.load(Relaxed) != 0
}
/// Raw preset theme by 1-based preset id (`1..=NAMES.len()`).
pub fn preset_theme(preset: u8) -> Option<&'static Theme> {
    preset.checked_sub(1).and_then(|id| THEMES.get(id as usize))
}
pub fn current() -> Option<&'static Theme> {
    let id = config().preset.checked_sub(1)?;
    if super::style() != Style::Normal { return None; }
    let base = THEMES.get(id as usize)?;
    let Some(acc) = accent_override() else { return Some(base); };
    static CACHE: std::sync::Mutex<Vec<(u8, u32, &'static Theme)>> = std::sync::Mutex::new(Vec::new());
    let mut v = CACHE.lock().unwrap();
    if let Some(e) = v.iter().find(|e| e.0 == id && e.1 == acc) {
        return Some(e.2);
    }
    let mut custom = *base;
    custom.pal.accent = acc;
    let leaked: &'static Theme = Box::leak(Box::new(custom));
    v.push((id, acc, leaked));
    Some(leaked)
}
pub(super) fn reload() {
    let (c, accent, sync) = read_full();
    ACCENT_SLOT.store(accent.unwrap_or(NO_ACCENT), Relaxed);
    SYNC_SMOOTH_SLOT.store(u32::from(sync), Relaxed);
    slot().store(c.pack(), Relaxed);
}

fn sync_smooth_accent(c: Config, accent: Option<u32>, sync_smooth: bool) {
    if !sync_smooth {
        return;
    }
    if cfg!(debug_assertions) && std::env::var_os("WINRUST_TEST_ROOT").is_some() {
        return;
    }
    let Some(root) = std::env::var_os("LOCALAPPDATA") else { return };
    let path = PathBuf::from(&root).join("Smooth").join("config.toml");
    if !path.is_file() {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&path) else { return };
    let effective = if c.preset == 0 {
        None
    } else {
        accent.or_else(|| preset_theme(c.preset).map(|t| t.pal.accent))
    };
    let val = match effective {
        Some(col) => {
            let [r, g, b, _] = col.to_le_bytes();
            format!("\"#{r:02X}{g:02X}{b:02X}\"")
        }
        None => "\"windows\"".to_string(),
    };
    let updated = crate::patch_smooth_toml_key(&text, "look", "accent", &val);
    if updated != text {
        let _ = super::write_atomic_bytes(&path, updated.as_bytes());
    }
}

fn persist(c: Config, accent: Option<u32>, sync_smooth: bool) -> io::Result<()> {
    if !c.valid() { return Err(io::Error::from(io::ErrorKind::InvalidInput)); }
    let file = path().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    super::write_atomic_bytes(&file, c.text_with_extras(accent, sync_smooth).as_bytes())?;
    ACCENT_SLOT.store(accent.unwrap_or(NO_ACCENT), Relaxed);
    SYNC_SMOOTH_SLOT.store(u32::from(sync_smooth), Relaxed);
    slot().store(c.pack(), Relaxed);
    sync_smooth_accent(c, accent, sync_smooth);
    super::broadcast();
    Ok(())
}

pub fn set_config(c: Config) -> io::Result<()> {
    persist(c, accent_override(), smooth_sync_enabled())
}
pub fn set_accent_override(accent: Option<u32>) -> io::Result<()> {
    persist(config(), accent, smooth_sync_enabled())
}
pub fn set_smooth_sync(enabled: bool) -> io::Result<()> {
    persist(config(), accent_override(), enabled)
}

// The taskbar may run elevated. Receive a plain directory-change notification
// without relaxing the elevated window's message filter or polling the disk.
struct Watch(HANDLE);
impl Drop for Watch {
    fn drop(&mut self) { unsafe { FindCloseChangeNotification(self.0); } }
}
fn watch() -> Option<Watch> {
    use std::os::windows::ffi::OsStrExt;
    let file = path()?;
    let dir = file.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    let w: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let h = unsafe { FindFirstChangeNotificationW(w.as_ptr(), 0, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) };
    (h != INVALID_HANDLE_VALUE && !h.is_null()).then(|| Watch(h))
}

/// Called by the main taskbar from its existing slow tick.
pub fn changed() -> bool {
    thread_local! { static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) }; }
    WATCH.with_borrow_mut(|guard| {
        if let Some(w) = guard {
            if unsafe { WaitForSingleObject(w.0, 0) } != WAIT_OBJECT_0 { return false; }
            if unsafe { FindNextChangeNotification(w.0) } == 0 { *guard = None; }
        } else {
            *guard = watch();
        }
        read() != config()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_without_settings_and_invalid_file_is_not_a_preset() {
        assert_eq!(Config::default().preset, 0);
        for text in ["theme=12","theme=1\ntransparency=36","grain=501","grain=-1","theme=x"] {
            assert!(Config::parse(text).is_none());
        }
    }
    #[test]
    fn settings_round_trip_and_preserve_inactive_choices() {
        for preset in 0..=NAMES.len() as u8 {
            for scenery in [false,true] {
                for grain in [0, 100, 255, 256, 300, 500] {
                    let c = Config { preset, scenery, transparency: 35, grain };
                    assert_eq!(Config::unpack(c.pack()), c);
                    assert_eq!(Config::parse(&c.text()), Some(c));
                    let legacy = format!("pixels=true\n{}", c.text());
                    assert_eq!(Config::parse(&legacy), Some(c));
                }
            }
        }
    }
    #[test]
    fn readable_surface_and_controls() {
        let luminance = |color: u32| {
            let ch = |n: u32| {
                let x = ((color >> n) & 255) as f32 / 255.;
                if x < 0.04045 { x/12.92 } else { ((x+0.055)/1.055).powf(2.4) }
            };
            0.2126*ch(0)+0.7152*ch(8)+0.0722*ch(16)
        };
        for t in THEMES {
            // The active sidebar row also receives the badge tint.
            let mut pill = 0;
            for shift in [0u32, 8, 16] {
                let channel = |c: u32| ((c >> shift) & 255) as f32;
                let v = channel(t.pal.active)*(1.0-ONLINE_TINT) + channel(t.online)*ONLINE_TINT;
                pill |= (v.ceil() as u32) << shift;
            }
            assert!((luminance(t.online)+0.05)/(luminance(pill)+0.05) >= 4.5);
            for ink in [t.pal.text,t.pal.dim,t.exit,t.good,t.online,t.warn,t.bad] {
                assert!((luminance(ink)+0.05)/(luminance(t.surface)+0.05) >= 4.5);
            }
            assert!((luminance(t.pal.accent)+0.05)/(luminance(t.pal.bg)+0.05) >= 3.);
        }
    }
}
