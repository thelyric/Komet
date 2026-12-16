use std::sync::{
    RwLock,
    atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, E_NOTIMPL, HWND, LPARAM, LRESULT, WPARAM},
        System::{Com::*, Variant::VARIANT},
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::{BSTR, Error, GUID, HSTRING, Interface, PCWSTR, Result, implement},
};

pub const INVOKE: u32 = WM_APP + 8;
pub const SELECT: u32 = WM_APP + 9;
pub const VALUE: u32 = WM_APP + 10;

#[derive(Clone)]
pub struct Node {
    pub name: String,
    pub value: Option<String>,
    pub role: u32,
    pub state: u32,
    pub bounds: [i32; 4],
}
#[derive(Clone)]
pub struct Snapshot {
    pub nodes: Vec<Node>,
    pub focus: Option<i32>,
    pub selected: Option<i32>,
    pub default_action: &'static str,
}
// Accessibility clients can query the COM object on a different thread.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static SNAPSHOT: RwLock<Option<Snapshot>> = RwLock::new(None);

pub fn refresh(hwnd: HWND) {
    if ACTIVE.load(Ordering::Relaxed)
        && let Some(value) = crate::komet::window::accessible_snapshot(hwnd)
    {
        if let Ok(mut current) = SNAPSHOT.write() {
            *current = Some(value);
        }
    }
}
impl Snapshot {
    fn element(&self, id: i32) -> Result<&Node> {
        self.nodes
            .get(id as usize)
            .ok_or_else(|| Error::from_hresult(E_INVALIDARG))
    }
}

#[implement(IAccessible)]
struct Accessible {
    hwnd: usize,
}
impl Accessible_Impl {
    fn data(&self) -> Result<Snapshot> {
        SNAPSHOT
            .read()
            .ok()
            .and_then(|value| value.clone())
            .ok_or_else(|| Error::from_hresult(E_INVALIDARG))
    }
    fn post(&self, message: u32, id: i32, value: usize) -> Result<()> {
        let _ = self.data()?.element(id)?;
        unsafe {
            PostMessageW(
                Some(HWND(self.hwnd as _)),
                message,
                WPARAM(value),
                LPARAM(id as isize),
            )
        }
    }
}
fn unavailable<T>() -> Result<T> {
    Err(Error::from_hresult(E_NOTIMPL))
}
fn child(v: &VARIANT) -> Result<i32> {
    i32::try_from(v)
}

impl IDispatch_Impl for Accessible_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        unavailable()
    }
    fn GetIDsOfNames(
        &self,
        _: *const GUID,
        _: *const PCWSTR,
        _: u32,
        _: u32,
        _: *mut i32,
    ) -> Result<()> {
        unavailable()
    }
    fn Invoke(
        &self,
        _: i32,
        _: *const GUID,
        _: u32,
        _: DISPATCH_FLAGS,
        _: *const DISPPARAMS,
        _: *mut VARIANT,
        _: *mut EXCEPINFO,
        _: *mut u32,
    ) -> Result<()> {
        unavailable()
    }
}

impl IAccessible_Impl for Accessible_Impl {
    fn accParent(&self) -> Result<IDispatch> {
        unsafe {
            let mut value = std::ptr::null_mut();
            AccessibleObjectFromWindow(
                HWND(self.hwnd as _),
                OBJID_WINDOW.0 as u32,
                &IDispatch::IID,
                &mut value,
            )?;
            if value.is_null() {
                return unavailable();
            }
            Ok(IDispatch::from_raw(value))
        }
    }
    fn accChildCount(&self) -> Result<i32> {
        Ok(self.data()?.nodes.len() as i32 - 1)
    }
    fn get_accChild(&self, _: &VARIANT) -> Result<IDispatch> {
        unavailable()
    }
    fn get_accName(&self, id: &VARIANT) -> Result<BSTR> {
        Ok(BSTR::from(self.data()?.element(child(id)?)?.name.as_str()))
    }
    fn get_accValue(&self, id: &VARIANT) -> Result<BSTR> {
        let data = self.data()?;
        Ok(BSTR::from(
            data.element(child(id)?)?
                .value
                .as_deref()
                .unwrap_or_default(),
        ))
    }
    fn get_accDescription(&self, _: &VARIANT) -> Result<BSTR> {
        unavailable()
    }
    fn get_accRole(&self, id: &VARIANT) -> Result<VARIANT> {
        Ok(VARIANT::from(self.data()?.element(child(id)?)?.role as i32))
    }
    fn get_accState(&self, id: &VARIANT) -> Result<VARIANT> {
        Ok(VARIANT::from(
            self.data()?.element(child(id)?)?.state as i32,
        ))
    }
    fn get_accHelp(&self, _: &VARIANT) -> Result<BSTR> {
        unavailable()
    }
    fn get_accHelpTopic(&self, _: *mut BSTR, _: &VARIANT) -> Result<i32> {
        unavailable()
    }
    fn get_accKeyboardShortcut(&self, _: &VARIANT) -> Result<BSTR> {
        unavailable()
    }
    fn accFocus(&self) -> Result<VARIANT> {
        Ok(self.data()?.focus.map(VARIANT::from).unwrap_or_default())
    }
    fn accSelection(&self) -> Result<VARIANT> {
        Ok(self.data()?.selected.map(VARIANT::from).unwrap_or_default())
    }
    fn get_accDefaultAction(&self, id: &VARIANT) -> Result<BSTR> {
        let data = self.data()?;
        let role = data.element(child(id)?)?.role;
        if matches!(
            role,
            ROLE_SYSTEM_PUSHBUTTON | ROLE_SYSTEM_CHECKBUTTON | ROLE_SYSTEM_LISTITEM
        ) {
            return Ok(BSTR::from(data.default_action));
        }
        unavailable()
    }
    fn accSelect(&self, _: i32, id: &VARIANT) -> Result<()> {
        self.post(SELECT, child(id)?, 0)
    }
    fn accLocation(
        &self,
        left: *mut i32,
        top: *mut i32,
        width: *mut i32,
        height: *mut i32,
        id: &VARIANT,
    ) -> Result<()> {
        if left.is_null() || top.is_null() || width.is_null() || height.is_null() {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        let [x, y, w, h] = self.data()?.element(child(id)?)?.bounds;
        unsafe {
            left.write(x);
            top.write(y);
            width.write(w);
            height.write(h);
        }
        Ok(())
    }
    fn accNavigate(&self, direction: i32, id: &VARIANT) -> Result<VARIANT> {
        let data = self.data()?;
        let source = child(id)?;
        let next = match direction as u32 {
            NAVDIR_FIRSTCHILD => 1,
            NAVDIR_LASTCHILD => data.nodes.len() as i32 - 1,
            NAVDIR_NEXT => source + 1,
            NAVDIR_PREVIOUS => source - 1,
            _ => return unavailable(),
        };
        Ok(if next > 0 && (next as usize) < data.nodes.len() {
            VARIANT::from(next)
        } else {
            VARIANT::default()
        })
    }
    fn accHitTest(&self, x: i32, y: i32) -> Result<VARIANT> {
        let data = self.data()?;
        let hit = data.nodes.iter().rposition(|node| {
            let [a, b, w, h] = node.bounds;
            x >= a && x < a + w && y >= b && y < b + h
        });
        Ok(hit.map(|id| VARIANT::from(id as i32)).unwrap_or_default())
    }
    fn accDoDefaultAction(&self, id: &VARIANT) -> Result<()> {
        self.post(INVOKE, child(id)?, 0)
    }
    fn put_accName(&self, _: &VARIANT, _: &BSTR) -> Result<()> {
        unavailable()
    }
    fn put_accValue(&self, id: &VARIANT, value: &BSTR) -> Result<()> {
        let id = child(id)?;
        let data = self.data()?;
        match data.element(id)?.role {
            ROLE_SYSTEM_SLIDER => {
                let value = String::from_utf16_lossy(value)
                    .trim_end_matches('%')
                    .parse::<u32>()
                    .map_err(|_| Error::from_hresult(E_INVALIDARG))?;
                self.post(VALUE, id, value as usize)
            }
            ROLE_SYSTEM_TEXT => {
                let text = HSTRING::from_wide(value);
                unsafe {
                    let edit = FindWindowExW(
                        Some(HWND(self.hwnd as _)),
                        None,
                        windows::core::w!("EDIT"),
                        None,
                    )?;
                    SetWindowTextW(edit, &text)
                }
            }
            _ => unavailable(),
        }
    }
}

pub fn window_object(hwnd: HWND, wparam: WPARAM) -> LRESULT {
    ACTIVE.store(true, Ordering::Relaxed);
    refresh(hwnd);
    let accessible: IAccessible = Accessible {
        hwnd: hwnd.0 as usize,
    }
    .into();
    unsafe { LresultFromObject(&IAccessible::IID, wparam, &accessible) }
}
