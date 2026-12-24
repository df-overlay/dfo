use super::*;

pub(super) fn lobby_order(
    id: u64,
    season_branch: bool,
    position: usize,
    open: bool,
    completed: bool,
) -> (u8, usize, u64) {
    if season_branch {
        return (0, position, id);
    }

    (
        if completed {
            2
        } else if open {
            0
        } else {
            1
        },
        0,
        id,
    )
}

pub(in crate::overlay) fn map_mission_order(
    tab: Tab,
    quest_type: u64,
    rules: &df_overlay::schema::MissionRules,
    season_main: bool,
    id: u64,
) -> (u8, u64) {
    let kind = match (tab, quest_type, season_main) {
        (Tab::Season, value, _) if value == rules.fate_type => 1,
        (Tab::Season, _, true) => 0,
        (Tab::Season, _, false) => 2,
        (Tab::Department, value, _) if value == rules.main_type => 3,
        (Tab::Department, _, _) => 4,
    };
    (kind, id)
}
