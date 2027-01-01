//! The virtual desktops. When Windows Explorer is running, Windows manages virtual desktops and
//! Smooth talks to it via registry + shortcuts. In Zero-Explorer Mode 2 (no `explorer.exe`), Smooth
//! runs its own instant native virtual desktop manager (hide/restore top-level app windows per
//! desktop, always unhiding every window on exit so nothing is ever lost).
use crate::keys::shortcut;
use crate::{util, Post};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use windows::core::{BOOL, HSTRING};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_D, VK_F4, VK_LCONTROL, VK_LEFT, VK_LWIN, VK_RIGHT, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindow, GetWindowLongW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, ShowWindowAsync, GWL_EXSTYLE, GW_OWNER, SW_HIDE, SW_SHOWMINNOACTIVE,
    SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

const PLACE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Desk {
    /// As Windows writes it: `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` (or `vdesk-N` in Zero-Explorer mode).
    pub id: String,
    /// The one it was given, or nothing.
    pub name: String,
}
/// All of them in order; there is always one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desks {
    pub all: Vec<Desk>,
    pub shown: usize,
}
impl Default for Desks {
    fn default() -> Self {
        Self { all: vec![Desk::default()], shown: 0 }
    }
}

/// True when `explorer.exe` has no taskbar shell running (Zero-Explorer Mode 2), so Smooth manages
/// virtual desktops directly instead of delegating to `twinui.pcshell.dll`.
pub fn virtual_mode() -> bool {
    crate::taskbar::explorer_bars().is_empty()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SavedWin {
    hwnd: isize,
    minimized: bool,
}

#[derive(Debug)]
struct VirtualState {
    desks: Vec<Desk>,
    shown: usize,
    hidden: Vec<Vec<SavedWin>>,
    next_id: usize,
}

impl Default for VirtualState {
    fn default() -> Self {
        Self {
            desks: vec![Desk { id: "vdesk-1".into(), name: String::new() }],
            shown: 0,
            hidden: vec![Vec::new()],
            next_id: 2,
        }
    }
}

impl VirtualState {
    fn snapshot(&self) -> Desks {
        Desks { all: self.desks.clone(), shown: self.shown }
    }

    /// Switches to `shown + by` (clamped). Calls `capture_and_hide` for the departing desktop and
    /// returns the saved windows to restore for the target desktop.
    fn switch_by(&mut self, by: isize, capture_and_hide: impl FnOnce() -> Vec<SavedWin>) -> Option<Vec<SavedWin>> {
        let len = self.desks.len();
        if len <= 1 || by == 0 {
            return None;
        }
        let to = (self.shown as isize + by).clamp(0, len as isize - 1) as usize;
        if to == self.shown {
            return None;
        }
        let old = self.shown;
        let outgoing = capture_and_hide();
        self.hidden[old].extend(outgoing);
        self.shown = to;
        Some(std::mem::take(&mut self.hidden[to]))
    }

    /// Creates a new empty virtual desktop and switches to it.
    fn add_desk(&mut self, capture_and_hide: impl FnOnce() -> Vec<SavedWin>) -> Desks {
        let old = self.shown;
        let outgoing = capture_and_hide();
        self.hidden[old].extend(outgoing);
        let id = format!("vdesk-{}", self.next_id);
        self.next_id += 1;
        self.desks.push(Desk { id, name: String::new() });
        self.hidden.push(Vec::new());
        self.shown = self.desks.len() - 1;
        self.snapshot()
    }

    /// Closes the active desktop; its currently visible windows stay visible and merge into the
    /// neighbor desktop, whose previously hidden windows are returned to be restored too.
    fn close_desk(&mut self) -> Option<(Desks, Vec<SavedWin>)> {
        if self.desks.len() <= 1 {
            return None;
        }
        let cur = self.shown;
        self.desks.remove(cur);
        let mut leftover = self.hidden.remove(cur);
        let next = cur.saturating_sub(1).min(self.desks.len() - 1);
        self.shown = next;
        let mut to_show = std::mem::take(&mut self.hidden[next]);
        to_show.append(&mut leftover);
        Some((self.snapshot(), to_show))
    }

    /// Drains every hidden window across all desktops (used on exit/shutdown so nothing stays hidden).
    fn drain_all_hidden(&mut self) -> Vec<SavedWin> {
        let mut all = Vec::new();
        for bucket in &mut self.hidden {
            all.append(bucket);
        }
        all
    }

    /// Moves a window from the active desktop into another existing desktop `to`.
    fn move_window(&mut self, w: SavedWin, to: usize) -> bool {
        if to >= self.desks.len() || to == self.shown {
            return false;
        }
        if !self.hidden[to].iter().any(|x| x.hwnd == w.hwnd) {
            self.hidden[to].push(w);
        }
        true
    }

    /// Creates a new desktop without leaving the active desktop and places `w` onto it.
    fn move_window_to_new(&mut self, w: SavedWin) -> Desks {
        let id = format!("vdesk-{}", self.next_id);
        self.next_id += 1;
        self.desks.push(Desk { id, name: String::new() });
        self.hidden.push(vec![w]);
        self.snapshot()
    }
}

static VIRTUAL: LazyLock<Mutex<(VirtualState, Option<Post<Desks>>)>> =
    LazyLock::new(|| Mutex::new((VirtualState::default(), None)));

fn emit_virtual() {
    let (snap, post) = {
        let g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
        (g.0.snapshot(), g.1.clone())
    };
    if let Some(p) = post {
        p(snap);
    }
}

fn enum_and_hide_current_windows() -> Vec<SavedWin> {
    let me = unsafe { GetCurrentProcessId() };
    unsafe extern "system" fn collect(h: HWND, l: LPARAM) -> BOOL {
        let (me, list) = &mut *(l.0 as *mut (u32, Vec<SavedWin>));
        if IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).unwrap_or_default().0.is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
            if pid != *me && !ex.contains(WS_EX_TOOLWINDOW) && !ex.contains(WS_EX_NOACTIVATE) {
                let mut cloaked = 0u32;
                let is_cloaked = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, size_of::<u32>() as u32).is_ok() && cloaked != 0;
                if !is_cloaked {
                    let mut cls = [0u16; 64];
                    let n = GetClassNameW(h, &mut cls) as usize;
                    let class = String::from_utf16_lossy(&cls[..n]);
                    if !matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "WinRustSnipOverlay") {
                        list.push(SavedWin { hwnd: h.0 as isize, minimized: IsIconic(h).as_bool() });
                    }
                }
            }
        }
        BOOL(1)
    }
    let mut ctx = (me, Vec::<SavedWin>::new());
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut ctx as *mut _ as isize));
    }
    let mut hidden = Vec::with_capacity(ctx.1.len());
    for w in ctx.1 {
        let h = HWND(w.hwnd as _);
        // Only track windows we could actually hide (elevated Admin windows may reject UIPI calls and stay visible).
        if unsafe { ShowWindowAsync(h, SW_HIDE) }.as_bool() {
            hidden.push(w);
        }
    }
    hidden
}

fn show_saved_windows(wins: Vec<SavedWin>, activate_first: bool) {
    let mut first_normal = None;
    for w in wins {
        let h = HWND(w.hwnd as _);
        if !unsafe { IsWindow(Some(h)) }.as_bool() {
            continue;
        }
        let cmd = if w.minimized { SW_SHOWMINNOACTIVE } else { SW_SHOWNOACTIVATE };
        let _ = unsafe { ShowWindowAsync(h, cmd) };
        if !w.minimized && first_normal.is_none() {
            first_normal = Some(h);
        }
    }
    if activate_first {
        if let Some(h) = first_normal {
            crate::util::foreground(h);
        }
    }
}

/// Unhides every window stored on inactive virtual desktops (called on exit/shutdown).
pub fn restore_all() {
    let saved = {
        let mut g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
        g.0.drain_all_hidden()
    };
    if !saved.is_empty() {
        show_saved_windows(saved, false);
    }
}

fn guid(b: &[u8; 16]) -> String {
    let (a, b, c, d) = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u16::from_le_bytes([b[4], b[5]]), u16::from_le_bytes([b[6], b[7]]), &b[8..]);
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02X}")).collect::<String>();
    format!("{{{a:08X}-{b:04X}-{c:04X}-{}-{}}}", hex(&d[..2]), hex(&d[2..]))
}
/// `ids` holds one after the other, `shown` one of them.
fn sort_out(ids: &[u8], shown: &[u8], name: impl Fn(&str) -> String) -> Desks {
    let ids = ids.as_chunks::<16>().0;
    let all: Vec<Desk> = ids.iter().map(guid).map(|id| Desk { name: name(&id), id }).collect();
    if all.is_empty() {
        return Desks::default();
    }
    Desks { all, shown: ids.iter().position(|i| i == shown).unwrap_or(0) }
}
fn read() -> Desks {
    let bytes = |name| util::reg_bytes(HKEY_CURRENT_USER, PLACE, name).unwrap_or_default();
    let name = |id: &str| util::reg_text(HKEY_CURRENT_USER, &format!(r"{PLACE}\Desktops\{id}"), "Name").unwrap_or_default().trim().into();
    sort_out(&bytes("VirtualDesktopIDs"), &bytes("CurrentVirtualDesktop"), name)
}

struct Event(HANDLE);
unsafe impl Send for Event {}
unsafe impl Sync for Event {}
impl Event {
    fn new() -> Option<Event> {
        unsafe { CreateEventW(None, false, false, None) }.ok().map(Event)
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
/// Reports the desktops as long as it is kept.
pub struct Watch(Arc<Event>);
impl Drop for Watch {
    fn drop(&mut self) {
        {
            let mut g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
            g.1 = None;
        }
        unsafe {
            let _ = SetEvent(self.0 .0);
        }
    }
}
/// Tells at once which there are, and again after every change. Sleeps in between.
pub fn watch(post: Post<Desks>) -> Option<Watch> {
    {
        let mut g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
        g.1 = Some(post.clone());
    }
    if virtual_mode() {
        emit_virtual();
    }
    let stop = Arc::new(Event::new()?);
    let watch = Watch(stop.clone());
    util::thread("desks", move || unsafe {
        let mut key = HKEY::default();
        let Some(changed) = Event::new() else { return };
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(PLACE), None, KEY_NOTIFY, &mut key).is_err() {
            return;
        }
        let mut last = None;
        loop {
            // Before looking, or what changes in between would be missed.
            let armed = RegNotifyChangeKeyValue(key, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, Some(changed.0), true).is_ok();
            if !virtual_mode() {
                let now = read();
                if last.as_ref() != Some(&now) {
                    last = Some(now.clone());
                    post(now);
                }
            }
            if !armed || WaitForMultipleObjects(&[stop.0, changed.0], false, INFINITE) != WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
                break;
            }
        }
        let _ = RegCloseKey(key);
    });
    Some(watch)
}

/// So many further to the right, or to the left if it is less than 0. `false` if Windows does not take it.
pub fn go(by: isize) -> bool {
    if virtual_mode() {
        if by == 0 {
            return true;
        }
        let to_show = {
            let mut g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
            g.0.switch_by(by, enum_and_hide_current_windows)
        };
        if let Some(wins) = to_show {
            show_saved_windows(wins, true);
            emit_virtual();
        }
        return true;
    }
    let step = move || shortcut(&[VK_LCONTROL, VK_LWIN], if by > 0 { VK_RIGHT } else { VK_LEFT });
    if by == 0 || !step() {
        return by == 0;
    }
    if by.abs() > 1 {
        util::thread("desk", move || {
            for _ in 1..by.abs() {
                // One after the other, so that Windows gets to see each of them.
                std::thread::sleep(Duration::from_millis(30));
                step();
            }
        });
    }
    true
}
pub fn add() -> bool {
    if virtual_mode() {
        {
            let mut g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
            g.0.add_desk(enum_and_hide_current_windows);
        }
        emit_virtual();
        return true;
    }
    shortcut(&[VK_LCONTROL, VK_LWIN], VK_D)
}
/// Close the one that is shown. Its windows move to the one next to it.
pub fn close() -> bool {
    if virtual_mode() {
        let res = {
            let mut g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
            g.0.close_desk()
        };
        if let Some((_, to_show)) = res {
            show_saved_windows(to_show, false);
            emit_virtual();
        }
        return true;
    }
    shortcut(&[VK_LCONTROL, VK_LWIN], VK_F4)
}
pub fn task_view() -> bool {
    shortcut(&[VK_LWIN], VK_TAB)
}

/// Moves a visible top-level window `hwnd` from the active virtual desktop onto `target_desk` (Mode 2).
/// Returns `false` if the window could not be hidden (e.g. elevated Admin window blocked by UIPI).
pub fn move_window_to(hwnd: isize, target_desk: usize) -> bool {
    if !virtual_mode() || hwnd == 0 {
        return false;
    }
    let h = HWND(hwnd as _);
    if !unsafe { IsWindow(Some(h)) }.as_bool() {
        return false;
    }
    let can_move = {
        let g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
        target_desk < g.0.desks.len() && target_desk != g.0.shown
    };
    if !can_move {
        return false;
    }
    let minimized = unsafe { IsIconic(h) }.as_bool();
    if !unsafe { ShowWindowAsync(h, SW_HIDE) }.as_bool() {
        return false;
    }
    let moved = {
        let mut g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
        g.0.move_window(SavedWin { hwnd, minimized }, target_desk)
    };
    if moved {
        emit_virtual();
    }
    moved
}

/// Creates a new virtual desktop (staying on the current one) and moves `hwnd` onto it (Mode 2).
pub fn move_window_to_new(hwnd: isize) -> bool {
    if !virtual_mode() || hwnd == 0 {
        return false;
    }
    let h = HWND(hwnd as _);
    if !unsafe { IsWindow(Some(h)) }.as_bool() {
        return false;
    }
    let minimized = unsafe { IsIconic(h) }.as_bool();
    if !unsafe { ShowWindowAsync(h, SW_HIDE) }.as_bool() {
        return false;
    }
    {
        let mut g = VIRTUAL.lock().unwrap_or_else(|e| e.into_inner());
        g.0.move_window_to_new(SavedWin { hwnd, minimized });
    }
    emit_virtual();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktops_as_windows_writes_them_down() {
        let one = [0xE9, 0x7D, 0xC4, 0x1E, 0xD0, 0x7F, 0x08, 0x49, 0xBB, 0x01, 0x0D, 0x64, 0xAB, 0x0A, 0xFC, 0x7A];
        let two = [0x40, 0x21, 0x34, 0xC8, 0xF0, 0x4C, 0xD0, 0x47, 0xA2, 0xB2, 0x6C, 0xA1, 0x17, 0x0E, 0xB8, 0x86];
        let name = |id: &str| if id.starts_with("{C8") { "Work".to_string() } else { String::new() };
        // Something half written at the end does no harm.
        let d = sort_out(&[&one[..], &two, &[0xAA, 0xBB]].concat(), &two, name);
        assert_eq!(d.all[0], Desk { id: "{1EC47DE9-7FD0-4908-BB01-0D64AB0AFC7A}".into(), name: String::new() });
        assert_eq!(d.all[1], Desk { id: "{C8342140-4CF0-47D0-A2B2-6CA1170EB886}".into(), name: "Work".into() });
        assert_eq!((d.all.len(), d.shown), (2, 1));
        assert_eq!(sort_out(&one, &[], name).shown, 0);
        assert_eq!(sort_out(&[], &two, name), Desks::default(), "nobody has made a second one yet");
    }

    #[test]
    fn virtual_state_adds_switches_closes_and_restores_all_windows() {
        let mut v = VirtualState::default();
        assert_eq!((v.snapshot().all.len(), v.snapshot().shown), (1, 0));
        // Switching with 1 desktop is a no-op
        assert!(v.switch_by(1, || vec![SavedWin { hwnd: 1, minimized: false }]).is_none());

        // Add Desktop 2: captures Desktop 1 windows
        let s = v.add_desk(|| vec![SavedWin { hwnd: 101, minimized: false }, SavedWin { hwnd: 102, minimized: true }]);
        assert_eq!((s.all.len(), s.shown), (2, 1));

        // Switch back to Desktop 1: hides Desktop 2's window 201 and restores 101+102
        let restored = v.switch_by(-1, || vec![SavedWin { hwnd: 201, minimized: false }]).unwrap();
        assert_eq!(restored, vec![SavedWin { hwnd: 101, minimized: false }, SavedWin { hwnd: 102, minimized: true }]);
        assert_eq!(v.snapshot().shown, 0);

        // Switch to Desktop 2 again
        let restored2 = v.switch_by(5, || vec![SavedWin { hwnd: 101, minimized: false }]).unwrap();
        assert_eq!(restored2, vec![SavedWin { hwnd: 201, minimized: false }]);
        assert_eq!(v.snapshot().shown, 1);

        // Close Desktop 2: merges back into Desktop 1 and returns Desktop 1's hidden windows
        let (after, to_show) = v.close_desk().unwrap();
        assert_eq!((after.all.len(), after.shown), (1, 0));
        assert_eq!(to_show, vec![SavedWin { hwnd: 101, minimized: false }]);

        // Cannot close the last remaining desktop
        assert!(v.close_desk().is_none());

        // Drain all restores windows across multiple inactive desktops
        v.add_desk(|| vec![SavedWin { hwnd: 301, minimized: false }]);
        v.add_desk(|| vec![SavedWin { hwnd: 401, minimized: true }]);
        let drained = v.drain_all_hidden();
        assert_eq!(drained, vec![SavedWin { hwnd: 301, minimized: false }, SavedWin { hwnd: 401, minimized: true }]);
        assert!(v.drain_all_hidden().is_empty());

        // Move window to another existing desktop and to a brand new desktop
        assert!(!v.move_window(SavedWin { hwnd: 501, minimized: false }, 2)); // same as shown
        assert!(v.move_window(SavedWin { hwnd: 501, minimized: false }, 0));
        let snap = v.move_window_to_new(SavedWin { hwnd: 502, minimized: true });
        assert_eq!((snap.all.len(), snap.shown), (4, 2)); // stayed on Desktop 3 while creating Desktop 4
        let moved_to_new = v.switch_by(1, || vec![]).unwrap();
        assert_eq!(moved_to_new, vec![SavedWin { hwnd: 502, minimized: true }]);
    }

    #[test]
    fn watching_ends_when_nobody_cares() {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let w = watch(Arc::new(move |d: Desks| _ = tx.lock().unwrap().send(d))).unwrap();
        assert!(!rx.recv_timeout(Duration::from_secs(5)).unwrap().all.is_empty());
        drop(w);
        let end = loop {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(_) => {}
                Err(e) => break e,
            }
        };
        assert_eq!(end, std::sync::mpsc::RecvTimeoutError::Disconnected);
    }
}
