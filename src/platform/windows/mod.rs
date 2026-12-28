mod elevation;
mod game_window;
mod input;
mod settings;
mod surface;

pub use df_overlay::logging::{install_panic_hook, log};
pub(crate) use elevation::prepare_launch;
use game_window::{GameWindow, is_cloaked};
pub(crate) use game_window::{china_game_window, executable_of};
pub use game_window::{focus_game, running_china_game};
use settings::SettingsWatch;
use surface::*;
pub use surface::{
    drag_pointer_position, fit_overlay_surface, lobby_pointer_position, overlay_is_visible,
    overlay_region_needs_refresh, present_overlay, release_drag, screen_to_overlay,
};

use super::keyboard::{InputEvent, RawInput};
use super::map_cursor::{MapAction, MapCursor, MapKey};
use super::settings_chrome::{ChromeSampler, Miss, Sample, SettingsChrome};
use super::virtual_desktop::Desktops;
use crate::bindings::{Bindings, PressedKeys};
use df_overlay::{
    AppResult,
    store::{self, SettingsData},
};
use eframe::egui;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering},
    mpsc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_FAILED,
    WAIT_OBJECT_0, WPARAM,
};
use windows_sys::Win32::Graphics::{
    Dwm::{
        DWMWA_CLOAKED, DWMWA_TRANSITIONS_FORCEDISABLED, DwmGetWindowAttribute,
        DwmSetWindowAttribute,
    },
    Gdi::{
        ClientToScreen, CombineRgn, CreateRectRgn, DeleteObject, GetMonitorInfoW, HRGN,
        MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect, RDW_INTERNALPAINT, RGN_OR,
        RedrawWindow, ScreenToClient, SetWindowRgn,
    },
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, SetEvent,
    WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_MENU, VK_RBUTTON, VK_SHIFT,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSOR_SUPPRESSED, CURSORINFO, EnumWindows, GW_OWNER, GWL_EXSTYLE, GWL_STYLE,
    GetClientRect, GetCursorInfo, GetCursorPos, GetForegroundWindow, GetPropW, GetSystemMetrics,
    GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST, IDC_ARROW,
    IsIconic, IsWindow, IsWindowVisible, LoadCursorW, MA_ACTIVATE, MA_NOACTIVATE,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PostMessageW, QS_HOTKEY, QS_RAWINPUT,
    RemovePropW, SM_SWAPBUTTON, STYLESTRUCT, SW_HIDE, SW_RESTORE, SWP_ASYNCWINDOWPOS,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSENDCHANGING,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetCursor, SetForegroundWindow, SetPropW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, ShowWindowAsync, WINDOWPOS, WM_APP, WM_ERASEBKGND,
    WM_KILLFOCUS, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_STYLECHANGING,
    WM_WINDOWPOSCHANGING, WS_EX_NOACTIVATE, WS_VISIBLE, WindowFromPoint,
};

const INSTANCE: &str = "Local\\DFTranslationOverlay.Instance.v1";
const QUIT: &str = "Local\\DFTranslationOverlay.Quit.v1";
const PREPARE_LOBBY: u32 = WM_APP + 51;
const HIDE_OVERLAY: u32 = WM_APP + 52;
const PREPARE_MAP: u32 = WM_APP + 53;
const PRESENT_FRAME: u32 = WM_APP + 54;
const PREPARE_SETTINGS: u32 = WM_APP + 55;
const RELEASE_SURFACE: u32 = WM_APP + 57;
const RESIZE_SURFACE: u32 = WM_APP + 58;
const OVERLAY_SUBCLASS: usize = 1;
const PRESENTATION_PROP: windows_sys::core::PCWSTR = windows_sys::w!("DFO.Presentation");

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn own_kernel_handle(raw: HANDLE) -> std::io::Result<OwnedHandle> {
    if raw.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

pub fn watch_process(pid: u32) -> std::io::Result<OwnedHandle> {
    unsafe { own_kernel_handle(OpenProcess(PROCESS_SYNCHRONIZE, 0, pid)) }
}

pub fn process_ended(handle: &OwnedHandle) -> bool {
    signaled(handle.as_raw_handle())
}

pub struct Instance {
    _mutex: OwnedHandle,
    quit: OwnedHandle,
}

impl Instance {
    pub fn acquire() -> AppResult<Option<Self>> {
        let name = wide(INSTANCE);

        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        let error = unsafe { GetLastError() };
        if mutex.is_null() {
            return Err(std::io::Error::from_raw_os_error(error as i32).into());
        }
        let mutex = unsafe { own_kernel_handle(mutex) }?;
        if error == ERROR_ALREADY_EXISTS {
            return Ok(None);
        }
        let name = wide(QUIT);
        let quit =
            unsafe { own_kernel_handle(CreateEventW(std::ptr::null(), 1, 0, name.as_ptr())) }?;
        Ok(Some(Self {
            _mutex: mutex,
            quit,
        }))
    }
}

pub fn request_quit() {
    if let Ok(handle) =
        unsafe { own_kernel_handle(OpenEventW(EVENT_MODIFY_STATE, 0, wide(QUIT).as_ptr())) }
    {
        unsafe {
            SetEvent(handle.as_raw_handle());
        }
    }
}

enum Command {
    Hide,
    ShowSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum OverlayView {
    Lobby,
    Match,
    Settings,
}

#[derive(Clone, Copy)]
pub enum PointerAction {
    Move,
    Primary(bool),
    Wheel(i16),
    Chrome(SettingsChrome),
    ChromeLost,
    Reset,
}

#[derive(Clone, Copy)]
pub struct SettingsInput {
    pub generation: u32,
    pub position: Option<[i32; 2]>,
    pub action: PointerAction,
}

#[derive(Default)]
struct SettingsInbox(VecDeque<SettingsInput>);
impl SettingsInbox {
    fn push(&mut self, input: SettingsInput) {
        if self.0.back().is_some_and(|last| {
            last.generation == input.generation
                && matches!(
                    (last.action, input.action),
                    (PointerAction::Move, PointerAction::Move)
                        | (PointerAction::Chrome(_), PointerAction::Chrome(_))
                )
        }) {
            self.0.pop_back();
        }
        if self.0.len() >= 256 {
            self.0.clear();
            self.0.push_back(SettingsInput {
                action: PointerAction::Reset,
                ..input
            });
        }
        self.0.push_back(input);
    }
}

pub struct Gate {
    overlay: usize,
    _instance: Instance,
    commands: mpsc::Sender<Command>,
    generation: Arc<AtomicU32>,
    view: Arc<AtomicU8>,
    canvas: Arc<Mutex<Option<Placement>>>,
    settings_inputs: Arc<Mutex<SettingsInbox>>,
    panel_raw_wheel: Arc<AtomicBool>,
    settings_data: Arc<Mutex<Option<Arc<SettingsData>>>>,
    back_requested: Arc<AtomicBool>,
    match_toggle_requested: Arc<AtomicBool>,
    release_resources: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Gate {
    pub fn spawn(
        ctx: egui::Context,
        overlay: usize,
        configured_exe: Option<PathBuf>,
        instance: Instance,
        dir: PathBuf,
        parent: u32,
        bindings: Bindings,
    ) -> AppResult<Self> {
        configure_overlay_window(overlay as HWND)?;
        let settings_file = df_overlay::settings::file_path(&dir);
        let (commands, inbox) = mpsc::channel();
        let settings_inputs = Arc::new(Mutex::new(SettingsInbox::default()));
        let settings_sender = Arc::clone(&settings_inputs);
        let panel_raw_wheel = Arc::new(AtomicBool::new(false));
        let panel_raw_wheel_for_thread = Arc::clone(&panel_raw_wheel);
        let settings_data = Arc::new(Mutex::new(None));
        let settings_for_thread = Arc::clone(&settings_data);
        let generation = Arc::new(AtomicU32::new(0));
        let view = Arc::new(AtomicU8::new(OverlayView::Lobby as u8));
        let canvas = Arc::new(Mutex::new(None));
        let back_requested = Arc::new(AtomicBool::new(false));
        let match_toggle_requested = Arc::new(AtomicBool::new(false));
        let match_toggle_for_thread = Arc::clone(&match_toggle_requested);
        let release_resources = Arc::new(AtomicBool::new(false));
        let release_for_thread = Arc::clone(&release_resources);
        let stop = Arc::new(AtomicBool::new(false));
        let generation_for_thread = Arc::clone(&generation);
        let view_for_thread = Arc::clone(&view);
        let canvas_for_thread = Arc::clone(&canvas);
        let back_for_thread = Arc::clone(&back_requested);
        let stop_for_thread = Arc::clone(&stop);
        let quit = instance.quit.as_raw_handle() as usize;
        let parent_handle = watch_process(parent)?;
        let worker = thread::Builder::new()
            .name("df-window-gate".into())
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut gate = WindowGate {
                        overlay: overlay as HWND,
                        configured_exe,
                        dir,
                        ctx,
                        generation: generation_for_thread,
                        view: view_for_thread,
                        canvas: canvas_for_thread,
                        settings_inputs: settings_sender,
                        panel_raw_wheel: panel_raw_wheel_for_thread,
                        settings_data: settings_for_thread,
                        chrome: ChromeSampler::new(),
                        settings_watch: SettingsWatch::default(),
                        chrome_checked: None,
                        settings_activity: None,
                        settings_return: None,
                        previous_pointer: None,
                        back_requested: back_for_thread,
                        match_toggle_requested: match_toggle_for_thread,
                        release_resources: release_for_thread,
                        hidden_since: Some(Instant::now()),
                        bindings,
                        settings_file,
                        bindings_checked: None,
                        bindings_stamp: None,
                        desktops: Desktops::connect(),
                        visible: None,
                        lobby_focused: false,
                        fullscreen_menu: false,
                        cursor_lost_since: None,
                        previous_foreground: null_mut(),
                        foreground_game: None,
                        previous_keys: None,
                        map_cursor: MapCursor::default(),
                        held: [false; 256],
                        placement: None,
                    };
                    gate.run(
                        inbox,
                        stop_for_thread,
                        quit as HANDLE,
                        parent_handle.as_raw_handle(),
                    );
                }));
                if outcome.is_err() {
                    std::process::exit(1);
                }
            })?;
        Ok(Self {
            overlay,
            _instance: instance,
            commands,
            generation,
            view,
            canvas,
            settings_inputs,
            panel_raw_wheel,
            settings_data,
            back_requested,
            match_toggle_requested,
            release_resources,
            stop,
            worker: Some(worker),
        })
    }

    pub fn hide(&self) {
        let _ = self.commands.send(Command::Hide);
    }

    pub fn generation(&self) -> u32 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn view(&self) -> OverlayView {
        read_view(&self.view)
    }

    pub fn canvas(&self) -> [i32; 4] {
        self.canvas
            .lock()
            .unwrap()
            .map_or([0; 4], |p| self.local_rect(p.client))
    }

    pub fn viewport(&self) -> [i32; 4] {
        self.canvas.lock().unwrap().map_or([0; 4], |p| {
            self.local_rect([p.x, p.y, p.x + p.width, p.y + p.height])
        })
    }

    fn local_rect(&self, [l, t, r, b]: [i32; 4]) -> [i32; 4] {
        let [x, y] = screen_to_overlay(self.overlay, [l, t]);
        [x, y, x + r - l, y + b - t]
    }

    pub fn show_settings(&self) {
        let _ = self.commands.send(Command::ShowSettings);
    }

    pub fn settings_inputs(&self) -> impl Iterator<Item = SettingsInput> {
        std::mem::take(&mut self.settings_inputs.lock().unwrap().0).into_iter()
    }

    pub fn panel_raw_wheel(&self) -> bool {
        self.panel_raw_wheel.load(Ordering::Acquire)
    }

    pub fn settings_data(&self) -> Option<Arc<SettingsData>> {
        self.settings_data.lock().unwrap().clone()
    }

    pub fn take_back_request(&self) -> bool {
        self.back_requested.swap(false, Ordering::AcqRel)
    }
    pub fn take_match_toggle(&self) -> bool {
        self.match_toggle_requested.swap(false, Ordering::AcqRel)
    }
    pub fn take_resource_release(&self) -> bool {
        self.release_resources.swap(false, Ordering::AcqRel)
    }
}

fn read_view(view: &AtomicU8) -> OverlayView {
    match view.load(Ordering::Acquire) {
        value if value == OverlayView::Match as u8 => OverlayView::Match,
        value if value == OverlayView::Settings as u8 => OverlayView::Settings,
        _ => OverlayView::Lobby,
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct WindowGate {
    overlay: HWND,
    configured_exe: Option<PathBuf>,
    dir: PathBuf,
    ctx: egui::Context,
    generation: Arc<AtomicU32>,
    view: Arc<AtomicU8>,
    canvas: Arc<Mutex<Option<Placement>>>,
    settings_inputs: Arc<Mutex<SettingsInbox>>,
    panel_raw_wheel: Arc<AtomicBool>,
    settings_data: Arc<Mutex<Option<Arc<SettingsData>>>>,
    chrome: Option<ChromeSampler>,
    settings_watch: SettingsWatch,
    chrome_checked: Option<Instant>,
    settings_activity: Option<Instant>,
    settings_return: Option<(GameWindow, Instant)>,
    previous_pointer: Option<[i32; 2]>,
    back_requested: Arc<AtomicBool>,
    match_toggle_requested: Arc<AtomicBool>,
    release_resources: Arc<AtomicBool>,
    hidden_since: Option<Instant>,
    bindings: Bindings,
    settings_file: PathBuf,
    bindings_checked: Option<Instant>,
    bindings_stamp: Option<(SystemTime, u64)>,
    desktops: Option<Desktops>,

    visible: Option<GameWindow>,
    lobby_focused: bool,
    fullscreen_menu: bool,
    cursor_lost_since: Option<Instant>,
    previous_foreground: HWND,
    foreground_game: Option<GameWindow>,
    previous_keys: Option<PressedKeys>,
    map_cursor: MapCursor,
    held: [bool; 256],
    placement: Option<Placement>,
}

impl WindowGate {
    fn run(
        &mut self,
        commands: mpsc::Receiver<Command>,
        stop: Arc<AtomicBool>,
        quit: HANDLE,
        parent: HANDLE,
    ) {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let mut input = RawInput::new();
        let mut last_input_attempt = Instant::now();
        let handles = [quit, parent];
        let mut wait_result = None;
        while !stop.load(Ordering::Acquire) {
            let cycle_started = Instant::now();
            if self.visible.is_none()
                && self
                    .hidden_since
                    .is_some_and(|time| time.elapsed() >= Duration::from_secs(20))
            {
                self.hidden_since = None;
                self.release_resources.store(true, Ordering::Release);
                unsafe {
                    PostMessageW(self.overlay, RELEASE_SURFACE, 0, 0);
                }
                self.ctx.request_repaint();
            }
            let should_exit = match wait_result {
                None | Some(WAIT_FAILED) => signaled(quit) || signaled(parent),

                Some(result) => {
                    (WAIT_OBJECT_0..WAIT_OBJECT_0 + handles.len() as u32).contains(&result)
                }
            };
            if should_exit {
                std::process::exit(0);
            }
            let foreground = unsafe { GetForegroundWindow() };
            if foreground != self.previous_foreground
                || self.foreground_game.is_some_and(|game| !game.still_open())
            {
                self.map_cursor.reset();
                self.previous_foreground = foreground;
                self.foreground_game =
                    GameWindow::match_window(foreground, self.configured_exe.as_deref());
            }
            self.lobby_focused |= !self.fullscreen_menu
                && self.visible.is_some()
                && read_view(&self.view) == OverlayView::Lobby
                && foreground == self.overlay;
            match commands.try_recv() {
                Ok(Command::Hide) => {
                    self.settings_return = None;
                    self.hide(true);
                }
                Ok(Command::ShowSettings)
                    if read_view(&self.view) == OverlayView::Lobby
                        && self.visible.is_some_and(|game| {
                            foreground == self.overlay || foreground == game.hwnd
                        }) =>
                {
                    self.show(OverlayView::Settings);
                }
                _ => {}
            }
            let eligible =
                self.foreground_game.is_some() || self.lobby_focused && foreground == self.overlay;
            if eligible && input.is_none() && last_input_attempt.elapsed() >= Duration::from_secs(2)
            {
                input = RawInput::new();
                last_input_attempt = Instant::now();
            }
            let raw_keyboard = self.inputs(foreground, eligible, input.as_mut());

            if let Some(game) = self.visible {
                let mode = read_view(&self.view);
                let overlay_has_focus = foreground == self.overlay && !is_cloaked(self.overlay);
                let active = game.still_open()
                    && if self.lobby_focused {
                        overlay_has_focus
                    } else {
                        foreground == game.hwnd
                            || mode == OverlayView::Settings && overlay_has_focus
                    };
                if mode == OverlayView::Lobby
                    && self.fullscreen_menu
                    && foreground == game.hwnd
                    && !game_cursor_free()
                {
                    let since = self.cursor_lost_since.get_or_insert(cycle_started);
                    if since.elapsed() >= Duration::from_millis(150) {
                        self.settings_return = None;
                        self.hide(false);
                        continue;
                    }
                } else {
                    self.cursor_lost_since = None;
                }
                if !active {
                    if mode == OverlayView::Settings
                        && self.settings_watch.has_tab()
                        && game.exists()
                        && foreground != game.hwnd
                    {
                        self.settings_return = Some((game, Instant::now()));
                    }
                    self.hide(false);
                } else {
                    match Placement::from_game(game) {
                        Some(placement) if self.placement.as_ref() == Some(&placement) => (),
                        Some(placement) if placement.apply(self.overlay, mode, false) => {
                            self.set_placement(placement)
                        }
                        _ => {
                            if mode == OverlayView::Settings
                                && self.settings_watch.has_tab()
                                && game.exists()
                            {
                                self.settings_return = Some((game, Instant::now()));
                            }
                            self.hide(true);
                        }
                    }
                }
            }
            if self.visible.is_none()
                && let Some((game, retry_at)) = self.settings_return
            {
                if !game.exists() {
                    self.settings_return = None;
                } else if game.hwnd == foreground && game.still_open() && Instant::now() >= retry_at
                {
                    self.settings_return =
                        Some((game, Instant::now() + Duration::from_millis(250)));
                    if Placement::from_game(game).is_some() {
                        self.settings_return = None;
                        self.show(OverlayView::Settings);
                    }
                }
            }

            let settings_open =
                self.visible.is_some() && read_view(&self.view) == OverlayView::Settings;

            let mut timeout = if settings_open {
                16
            } else if eligible && !raw_keyboard {
                8
            } else {
                25
            };
            if self.map_input_enabled()
                && let Some(delay) = self
                    .map_cursor
                    .next_sample_delay(self.visible.is_some(), Instant::now())
            {
                timeout = timeout.min(delay.as_nanos().div_ceil(1_000_000) as u32);
            }
            if settings_open && self.visible.is_some_and(|game| game.hwnd == foreground) {
                self.check_settings_chrome();
                if let Some(last) = self.chrome_checked {
                    let remaining = self.chrome_interval().saturating_sub(last.elapsed());
                    timeout = timeout.min(remaining.as_nanos().div_ceil(1_000_000) as u32);
                }
            }
            let mut result = unsafe {
                MsgWaitForMultipleObjectsEx(
                    handles.len() as u32,
                    handles.as_ptr(),
                    timeout,
                    QS_RAWINPUT | QS_HOTKEY,
                    MWMO_INPUTAVAILABLE,
                )
            };

            if (settings_open || self.panel_raw_wheel.load(Ordering::Relaxed))
                && result == WAIT_OBJECT_0 + handles.len() as u32
            {
                let remaining = Duration::from_millis(16).saturating_sub(cycle_started.elapsed());
                if !remaining.is_zero() {
                    let waited = unsafe {
                        WaitForMultipleObjects(
                            handles.len() as u32,
                            handles.as_ptr(),
                            0,
                            remaining.as_millis().max(1) as u32,
                        )
                    };
                    if (WAIT_OBJECT_0..WAIT_OBJECT_0 + handles.len() as u32).contains(&waited) {
                        result = waited;
                    }
                }
            }
            wait_result = Some(result);
            if result == WAIT_FAILED {
                thread::sleep(Duration::from_millis(u64::from(timeout)));
            }
        }
    }

    fn send_pointer(&self, position: Option<[i32; 2]>, action: PointerAction) {
        let view = read_view(&self.view);
        if self.visible.is_some()
            && (view == OverlayView::Settings
                || (view == OverlayView::Match
                    || self.fullscreen_menu && view == OverlayView::Lobby)
                    && matches!(action, PointerAction::Wheel(_)))
        {
            self.settings_inputs.lock().unwrap().push(SettingsInput {
                generation: self.generation.load(Ordering::Relaxed),
                position,
                action,
            });
            self.ctx.request_repaint();
        }
    }

    fn set_placement(&mut self, placement: Placement) {
        self.placement = Some(placement);
        *self.canvas.lock().unwrap() = Some(placement);
        self.ctx.request_repaint();
    }

    fn show(&mut self, view: OverlayView) {
        let (game, placement) = if let Some(game) = self.visible {
            (game, self.placement)
        } else {
            let foreground = unsafe { GetForegroundWindow() };
            let Some(game) = GameWindow::match_window(foreground, self.configured_exe.as_deref())
            else {
                return;
            };
            let Some(placement) = Placement::from_game(game) else {
                log(
                    &self.dir,
                    "오버레이 표시 실패 · 게임 창 영역을 찾지 못했습니다.",
                );
                return;
            };
            if self
                .desktops
                .as_ref()
                .is_some_and(|desktops| !desktops.align_overlay(game.hwnd, self.overlay))
            {
                log(
                    &self.dir,
                    "오버레이 표시 실패 · 게임 가상 데스크톱을 연결하지 못했습니다.",
                );
                return;
            }
            (game, Some(placement))
        };
        let fullscreen_menu = view != OverlayView::Match
            && game
                .fullscreen_selected()
                .unwrap_or_else(|| placement.is_some_and(|p| p.fills_monitor));
        if fullscreen_menu
            && (!game_cursor_free()
                || self.visible.is_some() && read_view(&self.view) == OverlayView::Match
                || self.map_cursor.opening(Instant::now()))
        {
            self.settings_return = None;
            return;
        }
        let settings_data = if view == OverlayView::Settings {
            match store::load_settings(&self.dir) {
                Ok(data) => Some(Arc::new(data)),
                Err(error) => {
                    log(&self.dir, &format!("설정 번역을 열지 못했습니다. {error}"));
                    return;
                }
            }
        } else {
            None
        };
        let generation = self
            .generation
            .load(Ordering::Relaxed)
            .wrapping_add(1)
            .max(1);
        let (message, target) = match view {
            OverlayView::Lobby => (
                PREPARE_LOBBY,
                if fullscreen_menu {
                    0
                } else {
                    game.hwnd as LPARAM
                },
            ),
            OverlayView::Match => (PREPARE_MAP, 0),
            OverlayView::Settings => (PREPARE_SETTINGS, game.hwnd as LPARAM),
        };
        if unsafe { PostMessageW(self.overlay, message, generation as WPARAM, target) } == 0 {
            log(&self.dir, "오버레이 창에 표시 준비를 요청하지 못했습니다.");
            return;
        }
        if let Some(placement) = placement {
            if !placement.apply(self.overlay, view, true) {
                log(
                    &self.dir,
                    &format!("게임 위 창 표시 실패: {}", std::io::Error::last_os_error()),
                );
                unsafe {
                    PostMessageW(self.overlay, HIDE_OVERLAY, 0, 0);
                }
                return;
            }
            self.set_placement(placement);
            self.visible = Some(game);
        }
        self.previous_pointer = None;
        self.hidden_since = None;
        self.lobby_focused = false;
        self.fullscreen_menu = fullscreen_menu;
        self.cursor_lost_since = None;
        self.settings_watch = SettingsWatch::default();
        self.settings_activity = None;
        self.chrome_checked = None;
        self.settings_return = None;
        *self.settings_data.lock().unwrap() = settings_data;
        if view != OverlayView::Match {
            self.map_cursor.reset();
        }
        self.view.store(view as u8, Ordering::Release);
        self.generation.store(generation, Ordering::Release);
        self.ctx.request_repaint();
    }

    fn hide(&mut self, restore_game: bool) {
        let Some(game) = self.visible.take() else {
            return;
        };
        if read_view(&self.view) == OverlayView::Settings {
            self.settings_data.lock().unwrap().take();
            self.settings_inputs.lock().unwrap().0.clear();
            self.settings_watch = SettingsWatch::default();
            self.held.fill(false);
            self.previous_keys = None;
        }
        self.back_requested.store(false, Ordering::Release);
        let target = if restore_game && game.exists() {
            game.hwnd as LPARAM
        } else {
            0
        };
        unsafe {
            PostMessageW(self.overlay, HIDE_OVERLAY, 0, target);
        }
        self.lobby_focused = false;
        self.fullscreen_menu = false;
        self.cursor_lost_since = None;
        self.placement = None;
        self.hidden_since = Some(Instant::now());
        self.ctx.request_repaint();
    }
}

fn signaled(handle: HANDLE) -> bool {
    !handle.is_null() && unsafe { WaitForSingleObject(handle, 0) == WAIT_OBJECT_0 }
}
