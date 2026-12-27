use super::{
    relaunch,
    replacement::{Recovery, verify},
};
use crate::{launcher::window::LauncherLock, platform::windows};
use df_overlay::{AppResult, updates::AppUpdate};
use std::{
    fs, io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    process::Command,
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
    System::Threading::{
        CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SetEvent, WaitForMultipleObjects,
        WaitForSingleObject,
    },
};

fn event_name(parent: u32) -> Vec<u16> {
    format!("Local\\DFO.Recovery.{parent}")
        .encode_utf16()
        .chain([0])
        .collect()
}

pub fn retry_recovery(root: &Path) -> AppResult<bool> {
    let target = std::env::current_exe()?;
    let Some(record) = Recovery::load(root, &target)? else {
        return Ok(false);
    };
    let Some(_lock) = LauncherLock::acquire()? else {
        return Ok(true);
    };
    let pending = AppUpdate::pending_path(root);
    if !pending.try_exists()? {
        let mut tmp = tempfile::NamedTempFile::new_in(pending.parent().unwrap())?;
        io::copy(&mut fs::File::open(&target)?, &mut tmp)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(&pending)?;
    }
    let _guard = verify(&pending, &record.new_digest)?;
    let pid = std::process::id();
    let name = event_name(pid);
    let event = unsafe { CreateEventW(null(), 1, 0, name.as_ptr()) };
    let error = unsafe { GetLastError() };
    if event.is_null() {
        return Err(io::Error::from_raw_os_error(error as i32).into());
    }
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    if error == ERROR_ALREADY_EXISTS {
        return Err("복구 요청이 이미 존재합니다.".into());
    }
    let child = Command::new(pending)
        .arg("--recover-update")
        .arg(pid.to_string())
        .spawn()?;
    let handles = [event.as_raw_handle(), child.as_raw_handle()];
    if unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, 10_000) } != WAIT_OBJECT_0 {
        return Err("복구 도우미가 응답하지 않습니다.".into());
    }
    Ok(true)
}

pub fn recover(root: &Path, parent: u32) -> AppResult<()> {
    let handle = windows::watch_process(parent)?;
    let target = windows::executable_of(parent).ok_or("복구할 DFO를 찾을 수 없습니다.")?;
    let helper = std::env::current_exe()?.canonicalize()?;
    if helper != AppUpdate::pending_path(root).canonicalize()? || helper == target.canonicalize()? {
        return Err("복구 도우미 경로가 올바르지 않습니다.".into());
    }
    let record = Recovery::load(root, &target)?.ok_or("업데이트 복구 기록이 없습니다.")?;
    let _guard = verify(&helper, &record.new_digest)?;
    let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, event_name(parent).as_ptr()) };
    if event.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    if unsafe { SetEvent(event.as_raw_handle()) } == 0
        || unsafe { WaitForSingleObject(handle.as_raw_handle(), 30_000) } != WAIT_OBJECT_0
    {
        return Err("복구 전 DFO 종료를 확인할 수 없습니다.".into());
    }
    record.restore(root, &target, relaunch)
}
