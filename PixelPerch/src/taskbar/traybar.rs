//! Tray icons on the dock: the ones the person keeps there, the "^"
//! flyout with the rest, clicks passed to their apps, and the tips that
//! name what the pointer rests on.

use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetForegroundWindow, GetWindowRect, KillTimer, MF_STRING,
    SetTimer, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
};
use windows::core::HSTRING;

use super::bar::{BarHit, TRAY_ICON, centred};
use super::buttons::OpenFlyout;
use super::flyout::{self, Flyout, FlyoutKind};
use super::tray::click::{Delivery, TrayClick, owner, post_click};
use super::tray::host::Icon;
use super::tray::parse::TrayId;
use super::tray::settings::{self, IconSetting};
use super::tray::{in_order, is_mic_sign, order_key, sign_page, split_icons};
use super::tuck::{menu_against, rect_of};
use super::{Host, TIMER_TRAY_MENU, clock, icons, winwatch};
use crate::config::BarMonitors;
use crate::layout::RectI;
use crate::log;
use crate::render::image::icon_bitmap;
use crate::i18n::tr;

pub(super) const TIMER_TRAY_RESTORE: usize = 18;

struct TrayRestore {
    timer: HWND,
    front: HWND,
    window: HWND,
    pid: u32,
    due: u64,
}

/// What the dock knows of the tray between redraws.
#[derive(Default)]
pub(super) struct TrayView {
    /// On the dock, and under "^", in the order apps added them.
    pub shown: Vec<Icon>,
    pub more: Vec<Icon>,
    /// An app is using the microphone: what Windows says about it.
    pub mic_use: Option<String>,
    /// Windows' choices, read again when the set of icons changes.
    settings: Vec<IconSetting>,
    ids: Vec<TrayId>,
    /// Pictures by icon, picture and size (a failed one is remembered).
    bitmaps: HashMap<(TrayId, isize, i32), Option<ID2D1Bitmap1>>,
    /// The left button's next release ends a double click already sent.
    swallow_up: bool,
    /// The overflow and the app that was asked to show its context menu.
    menu_target: Option<(HWND, u32)>,
    restore: Option<TrayRestore>,
}

fn guid_of(id: TrayId) -> Option<u128> {
    match id {
        TrayId::Guid(g) => Some(g),
        TrayId::Window(..) => None,
    }
}

fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

fn point(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

fn keep_after_blur(flyout: HWND, next: HWND, menu: Option<(HWND, u32)>, next_pid: u32) -> bool {
    next == flyout || menu.is_some_and(|(parent, owner)| parent == flyout && (next.is_invalid() || next_pid == owner))
}

impl Host {
    /// Tray icon `from`, on the dock or (`in_more`) in the "^" flyout,
    /// dragged to where icon `to` is.
    pub(super) fn move_tray_icon(&mut self, in_more: bool, from: usize, to: usize) {
        let keys = |v: &[Icon]| v.iter().map(order_key).collect::<Vec<String>>();
        let (dock, more) = (keys(&self.tray_view.shown), keys(&self.tray_view.more));
        let len = if in_more { more.len() } else { dock.len() };
        if from == to || from >= len || to >= len {
            return;
        }
        self.cfg.tray_order = super::drag::tray_order_after(&dock, &more, &self.cfg.tray_order, in_more, from, to);
        self.refresh_tray();
        self.refresh_overflow();
    }

    /// Windows' choice of icons may have changed (the person was just in
    /// Settings): read it again, and redraw if the dock's icons change.
    pub(super) fn recheck_tray_settings(&mut self) {
        if self.tray.is_none() {
            return;
        }
        let before: Vec<TrayId> = self.tray_view.shown.iter().map(|i| i.id).collect();
        self.tray_view.ids.clear();
        self.refresh_tray();
        let after: Vec<TrayId> = self.tray_view.shown.iter().map(|i| i.id).collect();
        if before != after {
            self.refresh_overflow();
            self.redraw_tray_bars();
        }
    }

    /// Drops the icons of apps that are gone, and shows the rest.
    pub(super) fn sweep_tray(&mut self) {
        if self.tray.as_ref().is_some_and(|t| t.remove_dead()) {
            self.on_tray_changed();
        }
    }

    /// Reads the icons again from the receiver.
    pub(super) fn refresh_tray(&mut self) {
        let Some(t) = &self.tray else {
            self.tray_view = TrayView::default();
            return;
        };
        let all = t.snapshot();
        let view = &mut self.tray_view;
        let ids: Vec<TrayId> = all.iter().map(|i| i.id).collect();
        if ids != view.ids {
            view.settings = settings::read_settings();
            view.ids = ids;
        }
        let s = &view.settings;
        let (shown, more) = split_icons(&all, |i| settings::is_promoted(s, guid_of(i.id), i.uid, &i.exe));
        let shown = in_order(shown, &self.cfg.tray_order);
        let more = in_order(more, &self.cfg.tray_order);
        view.mic_use = shown.iter().find(|i| is_mic_sign(i.id)).map(|i| i.tip.clone());
        view.shown = shown;
        view.more = more;
        if hides_windows_mic(self.cfg.mic, self.mic_button().is_some()) {
            self.tray_view.shown.retain(|i| !is_mic_sign(i.id));
        }
        let view = &mut self.tray_view;
        // Pictures of icons that changed or went are forgotten.
        let live: HashSet<(TrayId, isize)> = all.iter().filter_map(|i| Some((i.id, i.icon.as_ref()?.handle().0 as isize))).collect();
        view.bitmaps.retain(|(id, h, _), _| live.contains(&(*id, *h)));
    }

    fn tray_bitmap(&mut self, icon: &Icon, scale: f32) -> Option<ID2D1Bitmap1> {
        let h = icon.icon.as_ref()?.handle();
        let px = icons::native_icon_px(TRAY_ICON, scale);
        let key = (icon.id, h.0 as isize, px);
        if let Some(b) = self.tray_view.bitmaps.get(&key) {
            return b.clone();
        }
        let b = icon_bitmap(&self.dev, h, px.max(1) as u32).map_err(|e| log::debug(&format!("tray icon picture failed: {e}"))).ok();
        self.tray_view.bitmaps.insert(key, b.clone());
        b
    }

    /// The main dock: the primary monitor's (or the first when none is marked).
    pub(super) fn main_bar(&self) -> Option<usize> {
        self.bars.iter().position(|b| b.monitor.primary).or((!self.bars.is_empty()).then_some(0))
    }

    /// Whether dock `i` shows the tray icons and "^" button.
    pub(super) fn bar_has_tray(&self, i: usize) -> bool {
        bar_shows_tray(self.cfg.tray, self.main_bar(), i)
    }

    /// Redraws every dock that shows the tray.
    pub(super) fn redraw_tray_bars(&mut self) {
        for i in 0..self.bars.len() {
            if self.bar_has_tray(i) {
                self.redraw(i);
            }
        }
    }

    /// What dock `i` shows of the tray: its icons' pictures, and the "^"
    /// button (whether its flyout is open on this dock) when some are kept off it.
    pub(super) fn tray_scene(&mut self, i: usize) -> (Vec<Option<ID2D1Bitmap1>>, Option<bool>) {
        if !self.bar_has_tray(i) {
            return (Vec::new(), None);
        }
        let scale = self.bars[i].monitor.scale;
        let shown = self.tray_view.shown.clone();
        let cells = shown.iter().map(|ic| self.tray_bitmap(ic, scale)).collect();
        let open = self.flyout.as_ref().is_some_and(|f| f.flyout.kind == FlyoutKind::TrayOverflow && f.bar == i);
        (cells, (!self.tray_view.more.is_empty()).then_some(open))
    }

    /// Tells the receiver where the shown icons are, for apps that ask.
    /// When `bar` is given (e.g. a click or hover on another screen), its
    /// rects are reported so apps open their popups on that screen.
    pub(super) fn publish_tray_rects_for(&self, bar: Option<usize>) {
        let Some(t) = &self.tray else { return };
        let mut rects = Vec::new();
        let target = bar.filter(|&i| i < self.bars.len() && self.bar_has_tray(i)).or_else(|| self.main_bar());
        if let Some(i) = target {
            for (k, ic) in self.tray_view.shown.iter().enumerate() {
                rects.extend(self.bars[i].part_on_screen(BarHit::Tray(k)).map(|r| (ic.id, r)));
            }
        }
        if let Some(f) = self.flyout.as_ref().filter(|f| f.flyout.kind == FlyoutKind::TrayOverflow) {
            let mut win = RECT::default();
            if unsafe { GetWindowRect(f.flyout.hwnd, &mut win) }.is_ok() {
                let (s, px) = (f.flyout.scale(), |v: f32, s: f32| (v * s).round() as i32);
                for (c, ic) in flyout::overflow_cells(f.tray.len()).iter().zip(&f.tray) {
                    let r = RectI { left: win.left + px(c.x, s), top: win.top + px(c.y, s), right: win.left + px(c.x + c.w, s), bottom: win.top + px(c.y + c.h, s) };
                    rects.push((ic.id, r));
                }
            }
        }
        t.set_rects(rects);
    }

    /// A click on dock `i`'s tray icon `k`.
    pub(super) fn click_tray(&mut self, i: usize, k: usize, msg: u32) {
        if let Some(icon) = self.tray_view.shown.get(k).cloned() {
            self.tray_click(i, &icon, msg, None);
        }
    }

    /// Passes a button message on an icon to its app as Windows does.
    fn tray_click(&mut self, i: usize, icon: &Icon, msg: u32, overflow: Option<HWND>) {
        self.cancel_tray_restore();
        self.tray_view.menu_target = None;
        let click = match msg {
            WM_LBUTTONDBLCLK => {
                self.tray_view.swallow_up = true;
                TrayClick::Double
            }
            WM_LBUTTONUP if std::mem::take(&mut self.tray_view.swallow_up) => return,
            WM_LBUTTONUP => TrayClick::Left,
            WM_RBUTTONUP => TrayClick::Right,
            _ => return,
        };
        self.tip.hide();
        if let Some(page) = sign_page(icon.id) {
            if click != TrayClick::Double {
                crate::controls::system::open(page);
            }
            return;
        }
        self.publish_tray_rects_for(Some(i));
        let app = owner(icon);
        let pid = winwatch::window_pid(app);
        let front = unsafe { GetForegroundWindow() };
        let point = cursor();
        if click == TrayClick::Right && pid != 0 {
            self.tray_view.menu_target = overflow.map(|hwnd| (hwnd, pid));
        }
        match post_click(icon, click, point) {
            Delivery::Gone => {
                self.tray_view.menu_target = None;
                if let Some(t) = &self.tray {
                    t.remove_window(icon.hwnd);
                }
                self.on_tray_changed();
            }
            Delivery::Unavailable => {
                self.tray_view.menu_target = None;
                self.click_unavailable(i, icon, click, overflow, point);
            }
            Delivery::Sent if click == TrayClick::Left => {
                // Give the icon's own click handler (or a double click) first go.
                if let Some(window) = winwatch::tray_app_window(app).filter(|h| winwatch::needs_tray_restore(*h))
                {
                    let timer = self.bars[i].hwnd;
                    let delay = unsafe { GetDoubleClickTime() };
                    if unsafe { SetTimer(Some(timer), TIMER_TRAY_RESTORE, delay, None) } != 0 {
                        let due = super::buttons::now_ms() + u64::from(delay);
                        self.tray_view.restore = Some(TrayRestore { timer, front, window, pid, due });
                    }
                }
            }
            Delivery::Sent => {}
        }
    }

    fn cancel_tray_restore(&mut self) {
        if let Some(restore) = self.tray_view.restore.take() {
            unsafe { let _ = KillTimer(Some(restore.timer), TIMER_TRAY_RESTORE); }
        }
    }

    pub(super) fn finish_tray_restore(&mut self, timer: HWND) {
        if self.tray_view.restore.as_ref().is_some_and(|p| p.timer == timer && super::buttons::now_ms() < p.due) {
            return;
        }
        unsafe { let _ = KillTimer(Some(timer), TIMER_TRAY_RESTORE); }
        let Some(restore) = self.tray_view.restore.take_if(|pending| pending.timer == timer) else { return };
        if unsafe { GetForegroundWindow() } == restore.front
            && winwatch::window_pid(restore.window) == restore.pid
            && winwatch::needs_tray_restore(restore.window)
        {
            winwatch::activate(restore.window.0 as isize);
        }
    }

    /// A click whose callback is unknown or refused. Open its window, or
    /// offer Open in a menu that leaves the overflow in place.
    fn click_unavailable(&mut self, i: usize, icon: &Icon, click: TrayClick, overflow: Option<HWND>, (x, y): (i32, i32)) {
        if let Some(t) = &self.tray
            && t.is_silent(icon.id)
        {
            t.ask_silent();
        }
        if click == TrayClick::Right {
            if let Some(hwnd) = overflow {
                self.tray_view.menu_target = Some((hwnd, std::process::id()));
                unsafe {
                    let Ok(menu) = CreatePopupMenu() else { return };
                    let _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(tr("Open")));
                    let pick = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, None, hwnd, None);
                    let _ = DestroyMenu(menu);
                    if pick.0 == 1 {
                        winwatch::open_tray_app(owner(icon), &icon.exe);
                    }
                }
            } else {
                let anchor = self.tray_view.shown.iter().position(|s| s.id == icon.id).and_then(|k| self.bars[i].part_on_screen(BarHit::Tray(k)));
                self.silent_menu(i, icon, anchor);
            }
        } else if matches!(click, TrayClick::Left | TrayClick::Double) {
            winwatch::open_tray_app(owner(icon), &icon.exe);
        }
    }

    pub(super) fn keep_flyout_after_blur(&self, hwnd: isize, next: isize) -> bool {
        let hwnd = HWND(hwnd as *mut _);
        let front = unsafe { GetForegroundWindow() };
        let next = if front.is_invalid() { HWND(next as *mut _) } else { front };
        keep_after_blur(hwnd, next, self.tray_view.menu_target, winwatch::window_pid(next))
    }

    pub(super) fn update_tray_focus(&mut self) {
        let front = unsafe { GetForegroundWindow() };
        if self.tray_view.restore.as_ref().is_some_and(|pending| front != pending.front) {
            self.cancel_tray_restore();
        }
        let Some((popup, pid)) = self.tray_view.menu_target else { return };
        if !self.flyout.as_ref().is_some_and(|f| f.flyout.hwnd == popup) {
            self.tray_view.menu_target = None;
            return;
        }
        if !front.is_invalid() && front != popup && winwatch::window_pid(front) != pid {
            self.tray_view.menu_target = None;
            self.on_flyout_left(front.0 as isize);
        }
    }

    /// "^": opens the flyout with the icons kept off the dock, or closes it.
    pub(super) fn toggle_overflow(&mut self, i: usize) {
        let kind = FlyoutKind::TrayOverflow;
        if let Some(f) = self.flyout.as_ref().filter(|f| f.flyout.kind == kind) {
            let same = f.bar == i;
            self.close_flyout();
            if same {
                return;
            }
        }
        self.sweep_tray();
        let last = self.last_close.as_ref().filter(|(_, b, _)| *b == i).map(|(k, _, t)| (k, *t));
        if !flyout::should_reopen(last, &kind, super::buttons::now_ms()) || self.tray_view.more.is_empty() {
            return;
        }
        let Some(anchor) = self.bars[i].part_on_screen(BarHit::Chevron) else { return };
        self.tip.hide();
        let icons = self.tray_view.more.clone();
        let size = flyout::overflow_size(icons.len());
        match Flyout::open(&self.dev, &self.theme, kind, anchor, &self.bars[i].monitor, self.side, size) {
            Ok(f) => {
                let open = OpenFlyout::tray(f, i, anchor, icons);
                self.draw_overflow(&open);
                open.flyout.show();
                self.replace_flyout(open);
                self.redraw(i);
                self.publish_tray_rects_for(Some(i));
            }
            Err(e) => log::debug(&format!("taskbar tray flyout failed: {e}")),
        }
    }

    fn draw_overflow(&mut self, f: &OpenFlyout) {
        let scale = f.flyout.scale();
        let pictures: Vec<Option<ID2D1Bitmap1>> = f.tray.iter().map(|ic| self.tray_bitmap(ic, scale)).collect();
        let cells = flyout::overflow_cells(f.tray.len());
        let res = f.flyout.draw(&self.dev, &self.text, &self.theme, |p| {
            for (c, bmp) in cells.iter().zip(&pictures) {
                if let Some(bmp) = bmp {
                    p.crisp_image(bmp, centred(*c, TRAY_ICON));
                }
            }
        });
        if let Err(e) = res {
            log::debug(&format!("taskbar tray flyout draw failed: {e}"));
        }
    }

    /// Keeps an open "^" flyout in step with the icons.
    pub(super) fn refresh_overflow(&mut self) {
        let Some(f) = self.flyout.as_ref().filter(|f| f.flyout.kind == FlyoutKind::TrayOverflow) else { return };
        // The same icons, in any order: drawn again in place (a drag in it
        // goes on).
        let ids = |v: &[Icon]| v.iter().map(|i| i.id).collect::<HashSet<_>>();
        if self.tray_view.more.is_empty() {
            self.close_flyout();
        } else if f.tray.len() == self.tray_view.more.len() && ids(&f.tray) == ids(&self.tray_view.more) {
            let mut open = self.flyout.take();
            if let Some(o) = open.as_mut() {
                o.tray = self.tray_view.more.clone();
                self.draw_overflow(o);
            }
            self.flyout = open;
        } else {
            // Icons came or went: the flyout takes its new size.
            let bar = f.bar;
            self.close_flyout();
            self.last_close = None;
            self.toggle_overflow(bar);
        }
    }

    /// The open flyout lost the focus, or Esc was pressed: it closes. The "^"
    /// flyout stays while the menu of an icon in it is open, as Windows'
    /// does, and the dock with it (#142).
    pub(super) fn on_flyout_left(&mut self, next: isize) {
        let Some(f) = self.flyout.as_ref() else { return };
        let hwnd = f.flyout.hwnd;
        if (self.keep_flyout_after_blur(hwnd.0 as isize, next) || self.tray_menu_open())
            && unsafe { SetTimer(Some(hwnd), TIMER_TRAY_MENU, TRAY_MENU_MS, None) } != 0
        {
            return;
        }
        self.close_flyout();
    }

    /// Looks whether that menu has gone.
    pub(super) fn on_tray_menu_timer(&mut self) {
        let Some(hwnd) = self.flyout.as_ref().map(|f| f.flyout.hwnd) else { return };
        // Clicked again, it has the focus and closes by losing it.
        let front = unsafe { GetForegroundWindow() };
        let focused = front == hwnd;
        if !focused && (self.tray_menu_open() || !front.is_invalid() && self.keep_flyout_after_blur(hwnd.0 as isize, front.0 as isize)) {
            return;
        }
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_TRAY_MENU);
        }
        if !focused {
            self.close_flyout();
        }
    }

    fn tray_menu_open(&self) -> bool {
        let Some(f) = self.flyout.as_ref().filter(|f| f.is_overflow()) else { return false };
        let (Some(at), Some(b), Some(r)) = (self.tray_menu, self.bars.get(f.bar), rect_of(f.flyout.hwnd)) else { return false };
        waits_for_menu(super::buttons::now_ms().saturating_sub(at), || menu_against(r, b.monitor.rect))
    }

    /// A button message in the "^" flyout (client px).
    pub(super) fn overflow_click(&mut self, msg: u32, lp: windows::Win32::Foundation::LPARAM) {
        let Some(f) = self.flyout.as_ref() else { return };
        let bar = f.bar;
        let hwnd = f.flyout.hwnd;
        let (px, py) = point(lp);
        let (x, y) = f.flyout.to_dip(px, py);
        let cells = flyout::overflow_cells(f.tray.len());
        if let Some(icon) = flyout::menu_hit(&cells, x, y).and_then(|k| f.tray.get(k).cloned()) {
            self.tray_menu = (msg == WM_RBUTTONUP).then(super::buttons::now_ms);
            self.tray_click(bar, &icon, msg, Some(hwnd));
        }
    }

    /// The volume changed: a tip up over the speaker says the new level at
    /// once, not only when the pointer comes back (#60).
    pub(super) fn update_sound_tip(&mut self, volume: Option<(f32, bool)>) {
        let Some((key, BarHit::Sound)) = self.hover else { return };
        if !self.tip.is_shown() {
            return;
        }
        let Some(i) = self.bars.iter().position(|b| b.hwnd.0 as isize == key) else { return };
        let Some(anchor) = self.bars[i].part_on_screen(BarHit::Sound) else { return };
        let mon = self.bars[i].monitor.clone();
        let words = if volume.is_some() { sound_words(volume) } else { sound_tip() };
        self.tip.update(&self.dev, &self.text, &self.theme, &words, anchor, &mon, self.side);
    }

    /// The pointer has rested on a part of dock `i`: its tip (and, on a tray
    /// icon, the hover its app may want).
    pub(super) fn on_bar_hover(&mut self, i: usize) {
        let key = self.bars[i].hwnd.0 as isize;
        let Some(part) = self.hover.filter(|(h, _)| *h == key).map(|(_, p)| p) else { return };
        if self.flyout.is_some() || self.press.is_some() {
            return;
        }
        if let BarHit::Task(g) = part
            && self.show_peek(i, g)
        {
            return;
        }
        let text = match part {
            BarHit::Tray(k) => match self.tray_view.shown.get(k).cloned() {
                Some(ic) => {
                    self.publish_tray_rects_for(Some(i));
                    post_click(&ic, TrayClick::Hover, cursor());
                    ic.tip
                }
                None => String::new(),
            },
            BarHit::Task(g) => self.task_tip(i, g),
            BarHit::Clock => clock::long_date(),
            BarHit::Start => tr("Start").into(),
            BarHit::Search => tr("Search").into(),
            BarHit::Chevron => tr("Show hidden icons").into(),
            BarHit::More => tr("More apps").into(),
            BarHit::Mic => match (&self.tray_view.mic_use, self.mic) {
                (_, Some(true)) => tr("Microphone is muted").into(),
                (Some(who), _) if !who.is_empty() => who.clone(),
                (Some(_), _) => tr("Microphone in use").into(),
                _ => tr("Microphone").into(),
            },
            BarHit::Lang => tr("Keyboard language").into(),
            BarHit::Battery => String::new(),
            // While its speed shows, that is the tip.
            BarHit::Net if self.speed.is_some() => return,
            BarHit::Net => self.speed_tip(None),
            BarHit::Sound => sound_tip(),
            BarHit::Quick => tr("Quick settings").into(),
            BarHit::Desktop => tr("Show desktop").into(),
        };
        let Some(anchor) = self.bars[i].part_on_screen(part) else { return };
        let mon = self.bars[i].monitor.clone();
        self.tip.show(&self.dev, &self.text, &self.theme, &text, anchor, &mon, self.side);
    }
}

/// "Volume 45%", or "Muted".
fn sound_tip() -> String {
    sound_words(crate::controls::audio::Audio::new().ok().and_then(|a| a.volume()))
}

/// The speaker tip's words for a level and mute.
fn sound_words(volume: Option<(f32, bool)>) -> String {
    match volume {
        Some((_, true)) => tr("Muted").into(),
        Some((level, false)) => format!("{} {}%", tr("Volume"), (level * 100.0).round() as u8),
        None => tr("Sound").into(),
    }
}

/// How often an icon's open menu is looked for.
const TRAY_MENU_MS: u32 = 150;
/// How long an app may take to put up its menu.
const MENU_COMES_MS: u64 = 700;

/// Whether the "^" flyout stays, `since` ms after a right click in it.
fn waits_for_menu(since: u64, open: impl FnOnce() -> bool) -> bool {
    since < MENU_COMES_MS || open()
}

/// Whether dock `i` shows the tray icons and "^" button.
pub(super) fn bar_shows_tray(mode: BarMonitors, main: Option<usize>, i: usize) -> bool {
    match mode {
        BarMonitors::All => true,
        BarMonitors::Primary => main == Some(i),
    }
}

/// Whether Windows' own "microphone in use" icon leaves the dock's tray:
/// when the dock's mic is off in Settings (no mic shows at all), or when
/// the dock's own mic button already says it.
fn hides_windows_mic(dock_mic: bool, own_button: bool) -> bool {
    !dock_mic || own_button
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_stays_open_for_its_tray_menu_and_closes_for_another_app() {
        let flyout = HWND(1 as *mut _);
        let next = HWND(2 as *mut _);
        let menu = Some((flyout, 100));
        assert!(keep_after_blur(flyout, next, menu, 100));
        assert!(!keep_after_blur(flyout, next, menu, 101));
        assert!(!keep_after_blur(flyout, next, Some((HWND(3 as *mut _), 100)), 100));
        assert!(!keep_after_blur(flyout, next, None, 100));
    }

    #[test]
    fn the_speaker_tip_says_the_level_or_muted() {
        assert_eq!(sound_words(Some((0.45, false))), "Volume 45%");
        assert_eq!(sound_words(Some((0.45, true))), "Muted");
        assert_eq!(sound_words(None), "Sound");
    }

    #[test]
    fn windows_mic_icon_is_hidden_when_the_dock_mic_is_off() {
        // Off in Settings: no mic of any kind on the dock.
        assert!(hides_windows_mic(false, false));
        // On, with its own button: that button says it.
        assert!(hides_windows_mic(true, true));
        // On, but this PC has no mic button: Windows' sign stays.
        assert!(!hides_windows_mic(true, false));
    }

    #[test]
    fn the_flyout_stays_while_an_icons_menu_comes_and_is_open() {
        assert!(waits_for_menu(50, || false), "the menu is on its way");
        assert!(waits_for_menu(60_000, || true), "as long as it is open");
        assert!(!waits_for_menu(MENU_COMES_MS, || false), "none came, or it has gone");
    }

    #[test]
    fn tray_shows_only_on_main_screen_or_on_every_screen() {
        assert!(bar_shows_tray(BarMonitors::Primary, Some(0), 0));
        assert!(!bar_shows_tray(BarMonitors::Primary, Some(0), 1));
        assert!(bar_shows_tray(BarMonitors::Primary, Some(1), 1));
        assert!(!bar_shows_tray(BarMonitors::Primary, Some(1), 0));
        assert!(!bar_shows_tray(BarMonitors::Primary, None, 0));
        assert!(bar_shows_tray(BarMonitors::All, Some(0), 0));
        assert!(bar_shows_tray(BarMonitors::All, Some(0), 1));
        assert!(bar_shows_tray(BarMonitors::All, Some(1), 0));
    }
}
