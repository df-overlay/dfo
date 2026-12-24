use crate::bindings::normalize;
use std::{
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        UI::{
            Input::{
                GetRawInputData,
                KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey},
                RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RAWKEYBOARD, RAWMOUSE, RID_INPUT,
                RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
                RegisterRawInputDevices,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, HWND_MESSAGE,
                MSG, PM_REMOVE, PeekMessageW, RI_KEY_BREAK, RI_MOUSE_LEFT_BUTTON_DOWN,
                RI_MOUSE_LEFT_BUTTON_UP, RI_MOUSE_WHEEL, WM_HOTKEY, WM_INPUT,
            },
        },
    },
    core::w,
};

#[derive(Clone, Copy)]
pub struct KeyEvent {
    pub key: u16,
    pub down: bool,
}

#[derive(Clone, Copy)]
pub enum InputEvent {
    Key(KeyEvent),
    Primary(bool),
    Wheel(i16),
}

pub struct RawInput {
    window: HWND,
    keyboard: Registration,
    mouse: Registration,
    requested_hotkey: Option<(u32, u16)>,
    hotkey_registered: bool,
}

#[derive(Default)]
struct Registration {
    listening: bool,
    retry_after: Option<Instant>,
}

impl RawInput {
    pub fn new() -> Option<Self> {
        let window = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                null(),
            )
        };
        (!window.is_null()).then_some(Self {
            window,
            keyboard: Registration::default(),
            mouse: Registration::default(),
            requested_hotkey: None,
            hotkey_registered: false,
        })
    }

    pub fn lobby_hotkey(&mut self, chord: Option<(u32, u16)>) -> (bool, bool) {
        const ID: i32 = 1;
        let mut message = MSG::default();
        let changed = self.requested_hotkey != chord;
        if changed && self.hotkey_registered {
            unsafe { UnregisterHotKey(self.window, ID) };
        }
        let mut pressed = false;
        while unsafe { PeekMessageW(&mut message, self.window, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }
            != 0
        {
            if !changed && self.hotkey_registered && message.wParam == ID as usize {
                pressed = !pressed;
            }
        }
        if changed {
            self.requested_hotkey = chord;
            self.hotkey_registered = chord.is_some_and(|(modifiers, key)| unsafe {
                RegisterHotKey(self.window, ID, modifiers | MOD_NOREPEAT, u32::from(key)) != 0
            });
        }
        (self.hotkey_registered, pressed)
    }

    pub fn listen(&mut self, keyboard: bool, mouse: bool) -> bool {
        self.mouse.listen(self.window, 2, mouse);
        self.keyboard.listen(self.window, 6, keyboard)
    }

    pub fn mouse_listening(&self) -> bool {
        self.mouse.listening
    }

    pub fn drain(&self, foreground: Option<HWND>, mut accept: impl FnMut(InputEvent)) {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, self.window, WM_INPUT, WM_INPUT, PM_REMOVE) } != 0
        {
            if foreground.is_some_and(|expected| unsafe { GetForegroundWindow() } == expected) {
                read_input(message.lParam, &mut accept);
            }
            unsafe {
                DefWindowProcW(self.window, message.message, message.wParam, message.lParam);
            }
        }
    }
}

impl Registration {
    fn listen(&mut self, window: HWND, usage: u16, enabled: bool) -> bool {
        if !enabled {
            self.retry_after = None;
        }
        if enabled == self.listening || self.retry_after.is_some_and(|until| Instant::now() < until)
        {
            return self.listening;
        }

        let device = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: usage,
            dwFlags: if enabled {
                RIDEV_INPUTSINK
            } else {
                RIDEV_REMOVE
            },
            hwndTarget: if enabled { window } else { null_mut() },
        };
        let success =
            unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) } != 0;
        if success {
            self.listening = enabled;
            self.retry_after = None;
        } else if enabled {
            self.retry_after = Some(Instant::now() + Duration::from_secs(2));
        }
        self.listening
    }
}

impl Drop for RawInput {
    fn drop(&mut self) {
        self.lobby_hotkey(None);
        self.listen(false, false);
        unsafe {
            DestroyWindow(self.window);
        }
    }
}

fn read_input(raw: isize, accept: &mut impl FnMut(InputEvent)) {
    let mut input = RAWINPUT::default();
    let mut bytes = size_of::<RAWINPUT>() as u32;
    let read = unsafe {
        GetRawInputData(
            raw as _,
            RID_INPUT,
            (&mut input as *mut RAWINPUT).cast(),
            &mut bytes,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX {
        return;
    }
    let data_bytes = (read as usize).saturating_sub(size_of::<RAWINPUTHEADER>());
    match input.header.dwType {
        RIM_TYPEKEYBOARD if data_bytes >= size_of::<RAWKEYBOARD>() => {
            let keyboard = unsafe { input.data.keyboard };
            let key = normalize(keyboard.VKey);
            if key < 0xff {
                accept(InputEvent::Key(KeyEvent {
                    key,
                    down: u32::from(keyboard.Flags) & RI_KEY_BREAK == 0,
                }));
            }
        }
        RIM_TYPEMOUSE if data_bytes >= size_of::<RAWMOUSE>() => {
            let buttons = unsafe { input.data.mouse.Anonymous.Anonymous };
            let flags = u32::from(buttons.usButtonFlags);
            if flags & RI_MOUSE_LEFT_BUTTON_DOWN != 0 {
                accept(InputEvent::Primary(true));
            }
            if flags & RI_MOUSE_LEFT_BUTTON_UP != 0 {
                accept(InputEvent::Primary(false));
            }
            if flags & RI_MOUSE_WHEEL != 0 {
                accept(InputEvent::Wheel(buttons.usButtonData as i16));
            }
        }
        _ => (),
    }
}
