use super::*;
static RUNNING: std::sync::OnceLock<fn() -> Option<PathBuf>> = std::sync::OnceLock::new();

pub fn set_running_probe(probe: fn() -> Option<PathBuf>) {
    let _ = RUNNING.set(probe);
}

pub struct Installation {
    pub executable: PathBuf,
    pub manual: bool,
}

impl Config {
    pub fn manual_game(&self) -> Option<PathBuf> {
        validate_game(self.game_executable.as_deref()?).ok()
    }
}

fn resolve(
    config: &Config,
    running: impl FnOnce() -> Option<PathBuf>,
    defaults: impl FnOnce() -> Option<PathBuf>,
) -> Option<Installation> {
    if let Some(executable) = config.manual_game() {
        return Some(Installation {
            executable,
            manual: true,
        });
    }
    let executable = running()
        .or_else(|| validate_game(config.last_detected_game_executable.as_deref()?).ok())
        .or_else(defaults)?;
    Some(Installation {
        executable,
        manual: false,
    })
}

fn locate(config: &Config) -> Option<Installation> {
    resolve(
        config,
        || RUNNING.get().and_then(|probe| probe()),
        || {
            df_format::china::candidates()
                .into_iter()
                .filter(|root| root.is_dir())
                .find_map(|root| validate_game(&root).ok())
        },
    )
}

pub fn detect_game(dir: &Path) -> AppResult<Option<Installation>> {
    let config = config(dir)?;
    let selected = locate(&config);
    if let Some(game) = &selected
        && !game.manual
        && config.last_detected_game_executable.as_ref() != Some(&game.executable)
        && let Err(error) = settings::update_config(dir, |current| {
            if current.game_executable == config.game_executable
                && current.last_detected_game_executable == config.last_detected_game_executable
            {
                current.last_detected_game_executable = Some(game.executable.clone());
            }
        })
    {
        crate::logging::log(dir, &format!("자동 탐색 경로 저장 실패: {error}"));
    }
    Ok(selected)
}

pub fn find_game(dir: &Path) -> AppResult<PathBuf> {
    locate(&config(dir)?)
        .map(|game| game.executable)
        .ok_or_else(|| "CN installation unavailable".into())
}

#[test]
fn invalid_paths_fall_through_in_priority_order() -> AppResult<()> {
    let temp = tempfile::tempdir()?;
    let create = |name: &str, region: &str| -> AppResult<PathBuf> {
        let dir = temp.path().join(name);
        fs::create_dir_all(dir.join("Binaries/Win64"))?;
        fs::create_dir(dir.join("Config"))?;
        fs::write(
            dir.join("Config/DefaultGameVersion.ini"),
            format!("GameBuildRegion={region}"),
        )?;
        let exe = dir.join("Binaries/Win64").join(SHIPPING_EXE);
        fs::write(&exe, [])?;
        Ok(fs::canonicalize(exe)?)
    };
    let manual = create("manual", "CN")?;
    let running = create("running", "CN")?;
    let cached = create("cached", "CN")?;
    let default = create("default", "CN")?;
    let mut config = Config {
        game_executable: Some(manual.clone()),
        last_detected_game_executable: Some(cached.clone()),
        ..Default::default()
    };
    let found = resolve(&config, || unreachable!(), || unreachable!()).unwrap();
    assert!(found.manual);
    assert_eq!(found.executable, manual);
    fs::remove_file(manual)?;
    let found = resolve(&config, || Some(running.clone()), || unreachable!()).unwrap();
    assert!(!found.manual);
    assert_eq!(found.executable, running);
    assert_eq!(
        resolve(&config, || None, || unreachable!())
            .unwrap()
            .executable,
        cached
    );
    config.last_detected_game_executable = Some(create("global", "Global")?);
    assert_eq!(
        resolve(&config, || None, || Some(default.clone()))
            .unwrap()
            .executable,
        default
    );
    assert!(resolve(&config, || None, || None).is_none());
    Ok(())
}
