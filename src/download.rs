use crate::AppResult;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use windows_sys::{Win32::Networking::WinHttp::*, core::w};
mod async_request;
mod control;
pub use control::{Canceled, Control};

struct Request(*mut c_void);

impl Request {
    fn new(handle: *mut c_void) -> AppResult<Self> {
        if handle.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self(handle))
    }

    fn option(&self, name: u32, value: u32) -> AppResult<()> {
        checked(unsafe { WinHttpSetOption(self.0, name, (&raw const value).cast(), 4) })
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn checked(result: i32) -> AppResult<()> {
    if result == 0 {
        Err(std::io::Error::last_os_error().into())
    } else {
        Ok(())
    }
}

pub(crate) fn https_controlled(
    url: &str,
    max_bytes: u64,
    control: &Control,
    progress: bool,
) -> AppResult<Vec<u8>> {
    control.check()?;
    if url.contains(['\0', '#']) {
        return Err("올바른 HTTPS 다운로드 주소를 입력하세요.".into());
    }
    let url: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwHostNameLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        dwUserNameLength: u32::MAX,
        dwPasswordLength: u32::MAX,
        ..Default::default()
    };
    checked(unsafe { WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts) })?;
    if parts.nScheme != WINHTTP_INTERNET_SCHEME_HTTPS
        || parts.dwHostNameLength == 0
        || parts.dwUserNameLength != 0
        || parts.dwPasswordLength != 0
    {
        return Err("사용자 정보가 없는 HTTPS 다운로드 주소를 입력하세요.".into());
    }

    let field = |pointer: *const u16, length: u32| -> &[u16] {
        if length == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(pointer, length as usize) }
        }
    };
    let host: Vec<_> = field(parts.lpszHostName, parts.dwHostNameLength)
        .iter()
        .copied()
        .chain(Some(0))
        .collect();
    let mut resource = field(parts.lpszUrlPath, parts.dwUrlPathLength).to_vec();
    if resource.is_empty() {
        resource.push(b'/' as u16);
    }
    resource.extend_from_slice(field(parts.lpszExtraInfo, parts.dwExtraInfoLength));
    resource.push(0);

    let session = Request::new(unsafe {
        WinHttpOpen(
            w!("DFO/1"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            WINHTTP_FLAG_ASYNC,
        )
    })?;
    checked(unsafe { WinHttpSetTimeouts(session.0, 10_000, 10_000, 20_000, 30_000) })?;
    let connection =
        Request::new(unsafe { WinHttpConnect(session.0, host.as_ptr(), parts.nPort, 0) })?;
    let request = Request::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            resource.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        )
    })?;
    request.option(
        WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
    )?;
    request.option(
        WINHTTP_OPTION_AUTOLOGON_POLICY,
        WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
    )?;
    let mut request = async_request::AsyncRequest::new(request)?;
    request.send(control)?;
    let mut status = 0_u32;
    let mut size = size_of::<u32>() as u32;
    checked(unsafe {
        WinHttpQueryHeaders(
            request.handle(),
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        )
    })?;
    if status != 200 {
        return Err(format!("다운로드에 실패했습니다. HTTP {status}").into());
    }
    let mut total = 0_u32;
    let total = (unsafe {
        WinHttpQueryHeaders(
            request.handle(),
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut total).cast(),
            &mut size,
            null_mut(),
        )
    } != 0)
        .then_some(u64::from(total));
    if total.is_some_and(|total| total > max_bytes) {
        return Err("다운로드 파일의 허용 크기를 초과했습니다.".into());
    }
    if progress {
        control.report(0, total, false);
    }
    let mut bytes = Vec::new();
    loop {
        let chunk = request.read(control)?;
        if chunk.is_empty() {
            if total.is_some_and(|total| total != bytes.len() as u64) {
                return Err("다운로드 파일의 크기가 응답과 다릅니다.".into());
            }
            if progress {
                control.report(bytes.len() as u64, total, true);
            }
            return Ok(bytes);
        }
        if bytes.len() as u64 + chunk.len() as u64 > max_bytes {
            return Err("다운로드 파일의 허용 크기를 초과했습니다.".into());
        }
        bytes.extend_from_slice(chunk);
        if progress {
            control.report(bytes.len() as u64, total, false);
        }
    }
}
