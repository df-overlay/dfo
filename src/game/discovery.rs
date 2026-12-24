use super::*;
static RUNNING: std::sync::OnceLock<fn() -> Option<PathBuf>> = std::sync::OnceLock::new();

pub fn set_running_probe(probe: fn() -> Option<PathBuf>) {
    let _ = RUNNING.set(probe);
}
pub fn automatic_games() -> Vec<PathBuf> {
    let mut games = Vec::new();
    if let Some(exe) = RUNNING.get().and_then(|probe| probe()) {
        return vec![exe];
    }
    for root in df_format::china::candidates() {
        if root.is_dir()
            && let Ok(exe) = validate_game(&root)
            && !games.contains(&exe)
        {
            games.push(exe);
        }
    }
    games
}
pub fn find_game(overlay_dir: &Path) -> AppResult<PathBuf> {
    if let Some(configured) = config(overlay_dir)?.game_executable {
        return validate_game(&configured);
    }
    find_automatic_game()
}
fn find_automatic_game() -> AppResult<PathBuf> {
    automatic_games()
        .into_iter()
        .next()
        .ok_or_else(|| "CN installation unavailable".into())
}
