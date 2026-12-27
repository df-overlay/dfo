mod recovery;
mod replacement;
mod startup;
pub use recovery::{recover, retry_recovery};

use crate::{launcher::session, platform::windows};
use df_overlay::{
    AppResult,
    updates::{APP_VERSION, AppUpdate},
};
use replacement::Replacement;
use startup::StartupJob;
use std::{
    fs,
    os::windows::io::AsRawHandle,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};

const HELPER: &str = "DFO_UPDATE_HELPER_PID";
pub(crate) const RESULT: &str = "DFO_UPDATE_RESULT";

pub fn apply(root: &Path, parent: u32, version: &str, digest: &str) -> AppResult<()> {
    let pending = AppUpdate::pending_path(root);
    if version != APP_VERSION
        || std::env::current_exe()?.canonicalize()? != pending.canonicalize()?
    {
        return Err("업데이트 파일 또는 버전이 일치하지 않습니다.".into());
    }
    let supervisor = windows::watch_process(parent)?;
    if session::active(parent) != Some(false) {
        return Err("업데이트할 런처를 확인할 수 없습니다.".into());
    }
    let target = windows::executable_of(parent).ok_or("실행 중인 DFO를 찾을 수 없습니다.")?;
    if target.canonicalize()? == pending.canonicalize()? {
        return Err("임시 파일에서 직접 업데이트할 수 없습니다.".into());
    }
    let replacement = Replacement::prepare(target, &fs::read(pending)?, digest)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !session::exit_for_update(parent) {
        if Instant::now() >= deadline || windows::process_ended(&supervisor) {
            return Err("업데이트 재시작 승인을 받지 못했습니다.".into());
        }
        thread::sleep(Duration::from_millis(100));
    }
    if unsafe { WaitForSingleObject(supervisor.as_raw_handle(), 30_000) } != WAIT_OBJECT_0 {
        return Err("DFO 종료를 확인할 수 없습니다.".into());
    }
    replacement.apply(root, relaunch)
}

#[derive(Debug)]
struct ExitUnconfirmed;

impl std::fmt::Display for ExitUnconfirmed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("새 런처의 종료를 확인할 수 없어 복구를 보류했습니다.")
    }
}

impl std::error::Error for ExitUnconfirmed {}

pub fn join_startup(helper: u32) -> AppResult<()> {
    startup::join(helper)
}

fn relaunch(target: &Path, rollback: bool) -> AppResult<()> {
    let mut command = Command::new(target);
    let job = if rollback {
        None
    } else {
        command
            .arg("--update-start")
            .arg(std::process::id().to_string());
        Some(StartupJob::create()?)
    };
    let mut child = command
        .env(HELPER, std::process::id().to_string())
        .env(RESULT, if rollback { "restored" } else { "updated" })
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let failure: Box<dyn std::error::Error + Send + Sync> = loop {
        match child.try_wait() {
            Ok(Some(status)) => break format!("새 런처 시작 실패 ({status})").into(),
            Err(error) => break error.into(),
            Ok(None) => (),
        }
        if session::launcher_started(child.id()) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            if rollback {
                return Err("이전 런처의 시작을 확인하지 못했습니다.".into());
            }
            break "새 런처가 응답하지 않습니다.".into();
        }
        thread::sleep(Duration::from_millis(100));
    };
    if let Some(job) = job
        && !job.stop(&mut child)
    {
        return Err(ExitUnconfirmed.into());
    }
    Err(failure)
}

pub fn notice() -> Option<(String, bool)> {
    match std::env::var(RESULT).ok()?.as_str() {
        "updated" => Some((format!("v{APP_VERSION} 업데이트를 완료했습니다."), false)),
        "restored" => Some(("업데이트 실패로 이전 버전을 실행했습니다.".into(), true)),
        _ => None,
    }
}

pub fn cleanup(root: &Path) -> bool {
    let Some(pid) = std::env::var(HELPER)
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
    else {
        return false;
    };
    let pending = AppUpdate::pending_path(root);
    let Ok(handle) = windows::watch_process(pid) else {
        return false;
    };
    let Some(helper) = windows::executable_of(pid) else {
        return false;
    };
    if !matches!((helper.canonicalize(), pending.canonicalize()), (Ok(a), Ok(b)) if a == b) {
        return false;
    }
    thread::spawn(move || {
        if unsafe { WaitForSingleObject(handle.as_raw_handle(), 60_000) } == WAIT_OBJECT_0 {
            let _ = fs::remove_file(pending);
        }
    });
    true
}
