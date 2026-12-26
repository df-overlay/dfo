use super::window::{self, EXIT_MESSAGE, SHOW_MESSAGE};
use crate::{art, platform::windows};
use df_overlay::AppResult;
use std::{
    cell::{Cell, RefCell},
    os::windows::io::AsRawHandle,
    path::PathBuf,
    process::{Child, Command},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, LRESULT, WAIT_FAILED, WPARAM},
    System::Threading::WaitForSingleObject,
    UI::{
        Shell::{
            DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
            SetWindowSubclass, Shell_NotifyIconW,
        },
        WindowsAndMessaging::*,
    },
};

pub(super) const TITLE: &str = "DFO Session";
const READY: u32 = WM_APP + 46;
const QUERY: u32 = WM_APP + 44;
const TRAY: u32 = WM_APP + 45;
const START: u32 = WM_APP + 47;
const SET_UPDATER: u32 = WM_APP + 48;
const EXIT_FOR_UPDATE: u32 = WM_APP + 49;
const LAUNCHER_READY: u32 = WM_APP + 50;
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

enum Request {
    Show,
    Exit,
    Start,
    RestoreTray,
}
#[derive(Default)]
struct Mailbox {
    requests: RefCell<Vec<Request>>,
    active: Cell<bool>,
    start_failed: Cell<bool>,
    crashed: Cell<bool>,
    overlay_pid: Cell<u32>,
    ready: Cell<bool>,
    gui_pid: Cell<u32>,
    updater_pid: Cell<u32>,
    launcher_ready: Cell<bool>,
    taskbar: u32,
}

fn find(parent: u32) -> Option<HWND> {
    let hwnd = unsafe { FindWindowW(null(), wide(TITLE).as_ptr()) };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    (!hwnd.is_null() && pid == parent).then_some(hwnd)
}

pub fn active(parent: u32) -> Option<bool> {
    status(parent).map(|status| status.0)
}

pub fn status(parent: u32) -> Option<(bool, Option<&'static str>)> {
    let hwnd = find(parent)?;
    let mut result = 0;
    (unsafe { SendMessageTimeoutW(hwnd, QUERY, 0, 0, SMTO_ABORTIFHUNG, 500, &mut result) } != 0)
        .then(|| {
            (
                result & 1 != 0,
                if result & 4 != 0 {
                    Some("오버레이가 예기치 않게 종료되었습니다.")
                } else if result & 2 != 0 {
                    Some(super::START_FAILED)
                } else {
                    None
                },
            )
        })
}

pub fn start(parent: u32, sender: usize) -> AppResult<()> {
    let hwnd = find(parent).ok_or("실행 관리 프로세스가 종료됐습니다.")?;
    let mut result = 0;
    if unsafe { SendMessageTimeoutW(hwnd, START, sender, 0, SMTO_ABORTIFHUNG, 1000, &mut result) }
        == 0
        || result == 0
    {
        return Err("오버레이 시작 요청을 전달하지 못했습니다.".into());
    }
    Ok(())
}

fn send(parent: u32, message: u32, w: usize, l: isize) -> bool {
    let Some(hwnd) = find(parent) else {
        return false;
    };
    let mut result = 0;
    unsafe {
        SendMessageTimeoutW(hwnd, message, w, l, SMTO_ABORTIFHUNG, 1000, &mut result) != 0
            && result != 0
    }
}

pub(super) fn set_updater(parent: u32, sender: usize, pid: u32) -> bool {
    send(parent, SET_UPDATER, sender, pid as isize)
}

pub(crate) fn exit_for_update(parent: u32) -> bool {
    send(parent, EXIT_FOR_UPDATE, std::process::id() as usize, 0)
}

pub(super) fn launcher_ready(parent: u32) -> bool {
    send(parent, LAUNCHER_READY, std::process::id() as usize, 0)
}

pub(crate) fn launcher_started(parent: u32) -> bool {
    send(parent, LAUNCHER_READY, 0, 0)
}

pub fn overlay_ready(parent: u32) {
    if let Some(hwnd) = find(parent) {
        unsafe {
            PostMessageW(hwnd, READY, std::process::id() as usize, 0);
        }
    }
}

pub fn exit(parent: u32) {
    if let Some(hwnd) = find(parent) {
        unsafe {
            PostMessageW(hwnd, EXIT_MESSAGE, 0, 0);
        }
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let mailbox = unsafe { &*(data as *const Mailbox) };
    let request = match message {
        QUERY => {
            return mailbox.active.get() as LRESULT
                | ((mailbox.start_failed.get() as LRESULT) << 1)
                | ((mailbox.crashed.get() as LRESULT) << 2);
        }
        READY if w as u32 == mailbox.overlay_pid.get() => {
            mailbox.ready.set(true);
            return 0;
        }
        SHOW_MESSAGE => Some(Request::Show),
        EXIT_MESSAGE | WM_CLOSE => Some(Request::Exit),
        LAUNCHER_READY => {
            if w != 0 && w as u32 == mailbox.gui_pid.get() {
                mailbox.launcher_ready.set(true);
            }
            return mailbox.launcher_ready.get() as LRESULT;
        }
        EXIT_FOR_UPDATE => {
            if w == 0 || w as u32 != mailbox.updater_pid.get() || mailbox.active.get() {
                return 0;
            }
            Some(Request::Exit)
        }
        START | SET_UPDATER => {
            let mut sender = 0;
            unsafe {
                GetWindowThreadProcessId(w as HWND, &mut sender);
            }
            if sender == 0 || sender != mailbox.gui_pid.get() || mailbox.active.get() {
                return 0;
            }
            if message == SET_UPDATER {
                mailbox.updater_pid.set(l as u32);
                return 1;
            }
            if mailbox.updater_pid.get() != 0 {
                return 0;
            }
            Some(Request::Start)
        }
        TRAY if l as u32 == WM_LBUTTONUP => Some(Request::Show),
        TRAY if l as u32 == WM_RBUTTONUP => {
            let menu = unsafe { CreatePopupMenu() };
            if menu.is_null() {
                return 0;
            }
            let mut point = windows_sys::Win32::Foundation::POINT::default();
            let selected = unsafe {
                AppendMenuW(menu, MF_STRING, 1, wide("DFO").as_ptr());
                AppendMenuW(menu, MF_STRING, 2, wide("종료").as_ptr());
                GetCursorPos(&mut point);
                SetForegroundWindow(hwnd);
                let selected = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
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
            match selected {
                1 => Some(Request::Show),
                2 => Some(Request::Exit),
                _ => None,
            }
        }
        m if m == mailbox.taskbar => Some(Request::RestoreTray),
        _ => return unsafe { DefSubclassProc(hwnd, message, w, l) },
    };
    if let Some(request) = request {
        mailbox.requests.borrow_mut().push(request);
    }
    1
}

struct NativeWindow {
    hwnd: HWND,
    icon: HICON,
    mailbox: Box<Mailbox>,
}
impl NativeWindow {
    fn new() -> AppResult<Self> {
        let mailbox = Box::new(Mailbox {
            taskbar: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
            ..Default::default()
        });
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                wide("STATIC").as_ptr(),
                wide(TITLE).as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        if unsafe {
            SetWindowSubclass(
                hwnd,
                Some(procedure),
                1,
                &*mailbox as *const Mailbox as usize,
            )
        } == 0
        {
            unsafe {
                DestroyWindow(hwnd);
            }
            return Err(std::io::Error::last_os_error().into());
        }
        let icon = unsafe {
            CreateIconFromResourceEx(
                art::LOGO.as_ptr(),
                art::LOGO.len() as u32,
                1,
                0x30000,
                32,
                32,
                0,
            )
        };
        Ok(Self {
            hwnd,
            icon,
            mailbox,
        })
    }
    fn tray(&self, add: bool) -> bool {
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE,
            uCallbackMessage: TRAY,
            hIcon: if self.icon.is_null() {
                unsafe { LoadIconW(null_mut(), IDI_APPLICATION) }
            } else {
                self.icon
            },
            ..Default::default()
        };
        unsafe { Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &mut icon) != 0 }
    }
}
impl Drop for NativeWindow {
    fn drop(&mut self) {
        self.tray(false);
        unsafe {
            DestroyWindow(self.hwnd);
            if !self.icon.is_null() {
                DestroyIcon(self.icon);
            }
        }
    }
}

fn gui_window(child: &Child) -> Option<HWND> {
    let hwnd = unsafe { FindWindowW(null(), wide(window::TITLE).as_ptr()) };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    (!hwnd.is_null() && pid == child.id()).then_some(hwnd)
}

fn stop(child: &mut Option<Child>) {
    if let Some(mut child) = child.take() {
        if unsafe { WaitForSingleObject(child.as_raw_handle() as HANDLE, 2000) } != 0 {
            let _ = child.kill();
        }
        let _ = child.wait();
    }
}

pub fn run(dir: PathBuf) -> AppResult<()> {
    let Some(_lock) = window::LauncherLock::acquire()? else {
        return Ok(());
    };
    let mut update_result = crate::app_update::cleanup(&dir);
    let native = NativeWindow::new()?;
    let exe = std::env::current_exe()?;
    let mut gui: Option<Child> = None;
    let mut overlay: Option<Child> = None;
    let mut show = true;
    let mut closing_gui = false;
    let mut start_failed = false;
    let mut last_log_cleanup = Instant::now();
    let result = (|| -> AppResult<()> {
        loop {
            if last_log_cleanup.elapsed() >= Duration::from_secs(60) {
                df_overlay::logging::prune(&dir);
                last_log_cleanup = Instant::now();
            }
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            let requests = std::mem::take(&mut *native.mailbox.requests.borrow_mut());
            for request in requests {
                match request {
                    Request::Exit => return Ok(()),
                    Request::Show => show = true,
                    Request::RestoreTray if overlay.is_some() => {
                        if !native.tray(true) {
                            show = true;
                        }
                    }
                    Request::RestoreTray => (),
                    Request::Start if overlay.is_none() => {
                        native.mailbox.crashed.set(false);
                        native.mailbox.ready.set(false);
                        let started = Command::new(&exe)
                            .arg("--overlay")
                            .arg(std::process::id().to_string())
                            .spawn();
                        match started {
                            Ok(child) => {
                                native.mailbox.overlay_pid.set(child.id());
                                overlay = Some(child);
                                native.mailbox.active.set(true);
                                native.mailbox.start_failed.set(false);
                                if native.tray(true) {
                                    if let Some(hwnd) = gui.as_ref().and_then(gui_window) {
                                        closing_gui =
                                            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0 };
                                    }
                                } else {
                                    show = true;
                                }
                            }
                            Err(error) => {
                                windows::log(&dir, &format!("오버레이 시작 실패: {error}"));
                                native.mailbox.start_failed.set(true);
                                start_failed = true;
                                show = true;
                            }
                        }
                    }
                    Request::Start => (),
                }
            }
            if gui
                .as_mut()
                .map(|child| child.try_wait())
                .transpose()?
                .flatten()
                .is_some()
            {
                gui = None;
                closing_gui = false;
                native.mailbox.gui_pid.set(0);
                native.mailbox.updater_pid.set(0);
                native.mailbox.launcher_ready.set(false);
            }
            if let Some(status) = overlay
                .as_mut()
                .map(|child| child.try_wait())
                .transpose()?
                .flatten()
            {
                overlay = None;
                native.mailbox.active.set(false);
                native.tray(false);
                if !status.success() {
                    windows::log(&dir, &format!("오버레이 종료: {status}"));
                }
                start_failed = !status.success() && !native.mailbox.ready.get();
                native
                    .mailbox
                    .crashed
                    .set(!status.success() && native.mailbox.ready.get());
                native.mailbox.overlay_pid.set(0);
                native.mailbox.start_failed.set(start_failed);
                show = true;
            }
            if show && !closing_gui {
                if let Some(child) = &gui {
                    if let Some(hwnd) = gui_window(child) {
                        unsafe {
                            ShowWindow(hwnd, SW_RESTORE);
                            SetForegroundWindow(hwnd);
                        }
                    }
                } else {
                    let mut command = Command::new(&exe);
                    command
                        .arg("--launcher")
                        .arg(std::process::id().to_string())
                        .arg(if start_failed { "1" } else { "0" });
                    if !std::mem::take(&mut update_result) {
                        command.env_remove(crate::app_update::RESULT);
                    }
                    let child = command.spawn()?;
                    native.mailbox.gui_pid.set(child.id());
                    gui = Some(child);
                    start_failed = false;
                }
                show = false;
            }
            if gui.is_none() && overlay.is_none() {
                return Ok(());
            }
            let handles: Vec<HANDLE> = gui
                .iter()
                .chain(overlay.iter())
                .map(|child| child.as_raw_handle() as HANDLE)
                .collect();
            if unsafe {
                MsgWaitForMultipleObjectsEx(
                    handles.len() as u32,
                    handles.as_ptr(),
                    60_000,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            } == WAIT_FAILED
            {
                return Err(std::io::Error::last_os_error().into());
            }
        }
    })();
    windows::request_quit();
    if let Some(hwnd) = gui.as_ref().and_then(gui_window) {
        unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
    stop(&mut overlay);
    stop(&mut gui);
    result
}

#[cfg(test)]
mod app_update {
    use super::*;

    #[test]
    fn requires_launcher_consent_and_idle_overlay() -> AppResult<()> {
        let session = NativeWindow::new()?;
        let pid = std::process::id();
        let sender = session.hwnd as usize;
        session.mailbox.gui_pid.set(pid);
        assert!(!launcher_started(pid));
        assert!(launcher_ready(pid));
        assert!(launcher_started(pid));
        assert!(!exit_for_update(pid));
        assert!(!set_updater(pid, 0, pid));
        session.mailbox.active.set(true);
        assert!(!set_updater(pid, sender, pid));
        session.mailbox.active.set(false);
        assert!(set_updater(pid, sender, pid));
        assert!(!send(pid, EXIT_FOR_UPDATE, (pid + 1) as usize, 0));
        assert!(start(pid, sender).is_err());
        assert!(exit_for_update(pid));
        assert!(matches!(
            session.mailbox.requests.borrow().as_slice(),
            [Request::Exit]
        ));
        Ok(())
    }
}
