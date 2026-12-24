use super::*;

pub fn china_version(executable: &Path) -> AppResult<GameVersion> {
    let dir = game_directory(executable).ok_or("게임 경로를 확인할 수 없습니다.")?;
    let default = dir.join("Config/DefaultGameVersion.ini");
    let user = dir.join("Config/UserGameVersion.ini");
    Ok(GameVersion {
        executable: executable.to_owned(),
        game_version: version_ini(&default, "GameVersionStr"),
        resource_version: {
            let applied = dir.join("Saved/Config/WindowsClient/GameResVersion.ini");
            let current = version_ini(&applied, "GameResVersionStr");
            let next = version_ini(&applied, "GameResNewVersionStr");
            if next.is_some() && next != current {
                None
            } else {
                current
                    .or_else(|| version_ini(&user, "GameResVersionStr"))
                    .or_else(|| version_ini(&default, "GameResVersionStr"))
            }
        },
    })
}
