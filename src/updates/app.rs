use super::*;
use std::{
    fs::File,
    io::Read,
    path::PathBuf,
    process::{Child, Command},
};

impl AppUpdate {
    pub fn available(&self) -> bool {
        self.version.cmp_precedence(&current_app_version()).is_gt()
    }

    pub fn pending_path(root: &Path) -> PathBuf {
        root.join("updates").join("pending.exe")
    }

    pub fn prepare(&self, root: &Path, control: &Control) -> AppResult<()> {
        control.check()?;
        if !self.available() {
            return Err("현재 앱보다 최신 버전이 없습니다.".into());
        }
        let bytes = self
            .artifact
            .download(MAX_APP_BYTES, control, FailureKind::InvalidFile)?;
        FailureKind::SaveApp.result(save_download(&Self::pending_path(root), &bytes, control))
    }

    fn verified(&self, path: &Path) -> AppResult<File> {
        if !self.available() || path.symlink_metadata()?.file_type().is_symlink() {
            return Err("잘못된 업데이트 경로 또는 버전입니다.".into());
        }
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1);
        }
        let mut file = options.open(path)?;
        if !file.metadata()?.is_file() || file.metadata()?.len() > MAX_APP_BYTES {
            return Err("업데이트 파일 크기가 올바르지 않습니다.".into());
        }
        let mut bytes = Vec::new();
        (&mut file)
            .take(MAX_APP_BYTES + 1)
            .read_to_end(&mut bytes)?;
        self.artifact.verify_digest(&bytes)?;
        Ok(file)
    }

    pub fn prepared(&self, root: &Path) -> bool {
        self.verified(&Self::pending_path(root)).is_ok()
    }

    pub fn restart(&self, root: &Path, supervisor: u32) -> AppResult<Child> {
        let path = Self::pending_path(root);
        let _guard = FailureKind::InvalidFile.result(self.verified(&path))?;
        let child = Command::new(&path)
            .arg("--apply-update")
            .arg(supervisor.to_string())
            .arg(self.version.to_string())
            .arg(&self.artifact.sha256)
            .spawn()
            .map_err(|e| FailureKind::SaveApp.wrap(e.into()))?;
        Ok(child)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_update_requires_current_release_digest() -> AppResult<()> {
        let root = tempfile::tempdir()?;
        let path = AppUpdate::pending_path(root.path());
        let bytes = b"release";
        let mut update = AppUpdate {
            version: Version::new(current_app_version().major + 1, 0, 0),
            artifact: Artifact {
                file: "df-overlay.exe".into(),
                url: String::new(),
                sha256: format!("{:x}", Sha256::digest(bytes)),
            },
        };
        assert!(!update.prepared(root.path()));
        save_download(&path, bytes, &Control::default())?;
        assert!(update.prepared(root.path()));
        let canceled = Control::default();
        canceled.cancel();
        assert!(save_download(&path, b"incomplete", &canceled).is_err());
        assert!(update.prepared(root.path()));
        std::fs::write(&path, b"corrupt")?;
        assert!(!update.prepared(root.path()));
        assert!(update.restart(root.path(), 0).is_err());
        std::fs::write(path, bytes)?;
        update.version = current_app_version();
        assert!(!update.prepared(root.path()));
        Ok(())
    }
}
