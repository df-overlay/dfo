use crate::{
    AppResult, download, game, package,
    store::{self, Active, Summary},
};
use df_format::version::DataVersion;
use download::Control;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{io::Write, path::Path};
mod app;
mod failure;
mod releases;
pub use failure::{FailureKind, UpdateFailure};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_MANIFEST_BYTES: u64 = 16 * 1024;
const MAX_APP_BYTES: u64 = 128 * 1024 * 1024;

pub struct UpdateServer {
    asset_directory: String,
    repository: String,
}

impl UpdateServer {
    pub fn configured_app() -> AppResult<Option<Self>> {
        app_repository().map(Self::github).transpose()
    }

    pub fn configured_data() -> AppResult<Option<Self>> {
        data_server(app_repository(), option_env!("DFO_DATA_REPOSITORY"))
    }

    fn github(repository: &str) -> AppResult<Self> {
        let invalid = "GitHub 업데이트 저장소를 OWNER/REPO 형식으로 지정하세요.";
        let (owner, name) = repository.split_once('/').ok_or(invalid)?;
        if owner.is_empty()
            || !owner
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || name.is_empty()
            || matches!(name, "." | "..")
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(invalid.into());
        }
        Ok(Self {
            repository: repository.to_owned(),
            asset_directory: format!("https://github.com/{repository}/releases/latest/download"),
        })
    }

    pub fn app_controlled(&self, control: &Control) -> AppResult<AppUpdate> {
        let bytes = FailureKind::Network.result(download::https_controlled(
            &format!(
                "https://api.github.com/repos/{}/releases/latest",
                self.repository
            ),
            1024 * 1024,
            control,
            false,
        ))?;
        FailureKind::InvalidFile.result(releases::app(&self.repository, &bytes))
    }

    pub fn data_for_installation(
        &self,
        root: &Path,
        state: store::Installation,
        executable: &Path,
        control: &Control,
    ) -> AppResult<DataUpdate> {
        releases::select(
            root,
            &self.repository,
            state,
            || game_build(executable),
            |url, limit| {
                FailureKind::Network.result(download::https_controlled(url, limit, control, false))
            },
        )
    }

    fn asset_url(&self, file: &str) -> String {
        format!("{}/{file}", self.asset_directory)
    }

    fn artifact(&self, file: String, sha256: String, extension: &str) -> AppResult<Artifact> {
        if !valid_filename(&file, extension) {
            return Err(format!(
                "업데이트 파일 이름은 경로가 없는 .{extension} 파일이어야 합니다."
            )
            .into());
        }
        if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("업데이트 목록의 SHA-256 형식이 잘못되었습니다.".into());
        }
        Ok(Artifact {
            url: self.asset_url(&file),
            file,
            sha256,
        })
    }
}

fn app_repository() -> Option<&'static str> {
    option_env!("DFO_APP_REPOSITORY")
}

pub fn app_repository_url() -> Option<String> {
    let repository = app_repository()?;
    UpdateServer::github(repository).ok()?;
    Some(format!("https://github.com/{repository}"))
}

fn data_server(app: Option<&str>, data: Option<&str>) -> AppResult<Option<UpdateServer>> {
    let Some(data) = data else {
        return Ok(None);
    };
    if app.is_some_and(|app| app.eq_ignore_ascii_case(data)) {
        return Err("앱과 번역본에 각각 다른 GitHub 저장소를 지정하세요.".into());
    }
    UpdateServer::github(data).map(Some)
}

pub(crate) fn current_app_version() -> Version {
    Version::parse(APP_VERSION).expect("Cargo package version must be valid SemVer")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DataManifest {
    release: DataVersion,
    file: String,
    sha256: String,
    schema_version: u64,
    min_app_version: String,
    game_version: String,
    resource_version: String,
}

fn valid_filename(file: &str, extension: &str) -> bool {
    let Some((stem, suffix)) = file.rsplit_once('.') else {
        return false;
    };
    if stem.is_empty()
        || file.len() > 255
        || !suffix.eq_ignore_ascii_case(extension)
        || !file
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return false;
    }
    let stem = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !matches!(
            stem.as_bytes(),
            [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9']
        )
}

#[derive(Clone)]
struct Artifact {
    file: String,
    url: String,
    sha256: String,
}

impl Artifact {
    fn download(&self, limit: u64, control: &Control, invalid: FailureKind) -> AppResult<Vec<u8>> {
        let bytes = FailureKind::Network
            .result(download::https_controlled(&self.url, limit, control, true))?;
        control.check()?;
        invalid.result(self.verify_digest(&bytes))?;
        Ok(bytes)
    }

    fn verify_digest(&self, bytes: &[u8]) -> AppResult<()> {
        let actual = format!("{:x}", Sha256::digest(bytes));
        if !actual.eq_ignore_ascii_case(&self.sha256) {
            return Err(format!(
                "다운로드한 {} 파일의 SHA-256이 업데이트 목록과 다릅니다.",
                self.file
            )
            .into());
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct AppUpdate {
    pub version: Version,
    artifact: Artifact,
}

#[derive(Clone)]
pub struct DataUpdate {
    pub release: DataVersion,
    pub installed: Option<DataVersion>,
    target: GameTarget,
    min_app_version: String,
    replace_incompatible: bool,
    pub newer_requires_app: bool,
    artifact: Artifact,
}

impl DataUpdate {
    pub fn available(&self) -> bool {
        self.replace_incompatible
            || self
                .installed
                .is_none_or(|installed| self.release > installed)
    }

    pub fn install_controlled(
        &self,
        root: &Path,
        control: &Control,
    ) -> AppResult<(Active, Summary)> {
        control.check()?;
        if !self.available() {
            return Err("현재 내부 데이터보다 최신 배포가 없습니다.".into());
        }
        self.check_local_game(root)?;
        let bytes = self.artifact.download(
            package::MAX_PACKAGE_BYTES,
            control,
            FailureKind::InvalidData,
        )?;
        let installed = self.check_local_game(root)?;
        FailureKind::InvalidData.result(store::install_checked_package_controlled(
            &bytes,
            root,
            self.release,
            &installed,
            &self.min_app_version,
            self.installed.filter(|_| self.replace_incompatible),
            control,
        ))
    }

    fn check_local_game(&self, root: &Path) -> AppResult<GameTarget> {
        let installed = FailureKind::Incompatible.result(local_build(root))?;
        if self.target != installed {
            return Err(FailureKind::Incompatible.wrap("CN target changed".into()));
        }
        Ok(installed)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct GameTarget {
    pub game_version: String,
    pub resource_version: String,
}

fn local_build(root: &Path) -> AppResult<GameTarget> {
    game_build(&game::find_game(root)?)
}

fn game_build(executable: &Path) -> AppResult<GameTarget> {
    let version = game::china_version(executable)?;
    Ok(GameTarget {
        game_version: version.game_version.ok_or("Missing GameVersionStr")?,
        resource_version: version
            .resource_version
            .ok_or("Missing or pending GameResVersionStr")?,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Compatibility {
    min_data_version: DataVersion,
    max_data_version: Option<DataVersion>,
}
impl Compatibility {
    fn validate(&self) -> AppResult<()> {
        if self
            .max_data_version
            .is_some_and(|max| max < self.min_data_version)
        {
            return Err("Invalid data version range".into());
        }
        Ok(())
    }

    fn check(
        &self,
        release: DataVersion,
        schema_version: u64,
        minimum: &Version,
    ) -> Result<(), FailureKind> {
        if release < self.min_data_version {
            return Err(FailureKind::Incompatible);
        }
        if self.max_data_version.is_some_and(|max| release > max)
            || schema_version > store::SCHEMA_VERSION
            || current_app_version().cmp_precedence(minimum).is_lt()
        {
            return Err(FailureKind::AppRequired);
        }
        if schema_version != store::SCHEMA_VERSION {
            return Err(FailureKind::Incompatible);
        }
        Ok(())
    }
}

fn compatibility() -> AppResult<Compatibility> {
    let range: Compatibility = serde_json::from_str(include_str!("../data-compatibility.json"))?;
    range.validate()?;
    Ok(range)
}

pub(crate) fn check_data_compatibility(
    release: DataVersion,
    schema_version: u64,
    min_app_version: &str,
) -> AppResult<()> {
    let minimum =
        FailureKind::InvalidFile.result(Version::parse(min_app_version).map_err(Into::into))?;
    compatibility()?
        .check(release, schema_version, &minimum)
        .map_err(|kind| {
            kind.wrap(
                format!("Data {release}, schema {schema_version}, minimum app {minimum}").into(),
            )
        })
}

fn save_download(destination: &Path, bytes: &[u8], control: &Control) -> AppResult<()> {
    control.check()?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    for chunk in bytes.chunks(64 * 1024) {
        control.check()?;
        staged.write_all(chunk)?;
    }
    staged.as_file().sync_all()?;
    control.commit(|| {
        staged.persist(destination)?;
        Ok(())
    })
}

pub fn verify_local_data(root: &Path, file: &Path) -> AppResult<()> {
    let sidecar = file.with_file_name("data-manifest.json");
    if sidecar.metadata()?.len() > MAX_MANIFEST_BYTES
        || file.metadata()?.len() > package::MAX_PACKAGE_BYTES
    {
        return Err("번역 파일 크기가 허용 범위를 벗어났습니다.".into());
    }
    let manifest: DataManifest = serde_json::from_slice(&std::fs::read(sidecar)?)?;
    check_data_compatibility(
        manifest.release,
        manifest.schema_version,
        &manifest.min_app_version,
    )?;
    let installed = local_build(root)?;
    if file.file_name().and_then(|f| f.to_str()) != Some(manifest.file.as_str())
        || !valid_filename(&manifest.file, "dfo")
        || installed.game_version != manifest.game_version
        || installed.resource_version != manifest.resource_version
    {
        return Err("오버레이 또는 설치된 중국판 버전과 맞지 않습니다.".into());
    }
    let bytes = std::fs::read(file)?;
    if !format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(&manifest.sha256) {
        return Err("번역 파일 검사에 실패했습니다.".into());
    }
    let dir = tempfile::tempdir()?;
    store::install_checked_package_controlled(
        &bytes,
        dir.path(),
        manifest.release,
        &installed,
        &manifest.min_app_version,
        None,
        &Control::default(),
    )?;
    store::load_active(dir.path())?;
    store::load_settings(dir.path())?;
    Ok(())
}
