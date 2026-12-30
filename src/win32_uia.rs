//! Apartment-local UI Automation snapshots. Elements never cross a thread or
//! survive a backend operation. Tests can supply ordinary Rust pattern objects.
use crate::error::{KaxError, Result};
use std::rc::Rc;

pub const BUTTON: i32 = 50000;
pub const EDIT: i32 = 50004;
pub const LIST_ITEM: i32 = 50007;
pub const LIST: i32 = 50008;
pub const TAB_ITEM: i32 = 50019;
pub const TEXT: i32 = 50020;
pub const GROUP: i32 = 50026;
pub const WINDOW: i32 = 50032;
pub const PANE: i32 = 50033;

pub type Rect = (i32, i32, i32, i32);

pub struct Node {
    pub control: i32,
    pub name: String,
    pub class: String,
    pub automation_id: String,
    pub enabled: bool,
    pub offscreen: bool,
    /// Screen pixels, left/top/right/bottom.
    pub rect: Rect,
    pub element: Rc<dyn UiaElement>,
}

impl Node {
    pub fn is(&self, control: i32, class_prefix: &str) -> bool {
        self.control == control && self.class.starts_with(class_prefix)
    }
}

pub trait UiaApi: Send + Sync {
    fn root(&self, hwnd: usize) -> Result<Node>;
    fn descendants(&self, hwnd: usize) -> Result<Vec<Node>>;
}

fn unavailable() -> KaxError {
    KaxError::blocked("uia_pattern_unavailable")
}

pub trait UiaElement {
    fn invoke(&self) -> Result<()> {
        Err(unavailable())
    }
    fn value(&self) -> Result<String> {
        Err(unavailable())
    }
    fn set_value(&self, _text: &str) -> Result<()> {
        Err(unavailable())
    }
    fn toggled(&self) -> Result<bool> {
        Err(unavailable())
    }
    fn selected(&self) -> Result<bool> {
        Err(unavailable())
    }
    fn select(&self) -> Result<()> {
        Err(unavailable())
    }
    fn focus(&self) -> Result<()> {
        Err(unavailable())
    }
    fn focused(&self) -> Result<bool> {
        Err(unavailable())
    }
}

#[cfg(windows)]
pub use live::LiveUia;

#[cfg(windows)]
mod live {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use windows_sys::core::{BSTR, GUID};
    use windows_sys::Win32::Foundation::{SysAllocStringLen, SysFreeString, SysStringLen, RECT};
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows_sys::Win32::UI::Accessibility::*;

    type Raw = *mut c_void;
    const IID_AUTOMATION: GUID = GUID::from_u128(0x30cbe57d_d9d0_452a_ab13_7ac5ac4825ee);
    const IID_INVOKE: GUID = GUID::from_u128(0xfb377fbe_8ea6_46d5_9c73_6499642d3059);
    const IID_VALUE: GUID = GUID::from_u128(0xa94cd8b1_0844_4cd6_9d2d_640537ab39e9);
    const IID_TOGGLE: GUID = GUID::from_u128(0x94cf8058_9b8d_4ab9_8bfd_4cd0a33c8c70);
    const IID_SELECTION: GUID = GUID::from_u128(0xa8efa66a_0fda_421a_9194_38021f3578ea);

    fn check(hr: i32) -> Result<()> {
        if hr < 0 {
            Err(KaxError::blocked("uia_element_unavailable"))
        } else {
            Ok(())
        }
    }

    struct Apartment(bool);
    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() }
            }
        }
    }

    struct Str(BSTR);
    impl Drop for Str {
        fn drop(&mut self) {
            unsafe { SysFreeString(self.0) }
        }
    }

    // Each non-null COM reference holds its apartment until after Release.
    // Slots and typed property getters follow UIAutomationClient.h (IUnknown
    // occupies slots 0..=2). Typed getters avoid allocating VARIANTs.
    struct Com(Raw, Rc<Apartment>);
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                let release: unsafe extern "system" fn(Raw) -> u32 =
                    std::mem::transmute(self.slot(2));
                release(self.0);
            }
        }
    }

    impl Com {
        fn automation() -> Result<Self> {
            unsafe {
                let hr = CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
                let initialized = if hr == -2147417850i32 {
                    // RPC_E_CHANGED_MODE: thread already initialized COM (e.g. STA).
                    false
                } else {
                    check(hr)?;
                    true
                };
                let apt = Rc::new(Apartment(initialized));
                let mut p = null_mut();
                check(CoCreateInstance(
                    &CUIAutomation,
                    null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IID_AUTOMATION,
                    &mut p,
                ))?;
                if p.is_null() {
                    return Err(unavailable());
                }
                Ok(Self(p, apt))
            }
        }
        unsafe fn slot(&self, index: usize) -> Raw {
            *(*(self.0 as *const *const Raw)).add(index)
        }
        fn object(&self, f: impl FnOnce(*mut Raw) -> i32) -> Result<Self> {
            let mut ptr = null_mut();
            check(f(&mut ptr))?;
            if ptr.is_null() {
                return Err(unavailable());
            }
            Ok(Self(ptr, self.1.clone()))
        }
        unsafe fn get<T>(&self, index: usize, out: &mut T) -> Result<()> {
            let f: unsafe extern "system" fn(Raw, *mut T) -> i32 =
                std::mem::transmute(self.slot(index));
            check(f(self.0, out))
        }
        unsafe fn number(&self, index: usize) -> Result<i32> {
            let mut value = 0;
            self.get(index, &mut value)?;
            Ok(value)
        }
        unsafe fn string(&self, index: usize) -> Result<String> {
            let mut s = Str(std::ptr::null());
            self.get(index, &mut s.0)?;
            if s.0.is_null() {
                return Ok(String::new());
            }
            let units = std::slice::from_raw_parts(s.0, SysStringLen(s.0) as usize);
            String::from_utf16(units).map_err(|_| KaxError::blocked("uia_invalid_text"))
        }
        unsafe fn action(&self) -> Result<()> {
            let f: unsafe extern "system" fn(Raw) -> i32 = std::mem::transmute(self.slot(3));
            check(f(self.0))
        }
        fn pattern(&self, id: i32, iid: &GUID) -> Result<Self> {
            unsafe {
                // IUIAutomationElement::GetCurrentPatternAs
                let f: unsafe extern "system" fn(Raw, i32, *const GUID, *mut Raw) -> i32 =
                    std::mem::transmute(self.slot(14));
                self.object(|p| f(self.0, id, iid, p))
            }
        }
        fn root(&self, hwnd: usize) -> Result<Self> {
            unsafe {
                let f: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> i32 =
                    std::mem::transmute(self.slot(6));
                self.object(|p| f(self.0, hwnd as Raw, p))
            }
        }
        fn node(self, cached: bool) -> Result<Node> {
            // Current* and Cached* are consecutive, identically ordered groups.
            let base = if cached { 32 } else { 0 };
            unsafe {
                let mut r: RECT = std::mem::zeroed();
                self.get(base + 43, &mut r)?;
                Ok(Node {
                    control: self.number(base + 21)?,
                    name: self.string(base + 23)?,
                    class: self.string(base + 30)?,
                    automation_id: self.string(base + 29)?,
                    enabled: self.number(base + 28)? != 0,
                    offscreen: self.number(base + 38)? != 0,
                    rect: (r.left, r.top, r.right, r.bottom),
                    element: Rc::new(self),
                })
            }
        }
    }

    impl UiaElement for Com {
        fn invoke(&self) -> Result<()> {
            unsafe { self.pattern(UIA_InvokePatternId, &IID_INVOKE)?.action() }
        }
        fn value(&self) -> Result<String> {
            unsafe { self.pattern(UIA_ValuePatternId, &IID_VALUE)?.string(4) }
        }
        fn set_value(&self, text: &str) -> Result<()> {
            let pattern = self.pattern(UIA_ValuePatternId, &IID_VALUE)?;
            let units: Vec<_> = text.encode_utf16().collect();
            unsafe {
                let s = Str(SysAllocStringLen(
                    units.as_ptr(),
                    units.len().try_into().map_err(|_| unavailable())?,
                ));
                if s.0.is_null() {
                    return Err(unavailable());
                }
                let f: unsafe extern "system" fn(Raw, BSTR) -> i32 =
                    std::mem::transmute(pattern.slot(3));
                check(f(pattern.0, s.0))
            }
        }
        fn toggled(&self) -> Result<bool> {
            unsafe {
                Ok(self.pattern(UIA_TogglePatternId, &IID_TOGGLE)?.number(4)? == ToggleState_On)
            }
        }
        fn selected(&self) -> Result<bool> {
            unsafe {
                Ok(self
                    .pattern(UIA_SelectionItemPatternId, &IID_SELECTION)?
                    .number(6)?
                    != 0)
            }
        }
        fn select(&self) -> Result<()> {
            unsafe {
                self.pattern(UIA_SelectionItemPatternId, &IID_SELECTION)?
                    .action()
            }
        }
        fn focus(&self) -> Result<()> {
            unsafe { self.action() }
        }
        fn focused(&self) -> Result<bool> {
            unsafe { Ok(self.number(26)? != 0) }
        }
    }

    pub struct LiveUia;
    impl UiaApi for LiveUia {
        fn root(&self, hwnd: usize) -> Result<Node> {
            Com::automation()?.root(hwnd)?.node(false)
        }
        fn descendants(&self, hwnd: usize) -> Result<Vec<Node>> {
            let api = Com::automation()?;
            let root = api.root(hwnd)?;
            unsafe {
                // CreateCacheRequest, CreateTrueCondition, FindAllBuildCache.
                // Batch property reads in one provider round trip.
                let create: unsafe extern "system" fn(Raw, *mut Raw) -> i32 =
                    std::mem::transmute(api.slot(20));
                let cache = api.object(|p| create(api.0, p))?;
                let add: unsafe extern "system" fn(Raw, i32) -> i32 =
                    std::mem::transmute(cache.slot(3));
                for id in [
                    UIA_ControlTypePropertyId,
                    UIA_NamePropertyId,
                    UIA_ClassNamePropertyId,
                    UIA_AutomationIdPropertyId,
                    UIA_IsEnabledPropertyId,
                    UIA_IsOffscreenPropertyId,
                    UIA_BoundingRectanglePropertyId,
                ] {
                    check(add(cache.0, id))?;
                }
                let condition: unsafe extern "system" fn(Raw, *mut Raw) -> i32 =
                    std::mem::transmute(api.slot(21));
                let all = api.object(|p| condition(api.0, p))?;
                let find: unsafe extern "system" fn(Raw, i32, Raw, Raw, *mut Raw) -> i32 =
                    std::mem::transmute(root.slot(8));
                let array =
                    root.object(|p| find(root.0, TreeScope_Descendants, all.0, cache.0, p))?;
                let len = array.number(3)?;
                if !(0..=8192).contains(&len) {
                    return Err(KaxError::blocked("uia_tree_too_large"));
                }
                let at: unsafe extern "system" fn(Raw, i32, *mut Raw) -> i32 =
                    std::mem::transmute(array.slot(4));
                (0..len)
                    .map(|i| array.object(|p| at(array.0, i, p))?.node(true))
                    .collect()
            }
        }
    }
}
