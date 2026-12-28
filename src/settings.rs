use crate::{AppResult, game::Config, logging, store};
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::ptr::null;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, INFINITE, ReleaseMutex, WaitForSingleObject,
};

pub const DEFAULT_OVERLAY_KEYS: &[u16] = &[0x11, b'P' as u16];
pub const DEFAULT_MAP_KEYS: &[u16] = &[b'M' as u16];
const SETTINGS_FILE: &str = "settings.json";

#[derive(Clone, Copy, Debug)]
pub enum TransferKind {
    Read,
    Progress,
    Missing,
    CurrentPath,
    Write,
    Conflict,
}
impl TransferKind {
    pub fn message(self) -> &'static str {
        match self {
            Self::Read => "설정 파일을 읽지 못했습니다.",
            Self::Progress => "임무 진행도를 가져오지 못했습니다.",
            Self::Missing => "선택한 설정 파일을 찾을 수 없습니다.",
            Self::CurrentPath => "현재 경로로 파일을 내보낼 수 없습니다.",
            Self::Write => "설정 파일을 내보내지 못했습니다.",
            Self::Conflict => "같은 단축키를 사용할 수 없습니다.",
        }
    }
    pub fn wrap(
        self,
        detail: Box<dyn std::error::Error + Send + Sync>,
    ) -> Box<dyn std::error::Error + Send + Sync> {
        if detail.is::<TransferError>() {
            detail
        } else {
            Box::new(TransferError { kind: self, detail })
        }
    }
}
#[derive(Debug)]
pub struct TransferError {
    pub kind: TransferKind,
    detail: Box<dyn std::error::Error + Send + Sync>,
}
impl std::fmt::Display for TransferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.kind.message(), self.detail)
    }
}
impl std::error::Error for TransferError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.detail.as_ref())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Document<Bindings, Progress> {
    #[serde(deserialize_with = "settings_version")]
    version: u32,
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
    config: Config,
    bindings: Bindings,
    mission_progress: Progress,
}

const VERSION: u32 = 1;

fn settings_version<'de, D: serde::Deserializer<'de>>(input: D) -> Result<u32, D::Error> {
    let version = u32::deserialize(input)?;
    if version != VERSION {
        return Err(serde::de::Error::custom("unsupported settings version"));
    }
    Ok(version)
}

type Settings = Document<Value, Value>;

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            extra: Default::default(),
            config: Config::default(),
            bindings: json!({
                "overlay": { "keys": DEFAULT_OVERLAY_KEYS },
                "map": { "keys": DEFAULT_MAP_KEYS },
            }),
            mission_progress: json!({ "department": [], "seasons": {} }),
        }
    }
}

pub fn default_directory(root: &Path) -> PathBuf {
    root.join("settings")
}

pub fn file_path(root: &Path) -> PathBuf {
    default_directory(root).join(SETTINGS_FILE)
}

fn read_bytes(path: &Path) -> AppResult<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => {
            Err(format!("설정 파일을 읽지 못했습니다. {} ({error})", path.display()).into())
        }
    }
}

fn decode<T: DeserializeOwned>(path: &Path, bytes: &[u8]) -> AppResult<T> {
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).map_err(|error| {
        format!("설정 파일을 읽지 못했습니다. {} ({error})", path.display()).into()
    })
}

fn read<T: DeserializeOwned>(path: &Path) -> AppResult<Option<T>> {
    read_bytes(path)?
        .map(|bytes| decode(path, &bytes))
        .transpose()
}

fn missing(path: &Path) -> String {
    format!("지정된 설정 파일을 찾을 수 없습니다. {}", path.display())
}

fn backup_file(root: &Path) -> PathBuf {
    default_directory(root).join("settings.backup.json")
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum State {
    #[default]
    Ready,
    Newer,
    Damaged {
        can_restore: bool,
    },
}

pub type Validator = fn(&Value, &Value) -> AppResult<()>;

static VALIDATE: std::sync::OnceLock<Validator> = std::sync::OnceLock::new();

fn checked(path: &Path, bytes: &[u8], validate: Validator) -> AppResult<Settings> {
    let doc: Settings = decode(path, bytes)?;
    validate(&doc.bindings, &doc.mission_progress)?;
    Ok(doc)
}

fn newer(path: &Path, bytes: &[u8]) -> bool {
    decode::<Value>(path, bytes)
        .ok()
        .and_then(|v| v.get("version")?.as_u64())
        .is_some_and(|v| v > u64::from(VERSION))
}

pub fn state(root: &Path, validate: Validator) -> State {
    let path = file_path(root);
    if let Ok(bytes) = fs::read(&path) {
        if newer(&path, &bytes) {
            return State::Newer;
        }
        if checked(&path, &bytes, validate).is_ok() {
            return State::Ready;
        }
    }
    let backup = backup_file(root);
    State::Damaged {
        can_restore: fs::read(&backup).is_ok_and(|b| checked(&backup, &b, validate).is_ok()),
    }
}

fn archive(root: &Path, bytes: &[u8]) -> AppResult<()> {
    let mut saved = tempfile::Builder::new()
        .prefix("settings-damaged-")
        .suffix(".json")
        .tempfile_in(default_directory(root))?;
    saved.write_all(bytes)?;
    saved.as_file().sync_all()?;
    saved.keep()?;
    Ok(())
}

pub fn recover(root: &Path, restore: bool, validate: Validator) -> AppResult<()> {
    let _lock = WriteLock::acquire(root)?;
    let path = file_path(root);
    let current = read_bytes(&path)?;
    if current
        .as_ref()
        .is_some_and(|bytes| newer(&path, bytes) || checked(&path, bytes, validate).is_ok())
    {
        return Err("settings changed before recovery".into());
    }
    let replacement = if restore {
        let backup = backup_file(root);
        checked(&backup, &fs::read(&backup)?, validate)?
    } else {
        Settings::default()
    };
    if let Some(bytes) = current {
        archive(root, &bytes)?;
    } else if !restore && let Some(bytes) = read_bytes(&backup_file(root))? {
        archive(root, &bytes)?;
    }
    store::write_atomic(&path, &serde_json::to_vec_pretty(&replacement)?)
}

pub fn prepare(root: &Path, validate: Validator) -> AppResult<()> {
    VALIDATE.get_or_init(|| validate);
    let _lock = WriteLock::acquire(root)?;
    let path = file_path(root);
    if !path.try_exists()? {
        let backup = backup_file(root);
        match read_bytes(&backup)? {
            Some(bytes)
                if !newer(&backup, &bytes) && checked(&backup, &bytes, validate).is_ok() =>
            {
                store::write_atomic(&path, &bytes)?
            }
            Some(_) => (),
            None => store::write_atomic(&path, &serde_json::to_vec_pretty(&Settings::default())?)?,
        }
    }
    Ok(())
}

pub fn export_file(root: &Path, destination: &Path) -> AppResult<()> {
    let path = file_path(root);
    if path == destination
        || fs::canonicalize(&path)
            .ok()
            .zip(fs::canonicalize(destination).ok())
            .is_some_and(|(left, right)| left == right)
    {
        return Err(TransferKind::CurrentPath.wrap(path.display().to_string().into()));
    }
    let bytes = read_bytes(&path)
        .map_err(|error| TransferKind::Read.wrap(error))?
        .ok_or_else(|| TransferKind::Read.wrap(missing(&path).into()))?;
    store::write_atomic(destination, &bytes).map_err(|error| TransferKind::Write.wrap(error))?;
    logging::log(
        root,
        &format!("설정 내보내기 완료: {}", destination.display()),
    );
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Imported {
    Settings,
    Progress,
}

pub fn import_file(root: &Path, source: &Path, validate: Validator) -> AppResult<Imported> {
    let _lock = WriteLock::acquire(root)?;
    let bytes = read_bytes(source)
        .map_err(|error| TransferKind::Read.wrap(error))?
        .ok_or_else(|| TransferKind::Missing.wrap(missing(source).into()))?;
    let mut document: Value = decode(source, &bytes).map_err(|e| TransferKind::Read.wrap(e))?;
    if document["type"] == "dfo-progress" {
        if document["version"] != 1 {
            return Err(TransferKind::Progress.wrap("unsupported dfo-progress version".into()));
        }
        let mut progress = document
            .get_mut("missionProgress")
            .and_then(Value::as_object_mut)
            .map(std::mem::take)
            .ok_or_else(|| TransferKind::Progress.wrap("invalid missionProgress".into()))?;
        edit_locked(root, validate, |data| {
            progress.remove("draft");
            progress.remove("lastMap");
            if let Some(map) = data.mission_progress.get("lastMap") {
                progress.insert("lastMap".into(), map.clone());
            }
            data.mission_progress = Value::Object(progress);
            Ok(())
        })
        .map_err(|e| TransferKind::Progress.wrap(e))?;
        logging::log(
            root,
            &format!("임무 진행도 가져오기 완료: {}", source.display()),
        );
        return Ok(Imported::Progress);
    }
    let mut data = checked(source, &bytes, validate).map_err(|e| TransferKind::Read.wrap(e))?;
    let path = file_path(root);
    let previous = config(root).ok();
    if let Some(current) = read_bytes(&path)? {
        if newer(&path, &current) {
            return Err(TransferKind::Read.wrap("unsupported settings version".into()));
        }
        if checked(&path, &current, validate).is_ok() {
            store::write_atomic(&backup_file(root), &current)?;
        } else {
            archive(root, &current)?;
        }
    }
    data.config.game_executable = previous
        .as_ref()
        .and_then(|cfg| cfg.game_executable.clone());
    data.config.last_detected_game_executable = previous
        .as_ref()
        .and_then(|cfg| cfg.last_detected_game_executable.clone());
    store::write_atomic(&file_path(root), &serde_json::to_vec_pretty(&data)?)?;
    logging::log(root, &format!("설정 가져오기 완료: {}", source.display()));
    if let Some(previous) = previous {
        log_config_changes(root, &previous, &data.config);
    }
    Ok(Imported::Settings)
}

pub(crate) fn config(dir: &Path) -> AppResult<Config> {
    Ok(read::<Document<IgnoredAny, IgnoredAny>>(&file_path(dir))?
        .map(|data| data.config)
        .unwrap_or_default())
}

pub(crate) fn update_config(dir: &Path, update: impl FnOnce(&mut Config)) -> AppResult<()> {
    edit(dir, |data| Ok(update(&mut data.config)))
}

pub fn remember_mission_screen(dir: &Path) -> AppResult<bool> {
    Ok(config(dir)?.remember_mission_screen)
}

pub fn set_remember_mission_screen(dir: &Path, enabled: bool) -> AppResult<()> {
    update_config(dir, |config| config.remember_mission_screen = enabled)
}

pub fn show_map_operations(dir: &Path) -> AppResult<bool> {
    Ok(config(dir)?.show_map_operations)
}

pub fn set_show_map_operations(dir: &Path, enabled: bool) -> AppResult<()> {
    update_config(dir, |config| config.show_map_operations = enabled)
}

pub fn save_map_positions(
    dir: &Path,
    mission: Option<[f32; 2]>,
    operations: Option<[f32; 2]>,
) -> AppResult<()> {
    let mission = mission
        .map(crate::game::PanelPosition::try_from)
        .transpose()?;
    let operations = operations
        .map(crate::game::PanelPosition::try_from)
        .transpose()?;
    update_config(dir, |config| {
        if let Some(position) = mission {
            config.map_mission_position = Some(position);
        }
        if let Some(position) = operations {
            config.map_operations_position = Some(position);
        }
    })
}

pub fn bindings<T: DeserializeOwned + Default>(dir: &Path) -> AppResult<T> {
    Ok(read::<Document<T, IgnoredAny>>(&file_path(dir))?
        .map(|data| data.bindings)
        .unwrap_or_default())
}

pub fn save_bindings(dir: &Path, bindings: &impl Serialize) -> AppResult<()> {
    let bindings = serde_json::to_value(bindings)?;
    edit(dir, |data| {
        for slot in ["overlay", "map"] {
            if !data.bindings[slot].is_object() {
                data.bindings[slot] = json!({});
            }
            data.bindings[slot]["keys"] = bindings[slot]["keys"].clone();
        }
        Ok(())
    })
}

pub fn mission_progress<T: DeserializeOwned + Default>(dir: &Path) -> AppResult<T> {
    Ok(read::<Document<IgnoredAny, T>>(&file_path(dir))?
        .map(|data| data.mission_progress)
        .unwrap_or_default())
}

pub fn update_mission_progress<T: DeserializeOwned + Serialize>(
    dir: &Path,
    update: impl FnOnce(&mut T) -> AppResult<()>,
) -> AppResult<T> {
    edit(dir, |data| {
        let mut progress = serde_json::from_value(std::mem::take(&mut data.mission_progress))?;
        update(&mut progress)?;
        data.mission_progress = serde_json::to_value(&progress)?;
        Ok(progress)
    })
}

fn edit<T>(dir: &Path, update: impl FnOnce(&mut Settings) -> AppResult<T>) -> AppResult<T> {
    let _lock = WriteLock::acquire(dir)?;
    let validate = *VALIDATE.get().ok_or("settings not initialized")?;
    edit_locked(dir, validate, update)
}

fn edit_locked<T>(
    dir: &Path,
    validate: Validator,
    update: impl FnOnce(&mut Settings) -> AppResult<T>,
) -> AppResult<T> {
    let path = file_path(dir);
    let original = read_bytes(&path)?;
    let mut data = match &original {
        Some(bytes) => checked(&path, bytes, validate)?,
        None => {
            let backup = backup_file(dir);
            let bytes = read_bytes(&backup)?.ok_or_else(|| missing(&path))?;
            checked(&backup, &bytes, validate)?
        }
    };
    let previous = data.config.clone();
    let result = update(&mut data)?;
    validate(&data.bindings, &data.mission_progress)?;
    if let Some(bytes) = original {
        store::write_atomic(&backup_file(dir), &bytes)?;
    }
    store::write_atomic(&path, &serde_json::to_vec_pretty(&data)?)?;
    log_config_changes(dir, &previous, &data.config);
    Ok(result)
}

fn log_config_changes(dir: &Path, previous: &Config, current: &Config) {
    for (name, before, after) in [
        (
            "이전 임무 화면 저장",
            previous.remember_mission_screen,
            current.remember_mission_screen,
        ),
        (
            "맵 오버레이 작전 표시",
            previous.show_map_operations,
            current.show_map_operations,
        ),
    ] {
        if before != after {
            logging::log(
                dir,
                &format!(
                    "{name}: {} → {}",
                    if before { "켜짐" } else { "꺼짐" },
                    if after { "켜짐" } else { "꺼짐" },
                ),
            );
        }
    }
    if previous.game_executable != current.game_executable {
        let text = |value: &Option<PathBuf>| {
            value
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "자동 탐색".into())
        };
        logging::log(
            dir,
            &format!(
                "게임 설치 경로: {} → {}",
                text(&previous.game_executable),
                text(&current.game_executable)
            ),
        );
    }
    for (name, before, after) in [
        (
            "맵 임무 창 위치",
            previous.map_mission_position,
            current.map_mission_position,
        ),
        (
            "맵 작전 창 위치",
            previous.map_operations_position,
            current.map_operations_position,
        ),
    ] {
        if before != after {
            let text = |value: Option<crate::game::PanelPosition>| {
                value
                    .map(|position| {
                        let [x, y]: [f32; 2] = position.into();
                        format!("({x}, {y})")
                    })
                    .unwrap_or_else(|| "기본값".into())
            };
            logging::log(dir, &format!("{name}: {} → {}", text(before), text(after)));
        }
    }
}

struct WriteLock(HANDLE);

impl WriteLock {
    fn acquire(root: &Path) -> AppResult<Self> {
        fs::create_dir_all(root)?;
        let identity = fs::canonicalize(root)?.to_string_lossy().to_lowercase();
        let hash = Sha256::digest(identity.as_bytes());
        let name: Vec<_> = format!("Global\\DFO.Settings.{hash:x}")
            .encode_utf16()
            .chain([0])
            .collect();

        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        match unsafe { WaitForSingleObject(handle, INFINITE) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            _ => {
                let error = io::Error::last_os_error();
                unsafe {
                    CloseHandle(handle);
                }
                Err(error.into())
            }
        }
    }
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}
