use df_overlay::{AppResult, settings};
use serde::{Deserialize, Serialize};
use std::path::Path;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_CONTROL, VK_ESCAPE, VK_F1, VK_F24,
    VK_MENU, VK_SHIFT, VK_TAB,
};

pub const MAX_KEYS: usize = 4;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "StoredShortcut", into = "StoredShortcut")]
pub struct Shortcut([u16; MAX_KEYS]);

#[derive(Deserialize, Serialize)]
struct StoredShortcut {
    keys: Vec<u16>,
}

impl TryFrom<StoredShortcut> for Shortcut {
    type Error = &'static str;

    fn try_from(stored: StoredShortcut) -> Result<Self, Self::Error> {
        Self::new(&stored.keys)
    }
}

impl From<Shortcut> for StoredShortcut {
    fn from(shortcut: Shortcut) -> Self {
        Self {
            keys: shortcut.keys().collect(),
        }
    }
}

impl Shortcut {
    pub fn new(keys: &[u16]) -> Result<Self, &'static str> {
        if !(1..=MAX_KEYS).contains(&keys.len()) {
            return Err("단축키는 1~4개의 문자 입력으로만 가능합니다.");
        }
        let mut sorted = [0; MAX_KEYS];
        for (slot, &key) in sorted.iter_mut().zip(keys) {
            *slot = normalize(key);
            if key_name(*slot).is_none() {
                return Err("이 키는 단축키로 사용할 수 없습니다.");
            }
        }
        sorted[..keys.len()].sort_unstable_by_key(|key| match *key {
            VK_CONTROL => 0,
            VK_SHIFT => 1,
            VK_MENU => 2,
            key => key + 3,
        });
        if sorted[..keys.len()]
            .windows(2)
            .any(|pair| pair[0] == pair[1])
        {
            return Err("같은 키를 두 번 지정할 수 없습니다.");
        }
        Ok(Self(sorted))
    }

    fn keys(self) -> impl Iterator<Item = u16> {
        self.0.into_iter().take_while(|&key| key != 0)
    }

    pub fn windows_hotkey(self) -> Option<(u32, u16)> {
        let mut modifiers = 0;
        let mut primary = None;
        for key in self.keys() {
            match key {
                VK_CONTROL => modifiers |= MOD_CONTROL,
                VK_SHIFT => modifiers |= MOD_SHIFT,
                VK_MENU => modifiers |= MOD_ALT,
                _ if primary.is_none() => primary = Some(key),
                _ => return None,
            }
        }
        (modifiers != 0).then_some((modifiers, primary?))
    }

    fn labels(self) -> impl Iterator<Item = String> {
        self.keys().filter_map(key_name)
    }

    pub fn label(self) -> String {
        self.labels().collect::<Vec<_>>().join("+")
    }

    fn pressed(self, modifiers: [bool; 3], is_down: impl Fn(u16) -> bool) -> bool {
        [VK_CONTROL, VK_SHIFT, VK_MENU]
            .into_iter()
            .zip(modifiers)
            .all(|(key, down)| self.0.contains(&key) == down)
            && self
                .keys()
                .filter(|key| !matches!(*key, VK_CONTROL | VK_SHIFT | VK_MENU))
                .all(is_down)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Bindings {
    pub overlay: Shortcut,
    pub map: Shortcut,
}

#[derive(Clone, Copy, Default)]
pub struct PressedKeys {
    pub overlay: bool,
    pub map: bool,
    pub back: bool,
    pub inventory: bool,
    pub shift: bool,
}

impl Default for Bindings {
    fn default() -> Self {
        Self {
            overlay: Shortcut::new(settings::DEFAULT_OVERLAY_KEYS)
                .expect("valid default overlay shortcut"),
            map: Shortcut::new(settings::DEFAULT_MAP_KEYS).expect("valid default map shortcut"),
        }
    }
}

impl Bindings {
    pub fn load(dir: &Path) -> AppResult<Self> {
        let bindings: Self = settings::bindings(dir)?;
        bindings.validate()?;
        Ok(bindings)
    }

    pub fn save(self, dir: &Path) -> AppResult<()> {
        self.validate()?;
        let previous = Self::load(dir).ok();
        settings::save_bindings(dir, &self)?;
        self.log_changes(dir, previous);
        Ok(())
    }

    pub fn log_changes(self, dir: &Path, previous: Option<Self>) {
        for (name, before, after) in [
            (
                "임무 오버레이 단축키",
                previous.map(|keys| keys.overlay),
                self.overlay,
            ),
            (
                "맵 오버레이 단축키",
                previous.map(|keys| keys.map),
                self.map,
            ),
        ] {
            if before != Some(after) {
                df_overlay::logging::log(
                    dir,
                    &format!(
                        "{name}: {} → {}",
                        before
                            .map(Shortcut::label)
                            .unwrap_or_else(|| "확인 불가".into()),
                        after.label(),
                    ),
                );
            }
        }
    }

    pub fn refresh(&mut self, dir: &Path) -> AppResult<bool> {
        let saved = Self::load(dir)?;
        let changed = *self != saved;
        *self = saved;
        Ok(changed)
    }

    pub(crate) fn validate(self) -> AppResult<()> {
        if self.map == self.overlay {
            return Err("같은 단축키를 사용할 수 없습니다.".into());
        }
        Ok(())
    }

    pub fn keys_down(self) -> PressedKeys {
        self.keys_from(down)
    }

    pub fn keys_from(self, is_down: impl Fn(u16) -> bool) -> PressedKeys {
        let modifiers = [VK_CONTROL, VK_SHIFT, VK_MENU].map(&is_down);
        let shift = modifiers[1];
        let overlay = self.overlay.pressed(modifiers, &is_down);

        let map = self.map.keys().all(&is_down);
        let back = is_down(VK_ESCAPE);
        let inventory = is_down(VK_TAB);
        PressedKeys {
            overlay,
            map,
            back,
            inventory,
            shift,
        }
    }

    pub fn uses(self, key: u16) -> bool {
        matches!(key, VK_CONTROL | VK_SHIFT | VK_MENU | VK_ESCAPE | VK_TAB)
            || self.overlay.0.contains(&key)
            || self.map.0.contains(&key)
    }
}

pub fn normalize(key: u16) -> u16 {
    match key {
        0xa0 | 0xa1 => VK_SHIFT,
        0xa2 | 0xa3 => VK_CONTROL,
        0xa4 | 0xa5 => VK_MENU,
        _ => key,
    }
}

fn down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

pub fn key_name(key: u16) -> Option<String> {
    let name = match key {
        0x30..=0x39 | 0x41..=0x5a => {
            return char::from_u32(key.into()).map(|value| value.to_string());
        }
        VK_F1..=VK_F24 => return Some(format!("F{}", key - VK_F1 + 1)),
        0x60..=0x69 => return Some(format!("Num {}", key - 0x60)),
        VK_CONTROL => "Ctrl",
        VK_SHIFT => "Shift",
        VK_MENU => "Alt",
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0d => "Enter",
        0x20 => "Space",
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2d => "Insert",
        0x2e => "Delete",
        0x6a => "Num *",
        0x6b => "Num +",
        0x6d => "Num -",
        0x6e => "Num .",
        0x6f => "Num /",
        0xba => ";",
        0xbb => "=",
        0xbc => ",",
        0xbd => "-",
        0xbe => ".",
        0xbf => "/",
        0xc0 => "`",
        0xdb => "[",
        0xdc => "\\",
        0xdd => "]",
        0xde => "'",
        _ => return None,
    };
    Some(name.to_owned())
}

#[derive(Default)]
pub struct KeyCapture {
    held: Vec<u16>,
    longest: Vec<u16>,
}

impl KeyCapture {
    pub fn label(&self) -> Option<String> {
        Shortcut::new(&self.longest).ok().map(Shortcut::label)
    }

    pub fn feed(&mut self, key: u16, pressed: bool) -> Option<Result<Shortcut, &'static str>> {
        let key = normalize(key);
        if pressed {
            if !self.held.contains(&key) {
                self.held.push(key);
                if self.held.len() > self.longest.len() {
                    self.longest.clone_from(&self.held);
                }
            }
            None
        } else if let Some(index) = self.held.iter().position(|&held| held == key) {
            self.held.swap_remove(index);
            self.held.is_empty().then(|| Shortcut::new(&self.longest))
        } else {
            None
        }
    }
}
