//! Alt+Tab: live pictures of every window, numbered, filtered by typing.
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;
use smooth_core::rect;

const PAD: f32 = 16.0;
const HEAD: f32 = 32.0;
const DESK_STRIP: f32 = 46.0;
const DESK_PILL_W: f32 = 108.0;
const DESK_GAP: f32 = 6.0;
const DESK_BTN_W: f32 = 34.0;

fn show_desks(st: &State) -> bool {
    st.task_view || st.desks.all.len() > 1
}

/// Ideal width needed for the virtual desktop strip (all desktop pills + optional close + add button).
fn strip_width(count: usize) -> f32 {
    let n = count.max(1) as f32;
    let close_w = if count > 1 { DESK_BTN_W + DESK_GAP } else { 0.0 };
    n * DESK_PILL_W + n * DESK_GAP + close_w + DESK_BTN_W
}

/// Columns and tile size for `n` windows on this screen.
fn grid(n: usize, ctx: Ctx) -> (usize, f32, f32) {
    let n = n.max(1);
    let room = (ctx.w * 0.86 - 2.0 * PAD, ctx.h * 0.70 - 2.0 * PAD);
    let tile = |cols: usize| (room.0 / cols as f32).min(330.0).min((room.1 / n.div_ceil(cols) as f32 - HEAD) * 1.6);
    // Allow a small reduction in tile width to avoid an unnecessarily tall grid.
    // E.g. nine windows on a 1920x1080 screen fit 5+4 almost as large as 3+3+3.
    let most = (1..=n.min(9)).map(tile).fold(0.0, f32::max);
    let shape = |cols: usize| {
        let rows = n.div_ceil(cols);
        let w = tile(cols);
        let wide = cols as f32 * w / (rows as f32 * (w / 1.6 + HEAD));
        let empty = (cols * rows - n) as f32 / cols as f32;
        (wide / 2.6).ln().abs() + 0.75 * empty
    };
    let cols = (1..=n.min(9)).filter(|c| tile(*c) >= most * 0.95).min_by(|a, b| shape(*a).total_cmp(&shape(*b))).unwrap_or(1);
    let w = tile(cols);
    (cols, w, w / 1.6 + HEAD)
}

/// Column and row of the `i`th of `n` windows. A last row that is not full stands in the middle.
fn cell(i: usize, n: usize, cols: usize) -> (f32, f32) {
    let row = i / cols;
    let free = cols - (n - row * cols).min(cols);
    ((i % cols) as f32 + free as f32 / 2.0, row as f32)
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = st.switch.len();
    let filter = if st.draft(Field::Filter).is_empty() { 0.0 } else { 40.0 };
    let desks_h = if show_desks(st) { DESK_STRIP } else { 0.0 };
    let desks_min_w = if show_desks(st) {
        (strip_width(st.desks.all.len()) + 2.0 * PAD).min(ctx.w * 0.90)
    } else {
        0.0
    };
    if n == 0 {
        return (380.0f32.max(desks_min_w), 130.0 + filter + desks_h);
    }
    let (cols, w, h) = grid(n, ctx);
    ((cols as f32 * w + 2.0 * PAD).max(260.0).max(desks_min_w), n.div_ceil(cols) as f32 * h + 2.0 * PAD + filter + desks_h)
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    if show_desks(st) {
        let strip = a.cut_top(34.0);
        a.cut_top(12.0);
        let count = st.desks.all.len().max(1);
        let can_close = count > 1;
        let close_w = if can_close { DESK_BTN_W + DESK_GAP } else { 0.0 };
        let fixed_w = close_w + DESK_BTN_W + (count as f32) * DESK_GAP;
        // Shrink pills proportionally if many desktops exist so every desktop always fits cleanly.
        let pill_w = ((strip.w - fixed_w) / count as f32).clamp(44.0, DESK_PILL_W);
        let total = count as f32 * pill_w + fixed_w;
        let mut x = (strip.cx() - total * 0.5).max(strip.x);
        let drop_target = st.desk_drag.and_then(|(_, to)| to);
        for i in 0..count {
            let r = rect(x, strip.y, pill_w, 32.0);
            let active = i == st.desks.shown;
            let dropping = drop_target == Some(i);
            let full_name = super::bar::desk_name(st, i);
            let label = if pill_w < 74.0 { (i + 1).to_string() } else { full_name.clone() };
            if active || dropping {
                ui.p.fill(r, 10.0, c.accent);
            } else {
                ui.plate(r, 10.0, c.card);
            }
            let s = ui.spot(r, &full_name, 10.0, Act::Desktop(i));
            s.role = Role::Radio(active);
            s.tip = Some(full_name);
            ui.center(&label, r.inset(6.0, 0.0), 12.0, if active || dropping { 600 } else { 500 }, if active || dropping { c.on_accent } else { c.dim });
            x += pill_w + DESK_GAP;
        }
        if can_close {
            let cr = rect(x, strip.y, DESK_BTN_W, 32.0);
            ui.plate(cr, 10.0, c.card);
            ui.icon_button(cr, g::CLOSE, tr("Close desktop"), Act::CloseDesktop);
            x += DESK_BTN_W + DESK_GAP;
        }
        let nr = rect(x, strip.y, DESK_BTN_W, 32.0);
        let dropping_new = drop_target == Some(usize::MAX);
        if dropping_new {
            ui.p.fill(nr, 10.0, c.accent);
        } else {
            ui.plate(nr, 10.0, c.card);
        }
        let s = ui.spot(nr, tr("New desktop"), 10.0, Act::NewDesktop);
        s.tip = Some(tr("New desktop").into());
        ui.p.icon(g::ADD, nr, 14.0, if dropping_new { c.on_accent } else { c.text });
    }
    if !st.draft(Field::Filter).is_empty() {
        let mut f = a.cut_top(34.0);
        a.cut_top(6.0);
        ui.p.icon(g::SEARCH, f.cut_left(28.0), 14.0, c.dim);
        ui.edit(f, Field::Filter, "", 14.0);
    }
    if st.switch.is_empty() {
        return ui.empty(a, g::WINDOW, tr("No windows"), if st.draft(Field::Filter).is_empty() { "" } else { tr("Nothing matches") });
    }
    let (cols, w, h) = grid(st.switch.len(), ui.ctx);
    let left = a.cx() - cols as f32 * w / 2.0;
    let mut close = None;
    for (i, hwnd) in st.switch.iter().enumerate() {
        let Some(win) = st.wins.iter().find(|x| x.hwnd == *hwnd) else { continue };
        let id = st.owner.get(hwnd).cloned().unwrap_or_default();
        let (x, y) = cell(i, st.switch.len(), cols);
        let r = rect(left + x * w, a.y + y * h, w, h).inset(4.0, 4.0);
        let on = i == st.selected;
        if on {
            ui.out.ring = Some((r, 16.0));
        }
        let s = ui.spot(r, &win.title, 16.0, Act::Window(*hwnd));
        s.role = Role::Radio(on);
        // Where pointing does not choose, it still has to show what a click would hit.
        s.glow = st.cfg.switcher.by_click.then_some(16.0);
        let mut t = rect(r.x + 10.0, r.y + 5.0, r.w - 14.0, 22.0);
        ui.picture(&IconRef::App(id.clone()), t.cut_left(18.0).center(17.0, 17.0));
        t.cut_left(7.0);
        if st.pointed == Some(*hwnd) {
            close = Some((t.cut_right(24.0).center(24.0, 24.0), format!("{} {}", tr("Close"), win.title), *hwnd));
        } else if i < 9 {
            ui.center(&(i + 1).to_string(), t.cut_right(18.0), 11.0, 600, c.faint);
        }
        ui.text(&win.title, t, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
        let shot = rect(r.x + 7.0, r.y + 30.0, r.w - 14.0, r.h - 37.0);
        ui.plate(shot, 11.0, c.card);
        if win.minimized {
            // The window manager keeps the last picture of it, which covers this. One that was never open has none.
            ui.picture(&IconRef::App(id), shot.center(48.0, 48.0));
        }
        ui.out.thumbs.push((*hwnd, shot));
    }
    // Behind all the others, which keep their numbers while the pointer goes from one to the next.
    if let Some((r, label, hwnd)) = close {
        ui.icon_button(r, g::CLOSE, &label, Act::CloseWindow(hwnd));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Draw the windows given as (window, app, minimized), and say which have a live picture.
    fn drawn(st: &mut State, windows: &[(isize, &str, bool)]) -> Vec<isize> {
        out(st, windows).thumbs.iter().map(|t| t.0).collect()
    }
    fn out(st: &mut State, windows: &[(isize, &str, bool)]) -> Out {
        use windows::Win32::System::WinRT::*;
        // The compositor wants one on its thread.
        let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
        for &(hwnd, id, minimized) in windows {
            st.wins.push(smooth_platform::wins::Win { hwnd, title: "Files".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized, monitor: 0 });
            st.owner.insert(hwnd, id.into());
            st.switch.push(hwnd);
        }
        let st = &*st;
        let ctx = Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };
        let (w, h) = size(st, ctx);
        let mut out = Out::default();
        let gfx = smooth_compose::Gfx::new().unwrap();
        gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1.0, |p| {
            p.inner(rect(0.0, 0.0, w, h), |p| {
                let mut ui = Ui::new(p, st, ctx);
                draw(&mut ui);
                out = ui.done();
            })
        })
        .unwrap();
        out
    }
    fn state() -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        State::new(Default::default(), look)
    }
    #[test]
    fn minimized_windows_have_a_picture_too() {
        assert_eq!(drawn(&mut state(), &[(1, "", false), (2, "", true)]), [1, 2]);
    }
    #[test]
    fn task_view_renders_every_desktop_pill_and_controls_inside_panel() {
        use windows::Win32::System::WinRT::*;
        let queue = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = unsafe { CreateDispatcherQueueController(queue) }.unwrap();
        let gfx = smooth_compose::Gfx::new().unwrap();
        let ctx = Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };
        for count in [1usize, 2, 3, 6] {
            let mut st = state();
            st.task_view = true;
            st.desks.all = (1..=count)
                .map(|i| smooth_platform::desks::Desk { id: format!("vdesk-{i}"), name: String::new() })
                .collect();
            st.desks.shown = count - 1;
            let (pw, ph) = size(&st, ctx);
            let mut o = Out::default();
            gfx.offscreen(pw.ceil() as u32, ph.ceil() as u32, 1.0, |p| {
                p.inner(rect(0.0, 0.0, pw, ph), |p| {
                    let mut ui = Ui::new(p, &st, ctx);
                    draw(&mut ui);
                    o = ui.done();
                })
            })
            .unwrap();
            for i in 0..count {
                let spot = o.spots.iter().find(|s| matches!(s.act, Act::Desktop(n) if n == i)).expect("desktop pill present");
                assert!(spot.r.x >= 0.0 && spot.r.right() <= pw + 0.5, "pill {i} fits in {pw} (got {:?})", spot.r);
            }
            assert!(o.spots.iter().any(|s| matches!(s.act, Act::NewDesktop)));
            assert_eq!(o.spots.iter().any(|s| matches!(s.act, Act::CloseDesktop)), count > 1);
        }
    }
    #[test]
    fn the_window_under_the_pointer_can_be_closed() {
        let mut st = state();
        st.pointed = Some(1);
        let is = out(&mut st, &[(1, "", false), (2, "", false)]).spots.into_iter().map(|s| s.act).collect::<Vec<_>>();
        assert!(matches!(is[..], [Act::Window(1), Act::Window(2), Act::CloseWindow(1)]), "the windows keep their places");
    }
    #[test]
    fn a_chosen_icon_is_shown_here_too() {
        let mut st = state();
        st.cfg.bar.icons.insert("a".into(), r"C:\a.png".into());
        drawn(&mut st, &[(1, "a", false), (2, "b", false)]);
        let mut asked: Vec<String> = st.wanted.borrow_mut().drain().collect();
        asked.sort();
        assert_eq!(asked, [r"C:\a.png", "a", "b"], "its own one as well, until the chosen one is there");
    }

    #[test]
    fn any_number_of_windows_fits_the_screen() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0), (2560.0, 1440.0)] {
            let ctx = Ctx { apps: 0, monitor: 0, w, h };
            for n in 1..60 {
                let (cols, tw, th) = grid(n, ctx);
                assert!(cols as f32 * tw + 2.0 * PAD <= w && n.div_ceil(cols) as f32 * th + 2.0 * PAD <= h * 0.8, "{n} on {w}x{h}");
                assert!(tw > 40.0, "{n} on {w}x{h}: {tw}");
            }
        }
    }

    #[test]
    fn a_short_last_row_stands_in_the_middle() {
        let cells = |n, cols| (0..n).map(|i| cell(i, n, cols)).collect::<Vec<_>>();
        assert_eq!(cells(5, 3), [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.5, 1.0), (1.5, 1.0)]);
        assert_eq!(cells(4, 2), [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]);
        assert_eq!(cells(1, 1), [(0.0, 0.0)]);
    }

    #[test]
    fn nine_windows_use_two_centered_rows_on_landscape_screens() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (2560.0, 1440.0), (3840.0, 2160.0)] {
            let ctx = Ctx { apps: 0, monitor: 0, w, h };
            assert_eq!(grid(8, ctx).0, 4);
            let (cols, tw, th) = grid(9, ctx);
            assert_eq!(cols, 5);
            assert_eq!(cell(5, 9, cols), (0.5, 1.0));
            assert_eq!(cell(8, 9, cols), (3.5, 1.0));
            assert!(cols as f32 * tw + 2.0 * PAD <= w * 0.86 + 0.01);
            assert!(2.0 * th + 2.0 * PAD <= h * 0.74 + 0.01);
            assert_eq!(grid(10, ctx).0, 5);
        }
    }

    #[test]
    fn wide_rather_than_tall() {
        let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let cols = |n| grid(n, ctx).0;
        assert_eq!((cols(1), cols(2), cols(3), cols(4)), (1, 2, 3, 2));
        assert_eq!((cols(5), cols(6), cols(7), cols(8), cols(9)), (3, 3, 4, 4, 5));
    }
}
