//! Notification-area (tray) icon and its right-click menu.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::Shell::{NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, KillTimer, LoadIconW, MF_SEPARATOR, MF_STRING, SetForegroundWindow, SetTimer,
    TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
};
use windows::core::{HSTRING, PCSTR, PCWSTR, w};

use crate::i18n::tr;
use crate::events::WM_APP_TRAY;

pub const ICON_ID: u32 = 1;
pub(crate) const ICON_TIP: &str = "PixelPerch";
pub const TIMER_RETRY_TRAY: usize = 14;
const RETRY_MS: u32 = 1000;
const RETRY_COUNT: u8 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayCommand {
    OpenSettings,
    OpenKomet,
    TogglePause,
    Restart,
    Quit,
    /// Turn our taskbar off and give Windows' back.
    ShowWindowsTaskbar,
    /// Put the fetched update in place.
    Update,
}

const ID_SETTINGS: u32 = 1;
const ID_PAUSE: u32 = 2;
const ID_RESTART: u32 = 3;
const ID_QUIT: u32 = 4;
const ID_SHOW_TASKBAR: u32 = 5;
const ID_UPDATE: u32 = 6;
const ID_KOMET: u32 = 7;
/// A separator line in `menu_items`.
const SEPARATOR: u32 = 0;

/// The menu's entries, top to bottom: (command id, label); id 0 is a
/// separator. "Show Windows taskbar" appears only while our bar replaces it,
/// "Install update" only when there is one.
pub fn menu_items(paused: bool, taskbar: bool, update: bool) -> Vec<(u32, &'static str)> {
    let mut items = if update { vec![(ID_UPDATE, tr("Install update")), (SEPARATOR, "")] } else { Vec::new() };
    items.extend([(ID_SETTINGS, tr("Settings")), (ID_KOMET, "Komet"), (ID_PAUSE, if paused { tr("Show notch") } else { tr("Pause notch") })]);
    if taskbar {
        items.push((ID_SHOW_TASKBAR, tr("Show Windows taskbar")));
    }
    items.extend([(SEPARATOR, ""), (ID_RESTART, tr("Restart")), (ID_QUIT, tr("Quit"))]);
    items
}

pub struct Tray {
    hwnd: HWND,
    visible: bool,
    retries_left: u8,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        Self { hwnd, visible: false, retries_left: 0 }
    }

    /// Shows or hides the icon (the `general.show_tray_icon` setting).
    pub fn set_visible(&mut self, show: bool) {
        if show == self.visible {
            return;
        }
        self.visible = show;
        if show {
            self.readd();
        } else {
            self.cancel_retry();
            self.remove_icon();
        }
    }

    /// Registers again when the taskbar changes, retrying if the shell is still starting.
    pub fn readd(&mut self) {
        if !self.visible {
            return;
        }
        self.cancel_retry();
        if !self.add_icon() {
            self.retries_left = RETRY_COUNT;
            unsafe { SetTimer(Some(self.hwnd), TIMER_RETRY_TRAY, RETRY_MS, None) };
        }
    }

    pub fn retry(&mut self) {
        if self.retries_left == 0 {
            return;
        }
        self.retries_left -= 1;
        if self.add_icon() || self.retries_left == 0 {
            self.cancel_retry();
        }
    }

    fn cancel_retry(&mut self) {
        self.retries_left = 0;
        unsafe { let _ = KillTimer(Some(self.hwnd), TIMER_RETRY_TRAY); }
    }

    fn add_icon(&self) -> bool {
        unsafe {
            let mut nid = self.data();
            nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            nid.uCallbackMessage = WM_APP_TRAY;
            nid.hIcon = notification_icon();
            let tip: Vec<u16> = ICON_TIP.encode_utf16().collect();
            nid.szTip[..tip.len()].copy_from_slice(&tip);
            Shell_NotifyIconW(NIM_ADD, &nid).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool()
        }
    }

    fn remove_icon(&self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.hwnd, uID: ICON_ID, ..Default::default() }
    }

    /// Shows the menu at the cursor and returns the chosen command.
    /// `taskbar`: our bar is replacing Windows' (offers to undo that);
    /// `update`: one can be installed.
    pub fn show_menu(&self, paused: bool, taskbar: bool, update: bool, dark: bool) -> Option<TrayCommand> {
        theme_menus(dark);
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            for (id, label) in menu_items(paused, taskbar, update) {
                if id == SEPARATOR {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                } else {
                    let _ = AppendMenuW(menu, MF_STRING, id as usize, &HSTRING::from(label));
                }
            }

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            // Required so the menu closes when clicking elsewhere (documented quirk).
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                None,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            match cmd.0 as u32 {
                ID_SETTINGS => Some(TrayCommand::OpenSettings),
                ID_KOMET => Some(TrayCommand::OpenKomet),
                ID_PAUSE => Some(TrayCommand::TogglePause),
                ID_RESTART => Some(TrayCommand::Restart),
                ID_QUIT => Some(TrayCommand::Quit),
                ID_SHOW_TASKBAR => Some(TrayCommand::ShowWindowsTaskbar),
                ID_UPDATE => Some(TrayCommand::Update),
                _ => None,
            }
        }
    }
}

/// Shared icon resource 1 from res/app.rc.
pub(crate) fn notification_icon() -> HICON {
    unsafe {
        GetModuleHandleW(None)
            .and_then(|inst| LoadIconW(Some(inst.into()), PCWSTR(1 as _)))
            .unwrap_or_default()
    }
}

/// Reports a feature's message through the existing PixelPerch icon.
pub fn notice(hwnd: HWND, title: &str, message: &str) {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: ICON_ID,
        uFlags: NIF_INFO, dwInfoFlags: NIIF_INFO, ..Default::default()
    };
    let fill = |dest: &mut [u16], value: &str| {
        let length = dest.len() - 1;
        for (d, v) in dest[..length].iter_mut().zip(value.encode_utf16()) {
            *d = v;
        }
    };
    fill(&mut data.szInfoTitle, title);
    fill(&mut data.szInfo, message);
    unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &data); }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.cancel_retry();
        self.remove_icon();
    }
}

/// Whether menus should be dark to match `theme` (#22): its words are light.
pub fn wants_dark_menu(theme: &crate::config::Theme) -> bool {
    let crate::config::Rgba(r, g, b, _) = theme.text;
    // Rec. 709 luma, 0..=255.
    0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32 > 128.0
}

/// Makes this program's menus dark or light, as Windows' own (Explorer's,
/// Notepad's) follow its colour mode. Windows offers this only by number in
/// uxtheme.dll (since 2018's 1809); where those aren't there, menus stay as
/// Windows draws them.
fn theme_menus(dark: bool) {
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemes = unsafe extern "system" fn();
    const FORCE_DARK: i32 = 2;
    const FORCE_LIGHT: i32 = 3;
    unsafe {
        let Ok(ux) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        let (Some(set), Some(flush)) = (GetProcAddress(ux, PCSTR(135 as *const u8)), GetProcAddress(ux, PCSTR(136 as *const u8))) else { return };
        let set: SetPreferredAppMode = std::mem::transmute(set);
        let flush: FlushMenuThemes = std::mem::transmute(flush);
        set(if dark { FORCE_DARK } else { FORCE_LIGHT });
        flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_is_dark_when_the_theme_has_light_words() {
        use crate::config::{Rgba, Theme};
        assert!(wants_dark_menu(&Theme::default()));
        let light = Theme { text: Rgba(0x10, 0x10, 0x12, 0xFF), ..Theme::default() };
        assert!(!wants_dark_menu(&light));
    }

    #[test]
    fn app_menu_offers_show_windows_taskbar_only_with_the_bar_on() {
        assert!(menu_items(false, true, false).iter().any(|(_, s)| *s == "Show Windows taskbar"));
        assert!(!menu_items(false, false, false).iter().any(|(_, s)| *s == "Show Windows taskbar"));
        assert!(menu_items(true, false, false).iter().any(|(_, s)| *s == "Show notch"));
        let has = |update| menu_items(false, false, update).iter().any(|(_, s)| *s == "Install update");
        assert!(has(true) && !has(false));
    }
}
