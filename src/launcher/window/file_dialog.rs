use super::wide;
use df_overlay::AppResult;
use std::{
    ffi::{OsString, c_void},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::{NonNull, null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
            FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FileOpenDialog, FileSaveDialog,
            SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
        },
    },
    core::{GUID, HRESULT, PCWSTR, PWSTR, w},
};

const IID_FILE_DIALOG: GUID = GUID::from_u128(0x42f85136_db7e_439c_85f1_e4075d135fc8);
const IID_SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const CANCELLED: HRESULT = 0x8007_04c7_u32 as i32;

const HOME: PCWSTR = w!("::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}");
const QUICK_ACCESS: PCWSTR = w!("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}");

#[repr(C)]
struct UnknownVtable {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct FileDialogVtable {
    unknown: UnknownVtable,
    show: unsafe extern "system" fn(*mut c_void, HWND) -> HRESULT,
    set_file_types:
        unsafe extern "system" fn(*mut c_void, u32, *const COMDLG_FILTERSPEC) -> HRESULT,
    set_file_type_index: usize,
    get_file_type_index: usize,
    advise: usize,
    unadvise: usize,
    set_options: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    get_options: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    set_default_folder: usize,
    set_folder: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    get_folder: usize,
    get_current_selection: usize,
    set_file_name: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    get_file_name: usize,
    set_title: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    set_ok_button_label: usize,
    set_file_name_label: usize,
    get_result: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    add_place: usize,
    set_default_extension: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
}

#[repr(C)]
struct ShellItemVtable {
    unknown: UnknownVtable,
    bind_to_handler: usize,
    get_parent: usize,
    get_display_name: unsafe extern "system" fn(*mut c_void, i32, *mut PWSTR) -> HRESULT,
}

struct ComPtr(NonNull<c_void>);

impl ComPtr {
    fn from_result(result: HRESULT, raw: *mut c_void) -> AppResult<Self> {
        check(result)?;
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| "Windows에서 파일 창 항목을 반환하지 않았습니다.".into())
    }

    fn as_ptr(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    unsafe fn vtable<T>(&self) -> &T {
        unsafe { &**self.as_ptr().cast::<*const T>() }
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        unsafe {
            (self.vtable::<UnknownVtable>().release)(self.as_ptr());
        }
    }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn check(result: HRESULT) -> AppResult<()> {
    if result >= 0 {
        Ok(())
    } else {
        Err(format!("Windows 파일 선택 오류 (0x{:08X})", result as u32).into())
    }
}

pub(super) fn pick(
    hwnd: HWND,
    title: &str,
    filter: &str,
    extension: &str,
    save_as: Option<&str>,
) -> AppResult<Option<PathBuf>> {
    check(unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) })?;
    let _apartment = Apartment;
    let class = if save_as.is_some() {
        &FileSaveDialog
    } else {
        &FileOpenDialog
    };
    let mut raw = null_mut();
    let result = unsafe {
        CoCreateInstance(
            class,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_FILE_DIALOG,
            &mut raw,
        )
    };
    let dialog = ComPtr::from_result(result, raw)?;
    let vtable = unsafe { dialog.vtable::<FileDialogVtable>() };
    let dialog = dialog.as_ptr();
    let mut options = 0;
    check(unsafe { (vtable.get_options)(dialog, &mut options) })?;
    options |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST;
    options |= if save_as.is_some() {
        FOS_OVERWRITEPROMPT
    } else {
        FOS_FILEMUSTEXIST
    };
    check(unsafe { (vtable.set_options)(dialog, options) })?;

    let title = wide(title);
    let filter = wide(filter);
    let pattern = wide(&format!("*.{extension}"));
    let extension = wide(extension);
    let filter = COMDLG_FILTERSPEC {
        pszName: filter.as_ptr(),
        pszSpec: pattern.as_ptr(),
    };
    check(unsafe { (vtable.set_title)(dialog, title.as_ptr()) })?;
    check(unsafe { (vtable.set_file_types)(dialog, 1, &filter) })?;
    check(unsafe { (vtable.set_default_extension)(dialog, extension.as_ptr()) })?;
    if let Some(name) = save_as {
        check(unsafe { (vtable.set_file_name)(dialog, wide(name).as_ptr()) })?;
    }
    for location in [HOME, QUICK_ACCESS] {
        let mut raw = null_mut();
        let result =
            unsafe { SHCreateItemFromParsingName(location, null_mut(), &IID_SHELL_ITEM, &mut raw) };
        if let Ok(item) = ComPtr::from_result(result, raw)
            && unsafe { (vtable.set_folder)(dialog, item.as_ptr()) } >= 0
        {
            break;
        }
    }

    let result = unsafe { (vtable.show)(dialog, hwnd) };
    if result == CANCELLED {
        return Ok(None);
    }
    check(result)?;
    let mut raw = null_mut();
    let result = unsafe { (vtable.get_result)(dialog, &mut raw) };
    let item = ComPtr::from_result(result, raw)?;
    let vtable = unsafe { item.vtable::<ShellItemVtable>() };
    let mut name = null_mut();
    check(unsafe { (vtable.get_display_name)(item.as_ptr(), SIGDN_FILESYSPATH, &mut name) })?;
    if name.is_null() {
        return Err("선택한 파일의 경로를 확인할 수 없습니다.".into());
    }
    let len = (0..)
        .take_while(|&index| unsafe { *name.add(index) != 0 })
        .count();
    let path = OsString::from_wide(unsafe { std::slice::from_raw_parts(name, len) });
    unsafe {
        CoTaskMemFree(name.cast());
    }
    Ok(Some(path.into()))
}
