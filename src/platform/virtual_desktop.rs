use std::{
    ffi::c_void,
    ptr::{self, NonNull},
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::Shell::VirtualDesktopManager,
    },
    core::{GUID, HRESULT},
};

const IID: GUID = GUID::from_u128(0xa5cd92ff_29be_454c_8d04_d82879fb3f1b);

#[repr(C)]
struct Interface {
    vtable: *const Vtable,
}

#[repr(C)]
struct Vtable {
    query_interface:
        unsafe extern "system" fn(*mut Interface, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut Interface) -> u32,
    release: unsafe extern "system" fn(*mut Interface) -> u32,
    is_current: unsafe extern "system" fn(*mut Interface, HWND, *mut i32) -> HRESULT,
    get_desktop: unsafe extern "system" fn(*mut Interface, HWND, *mut GUID) -> HRESULT,
    move_to_desktop: unsafe extern "system" fn(*mut Interface, HWND, *const GUID) -> HRESULT,
}

pub struct Desktops(NonNull<Interface>);

impl Desktops {
    pub fn connect() -> Option<Self> {
        if unsafe { CoInitializeEx(ptr::null(), COINIT_MULTITHREADED as u32) } < 0 {
            return None;
        }
        let mut interface = ptr::null_mut();
        let result = unsafe {
            CoCreateInstance(
                &VirtualDesktopManager,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID,
                &mut interface,
            )
        };
        if result >= 0
            && let Some(interface) = NonNull::new(interface.cast())
        {
            return Some(Self(interface));
        }
        unsafe {
            CoUninitialize();
        }
        None
    }

    fn vtable(&self) -> &Vtable {
        unsafe { &*self.0.as_ref().vtable }
    }

    fn current(&self, window: HWND) -> Option<bool> {
        let mut current = 0;
        let result = unsafe { (self.vtable().is_current)(self.0.as_ptr(), window, &mut current) };
        (result >= 0).then_some(current != 0)
    }

    pub fn align_overlay(&self, game: HWND, overlay: HWND) -> bool {
        if self.current(game) == Some(false) {
            return false;
        }
        if self.current(overlay) == Some(true) {
            return true;
        }
        let mut desktop = GUID::from_u128(0);
        let result = unsafe { (self.vtable().get_desktop)(self.0.as_ptr(), game, &mut desktop) };
        if result >= 0 {
            let moved =
                unsafe { (self.vtable().move_to_desktop)(self.0.as_ptr(), overlay, &desktop) };
            if moved >= 0 {
                return true;
            }
        }

        self.current(overlay) != Some(false)
    }
}

impl Drop for Desktops {
    fn drop(&mut self) {
        unsafe {
            (self.vtable().release)(self.0.as_ptr());
            CoUninitialize();
        }
    }
}
