//! Clicks on a tray icon, sent to its app as Windows' taskbar sends them.

use std::sync::OnceLock;

use windows::Win32::Foundation::{E_ACCESSDENIED, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, SECURITY_MAX_SID_SIZE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel};
use windows::Win32::System::SystemServices::SECURITY_MANDATORY_MEDIUM_RID;
use windows::Win32::System::Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetWindowThreadProcessId, IsWindow, PostMessageW, WM_USER};
use windows::core::Owned;

use super::host::Icon;
use super::wide_handle;
use crate::log;

/// What the pointer did on an icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayClick {
    Left,
    Right,
    Double,
    Hover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    Unavailable,
    Gone,
}

pub fn owner(icon: &Icon) -> HWND {
    HWND(wide_handle(icon.hwnd) as *mut _)
}

fn standard_integrity(pid: u32) -> Option<bool> {
    #[repr(C)]
    struct Integrity {
        label: TOKEN_MANDATORY_LABEL,
        sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut token = HANDLE::default();
        OpenProcessToken(*process, TOKEN_QUERY, &mut token).ok()?;
        let token = Owned::new(token);
        let mut data = Integrity { label: TOKEN_MANDATORY_LABEL::default(), sid: [0; SECURITY_MAX_SID_SIZE as usize] };
        let mut size = 0;
        GetTokenInformation(*token, TokenIntegrityLevel, Some((&mut data as *mut Integrity).cast()), size_of::<Integrity>() as u32, &mut size).ok()?;
        let sid = data.label.Label.Sid;
        let rid = u32::from(*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, rid) <= SECURITY_MANDATORY_MEDIUM_RID as u32)
    }
}

/// The elevated receiver takes regular apps' icons. Limit callbacks to the
/// same integrity level that Explorer uses, with one exception for our icon.
pub(super) fn accepts_owner(hwnd: HWND, uid: u32, callback: Option<u32>) -> bool {
    static ELEVATED: OnceLock<bool> = OnceLock::new();
    if !*ELEVATED.get_or_init(crate::komet::elevated) {
        return true;
    }
    let pid = super::super::winwatch::window_pid(hwnd);
    if pid == std::process::id() {
        return uid == crate::window::tray::ICON_ID
            && callback.is_none_or(|msg| msg == crate::events::WM_APP_TRAY)
            && super::super::winwatch::class_of(hwnd) == "PixelPerchOverlay";
    }
    callback.is_none_or(|msg| msg == 0 || msg >= WM_USER) && standard_integrity(pid) == Some(true)
}

const WM_MOUSEMOVE: usize = 0x200;
const WM_LBUTTONDOWN: usize = 0x201;
const WM_LBUTTONUP: usize = 0x202;
const WM_LBUTTONDBLCLK: usize = 0x203;
const WM_RBUTTONDOWN: usize = 0x204;
const WM_RBUTTONUP: usize = 0x205;
const WM_CONTEXTMENU: usize = 0x7B;
const NIN_SELECT: usize = 0x400;
/// From this version on, icons also get `NIN_SELECT` and `WM_CONTEXTMENU`.
pub(super) const VERSION_3: u32 = 3;
/// Icons at this version get the pointer and their id with each message.
const VERSION_4: u32 = 4;

/// The (wParam, lParam) of each callback message for `click`, in order.
pub fn callback_messages(version: u32, click: TrayClick, uid: u32, x: i16, y: i16) -> Vec<(usize, isize)> {
    let v4 = version >= VERSION_4;
    let mut msgs = match click {
        TrayClick::Left => vec![WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT],
        TrayClick::Right => vec![WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU],
        TrayClick::Double => vec![WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        TrayClick::Hover => vec![WM_MOUSEMOVE],
    };
    if version < VERSION_3 {
        // Older icons get only the mouse messages.
        msgs.retain(|&m| m != NIN_SELECT && m != WM_CONTEXTMENU);
    }
    let point = (x as u16 as usize) | ((y as u16 as usize) << 16);
    msgs.into_iter()
        .map(|m| if v4 { (point, (m | ((uid as u16 as usize) << 16)) as isize) } else { (uid as usize, m as isize) })
        .collect()
}

/// Sends `click` to the icon's app and reports whether it reached its queue.
pub fn post_click(icon: &Icon, click: TrayClick, anchor: (i32, i32)) -> Delivery {
    let hwnd = owner(icon);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Delivery::Gone;
    }
    if icon.callback == 0 || !accepts_owner(hwnd, icon.uid, Some(icon.callback)) {
        return Delivery::Unavailable;
    }
    // The app may bring its own menu or window to the front.
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
    }
    let mut delivery = Delivery::Unavailable;
    for (wp, lp) in callback_messages(icon.version, click, icon.uid, anchor.0 as i16, anchor.1 as i16) {
        if let Err(e) = unsafe { PostMessageW(Some(hwnd), icon.callback, WPARAM(wp), LPARAM(lp)) } {
            if e.code() == E_ACCESSDENIED {
                log::debug("tray click blocked (admin app)");
            }
            break;
        }
        delivery = Delivery::Sent;
    }
    delivery
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_click_sends_down_up_select_to_version_4_icons() {
        assert_eq!(
            callback_messages(4, TrayClick::Left, 3, 10, 20),
            vec![(10 | (20 << 16), 0x201 | (3 << 16)), (10 | (20 << 16), 0x202 | (3 << 16)), (10 | (20 << 16), 0x400 | (3 << 16))]
        );
    }

    #[test]
    fn old_icons_get_the_mouse_message_and_id() {
        assert_eq!(callback_messages(0, TrayClick::Left, 3, 10, 20), vec![(3, 0x201), (3, 0x202)]);
    }

    #[test]
    fn right_click_ends_with_contextmenu_for_version_4() {
        assert_eq!(callback_messages(4, TrayClick::Right, 1, 0, 0).last().unwrap().1 & 0xFFFF, 0x7B);
        assert_eq!(callback_messages(0, TrayClick::Right, 1, 0, 0), vec![(1, 0x204), (1, 0x205)]);
    }

    #[test]
    fn version_3_icons_get_the_extra_messages_in_the_old_form() {
        assert_eq!(callback_messages(3, TrayClick::Right, 5, 10, 20), vec![(5, 0x204), (5, 0x205), (5, 0x7B)]);
        assert_eq!(callback_messages(3, TrayClick::Left, 5, 10, 20), vec![(5, 0x201), (5, 0x202), (5, 0x400)]);
    }

    #[test]
    fn double_click_sequence() {
        assert_eq!(callback_messages(0, TrayClick::Double, 1, 0, 0), vec![(1, 0x203), (1, 0x202)]);
        assert_eq!(callback_messages(0, TrayClick::Hover, 1, 0, 0), vec![(1, 0x200)]);
    }

    #[test]
    fn a_pointer_left_of_the_main_screen_keeps_its_sign() {
        let (wp, _) = callback_messages(4, TrayClick::Hover, 1, -5, 7)[0];
        assert_eq!(((wp & 0xFFFF) as u16 as i16, (wp >> 16) as u16 as i16), (-5, 7));
    }
}
