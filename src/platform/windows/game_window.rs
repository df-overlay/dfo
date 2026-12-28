use super::*;

fn same_path(left: &Path, right: &Path) -> bool {
    let left = left.to_string_lossy();
    let right = right.to_string_lossy();
    left.trim_start_matches(r"\\?\")
        .eq_ignore_ascii_case(right.trim_start_matches(r"\\?\"))
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    pid
}

pub(crate) fn executable_of(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }

    let process =
        unsafe { own_kernel_handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)) }
            .ok()?;
    let mut buffer = vec![0u16; 32768];
    let mut length = buffer.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process.as_raw_handle(),
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &mut length,
        )
    };
    (ok != 0).then(|| PathBuf::from(OsString::from_wide(&buffer[..length as usize])))
}

fn china_executable(path: &Path) -> Option<PathBuf> {
    if !path
        .file_name()?
        .eq_ignore_ascii_case(df_overlay::game::SHIPPING_EXE)
    {
        return None;
    }
    df_overlay::game::validate_game(path).ok()
}

fn game_matches(path: &Path, configured_exe: Option<&Path>) -> bool {
    let Some(expected) = configured_exe else {
        return china_executable(path).is_some();
    };
    same_path(path, expected)
        || path
            .file_name()
            .zip(expected.file_name())
            .is_some_and(|(left, right)| {
                left.to_string_lossy()
                    .eq_ignore_ascii_case(&right.to_string_lossy())
                    && std::fs::canonicalize(path)
                        .is_ok_and(|resolved| same_path(&resolved, expected))
            })
}

pub(crate) fn china_game_window(hwnd: HWND, previous_pid: u32) -> Option<(u32, PathBuf)> {
    let pid = pid_of(hwnd);
    if pid == 0 || pid == previous_pid {
        return None;
    }
    let mut rect = RECT::default();
    if unsafe {
        IsWindowVisible(hwnd) == 0
            || !GetWindow(hwnd, GW_OWNER).is_null()
            || GetClientRect(hwnd, &mut rect) == 0
    } || rect.right - rect.left < 320
        || rect.bottom - rect.top < 240
    {
        return None;
    }
    Some((pid, china_executable(&executable_of(pid)?)?))
}

pub fn running_china_game() -> Option<PathBuf> {
    unsafe extern "system" fn visit(hwnd: HWND, arg: LPARAM) -> i32 {
        if let Some((_, path)) = china_game_window(hwnd, 0) {
            unsafe { *(arg as *mut Option<PathBuf>) = Some(path) };
            return 0;
        }
        1
    }
    let mut result: Option<PathBuf> = None;
    unsafe {
        EnumWindows(Some(visit), (&mut result as *mut Option<PathBuf>) as LPARAM);
    }
    result
}

pub fn focus_game(hwnd: usize) {
    let hwnd = hwnd as HWND;
    if is_cloaked(hwnd) {
        return;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}

#[derive(Clone, Copy)]
pub(super) struct GameWindow {
    pub(super) hwnd: HWND,
    pid: u32,
}

pub(super) fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0_u32;
    let status = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    status >= 0 && cloaked != 0
}

impl GameWindow {
    pub(super) fn match_window(hwnd: HWND, configured_exe: Option<&Path>) -> Option<Self> {
        if hwnd.is_null()
            || unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 }
            || is_cloaked(hwnd)
        {
            return None;
        }
        let pid = pid_of(hwnd);
        let path = executable_of(pid)?;
        game_matches(&path, configured_exe).then_some(Self { hwnd, pid })
    }

    pub(super) fn fullscreen_selected(self) -> Option<bool> {
        df_overlay::game::fullscreen_selected(&executable_of(self.pid)?)
    }

    pub(super) fn exists(self) -> bool {
        unsafe { IsWindow(self.hwnd) != 0 && pid_of(self.hwnd) == self.pid }
    }

    pub(super) fn still_open(self) -> bool {
        self.exists()
            && unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 }
            && !is_cloaked(self.hwnd)
    }
}

#[test]
fn automatic_detection_accepts_only_china_clients_and_respects_manual_selection() {
    let root = tempfile::tempdir().unwrap();
    let installation = |name: &str, region: &str| {
        let dir = root.path().join(name);
        let exe = dir
            .join("Binaries/Win64")
            .join(df_overlay::game::SHIPPING_EXE);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, []).unwrap();
        std::fs::create_dir(dir.join("Config")).unwrap();
        std::fs::write(
            dir.join("Config/DefaultGameVersion.ini"),
            format!("GameBuildRegion={region}"),
        )
        .unwrap();
        exe
    };
    let first = installation("first", "CN");
    let second = installation("second", "CN");
    let global = installation("global", "WW");
    let selected = df_overlay::game::validate_game(&second).unwrap();
    assert!(game_matches(&first, None));
    assert!(game_matches(&second, None));
    assert!(!game_matches(&global, None));
    assert!(!game_matches(&std::env::current_exe().unwrap(), None));
    assert!(!game_matches(&first, Some(&selected)));
    assert!(game_matches(&second, Some(&selected)));
}
