use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    ptr::null,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, SYSTEMTIME, WAIT_ABANDONED, WAIT_OBJECT_0},
    System::{
        SystemInformation::GetLocalTime,
        Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    },
};

const FILE_NAME: &str = "df-overlay.log";
const MAX_BYTES: u64 = 3_000_000;
const MAX_ENTRY_BYTES: usize = 64_000;
const RETENTION_SECONDS: u64 = 7 * 24 * 60 * 60;

pub fn install_panic_hook(dir: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("오류 내용을 확인할 수 없습니다.");
        let location = info
            .location()
            .map(|location| {
                format!(
                    "{}:{}:{}",
                    source_path(location.file()),
                    location.line(),
                    location.column()
                )
            })
            .unwrap_or_else(|| "소스 위치를 확인할 수 없습니다.".into());
        log(&dir, &format!("패닉: {location} — {message}"));
    }));
}

fn source_path(file: &str) -> String {
    let path = file.replace('\\', "/");
    let relative = path
        .rfind("/src/")
        .map(|index| &path[index + 1..])
        .unwrap_or(&path);
    if relative.starts_with("src/") && !relative.split('/').any(|part| part == "..") {
        relative.into()
    } else {
        path.rsplit('/').next().unwrap_or(&path).into()
    }
}

pub fn log(dir: &Path, message: &str) {
    let _ = write(dir, Some(message), false);
}

pub fn prune(dir: &Path) {
    if dir.join(FILE_NAME).is_file() {
        let _ = write(dir, None, true);
    }
}

fn write(dir: &Path, message: Option<&str>, full_scan: bool) -> io::Result<()> {
    let _lock = LogLock::acquire(dir)?;
    let retention = Retention::now()?;
    let mut file = OpenOptions::new()
        .create(message.is_some())
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(FILE_NAME))?;
    let entry = message.map(record).unwrap_or_default();
    compact(&mut file, &retention, entry.len() as u64, full_scan)?;
    if !entry.is_empty() {
        file.seek(SeekFrom::End(0))?;
        file.write_all(entry.as_bytes())?;
    }
    Ok(())
}

fn record(message: &str) -> String {
    let mut now = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut now) };
    let mut entry = format!("[{}] ", date_text(&now));
    for character in message.chars() {
        if entry.len() + 32 > MAX_ENTRY_BYTES {
            entry.push_str(" … [이하 생략]");
            break;
        }
        match character {
            '\n' => entry.push_str("\\n"),
            '\r' => entry.push_str("\\r"),
            '\0' => entry.push_str("\\0"),
            _ => entry.push(character),
        }
    }
    entry.push('\n');
    entry
}

fn date_text(time: &SYSTEMTIME) -> String {
    format!(
        "{:04}/{:02}/{:02} {:02}:{:02}:{:02}",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond,
    )
}

struct Retention {
    local: String,
    unix: u64,
}

impl Retention {
    fn now() -> io::Result<Self> {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs()
            .saturating_sub(RETENTION_SECONDS);
        let ticks = (unix + 11_644_473_600) * 10_000_000;
        let time = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut utc = SYSTEMTIME::default();
        let mut local = SYSTEMTIME::default();
        if unsafe { FileTimeToSystemTime(&time, &mut utc) } == 0
            || unsafe { SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            local: date_text(&local),
            unix,
        })
    }

    fn keep(&self, line: &[u8]) -> Option<bool> {
        let body = line.strip_prefix(b"[")?;
        let end = body.iter().take(24).position(|&byte| byte == b']')?;
        let date = &body[..end];
        if date.len() == 19
            && date.iter().enumerate().all(|(index, byte)| match index {
                4 | 7 => *byte == b'/',
                10 => *byte == b' ',
                13 | 16 => *byte == b':',
                _ => byte.is_ascii_digit(),
            })
        {
            Some(date >= self.local.as_bytes())
        } else {
            std::str::from_utf8(date)
                .ok()?
                .parse::<u64>()
                .ok()
                .map(|timestamp| timestamp >= self.unix)
        }
    }
}

fn compact(
    file: &mut File,
    retention: &Retention,
    incoming: u64,
    full_scan: bool,
) -> io::Result<()> {
    let length = file.metadata()?.len();
    if length == 0 {
        return Ok(());
    }
    let mut header = [0; 64];
    file.seek(SeekFrom::Start(0))?;
    let count = file.read(&mut header)?;
    if !full_scan
        && length + incoming <= MAX_BYTES
        && retention.keep(&header[..count]) == Some(true)
    {
        file.seek(SeekFrom::End(-1))?;
        let mut last = [0];
        file.read_exact(&mut last)?;
        if last[0] == b'\n' {
            return Ok(());
        }
    }
    let start = length.saturating_sub(MAX_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((length - start) as usize);
    Read::by_ref(file).take(MAX_BYTES).read_to_end(&mut bytes)?;
    let mut read = if start > 0 {
        bytes
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(bytes.len(), |index| index + 1)
    } else {
        0
    };
    let mut written = 0;
    let mut keep = false;
    while read < bytes.len() {
        let Some(relative_end) = bytes[read..].iter().position(|&byte| byte == b'\n') else {
            break;
        };
        let end = read + relative_end + 1;
        if let Some(current) = retention.keep(&bytes[read..end]) {
            keep = current;
        }
        if keep {
            bytes.copy_within(read..end, written);
            written += end - read;
        }
        read = end;
    }
    bytes.truncate(written);
    if bytes.len() as u64 + incoming > MAX_BYTES {
        let target = (MAX_BYTES * 2 / 3).min(MAX_BYTES - incoming) as usize;
        let mut first = bytes.len().saturating_sub(target);
        if first > 0 {
            first = bytes[first..]
                .iter()
                .position(|&byte| byte == b'\n')
                .map_or(bytes.len(), |index| first + index + 1);
            while first < bytes.len() && retention.keep(&bytes[first..]).is_none() {
                first = bytes[first..]
                    .iter()
                    .position(|&byte| byte == b'\n')
                    .map_or(bytes.len(), |index| first + index + 1);
            }
        }
        bytes.drain(..first);
    }
    if start != 0 || bytes.len() as u64 != length {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&bytes)?;
    }
    Ok(())
}

struct LogLock(HANDLE);

impl LogLock {
    fn acquire(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let identity = fs::canonicalize(dir)?.to_string_lossy().to_lowercase();
        let hash = Sha256::digest(identity.as_bytes());
        let name: Vec<_> = format!("Local\\DFO.Log.{hash:x}")
            .encode_utf16()
            .chain([0])
            .collect();
        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        match unsafe { WaitForSingleObject(handle, 1000) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            _ => {
                unsafe { CloseHandle(handle) };
                Err(io::Error::other("로그 파일 잠금을 얻지 못했습니다."))
            }
        }
    }
}

impl Drop for LogLock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}
