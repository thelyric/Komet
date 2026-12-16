//! Hiding and restoring Windows' own taskbar.
//!
//! While ours runs, Windows' bar is switched to auto-hide (so the screen
//! space it reserves is freed) and its windows are hidden. Its original
//! auto-hide setting is written to a marker file *before* anything changes,
//! so every restore path (quit, the watchdog, the next start) can put it
//! back exactly.

use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABM_GETTASKBARPOS, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, FindWindowExW, GWL_EXSTYLE, GW_HWNDPREV,
    GetWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsWindow,
    IsWindowVisible, OBJID_WINDOW, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SW_SHOWNA, SetWindowPos, ShowWindow, WINEVENT_OUTOFCONTEXT, WS_EX_TOPMOST,
};
use windows::core::{PCWSTR, w};

use super::geometry::{Side, side_from_abe};
use super::{winwatch, workarea};
use crate::layout::RectI;
use crate::log;

/// What to put back when Windows' bar is restored.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Marker {
    pub autohide_was: bool,
}

impl Marker {
    pub fn to_text(&self) -> String {
        format!("autohide_was={}\n", u8::from(self.autohide_was))
    }

    pub fn parse(s: &str) -> Option<Marker> {
        match s.trim().strip_prefix("autohide_was=")? {
            "1" => Some(Marker { autohide_was: true }),
            "0" => Some(Marker { autohide_was: false }),
            _ => None,
        }
    }
}

/// The marker as found on disk: no file means nothing to restore; a file we
/// can't read still means Windows' bar may be hidden, so restore it with
/// auto-hide off (Windows' default).
pub fn marker_from_file(text: Option<&str>) -> Option<Marker> {
    text.map(|t| Marker::parse(t).unwrap_or(Marker { autohide_was: false }))
}

pub fn marker_path() -> PathBuf {
    crate::config::data_dir().join("taskbar-hidden.txt")
}

/// Writes the marker atomically (temp file, then rename).
pub fn write_marker(m: &Marker) -> std::io::Result<()> {
    let path = marker_path();
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, m.to_text())?;
    std::fs::rename(&tmp, &path)
}

pub fn read_marker() -> Option<Marker> {
    let text = std::fs::read(marker_path()).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    marker_from_file(text.as_deref())
}

pub fn clear_marker() {
    let path = marker_path();
    if path.exists()
        && let Err(e) = std::fs::remove_file(&path)
    {
        log::debug(&format!("taskbar marker not removed: {e}"));
    }
}

fn windows_of_class(class: PCWSTR) -> Vec<HWND> {
    let me = std::process::id();
    let mut out = Vec::new();
    let mut after: Option<HWND> = None;
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, class, None) {
            if h.is_invalid() {
                break;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != me {
                out.push(h);
            }
            after = Some(h);
        }
    }
    out
}

/// Windows' taskbar windows (main and per-monitor), never ours.
pub fn explorer_trays() -> Vec<HWND> {
    let mut all = windows_of_class(w!("Shell_TrayWnd"));
    all.extend(windows_of_class(w!("Shell_SecondaryTrayWnd")));
    all
}

/// Where Windows' taskbars are (screen px), only those shown or hidden.
fn tray_rects(shown: bool) -> Vec<RectI> {
    explorer_trays()
        .into_iter()
        .filter(|h| unsafe { IsWindowVisible(*h).as_bool() } == shown)
        .filter_map(|h| {
            let mut r = RECT::default();
            unsafe { GetWindowRect(h, &mut r) }.ok()?;
            Some(RectI { left: r.left, top: r.top, right: r.right, bottom: r.bottom })
        })
        .collect()
}

/// Where Windows' taskbars are while hidden: space Windows may still count
/// as taken.
pub fn hidden_tray_rects() -> Vec<RectI> {
    tray_rects(false)
}

/// Windows' main taskbar window (Explorer's `Shell_TrayWnd`), never ours.
pub fn explorer_main_tray() -> Option<HWND> {
    windows_of_class(w!("Shell_TrayWnd")).into_iter().next()
}

fn screen_of(hwnd: HWND) -> Option<RectI> {
    crate::monitors::info_for(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }).map(|m| m.rect)
}

fn window_rect(hwnd: HWND) -> Option<RectI> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).ok()?; }
    Some(RectI { left: r.left, top: r.top, right: r.right, bottom: r.bottom })
}

fn topmost(hwnd: HWND) -> bool {
    (unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0) != 0
}

/// Moves an auto-hidden bar just into its monitor without changing its size.
fn on_screen(rect: RectI, screen: RectI) -> RectI {
    let x = rect.left.clamp(screen.left, (screen.right - rect.width()).max(screen.left));
    let y = rect.top.clamp(screen.top, (screen.bottom - rect.height()).max(screen.top));
    RectI { left: x, top: y, right: x + rect.width(), bottom: y + rect.height() }
}

/// Explorer's bar temporarily shown above a fullscreen window with Komet.
/// The user's auto-hide setting stays under Explorer's control.
pub(super) struct RevealedTray {
    pub hwnd: HWND,
    pub requested_screen: RectI,
    screen: RectI,
    was_visible: bool,
    was_topmost: bool,
    above: Option<HWND>,
    moved: Option<(RectI, RectI)>,
    hook: HWINEVENTHOOK,
}

impl RevealedTray {
    pub fn open(requested_screen: RectI) -> Option<Self> {
        let hwnd = explorer_trays().into_iter().find(|h| screen_of(*h) == Some(requested_screen)).or_else(explorer_main_tray)?;
        let screen = screen_of(hwnd)?;
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let mut tray = Self {
            hwnd, requested_screen, screen,
            was_visible: unsafe { IsWindowVisible(hwnd) }.as_bool(),
            was_topmost: topmost(hwnd),
            above: unsafe { GetWindow(hwnd, GW_HWNDPREV) }.ok(),
            moved: None,
            hook: HWINEVENTHOOK::default(),
        };
        tray.show(true);
        if pid != 0 && thread != 0 {
            tray.hook = unsafe { SetWinEventHook(EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_tray_moved), pid, thread, WINEVENT_OUTOFCONTEXT) };
        }
        Some(tray)
    }

    pub fn is_alive(&self) -> bool {
        unsafe { IsWindow(Some(self.hwnd)) }.as_bool() && is_tray_class(&winwatch::class_of(self.hwnd))
    }

    pub fn keep_visible(&mut self) {
        self.show(false);
    }

    fn show(&mut self, raise: bool) {
        let Some(rect) = window_rect(self.hwnd) else { return };
        let target = on_screen(rect, self.screen);
        let visible = unsafe { IsWindowVisible(self.hwnd) }.as_bool();
        if !raise && visible && rect == target && topmost(self.hwnd) {
            return;
        }
        let mut flags = SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW;
        if rect == target {
            flags |= SWP_NOMOVE;
        }
        if unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), target.left, target.top, 0, 0, flags) }.is_ok()
            && rect != target
        {
            self.moved = Some((rect, target));
        }
    }
}

impl Drop for RevealedTray {
    fn drop(&mut self) {
        if !self.hook.is_invalid() {
            unsafe { let _ = UnhookWinEvent(self.hook); }
        }
        if !self.is_alive() {
            return;
        }
        let Some(current) = window_rect(self.hwnd) else { return };
        let mut flags = SWP_NOACTIVATE | SWP_NOSIZE;
        let position = if let Some((before, _)) = self.moved.filter(|(_, shown)| *shown == current) {
            before
        } else {
            flags |= SWP_NOMOVE;
            current
        };
        flags |= if self.was_visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
        let z = self.above.filter(|&h| unsafe { IsWindow(Some(h)) }.as_bool() && topmost(h) == self.was_topmost)
            .unwrap_or(if self.was_topmost { HWND_TOPMOST } else { HWND_NOTOPMOST });
        if !self.was_topmost && topmost(self.hwnd) {
            unsafe { let _ = SetWindowPos(self.hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE); }
        }
        unsafe { let _ = SetWindowPos(self.hwnd, Some(z), position.left, position.top, 0, 0, flags); }
    }
}

unsafe extern "system" fn on_tray_moved(_hook: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _thread: u32, _time: u32) {
    if object == OBJID_WINDOW.0 && child == 0 && matches!(event, EVENT_OBJECT_HIDE | EVENT_OBJECT_LOCATIONCHANGE) {
        super::keep_komet_windows_tray(hwnd);
    }
}

fn appbar_data(hwnd: HWND, lparam: isize) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, lParam: LPARAM(lparam), ..Default::default() }
}

fn autohide_on(main: HWND) -> bool {
    let mut d = appbar_data(main, 0);
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut d) } as u32;
    state & ABS_AUTOHIDE != 0
}

fn set_autohide(main: HWND, on: bool) {
    let mut d = appbar_data(main, if on { ABS_AUTOHIDE as isize } else { 0 });
    unsafe {
        SHAppBarMessage(ABM_SETSTATE, &mut d);
    }
}

/// The edge Windows' own taskbar is on; `None` when Windows can't say.
pub fn windows_side() -> Option<Side> {
    let mut d = appbar_data(HWND::default(), 0);
    let ok = unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut d) } != 0;
    if ok { side_from_abe(d.uEdge) } else { None }
}

/// Hides Windows' taskbar, saving what to restore first. An existing
/// marker (a restore that didn't finish) is kept, so the original setting
/// is never overwritten by our own auto-hide.
pub fn hide(main: HWND) -> Result<Marker, String> {
    let m = match read_marker() {
        Some(m) => m,
        None => {
            let m = Marker { autohide_was: autohide_on(main) };
            write_marker(&m).map_err(|e| format!("can't save the taskbar marker: {e}"))?;
            m
        }
    };
    set_autohide(main, true);
    rehide();
    Ok(m)
}

/// Hides Windows' taskbar windows again (Explorer may re-show them).
pub fn rehide() {
    for h in explorer_trays() {
        hide_tray(h);
    }
}

fn hide_tray(hwnd: HWND) {
    // Hide synchronously without activating Explorer or moving its bar.
    // A queued hide could arrive after the dock gives the taskbar back.
    let flags = SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
    if unsafe { IsWindowVisible(hwnd) }.as_bool()
        && let Err(e) = unsafe { SetWindowPos(hwnd, None, 0, 0, 0, 0, flags) }
    {
        log::debug(&format!("taskbar: hiding Windows' taskbar failed: {e}"));
    }
}

/// Whether a window of that class is a taskbar of Windows'.
fn is_tray_class(class: &str) -> bool {
    matches!(class, "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// Hides Windows' taskbar the moment Explorer shows it, for as long as this
/// lives: Explorer does so on its own now and then (an app asking for
/// attention, a screen coming or going), without any window coming to the
/// front, and its bar would stay beside ours until the next click.
pub struct Keeper(HWINEVENTHOOK);

impl Keeper {
    /// Watches the Explorer that runs now; `None` without one.
    pub fn start(main: HWND) -> Option<Keeper> {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(main, Some(&mut pid));
            // 0 would mean every process.
            if pid == 0 {
                return None;
            }
            let hook = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_show), pid, 0, WINEVENT_OUTOFCONTEXT);
            (!hook.is_invalid()).then_some(Keeper(hook))
        }
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWinEvent(self.0);
        }
    }
}

unsafe extern "system" fn on_show(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, object: i32, child: i32, _thread: u32, _time: u32) {
    if object == OBJID_WINDOW.0 && child == 0 && is_tray_class(&winwatch::class_of(hwnd)) {
        hide_tray(hwnd);
    }
}

/// Shows Windows' taskbar again with its original auto-hide setting and
/// removes the marker. `docks`: the strips our docks held.
pub fn restore(m: &Marker, docks: &[RectI]) {
    for h in explorer_trays() {
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
    match explorer_main_tray() {
        Some(main) => set_autohide(main, m.autohide_was),
        None => log::debug("restore: Windows' taskbar was not found"),
    }
    workarea::give_back(docks, &if m.autohide_was { Vec::new() } else { tray_rects(true) });
    clear_marker();
}

/// At start: a marker left by a run that didn't end cleanly means Windows'
/// bar may still be hidden; put it back before anything else.
pub fn recover_at_startup() {
    if let Some(m) = read_marker() {
        log::debug("taskbar: restoring Windows' taskbar left hidden by an earlier run");
        restore(&m, &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporarily_showing_an_autohidden_tray_keeps_its_size_on_its_monitor() {
        let screen = RectI { left: -1920, top: 0, right: 0, bottom: 1080 };
        let bottom = RectI { top: 1078, bottom: 1126, ..screen };
        let visible = RectI { top: 1032, bottom: 1080, ..screen };
        assert_eq!(on_screen(bottom, screen), visible);
        assert_eq!(on_screen(visible, screen), visible);
        let left = RectI { left: -1966, right: -1918, ..screen };
        assert_eq!(on_screen(left, screen), RectI { right: -1872, ..screen });
    }

    #[test]
    fn marker_round_trips() {
        for v in [true, false] {
            assert_eq!(Marker::parse(&Marker { autohide_was: v }.to_text()), Some(Marker { autohide_was: v }));
        }
    }

    #[test]
    fn only_windows_taskbars_are_kept_hidden() {
        assert!(is_tray_class("Shell_TrayWnd") && is_tray_class("Shell_SecondaryTrayWnd"));
        // The desktop, File Explorer, Start's and Alt+Tab's window.
        for other in ["Progman", "WorkerW", "CabinetWClass", "XamlExplorerHostIslandWindow", ""] {
            assert!(!is_tray_class(other), "{other}");
        }
    }

    #[test]
    fn unreadable_marker_still_restores_with_autohide_off() {
        assert_eq!(marker_from_file(None), None);
        assert_eq!(marker_from_file(Some("garbage")), Some(Marker { autohide_was: false }));
        assert_eq!(marker_from_file(Some("autohide_was=1\n")), Some(Marker { autohide_was: true }));
    }
}
