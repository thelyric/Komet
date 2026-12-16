use std::{
    sync::{
        RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::PtInRect,
        System::{Com::*, Variant::VARIANT},
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::BSTR,
};

pub const CHANGED: u32 = WM_APP + 12;
static EVENT_PENDING: AtomicBool = AtomicBool::new(false);
static BUTTONS: RwLock<Vec<Button>> = RwLock::new(Vec::new());

struct Button {
    bar: usize,
    bounds: RECT,
}

pub struct Watch {
    requests: SyncSender<()>,
    events: Option<HWINEVENTHOOK>,
}

impl Watch {
    pub fn new() -> Option<Self> {
        let (requests, pending) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("Start button discovery".into())
            .spawn(move || unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    return;
                }
                if let Ok(automation) =
                    CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                {
                    while pending.recv().is_ok() {
                        let buttons = discover(&automation);
                        if let Ok(mut cache) = BUTTONS.write() {
                            *cache = buttons;
                        }
                    }
                }
                CoUninitialize();
            })
            .ok()?;
        let mut watch = Self {
            requests,
            events: None,
        };
        watch.reconnect();
        Some(watch)
    }

    pub fn reconnect(&mut self) {
        if let Some(events) = self.events.take() {
            unsafe {
                let _ = UnhookWinEvent(events);
            }
        }
        if let Ok(mut cache) = BUTTONS.write() {
            cache.clear();
        }
        if let Some(bar) = crate::taskbar::explorer::explorer_main_tray() {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(bar, Some(&mut pid));
            }
            if pid != 0 {
                let events = unsafe {
                    SetWinEventHook(
                        EVENT_OBJECT_CREATE,
                        EVENT_OBJECT_LOCATIONCHANGE,
                        None,
                        Some(shell_event),
                        pid,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    )
                };
                if !events.is_invalid() {
                    self.events = Some(events);
                }
            }
        }
        self.refresh();
    }

    pub fn refresh(&self) {
        EVENT_PENDING.store(false, Ordering::Relaxed);
        let _ = self.requests.try_send(());
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(events) = self.events.take() {
            unsafe {
                let _ = UnhookWinEvent(events);
            }
        }
    }
}

fn taskbar(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
    let name = &class[..len];
    name.iter().copied().eq("Shell_TrayWnd".encode_utf16())
        || name
            .iter()
            .copied()
            .eq("Shell_SecondaryTrayWnd".encode_utf16())
}

unsafe extern "system" fn shell_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if !matches!(
        event,
        EVENT_OBJECT_CREATE
            | EVENT_OBJECT_DESTROY
            | EVENT_OBJECT_SHOW
            | EVENT_OBJECT_HIDE
            | EVENT_OBJECT_REORDER
            | EVENT_OBJECT_LOCATIONCHANGE
    ) {
        return;
    }
    if hwnd.is_invalid() {
        return;
    }
    let bar = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if !taskbar(bar) {
        return;
    }
    let visibility_changed = matches!(
        event,
        EVENT_OBJECT_SHOW | EVENT_OBJECT_HIDE | EVENT_OBJECT_CREATE | EVENT_OBJECT_DESTROY
    ) && hwnd == bar;
    if !visibility_changed && !unsafe { IsWindowVisible(bar) }.as_bool() {
        return;
    }
    if !EVENT_PENDING.swap(true, Ordering::Relaxed) {
        if let Ok(mut cache) = BUTTONS.try_write() {
            cache.clear();
        }
        crate::komet::platform::post_hook_message(CHANGED, WPARAM(0), LPARAM(0));
    }
}

fn discover(automation: &IUIAutomation) -> Vec<Button> {
    let mut buttons = Vec::new();
    let id = VARIANT::from(BSTR::from("StartButton"));
    let Ok(start) =
        (unsafe { automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &id) })
    else {
        return buttons;
    };
    for bar in crate::taskbar::explorer::explorer_trays() {
        if !unsafe { IsWindowVisible(bar) }.as_bool() {
            continue;
        }
        let Ok(root) = (unsafe { automation.ElementFromHandle(bar) }) else {
            continue;
        };
        let Ok(element) = (unsafe { root.FindFirst(TreeScope_Descendants, &start) }) else {
            continue;
        };
        if let Ok(bounds) = unsafe { element.CurrentBoundingRectangle() }
            && bounds.left < bounds.right
            && bounds.top < bounds.bottom
        {
            buttons.push(Button {
                bar: bar.0 as usize,
                bounds,
            });
        }
    }
    buttons
}

pub fn hit(point: POINT) -> bool {
    let Ok(buttons) = BUTTONS.try_read() else {
        return false;
    };
    if !buttons
        .iter()
        .any(|button| unsafe { PtInRect(&button.bounds, point).as_bool() })
    {
        return false;
    }
    let bar = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    buttons.iter().any(|button| {
        bar.0 as usize == button.bar && unsafe { PtInRect(&button.bounds, point).as_bool() }
    })
}
