#![windows_subsystem = "windows"]
// Modules are wired up task by task; remove this allow in Task 17.
#![allow(dead_code)]

#[macro_use]
mod i18n;
mod ai;
mod app;
mod autostart;
mod calendar;
mod clipboard;
mod controls;
mod notes;
mod notifications;
mod config;
mod events;
mod kept;
mod komet;
mod layout;
mod log;
mod monitors;
mod music;
mod net;
mod panels;
mod settings;
mod shelf;
mod setup;
mod store;
mod support;
mod taskbar;
mod popups;
mod presence;
mod preview;
mod render;
mod screentime;
mod search;
mod taskmgr;
mod todo;
mod tools;
mod ui;
mod update;
mod wallpaper;
mod widgets;
mod window;

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED, GetLastError, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateMutexExW, PROCESS_SYNCHRONIZE};
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, FindWindowW, GetWindowThreadProcessId, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT, TranslateMessage, WM_QUIT};
use windows::System::DispatcherQueueController;
use windows::core::{Result, w};

fn main() {
    if let Err(e) = run() {
        log::debug(&format!("fatal: {e}"));
        std::process::exit(1);
    }
}

/// What windows with glass need on their thread. Keep it while they are there.
pub fn ui_thread() -> Result<DispatcherQueueController> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        // Drag-out of clipboard items needs OLE on the UI thread.
        windows::Win32::System::Ole::OleInitialize(None)?;
        // The compositor needs a DispatcherQueue on this (UI) thread.
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })
    }
}

fn run() -> Result<()> {
    // `pixelperch.exe --settings` opens the Settings window.
    let args: Vec<String> = std::env::args().collect();
    // `pixelperch.exe --watchdog <pid>` restores Windows' taskbar if that
    // process dies while it is hidden. Not a second instance of the app.
    if let Some(pid) = taskbar::watchdog::watchdog_pid(&args) {
        taskbar::watchdog::run(pid);
        return Ok(());
    }
    let predecessor = args.windows(2).find(|a| a[0] == "--komet-after")
        .and_then(|a| a[1].parse::<u32>().ok()).filter(|&pid| pid != 0);
    if let Some(pid) = predecessor
        && !komet::window::wait_for_predecessor(pid)?
    {
        return Ok(());
    }
    // The words' language, for the setup window too.
    i18n::apply(&app::load_startup_config().0.general.language);
    // Installing, updating, removing.
    let exe = std::env::current_exe().unwrap_or_default();
    if let Some(job) = setup::job(&exe, &args[1.min(args.len())..]) {
        std::process::exit(setup::run(job));
    }
    let (show, show_arg) = if args.iter().any(|a| a == "--komet") {
        (events::WM_APP_OPEN_KOMET, " --komet")
    } else if args.iter().any(|a| a == "--settings") {
        (events::WM_APP_SETTINGS, " --settings")
    } else {
        (0, "")
    };
    let from_komet_startup = args.iter().any(|a| a == komet::startup::ARGUMENT);
    unsafe {
        let name = w!("Local\\PixelPerch.Personal.SingleInstance");
        // The handle keeps the name alive. Only synchronize access is needed,
        // so a regular launch can find an instance running as administrator.
        let mut mutex = CreateMutexExW(None, name, 0, PROCESS_SYNCHRONIZE.0)?;
        let mut duplicate = GetLastError() == ERROR_ALREADY_EXISTS;
        if duplicate && from_komet_startup && komet::window::wants_elevated_startup()
            && let Ok(existing) = FindWindowW(window::overlay::CLASS_NAME, None)
        {
            // The elevated logon task can arrive after PixelPerch's regular Run entry.
            let mut pid = 0;
            GetWindowThreadProcessId(existing, Some(&mut pid));
            if pid != 0 {
                let _ = PostMessageW(Some(existing), events::WM_APP_SHOW, WPARAM(4), LPARAM(0));
                let _ = CloseHandle(mutex);
                if !komet::window::wait_for_predecessor(pid)? {
                    return Ok(());
                }
                mutex = CreateMutexExW(None, name, 0, PROCESS_SYNCHRONIZE.0)?;
                duplicate = GetLastError() == ERROR_ALREADY_EXISTS;
            }
        }
        if duplicate {
            let _ = CloseHandle(mutex);
            if let Ok(existing) = FindWindowW(window::overlay::CLASS_NAME, None) {
                let (message, action) = if from_komet_startup {
                    (events::WM_APP_SHOW, 3)
                } else if show != 0 {
                    (show, 0)
                } else {
                    (events::WM_APP_RESUME, 0)
                };
                let _ = PostMessageW(Some(existing), message, WPARAM(action), LPARAM(0));
            }
            return Ok(());
        }

        if !store::STORE && !komet::elevated() && komet::data::Appearance::load(&komet::data::root()).run_as_admin {
            if predecessor.is_some() {
                return Err(ERROR_ELEVATION_REQUIRED.to_hresult().into());
            }
            // The elevated child waits for this launcher to release the mutex.
            let startup_arg = if from_komet_startup { " --komet-startup" } else { "" };
            let params = format!("--komet-after {}{show_arg}{startup_arg}", std::process::id());
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let launched = komet::launch_as_admin(None, &exe, &params);
            CoUninitialize();
            let _ = CloseHandle(mutex);
            return match launched {
                Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(()),
                result => result,
            };
        }

        // A run that ended without restoring Windows' taskbar left a marker.
        // With the dock on, it takes over the taskbar as it is, still hidden.
        let (cfg, cfg_err) = app::load_startup_config();
        if !taskbar::takes_over(&cfg.taskbar) {
            taskbar::explorer::recover_at_startup();
        }
        store::come_back_after_updates();
        let _queue = ui_thread()?;

        let hwnd = window::overlay::create()?;
        let (tx, rx) = events::EventSender::new(hwnd);
        if let Some(e) = cfg_err {
            log::debug(&e.to_string());
        }
        let komet = cfg.komet.clone();
        let app = app::App::new(cfg, tx, rx, mutex)?;
        window::overlay::attach(hwnd, Box::new(app));
        komet::window::attach(hwnd, komet, from_komet_startup || (predecessor.is_some() && show == events::WM_APP_SETTINGS));
        if show != 0 {
            let _ = PostMessageW(Some(hwnd), show, WPARAM(0), LPARAM(0));
        }

        let mut msg = MSG::default();
        'messages: loop {
            let timer = komet::window::frame_timer();
            let result = MsgWaitForMultipleObjectsEx(timer.as_ref().map(std::slice::from_ref), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            if result == windows::Win32::Foundation::WAIT_FAILED {
                let error = windows::core::Error::from_thread();
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                komet::window::shutdown();
                return Err(error);
            }
            if timer.is_some() && result == windows::Win32::Foundation::WAIT_OBJECT_0 {
                komet::window::paint_frame();
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'messages;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        komet::window::shutdown();
        Ok(())
    }
}
