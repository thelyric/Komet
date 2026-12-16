//! Native input for Komet's shortcut and portable folders, and the theme menu.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::{
    Controls::*, Input::KeyboardAndMouse::SetFocus, Shell::*, WindowsAndMessaging::*,
};
use windows::core::{HSTRING, Result, w};

use crate::komet::data::{ColorTheme, Config};
use crate::komet::window::{Settings, theme_label};
use crate::layout::RectF;

pub fn text_value(key: &str, config: &Config) -> String {
    if key == "shortcut" {
        config.shortcut.clone()
    } else {
        config
            .portable_paths
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("; ")
    }
}

pub fn edit(parent: HWND, rect: RectF, scale: f32, text: &str, message: u32) -> Result<HWND> {
    let px = |v: f32| (v * scale).round() as i32;
    unsafe {
        let module = GetModuleHandleW(None)?;
        let hwnd = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            w!("EDIT"),
            &HSTRING::from(text),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            px(rect.x),
            px(rect.y),
            px(rect.w),
            px(rect.h),
            Some(parent),
            None,
            Some(module.into()),
            None,
        )?;
        if !SetWindowSubclass(hwnd, Some(edit_proc), 1, message as usize).as_bool() {
            let error = windows::core::Error::from_thread();
            let _ = DestroyWindow(hwnd);
            return Err(error);
        }
        SendMessageW(
            hwnd,
            WM_SETFONT,
            Some(WPARAM(
                windows::Win32::Graphics::Gdi::GetStockObject(
                    windows::Win32::Graphics::Gdi::DEFAULT_GUI_FONT,
                )
                .0 as usize,
            )),
            Some(LPARAM(1)),
        );
        SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        let _ = SetFocus(Some(hwnd));
        Ok(hwnd)
    }
}

unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    message: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_CHAR && matches!(w.0, 13 | 27) {
            if let Ok(parent) = GetParent(hwnd) {
                let _ = PostMessageW(
                    Some(parent),
                    message as u32,
                    WPARAM(usize::from(w.0 == 13)),
                    LPARAM(hwnd.0 as _),
                );
            }
            return LRESULT(0);
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

pub fn read_edit(hwnd: HWND) -> String {
    unsafe {
        let mut text = vec![0; GetWindowTextLengthW(hwnd).max(0) as usize + 1];
        let len = GetWindowTextW(hwnd, &mut text).max(0) as usize;
        String::from_utf16_lossy(&text[..len])
    }
}

pub fn pick_theme(hwnd: HWND, settings: &Settings) -> Option<ColorTheme> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (index, color) in ColorTheme::ALL.into_iter().enumerate() {
            let flags = MF_STRING
                | if color == settings.appearance.color_theme {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            let label = HSTRING::from(theme_label(&settings.config, color));
            let _ = AppendMenuW(menu, flags, index + 1, &label);
        }
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        (choice.0 as usize)
            .checked_sub(1)
            .and_then(|i| ColorTheme::ALL.get(i))
            .copied()
    }
}
