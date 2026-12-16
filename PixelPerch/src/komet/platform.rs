use std::os::windows::process::CommandExt;
use std::{mem::size_of, path::Path, process::Command, time::Duration};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{
            LibraryLoader::GetModuleHandleW, Registry::*, Shutdown::LockWorkStation, Threading::*,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            Input::Ime::*,
            Input::KeyboardAndMouse::*,
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, PCWSTR, Result, w},
};

pub const TOGGLE: u32 = WM_APP + 1;
pub const TRAY: u32 = WM_APP + 3;
pub const OUTSIDE: u32 = WM_APP + 4;
pub const WIN_DOUBLE_TAP: u32 = WM_APP + 13;
const THEME: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
pub fn registry_number(key: PCWSTR, value: PCWSTR, fallback: u32) -> u32 {
    let mut result = fallback;
    let mut bytes = size_of::<u32>() as u32;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut result as *mut u32).cast()),
            Some(&mut bytes),
        );
    }
    result
}
#[derive(Clone, Copy)]
pub struct ContrastColors {
    pub window: u32,
    pub text: u32,
    pub selection: u32,
    pub selection_text: u32,
}

pub struct Theme {
    pub light: bool,
    pub contrast: Option<ContrastColors>,
    pub transparency: bool,
    pub motion: bool,
}
impl Theme {
    pub fn read() -> Self {
        unsafe {
            let mut high = HIGHCONTRASTW {
                cbSize: size_of::<HIGHCONTRASTW>() as u32,
                ..Default::default()
            };
            let _ = SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                high.cbSize,
                Some((&mut high as *mut HIGHCONTRASTW).cast()),
                Default::default(),
            );
            let mut anim = BOOL(1);
            let _ = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut anim as *mut BOOL).cast()),
                Default::default(),
            );
            let hc = high.dwFlags & HCF_HIGHCONTRASTON == HCF_HIGHCONTRASTON;
            let contrast = hc.then(|| ContrastColors {
                window: GetSysColor(COLOR_WINDOW),
                text: GetSysColor(COLOR_WINDOWTEXT),
                selection: GetSysColor(COLOR_HIGHLIGHT),
                selection_text: GetSysColor(COLOR_HIGHLIGHTTEXT),
            });
            let mut overlapping_disabled = BOOL(0);
            let _ = SystemParametersInfoW(
                SPI_GETDISABLEOVERLAPPEDCONTENT,
                0,
                Some((&mut overlapping_disabled as *mut BOOL).cast()),
                Default::default(),
            );
            Self {
                light: registry_number(THEME, w!("AppsUseLightTheme"), 1) != 0,
                transparency: !hc
                    && !overlapping_disabled.as_bool()
                    && registry_number(THEME, w!("EnableTransparency"), 1) != 0,
                motion: anim.as_bool() && !hc,
                contrast,
            }
        }
    }
    pub fn apply(&self, hwnd: HWND) {
        unsafe {
            let dark = if self.light { 0 } else { 1 };
            let no_border = 0xffff_fffeu32;
            let attr = |code, v: *const i32| DwmSetWindowAttribute(hwnd, code, v.cast(), 4);
            let _ = attr(DWMWA_USE_IMMERSIVE_DARK_MODE, &dark);
            let _ = attr(DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DONOTROUND.0);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&no_border as *const u32).cast(),
                4,
            );
            let _ = attr(DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_NONE.0);
        }
    }
}

pub fn fullscreen(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    unsafe {
        let mut name = [0; 64];
        let count = GetClassNameW(hwnd, &mut name).max(0) as usize;
        if matches!(
            String::from_utf16_lossy(&name[..count]).as_str(),
            "Progman" | "WorkerW"
        ) {
            return false;
        }
        let mut bounds = RECT::default();
        if GetWindowRect(hwnd, &mut bounds).is_err() {
            return false;
        }
        let info = monitor(hwnd);
        let screen = info.rcMonitor;
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let covers_screen = bounds.left <= screen.left
            && bounds.top <= screen.top
            && bounds.right >= screen.right
            && bounds.bottom >= screen.bottom;
        // A maximized browser may fill the monitor with auto-hide on. A
        // borderless game uses a popup or sizes itself without maximizing.
        let borderless = style & WS_CAPTION.0 != WS_CAPTION.0
            && (style & WS_MAXIMIZE.0 == 0 || style & WS_POPUP.0 != 0);
        covers_screen && (borderless || crate::monitors::game_holds_screen())
    }
}
pub fn monitor(hwnd: HWND) -> MONITORINFO {
    unsafe {
        let mut name = [0; 64];
        let n = GetClassNameW(hwnd, &mut name).max(0) as usize;
        let handle = if hwnd.is_invalid()
            || matches!(
                String::from_utf16_lossy(&name[..n]).as_str(),
                "Progman" | "WorkerW"
            ) {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(handle, &mut info);
        info
    }
}

pub fn region(hwnd: HWND, width: i32, height: i32, radius: i32) {
    unsafe {
        let handle = if radius <= 0 {
            CreateRectRgn(0, 0, width, height)
        } else {
            // Give the antialiased compositor edge room inside the binary hit-test region.
            let diameter = (radius - 4).max(1) * 2;
            // Keep the last pixel row and column inside the rounded region.
            CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter)
        };
        if !handle.is_invalid() && SetWindowRgn(hwnd, Some(handle), true) == 0 {
            let _ = DeleteObject(handle.into());
        }
    }
}

pub fn shortcut(input: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = MOD_NOREPEAT;
    let mut key = None;
    for word in input.split('+').map(|s| s.trim().to_ascii_uppercase()) {
        mods |= match word.as_str() {
            "CTRL" | "CONTROL" => MOD_CONTROL,
            "SHIFT" => MOD_SHIFT,
            "ALT" => MOD_ALT,
            "WIN" => MOD_WIN,
            _ => {
                if key.is_some() {
                    return None;
                }
                key = Some(virtual_key(&word)?);
                continue;
            }
        };
    }
    (mods != MOD_NOREPEAT).then_some((mods, key?))
}

// Preserve the key names accepted by the Windows Forms launcher configuration.
fn virtual_key(name: &str) -> Option<u32> {
    let numeric_key = |prefix: &str, max: u32| {
        name.strip_prefix(prefix)?
            .parse::<u32>()
            .ok()
            .filter(|&key| key <= max)
    };
    Some(match name {
        "BACK" => 8,
        "TAB" => 9,
        "LINEFEED" => 10,
        "CLEAR" => 12,
        "ENTER" | "RETURN" => 13,
        "SHIFTKEY" => 16,
        "CONTROLKEY" => 17,
        "MENU" => 18,
        "PAUSE" => 19,
        "CAPSLOCK" | "CAPITAL" => 20,
        "HANGULMODE" | "HANGUELMODE" | "KANAMODE" => 21,
        "JUNJAMODE" => 23,
        "FINALMODE" => 24,
        "KANJIMODE" | "HANJAMODE" => 25,
        "ESCAPE" | "ESC" => 27,
        "IMECONVERT" => 28,
        "IMENONCONVERT" => 29,
        "IMEACCEPT" | "IMEACEEPT" => 30,
        "IMEMODECHANGE" => 31,
        "SPACE" => 32,
        "PRIOR" | "PAGEUP" => 33,
        "PAGEDOWN" | "NEXT" => 34,
        "END" => 35,
        "HOME" => 36,
        "LEFT" => 37,
        "UP" => 38,
        "RIGHT" => 39,
        "DOWN" => 40,
        "SELECT" => 41,
        "PRINT" => 42,
        "EXECUTE" => 43,
        "SNAPSHOT" | "PRINTSCREEN" => 44,
        "INSERT" => 45,
        "DELETE" => 46,
        "HELP" => 47,
        "LWIN" => 91,
        "RWIN" => 92,
        "APPS" => 93,
        "SLEEP" => 95,
        "MULTIPLY" => 106,
        "ADD" => 107,
        "SEPARATOR" => 108,
        "SUBTRACT" => 109,
        "DECIMAL" => 110,
        "DIVIDE" => 111,
        "NUMLOCK" => 144,
        "SCROLL" => 145,
        "LSHIFTKEY" => 160,
        "RSHIFTKEY" => 161,
        "LCONTROLKEY" => 162,
        "RCONTROLKEY" => 163,
        "LMENU" => 164,
        "RMENU" => 165,
        "BROWSERBACK" => 166,
        "BROWSERFORWARD" => 167,
        "BROWSERREFRESH" => 168,
        "BROWSERSTOP" => 169,
        "BROWSERSEARCH" => 170,
        "BROWSERFAVORITES" => 171,
        "BROWSERHOME" => 172,
        "VOLUMEMUTE" => 173,
        "VOLUMEDOWN" => 174,
        "VOLUMEUP" => 175,
        "MEDIANEXTTRACK" => 176,
        "MEDIAPREVIOUSTRACK" => 177,
        "MEDIASTOP" => 178,
        "MEDIAPLAYPAUSE" => 179,
        "LAUNCHMAIL" => 180,
        "SELECTMEDIA" => 181,
        "LAUNCHAPPLICATION1" => 182,
        "LAUNCHAPPLICATION2" => 183,
        "OEMSEMICOLON" | "OEM1" => 186,
        "OEMPLUS" => 187,
        "OEMCOMMA" => 188,
        "OEMMINUS" => 189,
        "OEMPERIOD" => 190,
        "OEM2" | "OEMQUESTION" => 191,
        "OEM3" | "OEMTILDE" => 192,
        "OEM4" | "OEMOPENBRACKETS" => 219,
        "OEMPIPE" | "OEM5" => 220,
        "OEMCLOSEBRACKETS" | "OEM6" => 221,
        "OEMQUOTES" | "OEM7" => 222,
        "OEM8" => 223,
        "OEM102" | "OEMBACKSLASH" => 226,
        "PROCESSKEY" => 229,
        "PACKET" => 231,
        "ATTN" => 246,
        "CRSEL" => 247,
        "EXSEL" => 248,
        "ERASEEOF" => 249,
        "PLAY" => 250,
        "ZOOM" => 251,
        "NONAME" => 252,
        "PA1" => 253,
        "OEMCLEAR" => 254,
        _ if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() => {
            u32::from(name.as_bytes()[0])
        }
        _ if name.len() == 2 && name.starts_with('D') => 0x30 + numeric_key("D", 9)?,
        _ if name.starts_with('F') => 0x6f + numeric_key("F", 24).filter(|&key| key > 0)?,
        _ if name.starts_with("NUMPAD") => 0x60 + numeric_key("NUMPAD", 9)?,
        _ => name
            .parse::<u32>()
            .ok()
            .filter(|key| (8..=254).contains(key))?,
    })
}

pub fn app_icon() -> Result<HICON> {
    unsafe {
        let module = GetModuleHandleW(None)?;
        LoadIconW(Some(module.into()), PCWSTR(101 as _))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
    }
}
fn command(name: &str) -> Command {
    let mut command = Command::new(
        Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32")
            .join(name),
    );
    command.creation_flags(CREATE_NO_WINDOW.0);
    command
}
pub fn elevated() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

pub fn launch_as_admin(hwnd: Option<HWND>, exe: &Path, args: &str) -> Result<()> {
    let exe = HSTRING::from(exe.as_os_str());
    let args = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        hwnd: hwnd.unwrap_or_default(),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

pub fn relaunch_as_admin(hwnd: HWND) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let args = format!("--komet-after {} --settings", std::process::id());
    launch_as_admin(Some(hwnd), &exe, &args).is_ok()
}
pub fn power(action: crate::komet::ui::Action) -> Result<()> {
    use crate::komet::ui::Action::*;
    if action == Lock {
        return unsafe { LockWorkStation() };
    }
    let option = if action == Restart { "/r" } else { "/s" };
    command("shutdown.exe")
        .args([option, "/t", "0"])
        .spawn()
        .map(|_| ())
        .map_err(|_| windows::core::Error::from_thread())
}

static HOOK_TARGET: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const WIN_REPLAY: usize = 0x4E58_574E;
const MENU_MASK_KEY: u16 = 0xff;
#[derive(Default)]
struct WinTap {
    held: u8,
    chord: bool,
    last_tap: Option<u32>,
}
impl WinTap {
    fn is_solo_release(
        &mut self,
        key: &KBDLLHOOKSTRUCT,
        message: u32,
        modifiers_held: impl FnOnce() -> bool,
    ) -> bool {
        // Remapped Win keys can also be injected. Skip only our own replay.
        if key.flags.contains(LLKHF_INJECTED) && key.dwExtraInfo == WIN_REPLAY {
            return false;
        }
        let win = match key.vkCode {
            0x5b => 1,
            0x5c => 2,
            _ => 0,
        };
        let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
        if win == 0 {
            if down {
                self.last_tap = None;
                self.chord |= self.held != 0;
            }
        } else if down {
            if self.held == 0 {
                self.chord = modifiers_held();
            } else if self.held & win == 0 {
                self.chord = true;
            }
            if self.chord {
                self.last_tap = None;
            }
            self.held |= win;
        } else {
            let tap = self.held == win && !self.chord;
            self.held &= !win;
            return tap;
        }
        false
    }

    fn tap_message(&mut self, time: u32, double_click_ms: u32) -> u32 {
        if self.last_tap.take().is_some_and(|last| time.wrapping_sub(last) < double_click_ms) {
            return WIN_DOUBLE_TAP;
        }
        self.last_tap = Some(time);
        TOGGLE
    }
}
thread_local! { static WIN_HELD: std::cell::RefCell<WinTap> = std::cell::RefCell::new(WinTap::default()); }

pub struct KeyboardHook {
    id: u32,
    pub handles_mouse: bool,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl KeyboardHook {
    pub fn start(module: HINSTANCE) -> Option<Self> {
        let (ready, started) = std::sync::mpsc::sync_channel(1);
        let instance = module.0 as usize;
        let thread = std::thread::Builder::new()
            .name("Windows key hook".into())
            .spawn(move || unsafe {
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let Ok(hook) = SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(key_hook),
                    Some(HINSTANCE(instance as _)),
                    0,
                ) else {
                    return;
                };
                let mouse = SetWindowsHookExW(
                    WH_MOUSE_LL,
                    Some(mouse_hook),
                    Some(HINSTANCE(instance as _)),
                    0,
                )
                .ok();
                let _ = ready.send((GetCurrentThreadId(), mouse.is_some()));
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if let Some(mouse) = mouse {
                    let _ = UnhookWindowsHookEx(mouse);
                }
                let _ = UnhookWindowsHookEx(hook);
            })
            .ok()?;
        let (id, handles_mouse) = started.recv().ok()?;
        Some(Self {
            id,
            handles_mouse,
            thread: Some(thread),
        })
    }
}
impl Drop for KeyboardHook {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
pub fn hook_target(hwnd: HWND) {
    HOOK_TARGET.store(hwnd.0 as usize, std::sync::atomic::Ordering::Relaxed);
}
fn hook_hwnd() -> HWND {
    HWND(HOOK_TARGET.load(std::sync::atomic::Ordering::Relaxed) as _)
}
fn masked_release(vk: u16) -> [INPUT; 3] {
    let event = |vk, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                dwFlags: flags,
                dwExtraInfo: WIN_REPLAY,
                ..Default::default()
            },
        },
    };
    [
        event(MENU_MASK_KEY, KEYBD_EVENT_FLAGS(0)),
        event(MENU_MASK_KEY, KEYEVENTF_KEYUP),
        event(vk, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY),
    ]
}

pub unsafe extern "system" fn key_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let key = &*(l.0 as *const KBDLLHOOKSTRUCT);
            let modifiers_held = || {
                [VK_SHIFT, VK_CONTROL, VK_MENU]
                    .iter()
                    .any(|k| GetAsyncKeyState(k.0 as i32) < 0)
            };
            if WIN_HELD.with(|state| {
                state
                    .borrow_mut()
                    .is_solo_release(key, w.0 as u32, modifiers_held)
            }) {
                // Only a lone Win-up needs replacing. Queue the mask and release together
                // after Windows has seen Win-down. If insertion fails, let Win-up through.
                let keys = masked_release(key.vkCode as u16);
                if SendInput(&keys, size_of::<INPUT>() as i32) == keys.len() as u32 {
                    let message = WIN_HELD.with(|state| state.borrow_mut().tap_message(key.time, GetDoubleClickTime()));
                    post_hook_message(message, WPARAM(0), LPARAM(0));
                    return LRESULT(1);
                }
                WIN_HELD.with(|state| state.borrow_mut().last_tap = None);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
static WATCH_OUTSIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
thread_local! { static START_PRESSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub fn watch_outside(enabled: bool) {
    WATCH_OUTSIDE.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

pub fn post_hook_message(message: u32, w: WPARAM, l: LPARAM) {
    unsafe {
        let _ = PostMessageW(Some(hook_hwnd()), message, w, l);
    }
}

pub unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let message = w.0 as u32;
        if message == WM_LBUTTONUP && START_PRESSED.replace(false) {
            return LRESULT(1);
        }
        if matches!(
            message,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        ) {
            let point = unsafe { (*(l.0 as *const MSLLHOOKSTRUCT)).pt };
            if message == WM_LBUTTONDOWN
                && crate::komet::start_button::hit(point)
                && !fullscreen(unsafe { GetForegroundWindow() })
            {
                START_PRESSED.set(true);
                post_hook_message(TOGGLE, WPARAM(0), LPARAM(0));
                return LRESULT(1);
            }
            if WATCH_OUTSIDE.load(std::sync::atomic::Ordering::Relaxed) {
                post_hook_message(OUTSIDE, WPARAM(point.x as usize), LPARAM(point.y as isize));
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

pub fn ime_composing(hwnd: HWND) -> bool {
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_invalid() {
            return false;
        }
        let size = ImmGetCompositionStringW(context, GCS_COMPSTR, None, 0);
        let _ = ImmReleaseContext(hwnd, context);
        size > 0
    }
}
pub fn ime_text(hwnd: HWND) -> Vec<u16> {
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.is_invalid() {
            return Vec::new();
        }
        let size = ImmGetCompositionStringW(context, GCS_COMPSTR, None, 0);
        let mut text = vec![0; size.max(0) as usize / 2];
        if !text.is_empty() {
            ImmGetCompositionStringW(
                context,
                GCS_COMPSTR,
                Some(text.as_mut_ptr().cast()),
                size as u32,
            );
        }
        let _ = ImmReleaseContext(hwnd, context);
        text
    }
}
pub fn frame_interval(monitor: HMONITOR) -> Duration {
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool()
            && EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
            .as_bool()
            && mode.dmDisplayFrequency > 1
        {
            (Duration::from_secs(1) / mode.dmDisplayFrequency).max(Duration::from_nanos(1))
        } else {
            Duration::from_secs(1) / 60
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_replay_is_ignored_during_a_win_tap() {
        for vk in [VK_LWIN, VK_RWIN] {
            let mut tap = WinTap::default();
            let remapped = KBDLLHOOKSTRUCT {
                vkCode: vk.0.into(),
                flags: LLKHF_INJECTED,
                ..Default::default()
            };
            assert!(!tap.is_solo_release(&remapped, WM_KEYDOWN, || false));
            assert!(!tap.is_solo_release(&remapped, WM_KEYDOWN, || false)); // auto-repeat
            let replay = masked_release(vk.0).map(|input| unsafe { input.Anonymous.ki });
            assert_eq!(replay.map(|key| key.wVk.0), [MENU_MASK_KEY, MENU_MASK_KEY, vk.0]);
            assert_eq!(
                replay.map(|key| key.dwFlags),
                [
                    KEYBD_EVENT_FLAGS(0),
                    KEYEVENTF_KEYUP,
                    KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY,
                ]
            );
            for key in replay {
                let event = KBDLLHOOKSTRUCT {
                    vkCode: key.wVk.0.into(),
                    flags: LLKHF_INJECTED,
                    dwExtraInfo: key.dwExtraInfo,
                    ..Default::default()
                };
                let message = if key.dwFlags.contains(KEYEVENTF_KEYUP) {
                    WM_KEYUP
                } else {
                    WM_KEYDOWN
                };
                assert!(!tap.is_solo_release(&event, message, || false));
            }
            assert!(tap.is_solo_release(&remapped, WM_KEYUP, || false));
            assert!(!tap.is_solo_release(&remapped, WM_KEYUP, || false));
        }
    }

    #[test]
    fn the_second_win_tap_explicitly_opens_komet() {
        let mut tap = WinTap::default();
        assert_eq!(tap.tap_message(u32::MAX - 99, 500), TOGGLE);
        assert_eq!(tap.tap_message(100, 500), WIN_DOUBLE_TAP);
        assert_eq!(tap.tap_message(400, 500), TOGGLE);
        assert_eq!(tap.tap_message(900, 500), TOGGLE);
        let intervening = KBDLLHOOKSTRUCT { vkCode: VK_E.0.into(), ..Default::default() };
        assert!(!tap.is_solo_release(&intervening, WM_KEYDOWN, || false));
        assert_eq!(tap.tap_message(1100, 500), TOGGLE);
    }

    #[test]
    fn accepts_shortcuts_saved_by_the_windows_forms_launcher() {
        for (value, expected) in [
            ("Ctrl+OemQuestion", 191),
            ("Alt+D3", 51),
            ("Ctrl+F24", 135),
            ("Shift+PageUp", 33),
            ("Alt+65", 65),
            ("Ctrl+BrowserBack", 166),
            ("Win+Space", 32),
        ] {
            assert_eq!(shortcut(value).map(|(_, key)| key), Some(expected));
        }
        assert!(shortcut("Alt+F0").is_none());
        assert!(shortcut("Ctrl+1+2").is_none());
    }
    #[test]
    fn consumes_a_lone_release_and_leaves_windows_chords_alone() {
        for (key, other) in [(VK_LWIN, VK_RWIN), (VK_RWIN, VK_LWIN)] {
            let mut tap = WinTap::default();
            let mut send = |vk: VIRTUAL_KEY, message, modified| {
                let event = KBDLLHOOKSTRUCT {
                    vkCode: vk.0.into(),
                    flags: LLKHF_EXTENDED,
                    ..Default::default()
                };
                tap.is_solo_release(&event, message, || modified)
            };
            for chord in [VK_E, VK_R, VK_D, other] {
                assert!(!send(key, WM_KEYDOWN, false));
                assert!(!send(chord, WM_KEYDOWN, false));
                assert!(!send(chord, WM_KEYUP, false));
                assert!(!send(key, WM_KEYUP, false));
            }
            assert!(!send(key, WM_SYSKEYDOWN, true));
            assert!(!send(key, WM_SYSKEYUP, false));
            assert!(!send(key, WM_KEYDOWN, false));
            assert!(send(key, WM_KEYUP, false));
        }
    }
}
