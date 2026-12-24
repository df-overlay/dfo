use crate::AppResult;
use std::path::PathBuf;

pub fn local_directory() -> AppResult<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("Windows LOCALAPPDATA 경로를 확인할 수 없습니다.")?;
    Ok(local.join("DFO"))
}
