use crate::{AppResult, package};
pub(crate) use df_format::catalog::SCHEMA_VERSION;
pub use df_format::catalog::{Active, Summary};
pub use df_format::files::write_atomic;
pub use df_format::runtime::{Manifest, MissionCatalog as Catalog, SettingsData};
use df_format::version::DataVersion;
use df_format::{catalog::require, runtime};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    path::{Path, PathBuf},
};

const PREVIOUS_DATA: &str = ".data-previous";
const STAGE_PREFIX: &str = ".data-stage-";

fn data_directory(overlay_dir: &Path) -> PathBuf {
    overlay_dir.join("data")
}

fn data_lock(root: &Path) -> AppResult<File> {
    fs::create_dir_all(root)?;
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".data-install.lock"))?)
}

fn installed(data: &Path) -> AppResult<Option<Manifest>> {
    if !nonempty_file(&data.join(runtime::MANIFEST_FILE))? {
        return Ok(None);
    }
    match runtime::read_manifest(data) {
        Ok(manifest) => Ok(Some(manifest)),
        Err(error) if error.is::<std::io::Error>() => Err(error),
        Err(_) => Ok(None),
    }
}

fn nonempty_file(path: &Path) -> AppResult<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(metadata.len() != 0),
        Ok(_) => Err(format!(
            "번역 데이터 경로가 일반 파일이 아닙니다. {}",
            path.display()
        )
        .into()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn intact(data: &Path, manifest: &Manifest) -> AppResult<bool> {
    for (name, expected) in [
        (runtime::MISSIONS_FILE, &manifest.missions_sha256),
        (runtime::SETTINGS_FILE, &manifest.settings_sha256),
        (df_format::catalog::FONT_FILE, &manifest.chinese_font_sha256),
    ] {
        let path = data.join(name);
        if !nonempty_file(&path)? {
            return Ok(false);
        }
        let mut file = File::open(path)?;
        let mut hash = Sha256::new();
        if file.metadata()?.len() > package::MAX_PACKAGE_BYTES {
            return Ok(false);
        }
        std::io::copy(&mut file, &mut hash)?;
        if format!("{:x}", hash.finalize()) != *expected {
            return Ok(false);
        }
    }
    Ok(true)
}

fn recover_install(root: &Path, data: &Path) -> AppResult<()> {
    let previous = root.join(PREVIOUS_DATA);
    if previous.try_exists()? {
        if data.try_exists()? {
            fs::remove_dir_all(previous)?;
        } else {
            fs::rename(previous, data)?;
        }
    }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGE_PREFIX)
            && entry.file_type()?.is_dir()
        {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct Installation {
    pub release: Option<DataVersion>,
    pub usable: bool,
}

pub fn installation(root: &Path) -> AppResult<Installation> {
    let lock = data_lock(root)?;
    lock.lock()?;
    let data = data_directory(root);
    recover_install(root, &data)?;
    let manifest = installed(&data)?;
    let usable = if let Some(manifest) = &manifest {
        check_manifest(manifest).is_ok() && intact(&data, manifest)?
    } else {
        false
    };
    Ok(Installation {
        release: manifest.as_ref().map(|m| m.release),
        usable,
    })
}

fn check_manifest(manifest: &Manifest) -> AppResult<()> {
    crate::updates::check_data_compatibility(
        manifest.release,
        manifest.schema_version,
        &manifest.min_app_version,
    )
}

fn read_data<T>(root: &Path, read: impl FnOnce(&Path, Manifest) -> AppResult<T>) -> AppResult<T> {
    let data = data_directory(root);
    let lock = data_lock(root)?;
    lock.lock_shared()?;
    if !data.try_exists()? && root.join(PREVIOUS_DATA).try_exists()? {
        lock.unlock()?;
        lock.lock()?;
        recover_install(root, &data)?;
    }
    let manifest = runtime::read_manifest(&data)?;
    check_manifest(&manifest)?;
    read(&data, manifest)
}

pub fn active(root: &Path) -> AppResult<Manifest> {
    read_data(root, |_, manifest| Ok(manifest))
}

pub fn load_active(root: &Path) -> AppResult<(Manifest, Catalog)> {
    read_data(root, |data, manifest| {
        let missions = runtime::read_missions(data, &manifest)?;
        Ok((manifest, missions))
    })
}

pub fn load_settings(root: &Path) -> AppResult<SettingsData> {
    read_data(root, |data, manifest| {
        runtime::read_settings(data, &manifest)
    })
}

pub(crate) fn install_checked_package_controlled(
    bytes: &[u8],
    root: &Path,
    expected_release: DataVersion,
    target: &crate::updates::GameTarget,
    min_app_version: &str,
    replacing: Option<DataVersion>,
    control: &crate::download::Control,
) -> AppResult<(Active, Summary)> {
    control.check()?;
    let (manifest, catalog) = package::open(bytes)?;
    require(
        manifest.release == Some(expected_release),
        "업데이트 목록과 서명된 번역 묶음의 배포 번호가 다릅니다.",
    )?;
    crate::updates::FailureKind::Incompatible.result(require(
        catalog.settings_layout().target_game.game_version == target.game_version
            && catalog.settings_layout().target_game.resource_version == target.resource_version,
        "서명된 데이터 묶음이 현재 게임 버전용으로 제작되지 않았습니다.",
    ))?;
    let summary = catalog.summary();
    crate::updates::check_data_compatibility(
        expected_release,
        summary.schema_version,
        min_app_version,
    )?;
    let lock = data_lock(root)?;
    lock.lock()?;
    control.check()?;
    let data = data_directory(root);
    recover_install(root, &data)?;
    if let Some(current) = installed(&data)? {
        let release = manifest.release.ok_or("배포 번호가 없습니다.")?;
        let repairing = replacing == Some(current.release) && current.release >= release;
        let damaged = repairing && !intact(&data, &current)?;
        require(
            current.release <= release
                || (repairing && (damaged || check_manifest(&current).is_err())),
            "현재 설치된 번역보다 배포 번호가 낮습니다.",
        )?;
        require(
            current.release != release || current.revision == manifest.revision || damaged,
            "같은 배포 번호에 다른 번역 데이터가 이미 설치되어 있습니다.",
        )?;
    }
    replace_data(root, &data, &manifest, catalog, min_app_version, control)?;
    Ok((manifest, summary))
}

fn replace_data(
    root: &Path,
    data: &Path,
    manifest: &Active,
    catalog: df_format::catalog::Catalog,
    min_app_version: &str,
    control: &crate::download::Control,
) -> AppResult<()> {
    let staged = tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .tempdir_in(root)?;
    runtime::write(staged.path(), manifest, catalog, min_app_version)?;
    control.check()?;
    control.commit(|| {
        let previous = root.join(PREVIOUS_DATA);
        let had_previous = data.try_exists()?;
        if had_previous {
            fs::rename(data, &previous)?;
        }
        if let Err(error) = fs::rename(staged.path(), data) {
            if had_previous {
                fs::rename(&previous, data)?;
            }
            return Err(error.into());
        }
        if had_previous {
            fs::remove_dir_all(previous)?;
        }
        Ok(())
    })
}

#[test]
fn intact_but_obsolete_installation_cannot_start() -> AppResult<()> {
    let root = tempfile::tempdir()?;
    let data = data_directory(root.path());
    fs::create_dir(&data)?;
    let hash = format!("{:x}", Sha256::digest(b"{}"));
    for file in [
        runtime::MISSIONS_FILE,
        runtime::SETTINGS_FILE,
        df_format::catalog::FONT_FILE,
    ] {
        fs::write(data.join(file), b"{}")?;
    }
    let manifest = Manifest {
        release: "2000.01.01".parse()?,
        revision: hash.clone(),
        schema_version: SCHEMA_VERSION,
        wegame_build_id: String::new(),
        min_app_version: crate::updates::APP_VERSION.to_owned(),
        chinese_font_sha256: hash.clone(),
        missions_sha256: hash.clone(),
        settings_sha256: hash,
    };
    fs::write(
        data.join(runtime::MANIFEST_FILE),
        serde_json::to_vec(&manifest)?,
    )?;
    assert!(intact(&data, &manifest)?);
    let state = installation(root.path())?;
    assert_eq!(state.release, Some(manifest.release));
    assert!(!state.usable);
    for error in [
        active(root.path()).err(),
        load_active(root.path()).err(),
        load_settings(root.path()).err(),
    ] {
        assert_eq!(
            error
                .as_ref()
                .and_then(|e| e.downcast_ref::<crate::updates::UpdateFailure>())
                .map(|e| e.kind),
            Some(crate::updates::FailureKind::Incompatible)
        );
    }
    Ok(())
}
