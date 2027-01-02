use crate::layout::{APP, App, OTHER, ToolbarAction, Tree, color, other, page, rgb, squarify};
use crate::scan::{ScanReq, ScanResult, post_or_drop};
use crate::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{
        Dwm::*,
        Gdi::*,
        GdiPlus::{
            FillModeAlternate, GpBrush, GpGraphics, GpPath, GpPen, GpSolidFill, GdipAddPathArc,
            GdipAddPathRectangle, GdipClosePathFigure, GdipCreateFromHDC, GdipCreatePath,
            GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteGraphics,
            GdipDeletePath, GdipDeletePen, GdipDrawPath, GdipFillPath, GdipSetPixelOffsetMode,
            GdipSetSmoothingMode, PixelOffsetModeHalf, SmoothingModeAntiAlias, UnitPixel,
        },
    },
    Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
    UI::{HiDpi::GetDpiForSystem, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use winrust_common::mft::*;
use winrust_common::style::{self, argb_u8, card, mix, on_accent};
use winrust_common::{t, tf};

const WM_DONE: u32 = WM_APP + 1; // lparam = Box<Result<(Tree, Vec<ScanIssue>), String>>, wparam = the scan it answers
const DRIVE_FIXED: u32 = 3;

pub(crate) fn fixed_drives() -> Vec<char> {
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z').filter(|c| mask & (1 << (*c as u8 - b'A')) != 0 && unsafe { GetDriveTypeW(wide(&format!("{c}:\\")).as_ptr()) } == DRIVE_FIXED).collect()
}

pub(crate) fn issue_status(issues: &[ScanIssue]) -> String {
    match issues {
        [] => String::new(),
        [one] => one.message(),
        [first, rest @ ..] => format!("{} (+{})", first.message(), rest.len()),
    }
}

pub(crate) fn footer_text(status: &str, hover: Option<String>, hint: impl FnOnce() -> String) -> String {
    match hover {
        Some(s) => s,
        None if !status.is_empty() => status.to_string(),
        None => hint(),
    }
}

pub(crate) fn is_key_repeat(lp: LPARAM) -> bool {
    (lp & (1 << 30)) != 0
}

fn post_done(req: ScanReq, r: ScanResult) {
    post_or_drop(r, |ptr| unsafe { PostMessageW(req.hwnd as HWND, WM_DONE, req.id, ptr as isize) != 0 });
}

pub(crate) fn rescan(hwnd: HWND, drive: char) {
    let drives = fixed_drives();
    let n = APP.with_borrow_mut(|a| {
        a.history.clear();
        a.navigate(ROOT, 0);
        a.drives = drives;
        (a.tree, a.drive) = (None, drive);
        a.status = tf!("Чтение диска {drive}: ...", "Reading drive {drive}: ...", vi: "Đang quét ổ đĩa {drive}: ...", ar: "جارٍ قراءة محرك الأقراص {drive}: ...", ja: "ドライブ {drive}: を読み込んでいます...", pt: "Lendo a unidade {drive}: ...", zh: "正在读取 {drive}: 驱动器…", cs: "Čtení disku {drive}: ...", es: "Leyendo la unidad {drive}: ...", de: "Laufwerk {drive}: wird gelesen ...", fr: "Lecture du lecteur {drive}…", tr: "{drive} sürücüsü okunuyor: ...", tw: "正在讀取磁碟機 {drive}:…", ko: "드라이브 {drive}: 읽는 중...", uk: "Читання диска {drive}: ...", pl: "Odczytywanie dysku {drive}: ...");
        a.scan += 1;
        a.scan
    });
    unsafe { InvalidateRect(hwnd, null(), 0) };
    crate::scan::start(ScanReq { id: n, hwnd: hwnd as isize, drive }, post_done);
}

/// Syncs DWM dark mode, rounded corners, caption color, and border color to the active WinRustSmooth theme.
pub(crate) unsafe fn title_bar(hwnd: HWND) {
    let p = style::pal();
    let dark = !style::style().light() as i32;
    let corner = if style::style().square() { DWMWCP_DONOTROUND } else { DWMWCP_ROUND } as u32;
    let caption = card();
    let border = p.line;
    unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark as *const _ as _, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &corner as *const _ as _, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR as u32, &caption as *const _ as _, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR as u32, &border as *const _ as _, 4);
    }
}

unsafe fn round_path(r: RECT, radius: f32) -> *mut GpPath {
    unsafe {
        let mut path: *mut GpPath = null_mut();
        GdipCreatePath(FillModeAlternate, &mut path);
        if path.is_null() {
            return path;
        }
        let (x, y) = (r.left as f32, r.top as f32);
        let (w, h) = ((r.right - r.left).max(1) as f32, (r.bottom - r.top).max(1) as f32);
        let rad = if style::style().square() { 0.0 } else { radius.min(w * 0.5).min(h * 0.5) };
        if rad < 0.75 {
            GdipAddPathRectangle(path, x, y, w, h);
        } else {
            let d = rad * 2.0;
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
        path
    }
}

unsafe fn gdip_round_box(dc: HDC, r: RECT, radius: f32, fill_col: u32, fill_alpha: u8, border_col: Option<(u32, u8, f32)>) {
    if r.right <= r.left || r.bottom <= r.top {
        return;
    }
    unsafe {
        let mut g: *mut GpGraphics = null_mut();
        if GdipCreateFromHDC(dc, &mut g) != 0 || g.is_null() {
            return;
        }
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        let path = round_path(r, radius);
        if !path.is_null() {
            if fill_alpha > 0 {
                let mut br: *mut GpSolidFill = null_mut();
                if GdipCreateSolidFill(argb_u8(fill_col, fill_alpha), &mut br) == 0 && !br.is_null() {
                    GdipFillPath(g, br as *mut GpBrush, path);
                    GdipDeleteBrush(br as *mut GpBrush);
                }
            }
            if let Some((bc, ba, bw)) = border_col {
                let mut pen: *mut GpPen = null_mut();
                if GdipCreatePen1(argb_u8(bc, ba), bw, UnitPixel, &mut pen) == 0 && !pen.is_null() {
                    GdipDrawPath(g, pen, path);
                    GdipDeletePen(pen);
                }
            }
            GdipDeletePath(path);
        }
        GdipDeleteGraphics(g);
    }
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        let (w, h) = (rc.right, rc.bottom);
        let mem = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(mem, bmp);
        APP.with_borrow_mut(|a| {
            let k = a.dpi as f64 / 96.0;
            let px = |v: f64| (v * k).round() as i32;
            let (top, bot) = a.bars();
            let fill = |r: &RECT, c: u32| {
                let b = CreateSolidBrush(c);
                FillRect(mem, r, b);
                DeleteObject(b as _);
            };
            let pal = style::pal();
            let surface = card();
            let sq = style::style().square();
            fill(&rc, pal.bg);

            // Top elevated toolbar & bottom status bar surfaces
            fill(&RECT { left: 0, top: 0, right: w, bottom: top }, surface);
            fill(&RECT { left: 0, top: top - 1, right: w, bottom: top }, pal.line);
            fill(&RECT { left: 0, top: h - bot, right: w, bottom: h }, surface);
            fill(&RECT { left: 0, top: h - bot, right: w, bottom: h - bot + 1 }, pal.line);

            SetBkMode(mem, TRANSPARENT as _);
            let draw_text = |font: isize, s: &str, mut r: RECT, c: u32, fmt: u32| {
                SelectObject(mem, font as _);
                SetTextColor(mem, c);
                let t = wide(s);
                DrawTextW(mem, t.as_ptr(), -1, &mut r, fmt);
            };
            let one = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;
            let center = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;

            // Build & render top toolbar pills: [↑ Up] [C:] [D:] ... [↻ Rescan]  <path>   <size badge>
            a.toolbar_btns.clear();
            let btn_h = px(30.0);
            let btn_y = (top - btn_h) / 2;
            let mut x = px(12.0);
            let gap = px(6.0);
            let pill_r = if sq { 0.0 } else { (7.0 * k) as f32 };

            // Up button
            let up_r = RECT { left: x, top: btn_y, right: x + px(34.0), bottom: btn_y + btn_h };
            let up_idx = a.toolbar_btns.len();
            a.toolbar_btns.push((up_r, ToolbarAction::Up));
            let can_up = !a.history.is_empty();
            let up_hot = a.hot_btn == Some(up_idx) && can_up;
            gdip_round_box(
                mem,
                up_r,
                pill_r,
                if up_hot { pal.hover } else { pal.bg },
                255,
                Some((if up_hot { pal.accent } else { pal.line }, 200, 1.0)),
            );
            draw_text(a.bold_font, "\u{2191}", up_r, if can_up { pal.text } else { pal.dim }, center);
            x = up_r.right + gap;

            // Drive pills
            let drives: Vec<char> = if a.drives.is_empty() { vec![a.drive] } else { a.drives.clone() };
            for d in drives {
                let dr = RECT { left: x, top: btn_y, right: x + px(42.0), bottom: btn_y + btn_h };
                let idx = a.toolbar_btns.len();
                a.toolbar_btns.push((dr, ToolbarAction::Drive(d)));
                let active = d == a.drive;
                let hot = a.hot_btn == Some(idx);
                let bg_c = if active { pal.accent } else if hot { pal.hover } else { pal.bg };
                let bd_c = if active { pal.accent } else if hot { mix(pal.line, pal.accent, 0.5) } else { pal.line };
                gdip_round_box(mem, dr, pill_r, bg_c, 255, Some((bd_c, 210, 1.0)));
                let fg_c = if active { on_accent() } else { pal.text };
                draw_text(if active { a.bold_font } else { a.font }, &format!("{d}:"), dr, fg_c, center);
                x = dr.right + gap;
            }

            // Rescan pill
            let rescan_label = t!("Обновить", "Rescan", vi: "Quét lại", zh: "重新扫描", ja: "再スキャン");
            let rs_w = px(78.0);
            let rs_r = RECT { left: x, top: btn_y, right: x + rs_w, bottom: btn_y + btn_h };
            let rs_idx = a.toolbar_btns.len();
            a.toolbar_btns.push((rs_r, ToolbarAction::Rescan));
            let rs_hot = a.hot_btn == Some(rs_idx);
            gdip_round_box(
                mem,
                rs_r,
                pill_r,
                if rs_hot { pal.hover } else { pal.bg },
                255,
                Some((if rs_hot { pal.accent } else { pal.line }, 200, 1.0)),
            );
            draw_text(a.small_font, &format!("\u{21BB} {rescan_label}"), rs_r, if rs_hot { pal.accent } else { pal.text }, center);
            x = rs_r.right + px(12.0);

            a.cells.clear();
            let mut head = format!("{}:\\", a.drive);
            let mut size_badge = String::new();
            let mut foot = a.status.clone();
            let mut pct_badge: Option<String> = None;

            if let Some(t) = &a.tree {
                head = path_of(&t.recs, a.cur, a.drive).0;
                let view = a.page.get_or_insert_with(|| page(t, a.cur, a.offset));
                let label = other(view.count);
                let pad = 8.0 * k;
                let cur_total = t.tot.get(&a.cur).copied().unwrap_or(0).max(1);
                for (id, r) in squarify(&view.items, (pad, top as f64 + pad, w as f64 - 2.0 * pad, (h - top - bot) as f64 - 2.0 * pad)) {
                    a.cells.push((RECT { left: r[0] as i32, top: r[1] as i32, right: r[2] as i32, bottom: r[3] as i32 }, id));
                }
                let cell_r = if sq { 0.0 } else { (6.0 * k) as f32 };
                for (n, (c, id)) in a.cells.iter().enumerate() {
                    if RectVisible(dc, c) == 0 {
                        continue; // outside the update region: a hover repaints two cells, not the whole map
                    }
                    let (name, size, tint) = if *id == OTHER {
                        (&label, view.rest, mix(pal.active, pal.accent, 0.16))
                    } else {
                        let rec = &t.recs[id];
                        (&rec.name, t.tot[id], color(&rec.name, rec.dir))
                    };
                    let inset = px(1.5).max(1);
                    let inner = RECT {
                        left: c.left + inset,
                        top: c.top + inset,
                        right: (c.right - inset).max(c.left + inset + 1),
                        bottom: (c.bottom - inset).max(c.top + inset + 1),
                    };
                    let is_hot = a.hot == Some(n);
                    let tile_fill = if is_hot { mix(tint, rgb(255, 255, 255), 0.14) } else { tint };
                    let border = if is_hot {
                        Some((rgb(255, 255, 255), 245, (1.6 * k) as f32))
                    } else {
                        Some((mix(tint, pal.bg, 0.45), 180, 1.0))
                    };
                    let cw = inner.right - inner.left;
                    let ch = inner.bottom - inner.top;
                    if cw >= px(10.0) && ch >= px(10.0) {
                        gdip_round_box(mem, inner, cell_r.min((cw.min(ch) as f32) * 0.25), tile_fill, 255, border);
                    } else {
                        fill(&inner, tile_fill);
                    }
                    if cw > px(74.0) && ch > px(36.0) {
                        let pad_x = px(7.0);
                        let pad_y = px(5.0);
                        let name_r = RECT { left: inner.left + pad_x, top: inner.top + pad_y, right: inner.right - pad_x, bottom: (inner.top + pad_y + px(19.0)).min(inner.bottom - pad_y) };
                        draw_text(a.bold_font, name, name_r, rgb(255, 255, 255), one);
                        let meta_top = name_r.bottom + px(1.0);
                        if inner.bottom - meta_top >= px(14.0) {
                            let pct = (size as f64 * 100.0 / cur_total as f64).min(100.0);
                            let meta = if cw > px(130.0) {
                                format!("{} · {:.1}%", human(size), pct)
                            } else {
                                human(size)
                            };
                            let meta_r = RECT { left: inner.left + pad_x, top: meta_top, right: inner.right - pad_x, bottom: inner.bottom - pad_y };
                            draw_text(a.small_font, &meta, meta_r, mix(rgb(255, 255, 255), tint, 0.22), one);
                        }
                    }
                }
                let size = t.tot.get(&a.cur).copied().unwrap_or(0);
                if a.offset != 0 {
                    let bytes: u64 = view.items.iter().map(|i| i.1).sum();
                    head = format!("{head} · {}", other(t.kids[&a.cur].len() - a.offset));
                    size_badge = human(bytes);
                } else {
                    size_badge = human(size);
                }
                let hover = a.hot.and_then(|n| a.cells.get(n)).map(|(_, id)| {
                    let sz = if *id == OTHER { view.rest } else { t.tot[id] };
                    let pct = (sz as f64 * 100.0 / cur_total as f64).min(100.0);
                    pct_badge = Some(format!("{pct:.1}%"));
                    if *id == OTHER {
                        format!("{label}  ·  {}", human(view.rest))
                    } else {
                        format!("{}  ·  {}", path_of(&t.recs, *id, a.drive).0, human(sz))
                    }
                });
                foot = footer_text(&a.status, hover, || {
                    use winrust_common::shortcuts::{get, Action};
                    footer_hint(get(Action::DiskUp), get(Action::DiskNextDrive), get(Action::DiskRefresh))
                });
            }

            // Path breadcrumb + right-aligned total size pill in top toolbar
            let mut path_right = w - px(14.0);
            if !size_badge.is_empty() {
                let bw = px(88.0);
                let br = RECT { left: (w - px(12.0) - bw).max(x + px(40.0)), top: btn_y + px(2.0), right: w - px(12.0), bottom: btn_y + btn_h - px(2.0) };
                gdip_round_box(mem, br, pill_r, mix(pal.bg, pal.accent, 0.16), 255, Some((mix(pal.line, pal.accent, 0.45), 200, 1.0)));
                draw_text(a.bold_font, &size_badge, br, pal.accent, center);
                path_right = br.left - px(10.0);
            }
            if path_right > x + px(24.0) {
                draw_text(a.bold_font, &head, RECT { left: x, top: 0, right: path_right, bottom: top }, pal.text, one);
            }

            // Footer with optional hover % pill badge
            let mut foot_left = px(12.0);
            if let Some(pct_s) = pct_badge {
                let pr = RECT { left: foot_left, top: h - bot + px(6.0), right: foot_left + px(54.0), bottom: h - px(6.0) };
                gdip_round_box(mem, pr, if sq { 0.0 } else { (6.0 * k) as f32 }, pal.accent, 255, None);
                draw_text(a.bold_font, &pct_s, pr, on_accent(), center);
                foot_left = pr.right + px(10.0);
            }
            draw_text(a.small_font, &foot, RECT { left: foot_left, top: h - bot, right: w - px(12.0), bottom: h }, if a.hot.is_some() { pal.text } else { pal.dim }, one);
        });
        BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        DeleteObject(bmp as _);
        DeleteDC(mem);
        EndPaint(hwnd, &ps);
    }
}

pub(crate) fn footer_hint(up: winrust_common::shortcuts::Shortcut, drive: winrust_common::shortcuts::Shortcut, refresh: winrust_common::shortcuts::Shortcut) -> String {
    let mut parts = vec![
        t!("Щелчок: открыть папку / показать файл    Ctrl+щелчок: открыть в проводнике", "Click: open folder / show file    Ctrl+click: reveal in Explorer", vi: "Nhấp: mở thư mục / xem tệp    Ctrl+nhấp: mở trong Explorer", ar: "النقر: فتح المجلد / عرض الملف    Ctrl+النقر: الإظهار في مستكشف الملفات", ja: "クリック: フォルダーを開く / ファイルを表示    Ctrl+クリック: エクスプローラーで開く", pt: "Clique: abrir pasta / mostrar arquivo    Ctrl+clique: abrir no Explorer", zh: "单击：打开文件夹 / 定位文件    Ctrl+单击：在资源管理器中定位", es: "Clic: abrir carpeta / mostrar archivo    Ctrl+clic: mostrar en el Explorador", fr: "Clic\u{00A0}: ouvrir le dossier / afficher le fichier    Ctrl+clic\u{00A0}: afficher dans l’Explorateur", tw: "按一下：開啟資料夾／顯示檔案    Ctrl+按一下：在檔案總管中顯示", uk: "Клік: відкрити теку / показати файл    Ctrl+клік: показати в Провіднику", de: "Klick: Ordner öffnen / Datei anzeigen    Strg+Klick: im Explorer anzeigen", pl: "Kliknięcie: otwórz folder / pokaż plik    Ctrl+kliknięcie: pokaż w Eksploratorze").to_string(),
        if up.is_none() {
            t!("ПКМ: вверх", "Right click: up", vi: "Chuột phải: lên trên", ar: "النقر بزر الماوس الأيمن: إلى الأعلى", ja: "右クリック: 上へ", pt: "Botão direito: subir", zh: "右键：上一层", es: "Clic derecho: subir", fr: "Clic droit\u{00A0}: remonter", tw: "右鍵：上一層", uk: "ПКМ: угору", de: "Rechtsklick: nach oben", pl: "Prawy przycisk: w górę").into()
        } else {
            tf!("ПКМ, {}: вверх", "Right click, {}: up", vi: "Chuột phải, {}: lên trên", ar: "النقر بزر الماوس الأيمن، {}: إلى الأعلى", ja: "右クリック、{}: 上へ", pt: "Botão direito, {}: subir", zh: "右键、{}：上一层", es: "Clic derecho, {}: subir", fr: "Clic droit, {}\u{00A0}: remonter", tw: "右鍵、{}：上一層", uk: "ПКМ, {}: угору", de: "Rechtsklick, {}: nach oben", pl: "Prawy przycisk, {}: w górę", up.format())
        },
    ];
    if !drive.is_none() {
        parts.push(tf!("{}: диск", "{}: drive", vi: "{}: đổi ổ đĩa", ar: "{}: محرك أقراص", ja: "{}: ドライブ", pt: "{}: unidade", zh: "{}：磁盘", es: "{}: unidad", fr: "{}\u{00A0}: lecteur", tw: "{}：磁碟機", uk: "{}: диск", de: "{}: Laufwerk", pl: "{}: dysk", drive.format()));
    }
    if !refresh.is_none() {
        parts.push(tf!("{}: обновить", "{}: rescan", vi: "{}: quét lại", ar: "{}: إعادة الفحص", ja: "{}: 再スキャン", pt: "{}: examinar", zh: "{}：重新扫描", es: "{}: volver a analizar", fr: "{}\u{00A0}: réanalyser", tw: "{}：重新掃描", uk: "{}: оновити", de: "{}: neu einlesen", pl: "{}: skanuj ponownie", refresh.format()));
    }
    parts.join("    ")
}

fn up(hwnd: HWND) {
    APP.with_borrow_mut(App::back);
    unsafe { InvalidateRect(hwnd, null(), 0) };
}

pub(crate) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == winrust_common::style::msg() {
            winrust_common::style::reload(); // the style changed in the bar's menu
            title_bar(hwnd);
            winrust_common::icons::apply(hwnd, 1);
            InvalidateRect(hwnd, null(), 0);
            return 0;
        }
        match msg {
            WM_CREATE => {
                let dpi = GetDpiForSystem() as i32;
                let face = wide(winrust_common::style::ui_face());
                let f = CreateFontW(-(14 * dpi / 96), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
                let fb = CreateFontW(-(14 * dpi / 96), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
                let fs = CreateFontW(-(12 * dpi / 96), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
                APP.with_borrow_mut(|a| {
                    a.dpi = dpi;
                    a.font = f as isize;
                    a.bold_font = fb as isize;
                    a.small_font = fs as isize;
                });
                0
            }
            WM_SIZE => {
                // The treemap and footer move with the client size, including pixels that were already visible.
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_PAINT => {
                paint(hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_DONE => {
                let r = *Box::from_raw(lp as *mut Result<(Tree, Vec<ScanIssue>), String>);
                if wp != APP.with_borrow(|a| a.scan) {
                    return 0;
                }
                match r {
                    Ok((t, issues)) => APP.with_borrow_mut(|a| {
                        a.status = issue_status(&issues);
                        a.tree = Some(t);
                    }),
                    Err(e) => APP.with_borrow_mut(|a| a.status = e),
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_MOUSEMOVE => {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                for r in APP.with_borrow_mut(|a| a.hover(lp, rc)) {
                    InvalidateRect(hwnd, &r, 0);
                }
                0
            }
            WM_LBUTTONDOWN => {
                let toolbar_act = APP.with_borrow(|a| a.hit_toolbar(lp).map(|i| a.toolbar_btns[i].1));
                if let Some(act) = toolbar_act {
                    match act {
                        ToolbarAction::Up => up(hwnd),
                        ToolbarAction::Rescan => rescan(hwnd, APP.with_borrow(|a| a.drive)),
                        ToolbarAction::Drive(d) => {
                            if APP.with_borrow(|a| a.drive != d) {
                                rescan(hwnd, d);
                            }
                        }
                    }
                    return 0;
                }
                let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
                let act = APP.with_borrow_mut(|a| {
                    let id = a.cells[a.hit(lp)?].1;
                    if id == OTHER {
                        a.enter(id);
                        return None;
                    }
                    let t = a.tree.as_ref()?;
                    let path = path_of(&t.recs, id, a.drive).0;
                    if t.recs[&id].dir && !ctrl {
                        // Click: open folder
                        a.enter(id);
                        None
                    } else {
                        // Ctrl+Click: reveal in Explorer
                        Some(path)
                    }
                });
                if let Some(p) = act {
                    winrust_common::reveal(&p);
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_RBUTTONDOWN => {
                up(hwnd);
                0
            }
            m if m == winrust_common::shortcuts::msg() => {
                winrust_common::shortcuts::reload();
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                use winrust_common::shortcuts::{current_mods, get, Action};
                let (vk, mods) = (wp as u32, current_mods());
                let is = |a: Action| get(a).matches(mods, vk);
                if vk == VK_ESCAPE as u32 && mods == 0 {
                    if !is_key_repeat(lp) {
                        DestroyWindow(hwnd);
                    }
                } else if is(Action::DiskUp) {
                    up(hwnd);
                } else if is(Action::DiskRefresh) {
                    if !is_key_repeat(lp) {
                        rescan(hwnd, APP.with_borrow(|a| a.drive));
                    }
                } else if is(Action::DiskNextDrive) {
                    if !is_key_repeat(lp) {
                        let (d, all) = (APP.with_borrow(|a| a.drive), fixed_drives());
                        // a USB disk is not in the list: from there to the first one
                        let n = all.iter().position(|&c| c == d).map_or(0, |n| (n + 1) % all.len());
                        if let Some(&next) = all.get(n) {
                            rescan(hwnd, next);
                        }
                    }
                } else if msg == WM_SYSKEYDOWN {
                    return DefWindowProcW(hwnd, msg, wp, lp); // Alt+F4, Alt+Space
                }
                0
            }
            WM_DESTROY => {
                winrust_common::window_memory::save(hwnd, "wiztree");
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{ScanQueue, ScanReq, post_or_drop, run_loop};
    use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

    // Use the real Win32 size message on an owned window without starting a disk scan.
    #[test]
    fn resizing_invalidates_the_whole_client() {
        unsafe extern "system" fn size_proc(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            if m == WM_SIZE { return unsafe { proc(w, m, wp, lp) }; }
            unsafe { DefWindowProcW(w, m, wp, lp) }
        }
        unsafe {
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            let instance = GetModuleHandleW(null());
            let class = wide("WinRustDiskResizeTest");
            assert_ne!(RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(size_proc), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed()
            }), 0);
            let w = CreateWindowExW(WS_EX_NOACTIVATE, class.as_ptr(), null(), WS_POPUP,
                0, 0, 240, 180, std::ptr::null_mut(), std::ptr::null_mut(), instance, null());
            assert!(!w.is_null());
            ShowWindow(w, SW_SHOWNOACTIVATE);
            ValidateRect(w, null());
            // Windows need not invalidate old pixels on growth without CS_H/VREDRAW.
            // A size message must explicitly request a whole-client redraw.
            SendMessageW(w, WM_SIZE, SIZE_RESTORED as usize, (180 << 16) | 240);
            let mut update: RECT = std::mem::zeroed();
            let pending = GetUpdateRect(w, &mut update, 0) != 0;
            DestroyWindow(w);
            UnregisterClassW(class.as_ptr(), instance);
            assert!(pending);
            assert_eq!((update.left, update.top, update.right, update.bottom), (0, 0, 240, 180));
        }
    }

    #[test]
    fn key_repeat_detects_previous_key_state_bit() {
        assert!(!is_key_repeat(0));
        assert!(!is_key_repeat(1));
        assert!(!is_key_repeat(0x003F_0001));
        assert!(!is_key_repeat((1 << 29) | 1));
        assert!(is_key_repeat(1 << 30));
        assert!(is_key_repeat((1 << 30) | 0x003F_0001));
        assert!(is_key_repeat((1 << 30) | (1 << 29) | 1));
        assert!(is_key_repeat(-1));
    }

    #[test]
    fn scan_queue_single_flight_coalesces_bursts() {
        let mut q = ScanQueue::new();
        let r1 = ScanReq { id: 1, hwnd: 10, drive: 'C' };
        let r2 = ScanReq { id: 2, hwnd: 10, drive: 'D' };
        let r3 = ScanReq { id: 3, hwnd: 10, drive: 'E' };
        let r4 = ScanReq { id: 4, hwnd: 10, drive: 'C' };

        assert!(!q.is_active());
        assert!(q.enqueue(r1));
        assert!(q.is_active());

        // Rapid burst while r1 is active coalesces to only the newest request.
        assert!(!q.enqueue(r2));
        assert!(!q.enqueue(r3));
        assert!(!q.enqueue(r4));
        assert!(q.is_active());

        // Finishing r1 pops r4 and keeps the worker active.
        assert_eq!(q.finish(), Some(r4));
        assert!(q.is_active());

        // Finishing r4 with no pending work clears active.
        assert_eq!(q.finish(), None);
        assert!(!q.is_active());

        // A new request after idle starts a new worker again.
        let r5 = ScanReq { id: 5, hwnd: 10, drive: 'F' };
        assert!(q.enqueue(r5));
        assert!(q.is_active());
        assert_eq!(q.take_pending(), None);
        assert!(q.is_active());
        assert_eq!(q.finish(), None);
        assert!(!q.is_active());
    }

    #[test]
    fn scan_loop_drops_stale_result_and_runs_only_latest_pending() {
        let queue = Mutex::new(ScanQueue::new());
        let r1 = ScanReq { id: 1, hwnd: 99, drive: 'C' };
        let r2 = ScanReq { id: 2, hwnd: 99, drive: 'D' };
        let r3 = ScanReq { id: 3, hwnd: 99, drive: 'E' };
        assert!(queue.lock().unwrap().enqueue(r1));

        let mut scanned = Vec::new();
        let mut delivered = Vec::new();
        run_loop(
            &queue,
            r1,
            |req| {
                scanned.push((req.id, req.drive));
                if req.id == 1 {
                    assert!(!queue.lock().unwrap().enqueue(r2));
                    assert!(!queue.lock().unwrap().enqueue(r3));
                }
                req.id * 10
            },
            |req, val| delivered.push((req.id, req.drive, val)),
        );

        assert_eq!(scanned, vec![(1, 'C'), (3, 'E')]);
        assert_eq!(delivered, vec![(3, 'E', 30)]);
        assert!(!queue.lock().unwrap().is_active());
    }

    #[test]
    fn post_or_drop_reclaims_box_on_failed_post() {
        struct Flag(Arc<AtomicBool>);
        impl Drop for Flag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let dropped_fail = Arc::new(AtomicBool::new(false));
        assert!(!post_or_drop(Flag(Arc::clone(&dropped_fail)), |_| false));
        assert!(dropped_fail.load(Ordering::SeqCst));

        let dropped_ok = Arc::new(AtomicBool::new(false));
        let mut sent = std::ptr::null_mut();
        assert!(post_or_drop(Flag(Arc::clone(&dropped_ok)), |ptr| {
            sent = ptr;
            true
        }));
        assert!(!dropped_ok.load(Ordering::SeqCst));
        drop(unsafe { Box::from_raw(sent) });
        assert!(dropped_ok.load(Ordering::SeqCst));
    }
}
