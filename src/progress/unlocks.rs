use super::*;

pub struct Unlocks {
    completed: BTreeSet<u64>,
    open_stages: BTreeSet<String>,
}

#[derive(Default)]
pub struct StageProgress {
    pub main_done: usize,
    pub main_total: usize,
    pub stars: u64,
    pub star_goal: u64,
}

impl StageProgress {
    pub fn star_label(&self) -> String {
        if self.star_goal == 0 {
            self.stars.to_string()
        } else {
            format!("{}/{}", self.stars, self.star_goal)
        }
    }
}

impl Unlocks {
    pub fn new(catalog: &Catalog, progress: &Progress, season: &str) -> Self {
        Self::from_marks(catalog, &progress.marks, season)
    }

    pub(super) fn from_marks(catalog: &Catalog, marks: &Marks, season: &str) -> Self {
        let checked = catalog
            .data
            .department_missions
            .iter()
            .filter(|mission| marks.marked(None, mission.quest_id))
            .chain(
                catalog
                    .data
                    .season_missions
                    .iter()
                    .filter(|mission| marks.marked(Some(season), mission.quest_id)),
            )
            .map(|mission| mission.quest_id)
            .collect();
        let completed = ordered_completion(&catalog.mission_previous, &checked);
        let open_stages = open_stages(
            &catalog.rules.season_main,
            &catalog.data.season_menu,
            &completed,
        );
        Self {
            completed,
            open_stages,
        }
    }

    pub fn stage_open(&self, stage: &str) -> bool {
        self.open_stages.contains(stage)
    }

    pub fn completed(&self, id: u64) -> bool {
        self.completed.contains(&id)
    }

    pub fn prerequisites_met(&self, catalog: &Catalog, id: u64) -> bool {
        catalog.mission_previous[&id]
            .iter()
            .all(|previous| self.completed(*previous))
    }

    pub fn season_open(&self, catalog: &Catalog, group: Option<usize>) -> bool {
        group
            .and_then(|index| catalog.data.season_menu[index].stage_id.as_deref())
            .is_none_or(|stage| self.stage_open(stage))
    }

    pub fn stage_progress(&self, catalog: &Catalog, stage: &str) -> StageProgress {
        let menu = &catalog.data.season_menu;
        let mut progress = stage_progress(&catalog.rules.season_main, menu, stage, &self.completed);
        if let Some(next) = menu
            .iter()
            .filter(|row| row.kind == "stage")
            .skip_while(|row| row.id != stage)
            .nth(1)
        {
            progress.star_goal = next.required_stars;
        }
        progress
    }
}

pub(super) fn include_dependents(previous: &BTreeMap<u64, Vec<u64>>, ids: &mut BTreeSet<u64>) {
    loop {
        let before = ids.len();
        for (&child, parents) in previous {
            if parents.iter().any(|parent| ids.contains(parent)) {
                ids.insert(child);
            }
        }
        if ids.len() == before {
            return;
        }
    }
}

pub(super) fn stage_progress(
    season_main: &str,
    menu: &[SeasonMenuRow],
    stage: &str,
    completed: &BTreeSet<u64>,
) -> StageProgress {
    let groups = || {
        menu.iter()
            .filter(|group| group.kind == "group" && group.stage_id.as_deref() == Some(stage))
    };
    let main = groups()
        .find(|group| group.cn_title.as_deref() == Some(season_main))
        .or_else(|| groups().find(|group| group.required_stars == 0));
    let mut progress = StageProgress::default();
    if let Some(main) = main {
        let ids: Vec<u64> = serde_json::from_str(&main.quest_ids).unwrap_or_default();
        progress.main_total = ids.len();
        progress.main_done = ids.iter().filter(|id| completed.contains(id)).count();
    }
    for group in groups().filter(|group| group.required_stars > 0) {
        progress.star_goal = progress.star_goal.saturating_add(group.required_stars);
        if all_checked(&group.quest_ids, completed) {
            progress.stars = progress.stars.saturating_add(group.required_stars);
        }
    }
    progress
}

pub(super) fn open_stages(
    season_main: &str,
    menu: &[SeasonMenuRow],
    completed: &BTreeSet<u64>,
) -> BTreeSet<String> {
    let mut open = BTreeSet::new();
    let mut previous: Option<&str> = None;
    for stage in menu.iter().filter(|entry| entry.kind == "stage") {
        if let Some(id) = previous {
            let progress = stage_progress(season_main, menu, id, completed);
            if progress.main_total == 0
                || progress.main_done != progress.main_total
                || progress.stars < stage.required_stars
            {
                break;
            }
        }
        open.insert(stage.id.clone());
        previous = Some(&stage.id);
    }
    open
}

pub(super) fn ordered_completion(
    previous: &BTreeMap<u64, Vec<u64>>,
    checked: &BTreeSet<u64>,
) -> BTreeSet<u64> {
    let mut completed = BTreeSet::new();
    loop {
        let before = completed.len();
        for id in checked {
            if previous
                .get(id)
                .is_some_and(|ids| ids.iter().all(|parent| completed.contains(parent)))
            {
                completed.insert(*id);
            }
        }
        if before == completed.len() {
            return completed;
        }
    }
}

pub(super) fn all_checked(json: &str, completed: &BTreeSet<u64>) -> bool {
    serde_json::from_str::<Vec<u64>>(json)
        .is_ok_and(|ids| !ids.is_empty() && ids.iter().all(|id| completed.contains(id)))
}
