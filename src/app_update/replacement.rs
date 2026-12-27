use df_overlay::{AppResult, store};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use tempfile::TempPath;

pub(super) struct Replacement {
    target: PathBuf,
    staged: TempPath,
    backup: TempPath,
    old_digest: [u8; 32],
    new_digest: [u8; 32],
}

fn stage(dir: &Path, suffix: &str, bytes: &[u8]) -> AppResult<TempPath> {
    let mut tmp = tempfile::Builder::new()
        .prefix(".dfo-")
        .suffix(suffix)
        .tempfile_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    Ok(tmp.into_temp_path())
}

pub(super) fn verify(path: &Path, expected: &[u8; 32]) -> AppResult<File> {
    if !path.symlink_metadata()?.is_file() {
        return Err("실행 파일 경로가 변경됐습니다.".into());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let mut file = options.open(path)?;
    let mut sha = Sha256::new();
    io::copy(&mut file, &mut sha)?;
    if &<[u8; 32]>::from(sha.finalize()) != expected {
        return Err("교체 중 실행 파일이 변경됐습니다.".into());
    }
    Ok(file)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Recovery {
    backup: String,
    old_digest: [u8; 32],
    pub new_digest: [u8; 32],
}

impl Recovery {
    fn path(root: &Path, target: &Path) -> AppResult<PathBuf> {
        let key = Sha256::digest(target.canonicalize()?.as_os_str().as_encoded_bytes());
        Ok(root.join("updates").join(format!("recover-{key:x}.json")))
    }

    fn backup_path(&self, target: &Path) -> AppResult<PathBuf> {
        let name = self
            .backup
            .strip_prefix(".dfo-")
            .and_then(|s| s.strip_suffix(".bak"));
        if !name.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return Err("잘못된 업데이트 백업 경로입니다.".into());
        }
        Ok(target.with_file_name(&self.backup))
    }

    pub fn load(root: &Path, target: &Path) -> AppResult<Option<Self>> {
        let path = Self::path(root, target)?;
        if !path.try_exists()? {
            return Ok(None);
        }
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() > 4096 {
            return Err("잘못된 업데이트 복구 기록입니다.".into());
        }
        let record: Self = serde_json::from_slice(&fs::read(&path)?)?;
        verify(target, &record.new_digest)?;
        verify(&record.backup_path(target)?, &record.old_digest)?;
        Ok(Some(record))
    }

    pub fn restore(
        &self,
        root: &Path,
        target: &Path,
        launch: impl FnOnce(&Path, bool) -> AppResult<()>,
    ) -> AppResult<()> {
        let marker = Self::path(root, target)?;
        let backup = self.backup_path(target)?;
        verify(target, &self.new_digest)?;
        verify(&backup, &self.old_digest)?;
        let mut source = TempPath::try_from_path(backup)?;
        source.disable_cleanup(true);
        replace(source, target)?;
        let _guard = verify(target, &self.old_digest)?;
        let _ = fs::remove_file(marker);
        launch(target, true)
    }
}

fn replace(mut source: TempPath, target: &Path) -> Result<(), tempfile::PathPersistError> {
    for _ in 0..20 {
        match source.persist(target) {
            Ok(()) => return Ok(()),
            Err(e) if matches!(e.error.raw_os_error(), Some(5 | 32 | 33)) => {
                source = e.path;
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e),
        }
    }
    source.persist(target)
}

impl Replacement {
    pub(super) fn prepare(target: PathBuf, bytes: &[u8], expected: &str) -> AppResult<Self> {
        let digest = Sha256::digest(bytes);
        if !format!("{digest:x}").eq_ignore_ascii_case(expected) {
            return Err("업데이트 파일이 변경됐습니다.".into());
        }
        let dir = target.parent().ok_or("EXE 폴더를 찾을 수 없습니다.")?;
        if !target.symlink_metadata()?.is_file() || target.metadata()?.permissions().readonly() {
            return Err("실행 파일을 교체할 수 없습니다.".into());
        }
        let original = fs::read(&target)?;
        let staged = stage(dir, ".new", bytes)?;
        let backup = stage(dir, ".bak", &original)?;
        let replacement = Self {
            target,
            staged,
            backup,
            old_digest: Sha256::digest(original).into(),
            new_digest: digest.into(),
        };
        verify(&replacement.backup, &replacement.old_digest)?;
        verify(&replacement.staged, &replacement.new_digest)?;
        Ok(replacement)
    }

    pub(super) fn apply(
        self,
        root: &Path,
        mut launch: impl FnMut(&Path, bool) -> AppResult<()>,
    ) -> AppResult<()> {
        let Self {
            target,
            staged,
            mut backup,
            old_digest,
            new_digest,
        } = self;
        verify(&target, &old_digest)?;
        let install = verify(&staged, &new_digest).and_then(|file| {
            drop(file);
            replace(staged, &target).map_err(Into::into)
        });
        let cause = match install {
            Ok(()) => {
                let startup =
                    verify(&target, &new_digest).and_then(|_guard| launch(&target, false));
                let Err(error) = startup else { return Ok(()) };
                backup.disable_cleanup(true);
                let record = Recovery {
                    backup: backup
                        .file_name()
                        .and_then(|name| name.to_str())
                        .ok_or("잘못된 백업 이름입니다.")?
                        .to_owned(),
                    old_digest,
                    new_digest,
                };
                let saved = store::write_atomic(
                    &Recovery::path(root, &target)?,
                    &serde_json::to_vec(&record)?,
                );
                let restore = if error.is::<super::ExitUnconfirmed>() {
                    Err(super::ExitUnconfirmed.into())
                } else {
                    record.restore(root, &target, launch)
                };
                if let Err(restore) = restore {
                    let detail = saved
                        .err()
                        .map(|e| format!(" 복구 기록 저장 실패: {e}"))
                        .unwrap_or_default();
                    return Err(format!(
                        "복구 실패 ({}): {restore}; {error}{detail}",
                        backup.display()
                    )
                    .into());
                }
                return Err(error);
            }
            Err(error) => error,
        };
        let _guard = verify(&target, &old_digest)?;
        launch(&target, true)?;
        Err(cause)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepare(root: &Path) -> AppResult<Replacement> {
        let target = root.join("내 오버레이 (2).exe");
        fs::write(&target, b"original")?;
        Replacement::prepare(
            target,
            b"update",
            &format!("{:x}", Sha256::digest(b"update")),
        )
    }

    #[test]
    fn replaces_renamed_executable_and_cleans_up() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let update = prepare(dir.path())?;
        let original = update.target.clone();
        update.apply(dir.path(), |path, rollback| {
            assert!(!rollback);
            assert_eq!(path, original);
            assert_eq!(fs::read(path)?, b"update");
            Ok(())
        })?;
        assert_eq!(fs::read(original)?, b"update");
        assert_eq!(dir.path().read_dir()?.count(), 1);
        Ok(())
    }

    #[test]
    fn invalid_download_is_rejected_before_staging() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("dfo.exe");
        fs::write(&path, b"original")?;
        assert!(Replacement::prepare(path.clone(), b"invalid", &"00".repeat(32)).is_err());
        assert_eq!(fs::read(path)?, b"original");
        assert_eq!(dir.path().read_dir()?.count(), 1);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn verified_windows_image_can_launch_before_backup_cleanup() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("DFO 테스트.exe");
        fs::write(&path, b"original")?;
        let image = fs::read(std::env::current_exe()?)?;
        let update = Replacement::prepare(path, &image, &format!("{:x}", Sha256::digest(&image)))?;
        update.apply(dir.path(), |path, rollback| {
            assert!(!rollback);
            let child = std::process::Command::new(path).arg("--list").output()?;
            assert!(child.status.success());
            Ok(())
        })?;
        assert_eq!(dir.path().read_dir()?.count(), 1);
        Ok(())
    }

    #[test]
    fn startup_failure_restores_and_relaunches_previous_build() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let update = prepare(dir.path())?;
        let mut starts = Vec::new();
        let root = tempfile::tempdir()?;
        let result = update.apply(root.path(), |path, rollback| {
            starts.push((fs::read(path)?, rollback));
            if rollback {
                Ok(())
            } else {
                Err("launcher failed".into())
            }
        });
        assert!(result.is_err());
        assert_eq!(
            starts,
            [(b"update".to_vec(), false), (b"original".to_vec(), true)]
        );
        assert_eq!(dir.path().read_dir()?.count(), 1);
        Ok(())
    }

    #[test]
    fn unconfirmed_exit_defers_restore_until_next_launch() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let root = tempfile::tempdir()?;
        let update = prepare(dir.path())?;
        let target = update.target.clone();
        let result = update.apply(root.path(), |_, rollback| {
            assert!(!rollback);
            Err(super::super::ExitUnconfirmed.into())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&target)?, b"update");
        let record = Recovery::load(root.path(), &target)?.unwrap();
        let backup = record.backup_path(&target)?;
        assert_eq!(fs::read(&backup)?, b"original");
        let other = dir.path().join("other.exe");
        fs::write(&other, b"update")?;
        assert!(Recovery::load(root.path(), &other)?.is_none());
        fs::write(&backup, b"changed")?;
        assert!(Recovery::load(root.path(), &target).is_err());
        fs::write(&backup, b"original")?;
        fs::write(&target, b"unrelated")?;
        assert!(
            record
                .restore(root.path(), &target, |_, _| panic!())
                .is_err()
        );
        assert_eq!(fs::read(&target)?, b"unrelated");
        fs::write(&target, b"update")?;
        record.restore(root.path(), &target, |path, rollback| {
            assert!(rollback);
            assert_eq!(fs::read(path)?, b"original");
            Ok(())
        })?;
        assert!(!backup.exists());
        assert!(Recovery::load(root.path(), &target)?.is_none());
        Ok(())
    }

    #[test]
    fn locked_target_keeps_recovery_record_and_backup() -> AppResult<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir()?;
        let root = tempfile::tempdir()?;
        let update = prepare(dir.path())?;
        let target = update.target.clone();
        let mut lock = None;
        let error = update
            .apply(root.path(), |path, rollback| {
                assert!(!rollback);
                lock = Some(File::options().read(true).share_mode(1).open(path)?);
                Err("startup failed".into())
            })
            .unwrap_err();
        assert!(error.to_string().contains("복구 실패"));
        drop(lock);
        let record = Recovery::load(root.path(), &target)?.unwrap();
        record.restore(root.path(), &target, |_, rollback| {
            assert!(rollback);
            Ok(())
        })?;
        assert_eq!(fs::read(&target)?, b"original");
        assert_eq!(dir.path().read_dir()?.count(), 1);
        Ok(())
    }

    #[test]
    fn backup_cannot_reference_other_paths() {
        for name in [
            "other.exe",
            "../other.bak",
            ".dfo-..\\outside.bak",
            ".dfo-a:stream.bak",
        ] {
            let record = Recovery {
                backup: name.into(),
                old_digest: [0; 32],
                new_digest: [0; 32],
            };
            assert!(record.backup_path(Path::new("df-overlay.exe")).is_err());
        }
    }

    #[test]
    fn tampering_never_launches_modified_bytes() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let update = prepare(dir.path())?;
        fs::write(&update.staged, b"broken")?;
        assert!(
            update
                .apply(dir.path(), |path, rollback| {
                    assert!(rollback);
                    assert_eq!(fs::read(path)?, b"original");
                    Ok(())
                })
                .is_err()
        );
        let update = prepare(dir.path())?;
        fs::write(&update.target, b"external replacement")?;
        assert!(
            update
                .apply(dir.path(), |_, _| panic!("changed target"))
                .is_err()
        );
        assert_eq!(dir.path().read_dir()?.count(), 1);
        Ok(())
    }
}
