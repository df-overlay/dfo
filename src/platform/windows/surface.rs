use super::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ClipCursor, GetClipCursor, WM_SETFOCUS, WM_WINDOWPOSCHANGED,
};

pub(super) struct Region(pub(super) HRGN);

impl Region {
    pub(super) fn rectangle([left, top, right, bottom]: [i32; 4]) -> std::io::Result<Self> {
        let handle = unsafe { CreateRectRgn(left, top, right, bottom) };
        if handle.is_null() {
            return Err(std::io::Error::other("CreateRectRgn failed"));
        }
        Ok(Self(handle))
    }

    pub(super) fn panels(rectangles: &[[i32; 4]]) -> std::io::Result<Self> {
        let merged = Self::rectangle([0; 4])?;
        for &rect in rectangles {
            let panel = Self::rectangle(rect)?;
            if unsafe { CombineRgn(merged.0, merged.0, panel.0, RGN_OR) } == 0 {
                return Err(std::io::Error::other("CombineRgn failed"));
            }
        }
        Ok(merged)
    }

    pub(super) fn apply(self, hwnd: HWND, redraw: bool) -> std::io::Result<()> {
        if unsafe { SetWindowRgn(hwnd, self.0, redraw.into()) } == 0 {
            return Err(std::io::Error::other("SetWindowRgn failed"));
        }

        std::mem::forget(self);
        Ok(())
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0);
        }
    }
}

#[derive(Default)]
pub(super) struct Presentation {
    pub(super) generation: Cell<usize>,
    pub(super) lobby_input: Cell<bool>,
    pub(super) compact_surface: Cell<bool>,
    pub(super) focus_target: Cell<HWND>,
    pub(super) frame_id: Cell<usize>,
    pub(super) region_needs_refresh: Cell<bool>,
    pub(super) pending: RefCell<Option<(usize, Region)>>,
    pub(super) surface: Cell<Option<[i32; 4]>>,
}

pub fn screen_to_overlay(hwnd: usize, [x, y]: [i32; 2]) -> [i32; 2] {
    let mut point = POINT { x, y };
    unsafe {
        ScreenToClient(hwnd as HWND, &mut point);
    }
    [point.x, point.y]
}

pub fn fit_overlay_surface(
    hwnd: usize,
    generation: u32,
    rectangles: &[[i32; 4]],
) -> std::io::Result<bool> {
    let hwnd = hwnd as HWND;
    let state = unsafe { GetPropW(hwnd, PRESENTATION_PROP) }.cast::<Presentation>();
    if state.is_null() {
        return Ok(false);
    }
    let state = unsafe { &*state };
    if state.generation.get() != generation as usize || unsafe { IsWindowVisible(hwnd) } == 0 {
        return Ok(false);
    }

    if !state.compact_surface.get() {
        return Ok(false);
    }
    let mut current = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut current) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let bounds = rectangles.iter().copied().reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    });
    let Some([l, t, r, b]) = bounds else {
        return Ok(false);
    };
    let desired = [
        current.left + l - 2,
        current.top + t - 2,
        current.left + r + 2,
        current.top + b + 2,
    ];
    if desired == [current.left, current.top, current.right, current.bottom] {
        return Ok(false);
    }
    state.surface.set(Some(desired));
    if unsafe { PostMessageW(hwnd, RESIZE_SURFACE, generation as WPARAM, 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(true)
}

pub fn overlay_region_needs_refresh(hwnd: usize) -> bool {
    let data = unsafe { GetPropW(hwnd as HWND, PRESENTATION_PROP) }.cast::<Presentation>();
    !data.is_null() && unsafe { (*data).region_needs_refresh.get() }
}

pub fn present_overlay(
    hwnd: usize,
    generation: u32,
    rectangles: &[[i32; 4]],
) -> std::io::Result<bool> {
    let hwnd = hwnd as HWND;
    let data = unsafe { GetPropW(hwnd, PRESENTATION_PROP) }.cast::<Presentation>();
    if data.is_null() {
        return Err(std::io::Error::other(
            "Overlay window subclass is unavailable",
        ));
    }
    let state = unsafe { &*data };
    let generation = generation as usize;
    if generation != state.generation.get() || unsafe { IsWindowVisible(hwnd) } == 0 {
        return Ok(false);
    }
    let region = Region::panels(rectangles)?;
    let frame_id = state.frame_id.get().wrapping_add(1);
    if unsafe { PostMessageW(hwnd, PRESENT_FRAME, frame_id, 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    state.frame_id.set(frame_id);
    state.pending.replace(Some((generation, region)));
    Ok(true)
}

pub(super) fn cursor_info() -> Option<CURSORINFO> {
    let mut cursor = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    (unsafe { GetCursorInfo(&mut cursor) } != 0).then_some(cursor)
}

pub(super) fn cursor_visible() -> Option<bool> {
    let cursor = cursor_info()?;
    (cursor.flags & CURSOR_SUPPRESSED == 0)
        .then_some(cursor.flags & CURSOR_SHOWING != 0 && !cursor.hCursor.is_null())
}

pub fn drag_pointer_position(hwnd: usize) -> Option<[i32; 2]> {
    let hwnd = hwnd as HWND;
    let button = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } == 0 {
        VK_LBUTTON
    } else {
        VK_RBUTTON
    };
    let mut point = POINT::default();
    if unsafe {
        IsWindowVisible(hwnd) == 0
            || GetAsyncKeyState(i32::from(button)) >= 0
            || GetCursorPos(&mut point) == 0
            || ScreenToClient(hwnd, &mut point) == 0
    } {
        return None;
    }
    Some([point.x, point.y])
}

pub fn lobby_pointer_position(hwnd: usize) -> Option<[i32; 2]> {
    let window = hwnd as HWND;
    if !has_focus(hwnd) {
        return None;
    }
    let mut point = POINT::default();
    unsafe {
        if GetCursorPos(&mut point) == 0
            || WindowFromPoint(point) != window
            || ScreenToClient(window, &mut point) == 0
        {
            return None;
        }
    }
    Some([point.x, point.y])
}

pub fn release_drag(hwnd: usize) {
    unsafe {
        PostMessageW(hwnd as HWND, WM_LBUTTONUP, 0, 0);
    }
}

pub fn has_focus(hwnd: usize) -> bool {
    unsafe { GetForegroundWindow() == hwnd as HWND }
}

pub fn overlay_is_visible(hwnd: usize) -> bool {
    unsafe { IsWindowVisible(hwnd as HWND) != 0 }
}

pub(super) fn configure_overlay_window(hwnd: HWND) -> AppResult<()> {
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{WS_CAPTION, WS_THICKFRAME};
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(
            hwnd,
            GWL_STYLE,
            style & !((WS_CAPTION | WS_THICKFRAME) as isize),
        );
    }
    Region::rectangle([0; 4])?.apply(hwnd, false)?;
    let disable_transitions = 1_i32;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            (&disable_transitions as *const i32).cast(),
            size_of::<i32>() as u32,
        );
    }
    let mut state = Box::<Presentation>::default();
    let data = &mut *state as *mut Presentation;
    if unsafe { SetPropW(hwnd, PRESENTATION_PROP, data.cast()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    if unsafe {
        SetWindowSubclass(
            hwnd,
            Some(overlay_window_proc),
            OVERLAY_SUBCLASS,
            data as usize,
        )
    } == 0
    {
        unsafe {
            RemovePropW(hwnd, PRESENTATION_PROP);
        }
        return Err("오버레이 창의 표시 및 포커스 제어를 설정하지 못했습니다.".into());
    }
    let _ = Box::into_raw(state);
    set_lobby_input(hwnd, false);

    if unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

pub(super) fn set_lobby_input(hwnd: HWND, enabled: bool) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let flag = WS_EX_NOACTIVATE as isize;
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            if enabled { style & !flag } else { style | flag },
        );
    }
}

fn cursor_pinned() -> Option<bool> {
    let mut clip = RECT::default();
    (unsafe { GetClipCursor(&mut clip) } != 0).then(|| {
        (0..=1).contains(&(i64::from(clip.right) - i64::from(clip.left)))
            && (0..=1).contains(&(i64::from(clip.bottom) - i64::from(clip.top)))
    })
}

pub(super) fn game_cursor_free() -> bool {
    cursor_visible() == Some(true) && cursor_pinned() == Some(false)
}

fn release_pinned_lobby_cursor(hwnd: HWND) {
    if unsafe { GetForegroundWindow() } == hwnd && cursor_pinned() == Some(true) {
        unsafe { ClipCursor(std::ptr::null()) };
    }
}

fn activate_lobby(hwnd: HWND, state: &Presentation, retry_on_frame: bool) {
    let game = state.focus_target.get();
    if game.is_null() {
        return;
    }
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.is_null() && retry_on_frame {
        return;
    }
    state.focus_target.set(null_mut());
    if foreground != game {
        return;
    }
    let generation = state.generation.get();
    unsafe { SetForegroundWindow(hwnd) };
    if retry_on_frame
        && state.generation.get() == generation
        && unsafe { GetForegroundWindow() } == game
    {
        state.focus_target.set(game);
    }
}

pub(super) unsafe extern "system" fn overlay_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let state = unsafe { &*(data as *const Presentation) };
    let lobby_input = state.lobby_input.get();
    match message {
        windows_sys::Win32::UI::WindowsAndMessaging::WM_NCCALCSIZE => return 0,
        RESIZE_SURFACE => {
            if state.generation.get() == wparam
                && unsafe { IsWindowVisible(hwnd) } != 0
                && let Some([l, t, r, b]) = state.surface.take()
            {
                state.pending.replace(None);
                let _ = Region::rectangle([0; 4]).and_then(|r| r.apply(hwnd, false));
                state.region_needs_refresh.set(true);
                unsafe {
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        l,
                        t,
                        (r - l).max(1),
                        (b - t).max(1),
                        SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
                    );
                    RedrawWindow(hwnd, std::ptr::null(), null_mut(), RDW_INTERNALPAINT);
                }
            }
            return 0;
        }
        RELEASE_SURFACE if unsafe { IsWindowVisible(hwnd) } == 0 => {
            unsafe {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    1,
                    1,
                    SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
                );
            }
            return 0;
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_NCPAINT => return 0,
        windows_sys::Win32::UI::WindowsAndMessaging::WM_NCACTIVATE => {
            return unsafe { DefSubclassProc(hwnd, message, wparam, -1) };
        }
        WM_ERASEBKGND => return 1,
        PREPARE_LOBBY | PREPARE_MAP | PREPARE_SETTINGS => {
            state.generation.set(wparam);
            state.region_needs_refresh.set(false);
            state.pending.replace(None);
            let lobby = message == PREPARE_LOBBY && lparam != 0;
            state.compact_surface.set(message == PREPARE_SETTINGS);
            state
                .focus_target
                .set(if lobby { lparam as HWND } else { null_mut() });
            state.lobby_input.set(lobby);
            set_lobby_input(hwnd, lobby);
            let _ = Region::rectangle([0; 4]).and_then(|region| region.apply(hwnd, true));
            if lobby && unsafe { IsWindowVisible(hwnd) } != 0 {
                activate_lobby(hwnd, state, true);
            } else if message == PREPARE_SETTINGS && lparam != 0 && has_focus(hwnd as usize) {
                focus_game(lparam as usize);
            }
            return 0;
        }
        PRESENT_FRAME => {
            if wparam != state.frame_id.get() {
                return 0;
            }
            let frame = state.pending.take();
            if let Some((generation, region)) = frame
                && generation == state.generation.get()
                && unsafe { IsWindowVisible(hwnd) } != 0
            {
                if region.apply(hwnd, true).is_err() {
                    return 0;
                }
                state.region_needs_refresh.set(false);
                if lobby_input {
                    activate_lobby(hwnd, state, false);
                    release_pinned_lobby_cursor(hwnd);
                }
            }
            return 0;
        }
        HIDE_OVERLAY => {
            state.generation.set(0);
            state.region_needs_refresh.set(false);
            state.pending.replace(None);
            state.focus_target.set(null_mut());
            let _ = Region::rectangle([0; 4]).and_then(|region| region.apply(hwnd, true));
            if lobby_input && lparam != 0 && has_focus(hwnd as usize) {
                focus_game(lparam as usize);
            }
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            state.lobby_input.set(false);
            set_lobby_input(hwnd, false);
            return 0;
        }
        WM_MOUSEACTIVATE => {
            return if lobby_input {
                MA_ACTIVATE
            } else {
                MA_NOACTIVATE
            } as LRESULT;
        }
        WM_WINDOWPOSCHANGED if lobby_input && lparam != 0 => {
            if unsafe { (*(lparam as *const WINDOWPOS)).flags } & SWP_SHOWWINDOW != 0 {
                activate_lobby(hwnd, state, true);
            }
        }
        WM_SETFOCUS if lobby_input => release_pinned_lobby_cursor(hwnd),
        WM_KILLFOCUS if lobby_input => {
            let mut screen = POINT::default();
            unsafe {
                if GetCursorPos(&mut screen) != 0 && WindowFromPoint(screen) == hwnd {
                    let arrow = LoadCursorW(null_mut(), IDC_ARROW);
                    if !arrow.is_null() {
                        SetCursor(arrow);
                    }
                }
            }
        }
        _ => {}
    }
    if message == WM_WINDOWPOSCHANGING && lparam != 0 {
        let placement = unsafe { &mut *(lparam as *mut WINDOWPOS) };
        placement.flags &= !SWP_SHOWWINDOW;
        if !lobby_input {
            placement.flags |= SWP_NOACTIVATE;
        }
    } else if message == WM_STYLECHANGING && lparam != 0 {
        let styles = unsafe { &mut *(lparam as *mut STYLESTRUCT) };
        match wparam as i32 {
            GWL_STYLE => {
                styles.styleNew = (styles.styleNew
                    & !(WS_VISIBLE
                        | windows_sys::Win32::UI::WindowsAndMessaging::WS_CAPTION
                        | windows_sys::Win32::UI::WindowsAndMessaging::WS_THICKFRAME))
                    | (styles.styleOld & WS_VISIBLE)
            }
            GWL_EXSTYLE if lobby_input => styles.styleNew &= !WS_EX_NOACTIVATE,
            GWL_EXSTYLE => styles.styleNew |= WS_EX_NOACTIVATE,
            _ => (),
        }
    } else if message == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(overlay_window_proc), id);
            RemovePropW(hwnd, PRESENTATION_PROP);
            drop(Box::from_raw(data as *mut Presentation));
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Placement {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) client: [i32; 4],
    pub(super) fills_monitor: bool,
}

impl Placement {
    pub(super) fn from_game(game: GameWindow) -> Option<Self> {
        let mut rect = RECT::default();
        let mut origin = POINT::default();
        if unsafe {
            GetClientRect(game.hwnd, &mut rect) == 0 || ClientToScreen(game.hwnd, &mut origin) == 0
        } {
            return None;
        }
        rect = RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x + rect.right,
            bottom: origin.y + rect.bottom,
        };

        let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if monitor.is_null() || unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return None;
        }
        Self::on_monitor(rect, info.rcMonitor)
    }

    pub(super) fn on_monitor(client: RECT, monitor: RECT) -> Option<Self> {
        let x = client.left.max(monitor.left);
        let y = client.top.max(monitor.top);
        let width = client.right.min(monitor.right) - x;
        let height = client.bottom.min(monitor.bottom) - y;
        if width < 320 || height < 240 {
            return None;
        }
        Some(Self {
            x,
            y,
            width,
            height,
            client: [client.left, client.top, client.right, client.bottom],
            fills_monitor: x == monitor.left
                && y == monitor.top
                && x + width == monitor.right
                && y + height == monitor.bottom,
        })
    }

    pub(super) fn pointer(&self) -> Option<[i32; 2]> {
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&mut point) } == 0 {
            return None;
        }
        let x = point.x - self.x;
        let y = point.y - self.y;
        (x >= 0 && y >= 0 && x < self.width && y < self.height).then_some([point.x, point.y])
    }

    fn surface_width(&self, view: OverlayView) -> i32 {
        self.width + i32::from(self.fills_monitor && view != OverlayView::Settings)
    }

    pub(super) fn apply(&self, overlay: HWND, view: OverlayView, show: bool) -> bool {
        let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS | SWP_NOSENDCHANGING;
        unsafe {
            SetWindowPos(
                overlay,
                HWND_TOPMOST,
                self.x,
                self.y,
                self.surface_width(view),
                self.height,
                flags | if show { SWP_SHOWWINDOW } else { 0 },
            ) != 0
        }
    }
}
