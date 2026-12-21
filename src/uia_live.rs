//! Live UI Automation client for the Qt6 KakaoTalk build. It calls `UIAutomationCore` through
//! its COM vtables with `windows-sys` only, as `win32_ocr` does for WinRT, so the crate keeps
//! no COM binding dependency.
//!
//! Vtable slots are the method positions in the `*Vtbl` structs of the Windows SDK header
//! `UIAutomationClient.h` (10.0.26100.0), counted from 0 with the three `IUnknown` methods.

#![cfg(target_os = "windows")]

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::Arc;
use std::time::Duration;

use windows_sys::core::{BSTR, GUID, HRESULT};
use windows_sys::Win32::Foundation::{SysAllocStringLen, SysFreeString, SysStringLen, RECT};
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};

use crate::error::{KaxError, Result};
use crate::uia_api::{control_type, qt_processes, UiaApi, UiaNode, UiaRect, WindowState};
use crate::win32_api::Win32Api;
use crate::win32_live::Win32Live;

/// `CLSID_CUIAutomation`.
const CLSID_CUIAUTOMATION: GUID = GUID::from_u128(0xff48dba4_60ef_4201_aa87_54103eef594e);
/// `IID_IUIAutomation`.
const IID_IUIAUTOMATION: GUID = GUID::from_u128(0x30cbe57d_d9d0_452a_ab13_7ac5ac4825ee);
/// `IID_IUIAutomationWindowPattern`.
const IID_IUIAUTOMATION_WINDOW_PATTERN: GUID =
    GUID::from_u128(0x0faef453_9208_43ef_bbb2_3b485177864f);
/// `UIA_WindowPatternId`.
const UIA_WINDOW_PATTERN_ID: i32 = 10009;
/// `IID_IUIAutomationValuePattern`.
const IID_IUIAUTOMATION_VALUE_PATTERN: GUID =
    GUID::from_u128(0xa94cd8b1_0844_4cd6_9d2d_640537ab39e9);
/// `UIA_ValuePatternId`.
const UIA_VALUE_PATTERN_ID: i32 = 10002;
/// `IID_IUIAutomationInvokePattern`.
const IID_IUIAUTOMATION_INVOKE_PATTERN: GUID =
    GUID::from_u128(0xfb377fbe_8ea6_46d5_9c73_6499642d3059);
/// `UIA_InvokePatternId`.
const UIA_INVOKE_PATTERN_ID: i32 = 10000;

/// `IUnknown::Release`.
const SLOT_RELEASE: usize = 2;
/// `IUIAutomation::GetRootElement`.
const SLOT_GET_ROOT_ELEMENT: usize = 5;
/// `IUIAutomation::ElementFromHandle`.
const SLOT_ELEMENT_FROM_HANDLE: usize = 6;
/// `IUIAutomation::get_RawViewWalker`.
const SLOT_RAW_VIEW_WALKER: usize = 16;
/// `IUIAutomationTreeWalker::GetFirstChildElement`.
const SLOT_FIRST_CHILD: usize = 4;
/// `IUIAutomationTreeWalker::GetNextSiblingElement`.
const SLOT_NEXT_SIBLING: usize = 6;
/// `IUIAutomationElement::GetCurrentPatternAs`.
const SLOT_GET_CURRENT_PATTERN_AS: usize = 14;
/// `IUIAutomationElement::get_CurrentProcessId`.
const SLOT_PROCESS_ID: usize = 20;
/// `IUIAutomationElement::get_CurrentControlType`.
const SLOT_CONTROL_TYPE: usize = 21;
/// `IUIAutomationElement::get_CurrentName`.
const SLOT_NAME: usize = 23;
/// `IUIAutomationElement::get_CurrentIsEnabled`.
const SLOT_IS_ENABLED: usize = 28;
/// `IUIAutomationElement::get_CurrentClassName`.
const SLOT_CLASS_NAME: usize = 30;
/// `IUIAutomationElement::get_CurrentNativeWindowHandle`.
const SLOT_NATIVE_WINDOW_HANDLE: usize = 36;
/// `IUIAutomationElement::get_CurrentBoundingRectangle`.
const SLOT_BOUNDING_RECTANGLE: usize = 43;
/// `IUIAutomationWindowPattern::get_CurrentWindowVisualState`.
const SLOT_WINDOW_VISUAL_STATE: usize = 10;
/// `IUIAutomationWindowPattern::Close`.
const SLOT_WINDOW_CLOSE: usize = 3;
/// `IUIAutomationValuePattern::SetValue`.
const SLOT_VALUE_SET_VALUE: usize = 3;
/// `IUIAutomationValuePattern::get_CurrentValue`.
const SLOT_VALUE_CURRENT_VALUE: usize = 4;
/// `IUIAutomationInvokePattern::Invoke`.
const SLOT_INVOKE: usize = 3;

/// `WM_MOUSEMOVE`, `WM_LBUTTONDOWN`, `WM_LBUTTONUP`, `WM_LBUTTONDBLCLK`, `WM_MOUSEWHEEL`.
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_MOUSEWHEEL: u32 = 0x020A;
/// `MK_LBUTTON`, the button state of a left press.
const MK_LBUTTON: usize = 0x0001;
/// `WHEEL_DELTA`, one wheel notch.
const WHEEL_DELTA: i32 = 120;
/// Pause after the posted mouse move, so Qt Quick updates which row is under the pointer
/// before the press arrives. In the survey a double-click without a preceding move opened
/// nothing; 120 ms after the move it opened the room.
const HOVER_SETTLE: Duration = Duration::from_millis(120);
/// Pause between the first click and the double-click message, well inside the 500 ms
/// double-click time Windows reported on the survey host.
const DOUBLE_CLICK_GAP: Duration = Duration::from_millis(60);
/// Pause between posted wheel notches, so Qt applies each one before the next arrives.
const WHEEL_NOTCH_GAP: Duration = Duration::from_millis(60);

/// Upper bound on the elements one [`UiaApi::tree`] call reads. The surveyed windows have
/// well under 200 elements; the bound only stops a runaway walk.
const MAX_TREE_NODES: usize = 10_000;

type GetPtrFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
type PtrArgFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
type GetI32Fn = unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT;
type GetBstrFn = unsafe extern "system" fn(*mut c_void, *mut BSTR) -> HRESULT;
type GetRectFn = unsafe extern "system" fn(*mut c_void, *mut RECT) -> HRESULT;
type PatternAsFn =
    unsafe extern "system" fn(*mut c_void, i32, *const GUID, *mut *mut c_void) -> HRESULT;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type NoArgFn = unsafe extern "system" fn(*mut c_void) -> HRESULT;
type BstrArgFn = unsafe extern "system" fn(*mut c_void, BSTR) -> HRESULT;

fn element_gone() -> KaxError {
    KaxError::blocked("uia_element_unavailable")
}

/// An owned COM interface pointer, released on drop.
struct ComPtr(*mut c_void);

impl ComPtr {
    /// Wraps a pointer a COM call returned, or `None` for a null pointer.
    fn from_raw(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then(|| Self(raw))
    }

    /// The function pointer in vtable slot `index`.
    ///
    /// # Safety
    ///
    /// `self.0` must point to a live COM object whose vtable has more than `index` slots, and
    /// `F` must be the signature of that slot.
    unsafe fn slot<F: Copy>(&self, index: usize) -> F {
        let vtbl = *(self.0 as *const *const *const c_void);
        let entry = *vtbl.add(index);
        std::mem::transmute_copy(&entry)
    }

    /// Calls a method that returns one interface pointer, such as `GetRootElement`.
    fn get_ptr(&self, index: usize) -> Result<Option<ComPtr>> {
        let mut out = null_mut();
        let hr = unsafe { self.slot::<GetPtrFn>(index)(self.0, &mut out) };
        if hr < 0 {
            return Err(element_gone());
        }
        Ok(ComPtr::from_raw(out))
    }

    /// Calls a method that takes one pointer argument and returns one interface pointer, such
    /// as `ElementFromHandle` or `GetFirstChildElement`.
    fn ptr_arg(&self, index: usize, arg: *mut c_void) -> Result<Option<ComPtr>> {
        let mut out = null_mut();
        let hr = unsafe { self.slot::<PtrArgFn>(index)(self.0, arg, &mut out) };
        if hr < 0 {
            return Err(element_gone());
        }
        Ok(ComPtr::from_raw(out))
    }

    fn get_i32(&self, index: usize) -> Result<i32> {
        let mut out = 0i32;
        let hr = unsafe { self.slot::<GetI32Fn>(index)(self.0, &mut out) };
        if hr < 0 {
            return Err(element_gone());
        }
        Ok(out)
    }

    fn get_bstr(&self, index: usize) -> Result<String> {
        let mut out: BSTR = std::ptr::null();
        let hr = unsafe { self.slot::<GetBstrFn>(index)(self.0, &mut out) };
        if hr < 0 {
            return Err(element_gone());
        }
        if out.is_null() {
            return Ok(String::new());
        }
        let text = unsafe {
            let len = SysStringLen(out) as usize;
            let value = String::from_utf16_lossy(std::slice::from_raw_parts(out, len));
            SysFreeString(out);
            value
        };
        Ok(text)
    }

    fn get_rect(&self, index: usize) -> Result<UiaRect> {
        let mut out = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let hr = unsafe { self.slot::<GetRectFn>(index)(self.0, &mut out) };
        if hr < 0 {
            return Err(element_gone());
        }
        Ok(UiaRect {
            left: out.left,
            top: out.top,
            right: out.right,
            bottom: out.bottom,
        })
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        unsafe {
            self.slot::<ReleaseFn>(SLOT_RELEASE)(self.0);
        }
    }
}

/// COM initialisation for the calling thread, undone on drop when this scope did it.
struct ComScope {
    owned: bool,
}

impl ComScope {
    fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) };
        // S_OK and S_FALSE both need a matching CoUninitialize. A failure such as
        // RPC_E_CHANGED_MODE means the thread already has COM in another mode, which UIA's
        // client objects also work with.
        Self { owned: hr >= 0 }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.owned {
            unsafe { CoUninitialize() };
        }
    }
}

/// One UIA client: the `IUIAutomation` object and its raw view walker. Fields drop in order,
/// so the COM objects are released before the thread's COM scope ends.
struct Session {
    automation: ComPtr,
    walker: ComPtr,
    _scope: ComScope,
}

impl Session {
    fn open() -> Result<Self> {
        let scope = ComScope::enter();
        let mut raw = null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_CUIAUTOMATION,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IUIAUTOMATION,
                &mut raw,
            )
        };
        let automation = match ComPtr::from_raw(raw) {
            Some(a) if hr >= 0 => a,
            _ => return Err(KaxError::blocked("uia_unavailable")),
        };
        let walker = automation
            .get_ptr(SLOT_RAW_VIEW_WALKER)
            .ok()
            .flatten()
            .ok_or_else(|| KaxError::blocked("uia_unavailable"))?;
        Ok(Self {
            automation,
            walker,
            _scope: scope,
        })
    }

    fn element(&self, hwnd: usize) -> Result<ComPtr> {
        self.automation
            .ptr_arg(SLOT_ELEMENT_FROM_HANDLE, hwnd as *mut c_void)?
            .ok_or_else(element_gone)
    }

    fn first_child(&self, element: &ComPtr) -> Result<Option<ComPtr>> {
        self.walker.ptr_arg(SLOT_FIRST_CHILD, element.0)
    }

    fn next_sibling(&self, element: &ComPtr) -> Result<Option<ComPtr>> {
        self.walker.ptr_arg(SLOT_NEXT_SIBLING, element.0)
    }

    /// The pattern `id` of `element` as interface `iid`, or `None` when it has none.
    fn pattern(&self, element: &ComPtr, id: i32, iid: &GUID) -> Result<Option<ComPtr>> {
        let mut raw = null_mut();
        let hr = unsafe {
            element.slot::<PatternAsFn>(SLOT_GET_CURRENT_PATTERN_AS)(element.0, id, iid, &mut raw)
        };
        if hr < 0 {
            return Err(element_gone());
        }
        Ok(ComPtr::from_raw(raw))
    }

    fn window_pattern(&self, hwnd: usize) -> Result<ComPtr> {
        let element = self.element(hwnd)?;
        self.pattern(
            &element,
            UIA_WINDOW_PATTERN_ID,
            &IID_IUIAUTOMATION_WINDOW_PATTERN,
        )?
        .ok_or_else(element_gone)
    }

    fn node(&self, element: &ComPtr) -> Result<UiaNode> {
        let hwnd = {
            let mut out = null_mut();
            let hr =
                unsafe { element.slot::<GetPtrFn>(SLOT_NATIVE_WINDOW_HANDLE)(element.0, &mut out) };
            if hr < 0 {
                return Err(element_gone());
            }
            out as usize
        };
        let control_type = element.get_i32(SLOT_CONTROL_TYPE)?;
        let value = if control_type == control_type::EDIT {
            match self.pattern(
                element,
                UIA_VALUE_PATTERN_ID,
                &IID_IUIAUTOMATION_VALUE_PATTERN,
            )? {
                Some(pattern) => Some(pattern.get_bstr(SLOT_VALUE_CURRENT_VALUE)?),
                None => None,
            }
        } else {
            None
        };
        Ok(UiaNode {
            control_type,
            class_name: element.get_bstr(SLOT_CLASS_NAME)?,
            name: element.get_bstr(SLOT_NAME)?,
            rect: element.get_rect(SLOT_BOUNDING_RECTANGLE)?,
            enabled: element.get_i32(SLOT_IS_ENABLED)? != 0,
            hwnd,
            value,
            children: Vec::new(),
        })
    }

    fn walk(&self, element: &ComPtr, depth: usize, budget: &mut usize) -> Result<UiaNode> {
        if *budget == 0 {
            return Err(KaxError::runtime(
                "RuntimeError",
                format!("UIA tree has more than {MAX_TREE_NODES} elements"),
            ));
        }
        *budget -= 1;
        let mut node = self.node(element)?;
        if depth > 0 {
            let mut child = self.first_child(element)?;
            while let Some(current) = child {
                node.children.push(self.walk(&current, depth - 1, budget)?);
                child = self.next_sibling(&current)?;
            }
        }
        Ok(node)
    }

    /// Collects every element of `element`'s tree, read `depth` levels down, for which
    /// `target` holds on the element without its children.
    fn collect(
        &self,
        element: ComPtr,
        depth: usize,
        target: &dyn Fn(&UiaNode) -> bool,
        budget: &mut usize,
        found: &mut Vec<ComPtr>,
    ) -> Result<()> {
        if *budget == 0 {
            return Err(KaxError::runtime(
                "RuntimeError",
                format!("UIA tree has more than {MAX_TREE_NODES} elements"),
            ));
        }
        *budget -= 1;
        if depth > 0 {
            let mut child = self.first_child(&element)?;
            while let Some(current) = child {
                child = self.next_sibling(&current)?;
                self.collect(current, depth - 1, target, budget, found)?;
            }
        }
        if target(&self.node(&element)?) {
            found.push(element);
        }
        Ok(())
    }

    /// The pattern `id` (interface `iid`) of the one element of window `hwnd`, searched
    /// `depth` levels down, for which `target` holds.
    fn unique_pattern(
        &self,
        hwnd: usize,
        depth: usize,
        target: &dyn Fn(&UiaNode) -> bool,
        id: i32,
        iid: &GUID,
    ) -> Result<ComPtr> {
        let mut found = Vec::new();
        let mut budget = MAX_TREE_NODES;
        self.collect(self.element(hwnd)?, depth, target, &mut budget, &mut found)?;
        match found.as_slice() {
            [] => Err(element_gone()),
            [one] => self
                .pattern(one, id, iid)?
                .ok_or_else(|| KaxError::blocked("uia_pattern_unavailable")),
            _ => Err(KaxError::blocked("uia_element_not_unique")),
        }
    }
}

/// [`UiaApi`] over the live UIA client, with process lookup through [`Win32Live`].
pub struct UiaLive {
    win32: Arc<Win32Live>,
}

impl UiaLive {
    /// Creates a client that finds `KakaoTalkUI.exe` through `win32`.
    pub fn new(win32: Arc<Win32Live>) -> Self {
        Self { win32 }
    }
}

impl UiaApi for UiaLive {
    fn qt_processes(&self) -> Vec<(u32, u64)> {
        qt_processes(&*self.win32)
    }

    fn top_level(&self, pid: u32) -> Result<Vec<UiaNode>> {
        let _dpi = self.win32.dpi_aware();
        let session = Session::open()?;
        let root = session
            .automation
            .get_ptr(SLOT_GET_ROOT_ELEMENT)
            .ok()
            .flatten()
            .ok_or_else(|| KaxError::blocked("uia_unavailable"))?;
        let mut found = Vec::new();
        let mut child = session.first_child(&root)?;
        while let Some(current) = child {
            // Windows of other processes can close during the walk; skip what cannot be read.
            if current.get_i32(SLOT_PROCESS_ID).ok() == Some(pid as i32) {
                if let Ok(node) = session.node(&current) {
                    found.push(node);
                }
            }
            child = session.next_sibling(&current)?;
        }
        Ok(found)
    }

    fn tree(&self, hwnd: usize, depth: usize) -> Result<UiaNode> {
        let _dpi = self.win32.dpi_aware();
        let session = Session::open()?;
        let element = session.element(hwnd)?;
        let mut budget = MAX_TREE_NODES;
        session.walk(&element, depth, &mut budget)
    }

    fn window_state(&self, hwnd: usize) -> Result<WindowState> {
        let session = Session::open()?;
        let pattern = session.window_pattern(hwnd)?;
        WindowState::from_uia(pattern.get_i32(SLOT_WINDOW_VISUAL_STATE)?).ok_or_else(element_gone)
    }

    fn close_window(&self, hwnd: usize) -> Result<()> {
        let session = Session::open()?;
        let pattern = session.window_pattern(hwnd)?;
        let hr = unsafe { pattern.slot::<NoArgFn>(SLOT_WINDOW_CLOSE)(pattern.0) };
        if hr < 0 {
            return Err(element_gone());
        }
        Ok(())
    }

    fn post_double_click(&self, hwnd: usize, x: i32, y: i32) -> Result<()> {
        let _dpi = self.win32.dpi_aware();
        let (cx, cy) = self.win32.point(hwnd, x, y, false)?;
        let at = packed(cx, cy);
        self.win32.post(hwnd, WM_MOUSEMOVE, 0, at)?;
        std::thread::sleep(HOVER_SETTLE);
        self.win32.post(hwnd, WM_LBUTTONDOWN, MK_LBUTTON, at)?;
        self.win32.post(hwnd, WM_LBUTTONUP, 0, at)?;
        std::thread::sleep(DOUBLE_CLICK_GAP);
        self.win32.post(hwnd, WM_LBUTTONDBLCLK, MK_LBUTTON, at)?;
        self.win32.post(hwnd, WM_LBUTTONUP, 0, at)
    }

    fn window_at(&self, x: i32, y: i32) -> usize {
        let _dpi = self.win32.dpi_aware();
        let hit = self.win32.window_from_point(x, y);
        if hit == 0 {
            0
        } else {
            self.win32.get_ancestor_root(hit)
        }
    }

    fn post_wheel(&self, hwnd: usize, x: i32, y: i32, notches: i32) -> Result<()> {
        // The point is in physical pixels. Posted from a thread that is not DPI aware,
        // Windows scales it up for the per-monitor aware Qt window, and the notch lands
        // outside the list: in the live diagnostic (claude_test/diag_qt_wheel) the same
        // message moved the list only when posted from a per-monitor aware thread.
        let _dpi = self.win32.dpi_aware();
        let delta = if notches >= 0 {
            WHEEL_DELTA
        } else {
            -WHEEL_DELTA
        };
        // WM_MOUSEWHEEL carries the signed delta in the high word of wParam and the point in
        // screen coordinates in lParam.
        let wparam = ((delta as u16) as usize) << 16;
        for _ in 0..notches.unsigned_abs() {
            self.win32.post(hwnd, WM_MOUSEWHEEL, wparam, packed(x, y))?;
            std::thread::sleep(WHEEL_NOTCH_GAP);
        }
        Ok(())
    }

    fn idle(&self, milliseconds: u32) -> Result<u32> {
        Win32Api::idle(&*self.win32, milliseconds)
    }

    fn last_input(&self) -> Result<u32> {
        Win32Api::last_input(&*self.win32)
    }

    fn set_value(
        &self,
        hwnd: usize,
        depth: usize,
        target: &dyn Fn(&UiaNode) -> bool,
        text: &str,
    ) -> Result<()> {
        let session = Session::open()?;
        let pattern = session.unique_pattern(
            hwnd,
            depth,
            target,
            UIA_VALUE_PATTERN_ID,
            &IID_IUIAUTOMATION_VALUE_PATTERN,
        )?;
        let wide: Vec<u16> = text.encode_utf16().collect();
        let value = unsafe { SysAllocStringLen(wide.as_ptr(), wide.len() as u32) };
        if value.is_null() {
            return Err(KaxError::runtime("MemoryError", "BSTR allocation failed"));
        }
        let hr = unsafe { pattern.slot::<BstrArgFn>(SLOT_VALUE_SET_VALUE)(pattern.0, value) };
        unsafe { SysFreeString(value) };
        if hr < 0 {
            return Err(KaxError::blocked("uia_action_rejected"));
        }
        Ok(())
    }

    fn invoke(&self, hwnd: usize, depth: usize, target: &dyn Fn(&UiaNode) -> bool) -> Result<()> {
        let session = Session::open()?;
        let pattern = session.unique_pattern(
            hwnd,
            depth,
            target,
            UIA_INVOKE_PATTERN_ID,
            &IID_IUIAUTOMATION_INVOKE_PATTERN,
        )?;
        let hr = unsafe { pattern.slot::<NoArgFn>(SLOT_INVOKE)(pattern.0) };
        if hr < 0 {
            return Err(KaxError::blocked("uia_action_rejected"));
        }
        Ok(())
    }
}

/// Packs a point into a mouse message `lParam`: x in the low word, y in the high word.
fn packed(x: i32, y: i32) -> isize {
    (((y as u16 as u32) << 16) | (x as u16 as u32)) as i32 as isize
}
