use crate::launcher::session;
use df_overlay::AppResult;
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Child,
    ptr::null,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JobObjectBasicAccountingInformation, OpenJobObjectW, QueryInformationJobObject,
            TerminateJobObject,
        },
        SystemServices::JOB_OBJECT_ASSIGN_PROCESS,
        Threading::{GetCurrentProcess, WaitForSingleObject},
    },
};

fn name(helper: u32) -> Vec<u16> {
    format!("Local\\DFO.Startup.{helper}")
        .encode_utf16()
        .chain([0])
        .collect()
}

pub(super) fn join(helper: u32) -> AppResult<()> {
    let job = unsafe { OpenJobObjectW(JOB_OBJECT_ASSIGN_PROCESS, 0, name(helper).as_ptr()) };
    if job.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), GetCurrentProcess()) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

pub(super) struct StartupJob(OwnedHandle);

impl StartupJob {
    pub fn create() -> AppResult<Self> {
        let name = name(std::process::id());
        let job = unsafe { CreateJobObjectW(null(), name.as_ptr()) };
        let error = unsafe { GetLastError() };
        if job.is_null() {
            return Err(io::Error::from_raw_os_error(error as i32).into());
        }
        let job = unsafe { OwnedHandle::from_raw_handle(job) };
        if error == ERROR_ALREADY_EXISTS {
            return Err("업데이트 실행 그룹이 이미 존재합니다.".into());
        }
        Ok(Self(job))
    }

    fn empty(&self) -> bool {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let ok = unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
        };
        ok != 0 && info.ActiveProcesses == 0
    }

    pub fn stop(&self, child: &mut Child) -> bool {
        if matches!(child.try_wait(), Ok(None)) {
            session::exit(child.id());
            if unsafe { WaitForSingleObject(child.as_raw_handle(), 5_000) }
                == windows_sys::Win32::Foundation::WAIT_OBJECT_0
                && self.empty()
            {
                return true;
            }
        }
        if !self.empty() {
            unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
        }
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.kill();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if matches!(child.try_wait(), Ok(Some(_))) && self.empty() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        process::{Command, Stdio},
    };

    #[test]
    fn stops_only_the_failed_launch_and_its_children() -> AppResult<()> {
        const TEST: &str =
            "app_update::startup::tests::stops_only_the_failed_launch_and_its_children";
        const ROLE: &str = "DFO_TEST_STARTUP_ROLE";
        let mut command = Command::new(std::env::current_exe()?);
        command.args(["--exact", TEST]).stdout(Stdio::null());
        match std::env::var(ROLE).as_deref() {
            Ok("gui") => {
                fs::write("gui.pid", std::process::id().to_string())?;
                thread::sleep(Duration::from_secs(20));
                return Ok(());
            }
            Ok("supervisor") => {
                join(std::env::var("DFO_TEST_JOB")?.parse()?)?;
                command.env(ROLE, "gui").spawn()?.wait()?;
                return Ok(());
            }
            _ => (),
        }
        let dir = tempfile::tempdir()?;
        let job = StartupJob::create()?;
        let mut supervisor = command
            .current_dir(dir.path())
            .env(ROLE, "supervisor")
            .env("DFO_TEST_JOB", std::process::id().to_string())
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(10);
        let pid = loop {
            if let Ok(s) = fs::read_to_string(dir.path().join("gui.pid"))
                && let Ok(pid) = s.parse::<u32>()
            {
                break pid;
            }
            assert!(supervisor.try_wait()?.is_none() && Instant::now() < deadline);
            thread::sleep(Duration::from_millis(25));
        };
        let gui = crate::platform::windows::watch_process(pid)?;
        assert!(job.stop(&mut supervisor));
        assert!(supervisor.try_wait()?.is_some());
        assert!(crate::platform::windows::process_ended(&gui));
        Ok(())
    }
}
