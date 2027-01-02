//! Modern GDI+ / DirectWrite Device Inspector card panel for Device Manager.
use super::{DEVS, Dev, driver, problem_text, selected_dev};
use crate::{draw, gui::*, theme};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Graphics::Gdi::*,
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
};
use winrust_common::{
    style::{BAD, GOOD, WARN, mix, pal},
    t,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnAction {
    Properties,
    Update,
    Toggle,
    Rollback,
    Uninstall,
    CopyId,
}

#[derive(Clone, Copy)]
struct ActionBtn {
    rect: RECT,
    act: BtnAction,
    cmd: usize,
}

thread_local! {
    static PANEL: Cell<isize> = const { Cell::new(0) };
    static BUTTONS: RefCell<Vec<ActionBtn>> = const { RefCell::new(Vec::new()) };
    static HOVER: Cell<Option<BtnAction>> = const { Cell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static COPIED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn panel_h() -> HWND {
    PANEL.get() as HWND
}

pub(super) fn refresh() {
    COPIED.set(false);
    let h = panel_h();
    if !h.is_null() {
        unsafe { InvalidateRect(h, null(), 0) };
    }
}

fn class_glyph(class: &str) -> &'static str {
    match class.to_ascii_lowercase().as_str() {
        "display" | "monitor" => "\u{E7F4}",
        "net" => "\u{E839}",
        "bluetooth" => "\u{E702}",
        "media" | "audioendpoint" => "\u{E767}",
        "diskdrive" | "volume" | "scsiadapter" | "hdc" => "\u{EDA2}",
        "usb" | "usbdevice" => "\u{E88E}",
        "keyboard" => "\u{E765}",
        "mouse" | "hidclass" => "\u{E962}",
        "battery" => "\u{E83F}",
        "processor" => "\u{E950}",
        "camera" | "image" => "\u{E722}",
        "printer" | "printqueue" => "\u{E749}",
        _ => "\u{E964}",
    }
}

fn status_visual(d: &Dev) -> (String, u32) {
    let p = pal();
    if d.absent {
        (
            t!("Не подключено", "Not connected", ar: "غير متصل", zh: "未连接", tw: "未連線", uk: "Не підключено", es: "No conectado", fr: "Non connecté", de: "Nicht angeschlossen", tr: "Bağlı değil", pl: "Nie podłączono").into(),
            p.dim,
        )
    } else if d.problem == 0 {
        (problem_text(0), GOOD)
    } else if d.problem == 22 {
        (problem_text(22), WARN)
    } else {
        (problem_text(d.problem), BAD)
    }
}

fn copy_text(owner: HWND, s: &str) {
    let wide = w(s);
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(owner) == 0 {
            return;
        }
        EmptyClipboard();
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !mem.is_null() {
            let ptr = GlobalLock(mem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(mem);
                SetClipboardData(13 /* CF_UNICODETEXT */, mem);
            }
        }
        CloseClipboard();
    }
}

fn paint(h: HWND) {
    let p = pal();
    let card_bg = draw::card();
    let dev = selected_dev();
    let hover = HOVER.get();
    let copied = COPIED.get();
    let (total_count, problem_count) = DEVS.with_borrow(|v| (v.len(), v.iter().filter(|d| !d.absent && d.problem != 0).count()));

    let face = theme::ui_face();
    let f_title = draw::Font::new(face, 12, 600);
    let f_sec = draw::Font::new(face, 9, 600);
    let f_body = draw::Font::new(face, 9, 400);
    let f_small = draw::Font::new(face, 8, 400);
    let f_mono = draw::Font::new("Consolas", 8, 400);

    let mut btns: Vec<ActionBtn> = Vec::new();

    draw::paint(h, |dc, all| {
        draw::fill(dc, &all, p.bg);
        let pad = px(16);
        let cw = (all.right - all.left).max(0);
        if cw < pad * 2 {
            return;
        }

        let Some(d) = dev.as_ref() else {
            // Clean empty-state hardware overview card.
            let card = RECT { left: pad, top: pad, right: all.right - pad, bottom: (pad + px(196)).min(all.bottom - pad) };
            draw::round(dc, &card, px(24), card_bg, Some(p.line));
            let badge = RECT { left: (card.left + card.right) / 2 - px(24), top: card.top + px(28), right: (card.left + card.right) / 2 + px(24), bottom: card.top + px(76) };
            draw::round_alpha(dc, &badge, px(48), p.accent, 0.16, Some((p.accent, 0.35)));
            draw::glyph(dc, "\u{E964}", badge, p.accent, 18);

            let title = t!("Выберите устройство", "Select a device", zh: "选择一个设备", tw: "選擇一個裝置", ja: "デバイスを選択", de: "Gerät auswählen", fr: "Sélectionnez un périphérique", es: "Seleccione un dispositivo");
            draw::text(dc, title, RECT { left: card.left + px(16), top: badge.bottom + px(14), right: card.right - px(16), bottom: badge.bottom + px(40) }, p.text, &f_title, DT_CENTER | DT_SINGLELINE | DT_VCENTER);

            let summary = if problem_count > 0 {
                format!("{total_count} {}  ·  {problem_count} ⚠", t!("устройств", "devices", zh: "个设备", tw: "個裝置"))
            } else {
                format!("{total_count} {}", t!("устройств работают нормально", "devices working properly", zh: "个设备运行正常", tw: "個裝置運作正常"))
            };
            draw::text(dc, &summary, RECT { left: card.left + px(16), top: badge.bottom + px(42), right: card.right - px(16), bottom: badge.bottom + px(64) }, if problem_count > 0 { WARN } else { p.dim }, &f_body, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            return;
        };

        let (status_txt, status_col) = status_visual(d);
        let mut y = pad;

        // 1. Header Card: Icon badge + Device Name + Status Pill
        let header_h = px(94);
        let hdr = RECT { left: pad, top: y, right: all.right - pad, bottom: y + header_h };
        draw::round(dc, &hdr, px(24), card_bg, Some(p.line));

        let ic_sz = px(44);
        let ic_r = RECT { left: hdr.left + px(16), top: hdr.top + (header_h - ic_sz) / 2, right: hdr.left + px(16) + ic_sz, bottom: hdr.top + (header_h + ic_sz) / 2 };
        draw::round_alpha(dc, &ic_r, ic_sz, status_col, 0.16, Some((status_col, 0.42)));
        draw::glyph(dc, class_glyph(&d.class), ic_r, status_col, 16);

        let tl = ic_r.right + px(14);
        let tr = hdr.right - px(16);
        draw::text(dc, &d.name, RECT { left: tl, top: hdr.top + px(16), right: tr, bottom: hdr.top + px(44) }, p.text, &f_title, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

        // Status pill below title
        let pill_w = (draw::width(dc, &status_txt, &f_small) + px(30)).min((tr - tl).max(px(60)));
        let pill = RECT { left: tl, top: hdr.top + px(48), right: tl + pill_w, bottom: hdr.top + px(72) };
        draw::round_alpha(dc, &pill, px(24), status_col, 0.16, Some((status_col, 0.45)));
        let dot = RECT { left: pill.left + px(9), top: (pill.top + pill.bottom) / 2 - px(3), right: pill.left + px(15), bottom: (pill.top + pill.bottom) / 2 + px(3) };
        draw::round(dc, &dot, px(6), status_col, None);
        draw::text(dc, &status_txt, RECT { left: dot.right + px(6), top: pill.top, right: pill.right - px(8), bottom: pill.bottom }, status_col, &f_small, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

        y = hdr.bottom + px(12);

        // 2. Quick Actions Row (directly accessible modern buttons)
        let actions: &[(BtnAction, usize, &str, bool, bool)] = if d.absent {
            &[
                (BtnAction::Properties, 10, t!("Свойства", "Properties", zh: "属性", tw: "內容"), true, false),
                (BtnAction::Uninstall, 8, t!("Удалить", "Uninstall", zh: "卸载", tw: "解除安裝"), false, true),
            ]
        } else if d.problem == 22 {
            &[
                (BtnAction::Toggle, 1, t!("Включить", "Enable", zh: "启用", tw: "啟用"), true, false),
                (BtnAction::Properties, 10, t!("Свойства", "Properties", zh: "属性", tw: "內容"), false, false),
                (BtnAction::Update, 6, t!("Обновить", "Update driver", zh: "更新驱动", tw: "更新驅動"), false, false),
                (BtnAction::Uninstall, 8, t!("Удалить", "Uninstall", zh: "卸载", tw: "解除安裝"), false, true),
            ]
        } else {
            &[
                (BtnAction::Properties, 10, t!("Свойства", "Properties", zh: "属性", tw: "內容"), true, false),
                (BtnAction::Update, 6, t!("Драйвер", "Update driver", zh: "更新驱动", tw: "更新驅動"), false, false),
                (BtnAction::Toggle, 2, t!("Отключить", "Disable", zh: "禁用", tw: "停用"), false, false),
                (BtnAction::Rollback, 7, t!("Откат", "Roll back", zh: "回退", tw: "回復"), false, false),
                (BtnAction::Uninstall, 8, t!("Удалить", "Uninstall", zh: "卸载", tw: "解除安裝"), false, true),
            ]
        };

        let btn_h = px(32);
        let gap = px(8);
        let mut bx = pad;
        let mut by = y;
        for &(act, cmd, lbl, primary, danger) in actions {
            let bw = (draw::width(dc, lbl, &f_sec) + px(24)).max(px(74));
            if bx > pad && bx + bw > all.right - pad {
                bx = pad;
                by += btn_h + gap;
            }
            let r = RECT { left: bx, top: by, right: (bx + bw).min(all.right - pad), bottom: by + btn_h };
            let hov = hover == Some(act);
            if primary {
                let bg = if hov { mix(p.accent, draw::on(p.accent), 0.14) } else { p.accent };
                draw::round(dc, &r, px(16), bg, None);
                draw::text(dc, lbl, r, draw::on(p.accent), &f_sec, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            } else if danger {
                draw::round_alpha(dc, &r, px(16), BAD, if hov { 0.24 } else { 0.12 }, Some((BAD, if hov { 0.65 } else { 0.35 })));
                draw::text(dc, lbl, r, BAD, &f_sec, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            } else {
                let bg = if hov { p.hover } else { card_bg };
                let bd = if hov { mix(p.line, p.accent, 0.55) } else { p.line };
                draw::round(dc, &r, px(16), bg, Some(bd));
                draw::text(dc, lbl, r, p.text, &f_sec, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            }
            btns.push(ActionBtn { rect: r, act, cmd });
            bx = r.right + gap;
        }
        y = by + btn_h + px(14);

        // 3. Structured Device Details Card
        let drv = driver::line(&d.data);
        let dash = "—";
        let rows: Vec<(&str, String, bool)> = vec![
            (t!("Изготовитель", "Manufacturer", zh: "制造商", tw: "製造商"), if d.maker.is_empty() { dash.into() } else { d.maker.clone() }, false),
            (t!("Класс", "Device class", zh: "设备类别", tw: "裝置類別"), if d.class.is_empty() { dash.into() } else { d.class.clone() }, false),
            (t!("Драйвер", "Driver", zh: "驱动程序", tw: "驅動程式"), if drv.is_empty() { dash.into() } else { drv }, false),
            ("Hardware ID", if d.hwid.is_empty() { dash.into() } else { d.hwid.clone() }, true),
        ];

        let row_h = px(44);
        let card_h = rows.len() as i32 * row_h + px(8);
        let card = RECT { left: pad, top: y, right: all.right - pad, bottom: (y + card_h).min(all.bottom - pad) };
        if card.bottom > card.top + px(24) {
            draw::round(dc, &card, px(24), card_bg, Some(p.line));
            let key_w = px(112).min((card.right - card.left) / 3);
            for (i, (k, v, mono)) in rows.iter().enumerate() {
                let ry = card.top + px(4) + i as i32 * row_h;
                if ry + row_h > card.bottom + px(4) {
                    break;
                }
                if i > 0 {
                    draw::fill(dc, &RECT { left: card.left + px(16), top: ry, right: card.right - px(16), bottom: ry + 1 }, p.line);
                }
                let kr = RECT { left: card.left + px(16), top: ry, right: card.left + px(16) + key_w, bottom: ry + row_h };
                draw::text(dc, k, kr, p.dim, &f_body, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

                let copy_w = if *mono && !d.hwid.is_empty() { px(74) } else { 0 };
                let vr = RECT { left: kr.right + px(8), top: ry, right: card.right - px(16) - copy_w, bottom: ry + row_h };
                draw::text(dc, v, vr, p.text, if *mono { &f_mono } else { &f_body }, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

                if copy_w > 0 {
                    let cr = RECT { left: card.right - px(14) - copy_w + px(6), top: ry + px(9), right: card.right - px(14), bottom: ry + row_h - px(9) };
                    let hov = hover == Some(BtnAction::CopyId);
                    let lbl = if copied { t!("Скопировано", "Copied", zh: "已复制", tw: "已複製") } else { t!("Копировать", "Copy", zh: "复制", tw: "複製") };
                    draw::round_alpha(dc, &cr, px(12), if copied { GOOD } else { p.text }, if copied { 0.18 } else if hov { 0.12 } else { 0.06 }, Some((if copied { GOOD } else { p.line }, 0.7)));
                    draw::text(dc, lbl, cr, if copied { GOOD } else { p.text }, &f_small, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                    btns.push(ActionBtn { rect: cr, act: BtnAction::CopyId, cmd: 0 });
                }
            }
        }
    });

    BUTTONS.set(btns);
}

fn hit_btn(pt: (i32, i32)) -> Option<ActionBtn> {
    BUTTONS.with_borrow(|v| v.iter().copied().find(|b| draw::inside(&b.rect, pt)))
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => paint(h),
        WM_MOUSEMOVE => {
            let hit = hit_btn(draw::point(lp)).map(|b| b.act);
            if HOVER.get() != hit {
                HOVER.set(hit);
                unsafe { InvalidateRect(h, null(), 0) };
            }
            if !TRACKING.get() {
                TRACKING.set(true);
                draw::track_leave(h);
            }
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            if HOVER.replace(None).is_some() {
                unsafe { InvalidateRect(h, null(), 0) };
            }
        }
        WM_SETCURSOR => {
            if HOVER.get().is_some() {
                draw::hand();
                return 1;
            }
            return unsafe { DefWindowProcW(h, msg, wp, lp) };
        }
        WM_LBUTTONUP => {
            if let Some(b) = hit_btn(draw::point(lp)) {
                if b.act == BtnAction::CopyId {
                    if let Some(d) = selected_dev() {
                        copy_text(h, &d.hwid);
                        COPIED.set(true);
                        unsafe { InvalidateRect(h, null(), 0) };
                    }
                } else {
                    let parent = unsafe { GetParent(h) };
                    send(parent, WM_COMMAND, b.cmd, 0);
                }
            }
        }
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

pub(super) fn create(parent: HWND) -> HWND {
    let class = w("wintools-dev-inspector");
    unsafe {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
    }
    let h = ctl(parent, "wintools-dev-inspector", "", 0, 0, 2);
    PANEL.set(h as isize);
    h
}
