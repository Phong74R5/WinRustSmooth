//! The WinRustSmooth shut-down overlay behind Alt+F4 on the desktop (#189).
//! Frameless rounded glass card rendered with anti-aliased GDI+ and DirectWrite, synced with WinRustSmooth's palette,
//! accent, and atmosphere presets — replacing the legacy Windows Task Dialog.
#![allow(unsafe_op_in_unsafe_fn)]
use crate::w;
use std::{
    cell::RefCell,
    mem::zeroed,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmSetWindowAttribute},
        Gdi::*,
        GdiPlus::{self, FillModeAlternate, GpBrush, GpGraphics, GpLineGradient, GpPath, GpPen, GpSolidFill, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GdipAddPathArc, GdipAddPathRectangle, GdipClosePathFigure, GdipCreateFromHDC, GdipCreateLineBrush, GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDrawPath, GdipFillPath, GdipFillRectangle, GdipSetPixelOffsetMode, GdipSetSmoothingMode, PixelOffsetModeHalf, PointF, SmoothingModeAntiAlias, UnitPixel, WrapModeTileFlipXY},
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::WM_MOUSELEAVE,
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext},
        Input::KeyboardAndMouse::{
            GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
        },
        WindowsAndMessaging::*,
    },
};
use winrust_common::{
    dwrite,
    power::Action,
    style::{self, BAD, argb, icon_face, mix, pal, rgb, ui_face},
    t,
};

static OPEN: AtomicBool = AtomicBool::new(false); // one dialog at a time
static BOX: AtomicIsize = AtomicIsize::new(0); // its window while on screen

/// Top to bottom. The first one has the focus, like in Explorer's box: Alt+F4, Enter shuts down.
const ACTIONS: [Action; 4] = [Action::ShutDown, Action::Restart, Action::Sleep, Action::SignOut];

/// Retained for compatibility with unit tests and action-id mapping.
#[cfg(test)]
const FIRST_ID: i32 = 100;

#[cfg(test)]
fn action_of(id: i32) -> Option<Action> {
    usize::try_from(id - FIRST_ID).ok().and_then(|i| ACTIONS.get(i)).copied()
}

/// `&` marks the key that picks the line.
fn label(a: Action) -> &'static str {
    match a {
        Action::ShutDown => t!("&Завершение работы", "&Shut down", vi: "Tắt máy (&U)", ar: "&إيقاف التشغيل", ja: "シャットダウン(&U)", pt: "&Desligar", zh: "关机(&U)", es: "&Apagar", de: "&Herunterfahren", fr: "&Arrêter", tr: "&Bilgisayarı kapat", tw: "關機(&U)", uk: "&Завершення роботи", pl: "&Zamknij system"),
        Action::Restart => t!("&Перезагрузка", "&Restart", vi: "Khởi động lại (&R)", ar: "&إعادة التشغيل", ja: "再起動(&R)", pt: "&Reiniciar", zh: "重启(&R)", es: "&Reiniciar", de: "&Neu starten", fr: "&Redémarrer", tr: "&Yeniden başlat", tw: "重新啟動(&R)", uk: "&Перезавантаження", pl: "&Uruchom ponownie"),
        Action::Sleep => t!("&Сон", "S&leep", vi: "Chế độ ngủ (&S)", ar: "&السكون", ja: "スリープ(&S)", pt: "&Suspender", zh: "睡眠(&S)", es: "&Suspender", de: "&Energie sparen", fr: "Mi&se en veille", tr: "&Uyku", tw: "睡眠(&S)", uk: "&Сон", pl: "U&śpij"),
        Action::SignOut => t!("&Выйти из системы", "Sign &out", vi: "Đăng xuất (&O)", ar: "تسجيل &الخروج", ja: "サインアウト(&O)", pt: "S&air", zh: "注销(&O)", es: "Cerrar s&esión", de: "&Abmelden", fr: "Se dé&connecter", tr: "&Oturumu kapat", tw: "登出(&O)", uk: "&Вийти із системи", pl: "&Wyloguj się"),
    }
}

fn subtitle(a: Action) -> &'static str {
    match a {
        Action::ShutDown => t!("Закрыть все приложения и выключить компьютер", "Close all apps and turn off the PC", vi: "Đóng mọi ứng dụng và tắt máy tính", zh: "关闭所有应用并关闭电脑", tw: "關閉所有應用程式並關閉電腦", ja: "すべてのアプリを閉じて PC の電源を切ります", ko: "모든 앱을 닫고 PC를 끕니다", de: "Alle Apps schließen und PC ausschalten", fr: "Fermer toutes les apps et éteindre le PC", es: "Cierra todas las aplicaciones y apaga el equipo"),
        Action::Restart => t!("Закрыть приложения и перезагрузить Windows", "Close all apps and start Windows again", vi: "Đóng ứng dụng và khởi động lại Windows", zh: "关闭所有应用并重新启动 Windows", tw: "關閉所有應用程式並重新啟動 Windows", ja: "すべてのアプリを閉じて Windows を再起動します", ko: "모든 앱을 닫고 Windows를 다시 시작합니다", de: "Alle Apps schließen und Windows neu starten", fr: "Fermer les apps et redémarrer Windows", es: "Cierra las aplicaciones y reinicia Windows"),
        Action::Sleep => t!("Сохранить сеанс в памяти с минимальным расходом энергии", "Keep your session open in low-power mode", vi: "Giữ phiên làm việc ở chế độ tiết kiệm điện", zh: "以低功耗保持当前会话", tw: "以低耗電模式保留目前工作階段", ja: "低電力で作業状態を保持します", ko: "저전력 모드로 현재 세션을 유지합니다", de: "Sitzung stromsparend im Speicher behalten", fr: "Garder la session ouverte en veille", es: "Mantiene la sesión abierta con bajo consumo"),
        Action::SignOut => t!("Закрыть приложения и вернуться на экран входа", "Close your apps and return to the sign-in screen", vi: "Đóng ứng dụng và quay lại màn hình đăng nhập", zh: "关闭应用并返回登录界面", tw: "關閉應用程式並返回登入畫面", ja: "アプリを閉じてサインイン画面に戻ります", ko: "앱을 닫고 로그인 화면으로 돌아갑니다", de: "Apps schließen und zum Anmeldebildschirm zurückkehren", fr: "Fermer vos apps et revenir à la connexion", es: "Cierra las aplicaciones y vuelve al inicio de sesión"),
    }
}

fn glyph(a: Action) -> &'static str {
    match a {
        Action::ShutDown => "\u{E7E8}", // PowerButton
        Action::Restart => "\u{E777}",  // UpdateRestore / Restart
        Action::Sleep => "\u{E708}",    // QuietHours / Moon
        Action::SignOut => "\u{F3B1}",  // SignOut
    }
}

fn key_badge(a: Action) -> char {
    match a {
        Action::ShutDown => 'U',
        Action::Restart => 'R',
        Action::Sleep => 'S',
        Action::SignOut => 'O',
    }
}

fn clean_label(raw: &str) -> String {
    // Strip `&` mnemonic markers and trailing `(&X)` CJK hints for clean display text.
    let stripped = raw.replace('&', "");
    if let Some(pos) = stripped.rfind('(') {
        if stripped.ends_with(')') && stripped.len() - pos <= 4 {
            return stripped[..pos].trim_end().to_string();
        }
    }
    stripped
}

fn shortcut_action(ch: char) -> Option<Action> {
    let lo = ch.to_ascii_lowercase();
    match lo {
        'u' => Some(Action::ShutDown),
        'r' => Some(Action::Restart),
        's' | 'l' => Some(Action::Sleep),
        'o' => Some(Action::SignOut),
        _ => ACTIONS.into_iter().find(|&a| {
            label(a)
                .split_once('&')
                .and_then(|(_, rest)| rest.chars().next())
                .is_some_and(|c| c.to_lowercase().any(|x| x == lo))
        }),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    None,
    Row(usize),
    Close,
    Cancel,
}

struct Layout {
    w: i32,
    h: i32,
    header_badge: RECT,
    title: RECT,
    sub: RECT,
    close: RECT,
    rows: [RECT; 4],
    footer_top: i32,
    hint: RECT,
    cancel: RECT,
}

fn scale(v: i32, dpi: i32) -> i32 {
    (v * dpi.max(96) + 48) / 96
}

fn compute_layout(dpi: i32) -> Layout {
    let p = |v: i32| scale(v, dpi);
    let w = p(432);
    let pad = p(20);
    let header_h = p(76);
    let badge_sz = p(40);
    let header_badge = RECT { left: pad, top: p(18), right: pad + badge_sz, bottom: p(18) + badge_sz };
    let close_sz = p(28);
    let close = RECT { left: w - pad - close_sz, top: p(18), right: w - pad, bottom: p(18) + close_sz };
    let title = RECT { left: header_badge.right + p(14), top: p(16), right: close.left - p(8), bottom: p(40) };
    let sub = RECT { left: header_badge.right + p(14), top: p(39), right: close.left - p(8), bottom: p(60) };

    let row_h = p(58);
    let row_gap = p(8);
    let mut y = header_h + p(6);
    let mut rows = [RECT::default(); 4];
    for r in &mut rows {
        *r = RECT { left: pad, top: y, right: w - pad, bottom: y + row_h };
        y += row_h + row_gap;
    }

    let footer_top = y + p(8);
    let footer_h = p(54);
    let cancel_w = p(88);
    let cancel_h = p(32);
    let cancel_y = footer_top + (footer_h - cancel_h) / 2;
    let cancel = RECT { left: w - pad - cancel_w, top: cancel_y, right: w - pad, bottom: cancel_y + cancel_h };
    let hint = RECT { left: pad, top: footer_top, right: cancel.left - p(12), bottom: footer_top + footer_h };

    Layout { w, h: footer_top + footer_h, header_badge, title, sub, close, rows, footer_top, hint, cancel }
}

fn contains(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn hit_test(lo: &Layout, x: i32, y: i32) -> Target {
    if contains(lo.close, x, y) {
        return Target::Close;
    }
    if contains(lo.cancel, x, y) {
        return Target::Cancel;
    }
    for (i, &r) in lo.rows.iter().enumerate() {
        if contains(r, x, y) {
            return Target::Row(i);
        }
    }
    Target::None
}

struct DialogState {
    dpi: i32,
    selected: usize,
    hover: Target,
    pressed: Target,
    tracking: bool,
    result: Option<Action>,
    done: bool,
}

thread_local! {
    static STATE: RefCell<Option<DialogState>> = const { RefCell::new(None) };
}

struct Palette {
    bg: u32,
    bg_bottom: u32,
    surface: u32,
    hover: u32,
    text: u32,
    dim: u32,
    accent: u32,
    danger: u32,
    sleep: u32,
    light: bool,
    square: bool,
}

fn palette() -> Palette {
    style::reload();
    let p = pal();
    let s = style::style();
    let light = s.light();
    let surface = if let Some(at) = style::atmos::current() {
        at.surface
    } else if light {
        rgb(255, 255, 255)
    } else {
        mix(p.bg, p.text, 0.06)
    };
    let bg_bottom = if light { mix(p.bg, rgb(224, 230, 240), 0.35) } else { mix(p.bg, rgb(8, 10, 14), 0.35) };
    Palette {
        bg: p.bg,
        bg_bottom,
        surface,
        hover: if light { mix(surface, p.accent, 0.07) } else { mix(surface, p.text, 0.07) },
        text: p.text,
        dim: p.dim,
        accent: p.accent,
        danger: if light { rgb(215, 45, 55) } else { BAD },
        sleep: if light { rgb(104, 92, 230) } else { rgb(146, 136, 255) },
        light,
        square: s.square(),
    }
}

unsafe fn round_path(x: f32, y: f32, w: f32, h: f32, rad: f32) -> *mut GpPath {
    let mut path = null_mut::<GpPath>();
    GdipCreatePath(FillModeAlternate, &mut path);
    let d = (rad * 2.0).min(w).min(h);
    if d <= 0.5 {
        GdipAddPathRectangle(path, x, y, w, h);
    } else {
        GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(path);
    }
    path
}

unsafe fn fill_round(g: *mut GpGraphics, r: RECT, rad: f32, color: u32, alpha: f32) {
    let (x, y, w, h) = (r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
    if w <= 0.0 || h <= 0.0 || alpha <= 0.0 {
        return;
    }
    let mut br = null_mut::<GpSolidFill>();
    if GdipCreateSolidFill(argb(color, alpha), &mut br) != GdiPlus::Ok || br.is_null() {
        return;
    }
    let path = round_path(x, y, w, h, rad);
    GdipFillPath(g, br as *mut GpBrush, path);
    GdipDeletePath(path);
    GdipDeleteBrush(br as *mut GpBrush);
}

unsafe fn stroke_round(g: *mut GpGraphics, r: RECT, rad: f32, color: u32, alpha: f32, width: f32) {
    let (w, h) = ((r.right - r.left) as f32 - width, (r.bottom - r.top) as f32 - width);
    if w <= 0.0 || h <= 0.0 || alpha <= 0.0 {
        return;
    }
    let mut pen = null_mut::<GpPen>();
    if GdipCreatePen1(argb(color, alpha), width, UnitPixel, &mut pen) != GdiPlus::Ok || pen.is_null() {
        return;
    }
    let half = width * 0.5;
    let path = round_path(r.left as f32 + half, r.top as f32 + half, w, h, (rad - half).max(0.0));
    GdipDrawPath(g, pen, path);
    GdipDeletePath(path);
    GdipDeletePen(pen);
}

unsafe fn fill_grad_v(g: *mut GpGraphics, r: RECT, top: u32, top_a: f32, bot: u32, bot_a: f32) {
    let (x, y, w, h) = (r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let mut br = null_mut::<GpLineGradient>();
    let (p0, p1) = (PointF { X: x, Y: y }, PointF { X: x, Y: y + h });
    if GdipCreateLineBrush(&p0, &p1, argb(top, top_a), argb(bot, bot_a), WrapModeTileFlipXY, &mut br) == GdiPlus::Ok && !br.is_null() {
        GdipFillRectangle(g, br as *mut GpBrush, x, y, w, h);
        GdipDeleteBrush(br as *mut GpBrush);
    }
}

unsafe fn draw_text_run(dc: HDC, text: &str, r: RECT, dpi: i32, size: f32, weight: i32, face: &str, color: u32, flags: u32) {
    let px = -((size * dpi.max(96) as f32 / 96.0).round() as i32);
    let f = CreateFontW(px, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, w(face).as_ptr());
    let old = SelectObject(dc, f as _);
    SetBkMode(dc, TRANSPARENT as i32);
    dwrite::draw_text(dc, text, r, color, flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    SelectObject(dc, old);
    DeleteObject(f as _);
}

unsafe fn paint(h: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mut rc = RECT::default();
    GetClientRect(h, &mut rc);
    let (cw, ch) = (rc.right, rc.bottom);
    if cw <= 0 || ch <= 0 {
        EndPaint(h, &ps);
        return;
    }
    let (dpi, selected, hover, pressed) = STATE.with_borrow(|s| {
        s.as_ref().map_or((96, 0, Target::None, Target::None), |st| (st.dpi, st.selected, st.hover, st.pressed))
    });
    let lo = compute_layout(dpi);
    let c = palette();
    let p = |v: i32| scale(v, dpi);
    let rad = |v: i32| if c.square { 0.0 } else { p(v) as f32 };

    // 32-bit top-down DIB backbuffer for flicker-free GDI+ + DirectWrite composition.
    let mut bi: BITMAPINFO = zeroed();
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: cw,
        biHeight: -ch,
        biPlanes: 1,
        biBitCount: 32,
        ..zeroed()
    };
    let mut bits = null_mut();
    let mem = CreateCompatibleDC(dc);
    let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    let old = SelectObject(mem, bmp as _);

    let mut g = null_mut::<GpGraphics>();
    if GdipCreateFromHDC(mem, &mut g) == GdiPlus::Ok && !g.is_null() {
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);

        // Background gradient + subtle top accent glow.
        fill_grad_v(g, rc, c.bg, 1.0, c.bg_bottom, 1.0);
        fill_grad_v(g, RECT { left: 0, top: 0, right: cw, bottom: p(96) }, c.accent, if c.light { 0.07 } else { 0.11 }, c.bg, 0.0);

        // Header power badge.
        let badge_r = if c.square { 0.0 } else { (lo.header_badge.right - lo.header_badge.left) as f32 * 0.5 };
        fill_round(g, lo.header_badge, badge_r, c.danger, if c.light { 0.14 } else { 0.20 });
        stroke_round(g, lo.header_badge, badge_r, c.danger, if c.light { 0.32 } else { 0.45 }, 1.0);

        // Close button hover/press background.
        if hover == Target::Close || pressed == Target::Close {
            let a = if pressed == Target::Close { 0.16 } else { 0.10 };
            fill_round(g, lo.close, rad(8), c.text, a);
        }

        // Action cards.
        for (i, &act) in ACTIONS.iter().enumerate() {
            let r = lo.rows[i];
            let is_sel = selected == i;
            let is_hov = hover == Target::Row(i);
            let is_prs = pressed == Target::Row(i);
            let tone = match act {
                Action::ShutDown => c.danger,
                Action::Restart => c.accent,
                Action::Sleep => c.sleep,
                Action::SignOut => c.dim,
            };

            let card_fill = if is_prs {
                mix(c.surface, tone, 0.18)
            } else if is_sel {
                mix(c.surface, tone, if c.light { 0.09 } else { 0.13 })
            } else if is_hov {
                c.hover
            } else {
                c.surface
            };
            let card_alpha = if c.light { 0.94 } else { 0.92 };
            fill_round(g, r, rad(13), card_fill, card_alpha);

            if is_sel {
                stroke_round(g, r, rad(13), tone, if c.light { 0.72 } else { 0.80 }, 1.3);
                // Left focus pill indicator (like Smooth / Win11 active marker).
                let bar = RECT { left: r.left + p(4), top: r.top + p(15), right: r.left + p(7), bottom: r.bottom - p(15) };
                fill_round(g, bar, rad(2), tone, 1.0);
            } else {
                let border_a = if is_hov { 0.24 } else { 0.11 };
                stroke_round(g, r, rad(13), c.text, border_a, 1.0);
            }

            // Circular icon chip inside the card.
            let ic_sz = p(34);
            let ic_r = RECT {
                left: r.left + p(14),
                top: (r.top + r.bottom - ic_sz) / 2,
                right: r.left + p(14) + ic_sz,
                bottom: (r.top + r.bottom + ic_sz) / 2,
            };
            let chip_rad = if c.square { 0.0 } else { ic_sz as f32 * 0.5 };
            fill_round(g, ic_r, chip_rad, tone, if is_sel { 0.24 } else { 0.14 });

            // Keyboard shortcut keycap badge on the right.
            let cap_sz = p(24);
            let cap_r = RECT {
                left: r.right - p(14) - cap_sz,
                top: (r.top + r.bottom - cap_sz) / 2,
                right: r.right - p(14),
                bottom: (r.top + r.bottom + cap_sz) / 2,
            };
            fill_round(g, cap_r, rad(7), if is_sel { tone } else { c.text }, if is_sel { 0.22 } else { 0.07 });
            stroke_round(g, cap_r, rad(7), if is_sel { tone } else { c.text }, if is_sel { 0.45 } else { 0.14 }, 1.0);
        }

        // Footer divider & Cancel pill button.
        fill_round(g, RECT { left: p(20), top: lo.footer_top, right: cw - p(20), bottom: lo.footer_top + 1 }, 0.0, c.text, 0.10);
        let cancel_a = if pressed == Target::Cancel {
            0.18
        } else if hover == Target::Cancel {
            0.12
        } else {
            0.06
        };
        fill_round(g, lo.cancel, rad(9), c.text, cancel_a);
        stroke_round(g, lo.cancel, rad(9), c.text, if hover == Target::Cancel { 0.28 } else { 0.15 }, 1.0);

        GdipDeleteGraphics(g);
    }

    // Crisp DirectWrite text & Segoe Fluent Icons on top of the GDI+ layer.
    let face = ui_face();
    let icons = icon_face();
    let title = t!("Завершение работы Windows", "Shut Down Windows", ar: "إيقاف تشغيل Windows", ja: "Windows のシャットダウン", pt: "Desligar o Windows", zh: "关闭 Windows", es: "Apagar Windows", de: "Windows herunterfahren", fr: "Arrêter Windows", tr: "Windows'u Kapat", tw: "關閉 Windows", uk: "Завершення роботи Windows", pl: "Zamykanie systemu Windows");
    let heading = t!("Что должен сделать компьютер?", "What do you want the computer to do?", ar: "ماذا تريد أن يفعل الكمبيوتر؟", ja: "コンピューターの操作を選んでください", pt: "O que você deseja que o computador faça?", zh: "希望计算机做什么？", es: "¿Qué quieres que haga el equipo?", de: "Was soll der Computer tun?", fr: "Que voulez-vous faire avec l’ordinateur ?", tr: "Bilgisayar ne yapsın?", tw: "您要電腦執行什麼動作？", uk: "Що має зробити комп'ютер?", pl: "Co komputer ma zrobić?");

    draw_text_run(mem, "\u{E7E8}", lo.header_badge, dpi, 18.0, 400, icons, c.danger, DT_CENTER);
    draw_text_run(mem, title, lo.title, dpi, 16.5, 600, face, c.text, DT_LEFT);
    draw_text_run(mem, heading, lo.sub, dpi, 12.0, 400, face, c.dim, DT_LEFT);
    draw_text_run(mem, "\u{E8BB}", lo.close, dpi, 10.5, 400, icons, if hover == Target::Close { c.text } else { c.dim }, DT_CENTER);

    for (i, &act) in ACTIONS.iter().enumerate() {
        let r = lo.rows[i];
        let is_sel = selected == i;
        let tone = match act {
            Action::ShutDown => c.danger,
            Action::Restart => c.accent,
            Action::Sleep => c.sleep,
            Action::SignOut => c.text,
        };
        let ic_sz = p(34);
        let ic_r = RECT {
            left: r.left + p(14),
            top: (r.top + r.bottom - ic_sz) / 2,
            right: r.left + p(14) + ic_sz,
            bottom: (r.top + r.bottom + ic_sz) / 2,
        };
        draw_text_run(mem, glyph(act), ic_r, dpi, 15.0, 400, icons, if act == Action::SignOut && !is_sel { c.dim } else { tone }, DT_CENTER);

        let text_l = ic_r.right + p(12);
        let text_r = r.right - p(48);
        let lbl = clean_label(label(act));
        draw_text_run(mem, &lbl, RECT { left: text_l, top: r.top + p(9), right: text_r, bottom: r.top + p(31) }, dpi, 14.0, 600, face, c.text, DT_LEFT);
        draw_text_run(mem, subtitle(act), RECT { left: text_l, top: r.top + p(30), right: text_r, bottom: r.bottom - p(8) }, dpi, 11.5, 400, face, c.dim, DT_LEFT);

        let cap_sz = p(24);
        let cap_r = RECT {
            left: r.right - p(14) - cap_sz,
            top: (r.top + r.bottom - cap_sz) / 2,
            right: r.right - p(14),
            bottom: (r.top + r.bottom + cap_sz) / 2,
        };
        let mut kb = [0u8; 4];
        let ks = key_badge(act).encode_utf8(&mut kb);
        draw_text_run(mem, ks, cap_r, dpi, 11.0, 600, face, if is_sel { c.text } else { c.dim }, DT_CENTER);
    }

    let hint_txt = t!("↑↓ Выбор  ·  Enter Подтвердить  ·  Esc Отмена", "↑↓ Select  ·  Enter Confirm  ·  Esc Cancel", zh: "↑↓ 选择  ·  Enter 确认  ·  Esc 取消", tw: "↑↓ 選擇  ·  Enter 確認  ·  Esc 取消", ja: "↑↓ 選択  ·  Enter 実行  ·  Esc キャンセル");
    let cancel_txt = t!("Отмена", "Cancel", ar: "إلغاء", ja: "キャンセル", pt: "Cancelar", zh: "取消", es: "Cancelar", de: "Abbrechen", fr: "Annuler", tr: "İptal", tw: "取消", uk: "Скасувати", pl: "Anuluj");
    draw_text_run(mem, hint_txt, lo.hint, dpi, 11.5, 400, face, c.dim, DT_LEFT);
    draw_text_run(mem, cancel_txt, lo.cancel, dpi, 12.5, 600, face, c.text, DT_CENTER);

    BitBlt(dc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteObject(bmp as _);
    DeleteDC(mem);
    EndPaint(h, &ps);
}

fn finish(h: HWND, picked: Option<Action>) {
    STATE.with_borrow_mut(|s| {
        if let Some(st) = s.as_mut() {
            st.result = picked;
            st.done = true;
        }
    });
    unsafe { DestroyWindow(h) };
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            paint(h);
            return 0;
        }
        WM_MOUSEMOVE => {
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let mut need_paint = false;
            let mut need_track = false;
            STATE.with_borrow_mut(|s| {
                if let Some(st) = s.as_mut() {
                    let lo = compute_layout(st.dpi);
                    let target = hit_test(&lo, x, y);
                    if st.hover != target {
                        st.hover = target;
                        if let Target::Row(i) = target {
                            st.selected = i;
                        }
                        need_paint = true;
                    }
                    if !st.tracking {
                        st.tracking = true;
                        need_track = true;
                    }
                }
            });
            if need_track {
                let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                TrackMouseEvent(&mut tme);
            }
            if need_paint {
                InvalidateRect(h, null(), 0);
            }
            return 0;
        }
        WM_MOUSELEAVE => {
            STATE.with_borrow_mut(|s| {
                if let Some(st) = s.as_mut() {
                    st.tracking = false;
                    st.hover = Target::None;
                    st.pressed = Target::None;
                }
            });
            InvalidateRect(h, null(), 0);
            return 0;
        }
        WM_SETCURSOR => {
            let hand = STATE.with_borrow(|s| s.as_ref().is_some_and(|st| st.hover != Target::None));
            SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
            return 1;
        }
        WM_LBUTTONDOWN => {
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            STATE.with_borrow_mut(|s| {
                if let Some(st) = s.as_mut() {
                    let lo = compute_layout(st.dpi);
                    st.pressed = hit_test(&lo, x, y);
                    if let Target::Row(i) = st.pressed {
                        st.selected = i;
                    }
                }
            });
            SetCapture(h);
            InvalidateRect(h, null(), 0);
            return 0;
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let fire = STATE.with_borrow_mut(|s| {
                let st = s.as_mut()?;
                let lo = compute_layout(st.dpi);
                let up = hit_test(&lo, x, y);
                let was = std::mem::replace(&mut st.pressed, Target::None);
                (was == up && up != Target::None).then_some(up)
            });
            match fire {
                Some(Target::Row(i)) => {
                    if let Some(&act) = ACTIONS.get(i) {
                        finish(h, Some(act));
                        return 0;
                    }
                }
                Some(Target::Close | Target::Cancel) => {
                    finish(h, None);
                    return 0;
                }
                _ => {
                    InvalidateRect(h, null(), 0);
                }
            }
            return 0;
        }
        WM_KEYDOWN => {
            let vk = wp as u16;
            match vk {
                VK_ESCAPE => {
                    finish(h, None);
                    return 0;
                }
                VK_RETURN | VK_SPACE => {
                    let sel = STATE.with_borrow(|s| s.as_ref().map_or(0, |st| st.selected));
                    finish(h, ACTIONS.get(sel).copied());
                    return 0;
                }
                VK_UP | VK_DOWN | VK_TAB | VK_HOME | VK_END => {
                    let shift = GetKeyState(VK_SHIFT as i32) < 0;
                    STATE.with_borrow_mut(|s| {
                        if let Some(st) = s.as_mut() {
                            let n = ACTIONS.len();
                            st.selected = match vk {
                                VK_UP => (st.selected + n - 1) % n,
                                VK_DOWN => (st.selected + 1) % n,
                                VK_TAB if shift => (st.selected + n - 1) % n,
                                VK_TAB => (st.selected + 1) % n,
                                VK_HOME => 0,
                                VK_END => n - 1,
                                _ => st.selected,
                            };
                        }
                    });
                    InvalidateRect(h, null(), 0);
                    return 0;
                }
                _ => {}
            }
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wp as u32) {
                if let Some(act) = shortcut_action(ch) {
                    finish(h, Some(act));
                    return 0;
                }
            }
        }
        WM_ACTIVATE if (wp & 0xFFFF) == 0 => {
            // Clicking outside dismisses the floating power sheet cleanly.
            let already_done = STATE.with_borrow(|s| s.as_ref().is_none_or(|st| st.done));
            if !already_done {
                finish(h, None);
            }
            return 0;
        }
        WM_CLOSE => {
            finish(h, None);
            return 0;
        }
        WM_DESTROY => {
            BOX.store(0, SeqCst);
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Shows the WinRustSmooth power overlay and waits. Ok(None): cancelled.
fn show() -> Result<Option<Action>, String> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (mut token, mut input): (usize, GdiplusStartupInput) = (0, zeroed());
        input.GdiplusVersion = 1;
        let gdip_ok = GdiplusStartup(&mut token, &input, null_mut()) == GdiPlus::Ok;

        let class = w("WinRustSmoothPowerDialog");
        let hinst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&wc);

        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let work = if GetMonitorInfoW(mon, &mut mi) != 0 {
            mi.rcWork
        } else {
            RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) }
        };

        let title = t!("Завершение работы Windows", "Shut Down Windows", ar: "إيقاف تشغيل Windows", ja: "Windows のシャットダウン", pt: "Desligar o Windows", zh: "关闭 Windows", es: "Apagar Windows", de: "Windows herunterfahren", fr: "Arrêter Windows", tr: "Windows'u Kapat", tw: "關閉 Windows", uk: "Завершення роботи Windows", pl: "Zamykanie systemu Windows");
        let h = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            w(title).as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            work.left,
            work.top,
            432,
            410,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if h.is_null() {
            if gdip_ok {
                GdiplusShutdown(token);
            }
            return Err("Could not create power dialog".into());
        }

        let dpi = (GetDpiForWindow(h) as i32).max(96);
        let lo = compute_layout(dpi);
        let x = work.left + ((work.right - work.left) - lo.w) / 2;
        let y = work.top + ((work.bottom - work.top) - lo.h) / 2;

        STATE.set(Some(DialogState {
            dpi,
            selected: 0,
            hover: Target::None,
            pressed: Target::None,
            tracking: false,
            result: None,
            done: false,
        }));
        BOX.store(h as isize, SeqCst);

        let c = palette();
        let dark = (!c.light) as u32;
        let corner = if c.square { DWMWCP_DONOTROUND } else { DWMWCP_ROUND } as u32;
        let border = mix(c.bg, c.text, if c.light { 0.20 } else { 0.28 });
        DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&dark as *const u32).cast(), 4);
        DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&corner as *const u32).cast(), 4);
        DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR as u32, (&border as *const u32).cast(), 4);

        SetWindowPos(h, HWND_TOPMOST, x, y, lo.w, lo.h, SWP_SHOWWINDOW);
        ShowWindow(h, SW_SHOWNORMAL);
        UpdateWindow(h);
        winrust_common::fg::force(h);

        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }

        let result = STATE.take().and_then(|st| st.result);
        BOX.store(0, SeqCst);
        if gdip_ok {
            GdiplusShutdown(token);
        }
        Ok(result)
    }
}

/// Opens the box, or brings the open one to the front. Returns at once: the box has its own thread, so the desktop keeps
/// working and Sleep (which returns only after wake-up) blocks nothing.
pub fn ask() {
    if OPEN.swap(true, SeqCst) {
        let h = BOX.load(SeqCst) as HWND;
        if !h.is_null() {
            unsafe { SetForegroundWindow(h) };
        }
        return;
    }
    std::thread::spawn(|| {
        let picked = show();
        OPEN.store(false, SeqCst); // before the action: after a sleep the box must open again at once
        let done = picked.and_then(|a| a.map_or(Ok(()), |a| a.run().map_err(|e| e.to_string())));
        if let Err(e) = done {
            let text = w(&format!("{}\n{e}", t!("Не получилось.", "That did not work.", ar: "لم ينجح ذلك.", ja: "操作できませんでした。", pt: "Não foi possível concluir.", zh: "操作失败。", es: "No funcionó.", de: "Das hat nicht funktioniert.", fr: "Cette opération a échoué.", tr: "İşe yaramadı.", tw: "操作失敗。", uk: "Не вдалося.", pl: "Nie udało się.")));
            unsafe { MessageBoxW(null_mut(), text.as_ptr(), w("WinRust").as_ptr(), MB_ICONWARNING) };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_ids_map_back_to_actions() {
        for (a, id) in ACTIONS.into_iter().zip(FIRST_ID..) {
            assert_eq!(action_of(id), Some(a));
        }
        assert_eq!(action_of(2), None); // IDCANCEL: Esc, Alt+F4, Cancel
        assert_eq!(action_of(0), None);
        assert_eq!(action_of(FIRST_ID + ACTIONS.len() as i32), None);
    }

    #[test]
    fn every_line_has_its_own_key() {
        let keys: std::collections::HashSet<_> = ACTIONS.into_iter().filter_map(|a| label(a).split_once('&')?.1.chars().next()).flat_map(char::to_lowercase).collect();
        assert_eq!(keys.len(), ACTIONS.len());
    }

    #[test]
    fn layout_keeps_all_rows_and_footer_inside_bounds() {
        for dpi in [96, 120, 144, 192] {
            let lo = compute_layout(dpi);
            assert!(lo.w > 0 && lo.h > 0);
            for (i, r) in lo.rows.iter().enumerate() {
                assert!(r.left > 0 && r.right < lo.w && r.top < r.bottom && r.bottom <= lo.footer_top, "row {i} dpi={dpi}");
                assert_eq!(hit_test(&lo, (r.left + r.right) / 2, (r.top + r.bottom) / 2), Target::Row(i));
            }
            assert_eq!(hit_test(&lo, (lo.cancel.left + lo.cancel.right) / 2, (lo.cancel.top + lo.cancel.bottom) / 2), Target::Cancel);
            assert_eq!(hit_test(&lo, (lo.close.left + lo.close.right) / 2, (lo.close.top + lo.close.bottom) / 2), Target::Close);
        }
    }

    #[test]
    fn shortcut_keys_resolve_to_actions() {
        assert_eq!(shortcut_action('u'), Some(Action::ShutDown));
        assert_eq!(shortcut_action('R'), Some(Action::Restart));
        assert_eq!(shortcut_action('s'), Some(Action::Sleep));
        assert_eq!(shortcut_action('o'), Some(Action::SignOut));
    }
}
