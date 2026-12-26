use df_overlay::AppResult;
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

fn verify(path: &Path, expected: &[u8; 32]) -> AppResult<File> {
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
                verify(&backup, &old_digest)?;
                if let Err(restore) = replace(backup, &target) {
                    return Err(format!(
                        "복구 실패 ({}): {restore}; {error}",
                        restore.path.display()
                    )
                    .into());
                }
                error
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
        update.apply(|path, rollback| {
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
        update.apply(|path, rollback| {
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
        let result = update.apply(|path, rollback| {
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
    fn tampering_never_launches_modified_bytes() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let update = prepare(dir.path())?;
        fs::write(&update.staged, b"broken")?;
        assert!(
            update
                .apply(|path, rollback| {
                    assert!(rollback);
                    assert_eq!(fs::read(path)?, b"original");
                    Ok(())
                })
                .is_err()
        );
        let update = prepare(dir.path())?;
        fs::write(&update.target, b"external replacement")?;
        assert!(update.apply(|_, _| panic!("changed target")).is_err());
        assert_eq!(dir.path().read_dir()?.count(), 1);
        Ok(())
    }
}
