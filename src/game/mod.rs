mod discovery;
mod version;
pub use discovery::{Installation, detect_game, find_game, set_running_probe};
pub use version::china_version;

use crate::{AppResult, settings};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const SHIPPING_EXE: &str = "DeltaForceClient-Win64-Shipping.exe";
const GAME_PATH: &str = "DeltaForce/Binaries/Win64/DeltaForceClient-Win64-Shipping.exe";

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_executable: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_detected_game_executable: Option<PathBuf>,
    pub remember_mission_screen: bool,
    pub show_map_operations: bool,
    pub map_mission_position: Option<PanelPosition>,
    pub map_operations_position: Option<PanelPosition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "[f32; 2]", into = "[f32; 2]")]
pub struct PanelPosition([f32; 2]);

impl TryFrom<[f32; 2]> for PanelPosition {
    type Error = &'static str;

    fn try_from(value: [f32; 2]) -> Result<Self, Self::Error> {
        if value.iter().all(|coordinate| coordinate.is_finite()) {
            Ok(Self(value))
        } else {
            Err("창 위치를 읽지 못했습니다.")
        }
    }
}

impl From<PanelPosition> for [f32; 2] {
    fn from(position: PanelPosition) -> Self {
        position.0
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            extra: Default::default(),
            game_executable: None,
            last_detected_game_executable: None,
            remember_mission_screen: true,
            show_map_operations: true,
            map_mission_position: None,
            map_operations_position: None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameVersion {
    pub executable: PathBuf,
    pub game_version: Option<String>,
    pub resource_version: Option<String>,
}

pub fn config(dir: &Path) -> AppResult<Config> {
    settings::config(dir)
}

pub fn set_game(dir: &Path, path: &Path) -> AppResult<PathBuf> {
    let exe = validate_game(path)?;
    settings::update_config(dir, |config| config.game_executable = Some(exe.clone()))?;
    Ok(exe)
}

pub fn reset_game(dir: &Path) -> AppResult<()> {
    settings::update_config(dir, |config| config.game_executable = None)
}

fn ini_value(path: &Path, section: Option<&str>, key: &str) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let text = if let Some(body) = bytes.strip_prefix(b"\xff\xfe") {
        if !body.len().is_multiple_of(2) {
            return None;
        }
        let units: Vec<_> = body
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16(&units).ok()?
    } else {
        let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        std::str::from_utf8(body).ok()?.to_owned()
    };
    let mut matches_section = section.is_none();
    text.lines().find_map(|line| {
        let line = line.trim();
        if line.starts_with('[') {
            matches_section = section.is_none_or(|wanted| line == wanted);
            return None;
        }
        let (name, value) = line.split_once('=')?;
        (matches_section && name.trim() == key).then(|| value.trim().to_owned())
    })
}

fn version_ini(path: &Path, key: &str) -> Option<String> {
    ini_value(path, None, key)
}

pub fn fullscreen_selected(exe: &Path) -> Option<bool> {
    let config = game_directory(exe)?.join("Saved/Config/WindowsClient");
    for (file, section, key) in [
        (
            "UserSystemSettingHD.ini",
            "[/Script/GPGlobalDefines.ClientVideoSettingHD]",
            "DisplayMode",
        ),
        (
            "GameUserSettings.ini",
            "[/Script/Engine.GameUserSettings]",
            "FullscreenMode",
        ),
    ] {
        match ini_value(&config.join(file), Some(section), key).as_deref() {
            Some("0") => return Some(true),
            Some("1" | "2") => return Some(false),
            _ => {}
        }
    }
    None
}

fn game_directory(exe: &Path) -> Option<&Path> {
    exe.ancestors().nth(3)
}

pub fn installation_directory(exe: &Path) -> Option<&Path> {
    if !exe
        .file_name()?
        .to_str()?
        .eq_ignore_ascii_case(SHIPPING_EXE)
    {
        return None;
    }
    let directory = game_directory(exe)?;
    if directory
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("DeltaForce"))
    {
        directory.parent()
    } else {
        Some(directory)
    }
}

pub fn validate_game(path: &Path) -> AppResult<PathBuf> {
    let exe = if path.is_dir() {
        [
            path.join(GAME_PATH),
            path.join("Game").join(GAME_PATH),
            path.join("Game").join("Binaries/Win64").join(SHIPPING_EXE),
            path.join("Binaries/Win64").join(SHIPPING_EXE),
        ]
        .into_iter()
        .find(|exe| exe.is_file())
        .ok_or_else(|| format!("델타포스 실행 파일을 찾지 못했습니다. {}", path.display()))?
    } else {
        path.to_path_buf()
    };
    if !exe.is_file()
        || !exe
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case(SHIPPING_EXE))
    {
        return Err(format!("델타포스 실행 파일을 찾지 못했습니다. {}", exe.display()).into());
    }
    let dir = game_directory(&exe).ok_or("게임 경로를 확인할 수 없습니다.")?;
    let ini = dir.join("Config/DefaultGameVersion.ini");
    if version_ini(&ini, "GameBuildRegion").as_deref() != Some("CN") {
        return Err(format!("중국판 설치를 확인할 수 없습니다. {}", ini.display()).into());
    }
    Ok(fs::canonicalize(exe)?)
}
