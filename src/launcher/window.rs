use crate::art;
use crate::bindings::{KeyCapture, Shortcut};
use df_overlay::AppResult;
use eframe::egui::Context;
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{
    BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, DefSubclassProc, GPFIDL_DEFAULT,
    NIF_ICON, NIF_MESSAGE, NIM_ADD, NIM_DELETE, NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, RemoveWindowSubclass, SHBrowseForFolderW,
    SHGetPathFromIDListEx, SetWindowSubclass, Shell_NotifyIconW,
};

mod file_dialog;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, DeregisterShellHookWindow, DestroyIcon,
    DestroyMenu, FindWindowW, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW,
    HICON, HSHELL_WINDOWCREATED, IDI_APPLICATION, IsIconic, IsWindowVisible, LoadIconW, MF_STRING,
    PostMessageW, RegisterShellHookWindow, RegisterWindowMessageW, SW_HIDE, SW_MINIMIZE,
    SW_RESTORE, SW_SHOW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TPM_BOTTOMALIGN,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CHAR, WM_CLOSE,
    WM_CONTEXTMENU, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONUP, WM_NCDESTROY, WM_NULL,
    WM_RBUTTONUP, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

pub const TITLE: &str = "Delta Force Overlay";
const LOCK: &str = "Local\\DFTranslationOverlay.Launcher.v1";
const TRAY_MESSAGE: u32 = WM_APP + 41;
pub(super) const SHOW_MESSAGE: u32 = WM_APP + 42;
pub(super) const EXIT_MESSAGE: u32 = WM_APP + 43;
const SUBCLASS_ID: usize = 1;
const TRAY_ID: u32 = 1;
const KEY_SELECT: u32 = NIN_SELECT + 1;
const TASKBAR_FLAGS: isize = (WS_EX_APPWINDOW | WS_EX_TOOLWINDOW) as isize;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub(super) fn open_website(url: &str) -> AppResult<()> {
    let result = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(url).as_ptr(),
            null(),
            null(),
            SW_SHOW,
        )
    } as isize;
    if result <= 32 {
        return Err(format!("링크를 열지 못했습니다. Windows 오류 {result}: {url}").into());
    }
    Ok(())
}

pub struct LauncherLock(HANDLE);

impl LauncherLock {
    pub fn acquire() -> AppResult<Option<Self>> {
        let handle = unsafe { CreateMutexW(null(), 0, wide(LOCK).as_ptr()) };
        let last_error = unsafe { GetLastError() };
        if handle.is_null() {
            return Err(std::io::Error::from_raw_os_error(last_error as i32).into());
        }
        let lock = Self(handle);
        if last_error == ERROR_ALREADY_EXISTS {
            send_to_launcher(SHOW_MESSAGE);
            return Ok(None);
        }
        Ok(Some(lock))
    }
}

impl Drop for LauncherLock {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn send_to_launcher(message: u32) {
    let window = unsafe { FindWindowW(null(), wide(super::session::TITLE).as_ptr()) };
    if !window.is_null() {
        unsafe {
            PostMessageW(window, message, 0, 0);
        }
    }
}

pub fn request_exit() {
    send_to_launcher(EXIT_MESSAGE);
}

#[derive(Clone, Copy)]
pub enum RecordedShortcut {
    Captured(Shortcut),
    Invalid(&'static str),
    Canceled,
}

struct State {
    context: Context,
    overlay_active: Cell<bool>,
    tray: Cell<bool>,
    version_four: Cell<bool>,
    exiting: Cell<bool>,
    capture: RefCell<Option<KeyCapture>>,
    recorded: Cell<Option<RecordedShortcut>>,
    destroyed: Cell<bool>,
    taskbar_created: u32,
    shell_message: u32,
    last_foreground: Cell<HWND>,
    game_pid: Cell<u32>,
    game_launched: Cell<bool>,
    icon: HICON,
    taskbar_style: isize,
}

impl State {
    fn check_game_window(&self, hwnd: HWND) {
        if !hwnd.is_null()
            && let Some((pid, _)) =
                crate::platform::windows::china_game_window(hwnd, self.game_pid.get())
        {
            self.game_pid.set(pid);
            self.game_launched.set(true);
            self.context.request_repaint();
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        if !self.icon.is_null() {
            unsafe {
                DestroyIcon(self.icon);
            }
        }
    }
}

pub struct LauncherWindow {
    hwnd: HWND,
    state: Box<State>,
}

impl LauncherWindow {
    pub fn new(hwnd: usize, context: Context) -> AppResult<Self> {
        let hwnd = hwnd as HWND;
        let state = Box::new(State {
            context,
            overlay_active: Cell::new(false),
            tray: Cell::new(false),
            version_four: Cell::new(false),
            exiting: Cell::new(false),
            capture: RefCell::new(None),
            recorded: Cell::new(None),
            destroyed: Cell::new(false),
            taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
            shell_message: unsafe { RegisterWindowMessageW(wide("SHELLHOOK").as_ptr()) },
            last_foreground: Cell::new(unsafe { GetForegroundWindow() }),
            game_pid: Cell::new(0),
            game_launched: Cell::new(false),
            icon: tray_icon(),
            taskbar_style: unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } & TASKBAR_FLAGS,
        });

        if unsafe {
            SetWindowSubclass(
                hwnd,
                Some(window_proc),
                SUBCLASS_ID,
                &*state as *const State as usize,
            )
        } == 0
        {
            return Err("시작 창을 등록하지 못했습니다.".into());
        }
        let dark = 1_i32;
        unsafe {
            if state.shell_message != 0 {
                RegisterShellHookWindow(hwnd);
            }
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&dark as *const i32).cast(),
                size_of::<i32>() as u32,
            );
        }
        Ok(Self { hwnd, state })
    }

    pub fn can_paint(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 }
    }

    pub fn take_game_launch(&self) -> bool {
        let foreground = unsafe { GetForegroundWindow() };
        if self.state.last_foreground.replace(foreground) != foreground {
            self.state.check_game_window(foreground);
        }
        self.state.game_launched.replace(false)
    }

    pub fn exit(&self) {
        unsafe {
            PostMessageW(self.hwnd, EXIT_MESSAGE, 0, 0);
        }
    }

    pub fn begin_capture(&self) {
        self.state.recorded.set(None);
        self.state.capture.replace(Some(KeyCapture::default()));
    }

    pub fn capture_label(&self) -> Option<String> {
        self.state
            .capture
            .borrow()
            .as_ref()
            .and_then(KeyCapture::label)
    }

    pub fn cancel_capture(&self) {
        self.state.capture.replace(None);
        self.state.recorded.set(None);
    }

    pub fn take_capture(&self) -> Option<RecordedShortcut> {
        self.state.recorded.take()
    }

    pub fn pick_settings_file(&self, export: bool) -> AppResult<Option<PathBuf>> {
        self.pick_file(
            if export {
                "설정 내보내기"
            } else {
                "설정 또는 임무 진행도 가져오기"
            },
            if export {
                "설정 JSON (*.json)"
            } else {
                "설정 및 진행도 JSON (*.json)"
            },
            "json",
            export.then_some("settings.json"),
        )
    }

    fn pick_file(
        &self,
        title: &str,
        filter: &str,
        extension: &str,
        save_as: Option<&str>,
    ) -> AppResult<Option<PathBuf>> {
        file_dialog::pick(self.hwnd, title, filter, extension, save_as)
    }

    pub fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        let title = wide(title);
        let initialized = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
        let browse = BROWSEINFOW {
            hwndOwner: self.hwnd,
            lpszTitle: title.as_ptr(),
            ulFlags: BIF_RETURNONLYFSDIRS | if initialized { BIF_NEWDIALOGSTYLE } else { 0 },
            ..Default::default()
        };
        let id = unsafe { SHBrowseForFolderW(&browse) };
        let mut result = None;
        if !id.is_null() {
            let mut path = vec![0u16; 32768];
            if unsafe {
                SHGetPathFromIDListEx(id, path.as_mut_ptr(), path.len() as u32, GPFIDL_DEFAULT)
            } != 0
            {
                let len = path
                    .iter()
                    .position(|unit| *unit == 0)
                    .unwrap_or(path.len());
                result = Some(PathBuf::from(OsString::from_wide(&path[..len])));
            }
            unsafe {
                CoTaskMemFree(id.cast());
            }
        }
        if initialized {
            unsafe {
                CoUninitialize();
            }
        }
        result
    }
}

impl Drop for LauncherWindow {
    fn drop(&mut self) {
        if !self.state.destroyed.get() {
            if self.state.tray.get() {
                delete_icon(self.hwnd);
            }
            unsafe {
                DeregisterShellHookWindow(self.hwnd);
                RemoveWindowSubclass(self.hwnd, Some(window_proc), SUBCLASS_ID);
            }
        }
    }
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        ..Default::default()
    }
}

fn tray_icon() -> HICON {
    unsafe {
        CreateIconFromResourceEx(
            art::LOGO.as_ptr(),
            art::LOGO.len() as u32,
            1,
            0x0003_0000,
            32,
            32,
            0,
        )
    }
}

fn add_icon(hwnd: HWND, state: &State) -> AppResult<()> {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_MESSAGE | NIF_ICON;
    data.uCallbackMessage = TRAY_MESSAGE;
    data.hIcon = if state.icon.is_null() {
        unsafe { LoadIconW(null_mut(), IDI_APPLICATION) }
    } else {
        state.icon
    };
    if unsafe { Shell_NotifyIconW(NIM_ADD, &mut data) } == 0 {
        return Err("Windows 알림 영역에 오버레이 아이콘을 만들지 못했습니다.".into());
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    state
        .version_four
        .set(unsafe { Shell_NotifyIconW(NIM_SETVERSION, &mut data) } != 0);
    Ok(())
}

fn delete_icon(hwnd: HWND) {
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &mut icon_data(hwnd));
    }
}

fn ensure_tray(hwnd: HWND, state: &State) -> AppResult<()> {
    if !state.tray.get() {
        add_icon(hwnd, state)?;
        state.tray.set(true);
    }
    Ok(())
}

fn set_taskbar_style(hwnd: HWND, flags: isize) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let updated = (style & !TASKBAR_FLAGS) | flags;
        if style != updated {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated);
        }
    }
}

fn restore(hwnd: HWND, state: &State) {
    set_taskbar_style(hwnd, state.taskbar_style);
    unsafe {
        ShowWindow(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(hwnd);
    }
}

fn hide_or_minimize(hwnd: HWND, in_tray: bool) {
    unsafe {
        ShowWindow(hwnd, if in_tray { SW_HIDE } else { SW_MINIMIZE });
    }
    if in_tray {
        set_taskbar_style(hwnd, WS_EX_TOOLWINDOW as isize);
    }
}

fn tray_menu(hwnd: HWND, state: &State, anchor: WPARAM) {
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return;
    }
    unsafe {
        AppendMenuW(menu, MF_STRING, 1, wide("DFO").as_ptr());
        AppendMenuW(menu, MF_STRING, 2, wide("종료").as_ptr());
    }
    let mut point = POINT {
        x: (anchor as u16 as i16).into(),
        y: ((anchor >> 16) as u16 as i16).into(),
    };
    if !state.version_four.get() || point.x == -1 && point.y == -1 {
        unsafe {
            GetCursorPos(&mut point);
        }
    }
    let selection = unsafe {
        SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        selected
    };
    match selection {
        1 => restore(hwnd, state),
        2 => unsafe {
            PostMessageW(hwnd, EXIT_MESSAGE, 0, 0);
        },
        _ => unsafe {
            Shell_NotifyIconW(NIM_SETFOCUS, &mut icon_data(hwnd));
        },
    }
    state.context.request_repaint();
}

fn record_message(state: &State, message: u32, key: WPARAM) -> bool {
    let mut recording = state.capture.borrow_mut();
    let Some(capture) = recording.as_mut() else {
        return false;
    };
    let result = match message {
        WM_KILLFOCUS => Some(RecordedShortcut::Canceled),
        WM_KEYDOWN | WM_SYSKEYDOWN if key == 0x1b => Some(RecordedShortcut::Canceled),
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => capture
            .feed(key as u16, matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN))
            .map(|result| match result {
                Ok(value) => RecordedShortcut::Captured(value),
                Err(error) => RecordedShortcut::Invalid(error),
            }),
        WM_CHAR | WM_SYSCHAR => None,
        _ => return false,
    };
    if let Some(result) = result {
        *recording = None;
        state.recorded.set(Some(result));
    }
    drop(recording);
    state.context.request_repaint();
    message != WM_KILLFOCUS
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let state = unsafe { &*(data as *const State) };
    if record_message(state, message, wparam) {
        return 0;
    }
    match message {
        TRAY_MESSAGE
            if lparam as u16 as u32 == WM_CONTEXTMENU
                || (!state.version_four.get() && lparam as u16 as u32 == WM_RBUTTONUP) =>
        {
            tray_menu(hwnd, state, wparam);
            return 0;
        }
        TRAY_MESSAGE if matches!(lparam as u16 as u32, WM_LBUTTONUP | NIN_SELECT | KEY_SELECT) => {
            restore(hwnd, state);
            return 0;
        }
        SHOW_MESSAGE => {
            restore(hwnd, state);
            return 0;
        }
        EXIT_MESSAGE => {
            state.exiting.set(true);
            if unsafe { IsWindowVisible(hwnd) } == 0 {
                unsafe {
                    ShowWindow(hwnd, SW_MINIMIZE);
                }
            }
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            return 0;
        }
        WM_CLOSE if state.overlay_active.get() && !state.exiting.get() => {
            let _ = ensure_tray(hwnd, state);
            hide_or_minimize(hwnd, state.tray.get());
            return 0;
        }
        WM_NCDESTROY => {
            if state.tray.replace(false) {
                delete_icon(hwnd);
            }
            state.destroyed.set(true);
            unsafe {
                DeregisterShellHookWindow(hwnd);
                RemoveWindowSubclass(hwnd, Some(window_proc), id);
            }
        }
        message if state.shell_message != 0 && message == state.shell_message => {
            if wparam as u32 == HSHELL_WINDOWCREATED {
                state.check_game_window(lparam as HWND);
            }
            return 0;
        }
        message if message == state.taskbar_created && state.overlay_active.get() => {
            state.tray.set(false);
            if ensure_tray(hwnd, state).is_err() {
                restore(hwnd, state);
            }
        }
        _ => (),
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
