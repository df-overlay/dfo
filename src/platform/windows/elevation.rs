use super::own_kernel_handle;
use std::{
    ffi::OsString,
    io,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::ERROR_CANCELLED,
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
        UI::{
            Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::w,
};

fn elevated() -> io::Result<bool> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { own_kernel_handle(token) }?;
    let mut info = TOKEN_ELEVATION::default();
    let mut size = 0;
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&mut info as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(info.TokenIsElevated != 0)
}

fn request_elevation() -> io::Result<()> {
    let exe: Vec<_> = std::env::current_exe()?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let mut launch = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: exe.as_ptr(),
        lpParameters: w!("--elevated"),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    let flags = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
    let initialized = unsafe { CoInitializeEx(null(), flags as u32) } >= 0;
    let result = if unsafe { ShellExecuteExW(&mut launch) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    };
    if initialized {
        unsafe { CoUninitialize() };
    }
    result
}

pub(crate) fn prepare_launch(args: &mut Vec<OsString>) -> io::Result<bool> {
    prepare(args, elevated, request_elevation)
}

fn prepare(
    args: &mut Vec<OsString>,
    check: impl FnOnce() -> io::Result<bool>,
    request: impl FnOnce() -> io::Result<()>,
) -> io::Result<bool> {
    if !args.is_empty() && args.as_slice() != ["--elevated"] {
        return Ok(true);
    }
    if check()? {
        args.clear();
        return Ok(true);
    }
    if !args.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "관리자 권한을 확인할 수 없습니다.",
        ));
    }
    match request() {
        Ok(()) => Ok(false),
        Err(error) if error.raw_os_error() == Some(ERROR_CANCELLED as i32) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_elevated_process_continues_startup() -> io::Result<()> {
        let mut args = vec![];
        let mut requested = false;
        assert!(!prepare(
            &mut args,
            || Ok(false),
            || {
                requested = true;
                Ok(())
            }
        )?);
        assert!(requested);
        for mut args in [vec![], vec![OsString::from("--elevated")]] {
            assert!(prepare(&mut args, || Ok(true), || unreachable!())?);
            assert!(args.is_empty());
        }
        Ok(())
    }

    #[test]
    fn cancellation_stops_and_failed_elevation_does_not_loop() -> io::Result<()> {
        let cancel = || Err(io::Error::from_raw_os_error(ERROR_CANCELLED as i32));
        assert!(!prepare(&mut vec![], || Ok(false), cancel)?);
        let mut args = vec![OsString::from("--elevated")];
        let error = prepare(&mut args, || Ok(false), || unreachable!()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        Ok(())
    }

    #[test]
    fn internal_processes_keep_their_arguments_without_prompting() -> io::Result<()> {
        for mode in [
            "--launcher",
            "--overlay",
            "--apply-update",
            "--update-start",
            "--recover-update",
        ] {
            let mut args = vec![OsString::from(mode), OsString::from("123")];
            assert!(prepare(&mut args, || unreachable!(), || unreachable!())?);
            assert_eq!(args, [mode, "123"]);
        }
        Ok(())
    }
}
