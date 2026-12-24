mod unlocks;
pub use unlocks::Unlocks;
use unlocks::include_dependents;

use df_overlay::{AppResult, schema::SeasonMenuRow, settings, store::Catalog};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Marks {
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
    department: BTreeSet<u64>,
    seasons: BTreeMap<String, BTreeSet<u64>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    department_order: Vec<u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    season_order: BTreeMap<String, Vec<u64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    department_objectives: BTreeMap<u64, BTreeSet<u64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    season_objectives: BTreeMap<String, BTreeMap<u64, BTreeSet<u64>>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accepted_fate: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    conditions: BTreeMap<String, BTreeMap<u64, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_map: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    draft: Option<SavedDraft>,
}

impl Marks {
    fn objectives(&self, season: Option<&str>, id: u64) -> Option<&BTreeSet<u64>> {
        match season {
            Some(season) => self.season_objectives.get(season)?.get(&id),
            None => self.department_objectives.get(&id),
        }
    }

    fn marked(&self, season: Option<&str>, id: u64) -> bool {
        match season {
            Some(season) => self
                .seasons
                .get(season)
                .is_some_and(|set| set.contains(&id)),
            None => self.department.contains(&id),
        }
    }

    fn set_mission(&mut self, season: Option<&str>, id: u64, complete: bool) {
        let (set, order) = match season {
            Some(season) => (
                self.seasons.entry(season.to_owned()).or_default(),
                self.season_order.entry(season.to_owned()).or_default(),
            ),
            None => (&mut self.department, &mut self.department_order),
        };
        if complete {
            if set.insert(id) {
                order.push(id);
            }
        } else {
            set.remove(&id);
            order.retain(|&completed| completed != id);
            match season {
                Some(season) => {
                    if let Some(goals) = self.season_objectives.get_mut(season) {
                        goals.remove(&id);
                    }
                }
                None => {
                    self.department_objectives.remove(&id);
                }
            }
        }
        if let Some(season) = season
            && self.accepted_fate.get(season) == Some(&id)
        {
            self.accepted_fate.remove(season);
        }
    }
}

pub struct Progress {
    dir: PathBuf,
    marks: Marks,
}

impl Progress {
    pub fn conditions_changed(
        &self,
        scope: Option<&str>,
        mission: &df_overlay::schema::Mission,
    ) -> bool {
        let id = mission.quest_id;
        (self.marked(scope, id) || self.marks.objectives(scope, id).is_some())
            && self
                .marks
                .conditions
                .get(scope.unwrap_or("department"))
                .and_then(|by_id| by_id.get(&id))
                .is_some_and(|saved| saved != &condition_signature(mission))
    }

    pub fn confirm_conditions(
        &mut self,
        scope: Option<&str>,
        mission: &df_overlay::schema::Mission,
    ) -> AppResult<()> {
        self.update(|marks| {
            marks.record_conditions(scope, mission);
            Ok(())
        })
    }

    pub fn last_map(&self) -> Option<u64> {
        self.marks.last_map
    }

    pub fn remember_map(&mut self, map: Option<u64>) -> AppResult<()> {
        self.update(|marks| {
            marks.last_map = map;
            Ok(())
        })
    }

    pub fn restore_draft(&self, revision: &str) -> Option<ObjectiveDraft> {
        let saved = self.marks.draft.as_ref()?;
        (saved.revision == revision && saved.baseline == self.marks.baseline())
            .then(|| saved.checks.clone())
    }

    pub fn save_draft(&mut self, revision: &str, draft: Option<&ObjectiveDraft>) -> AppResult<()> {
        if draft.is_none() && self.marks.draft.is_none() {
            return Ok(());
        }
        self.update(|marks| {
            marks.draft = draft.map(|checks| SavedDraft {
                revision: revision.to_owned(),
                baseline: marks.baseline(),
                checks: checks.clone(),
            });
            Ok(())
        })
    }

    pub fn load(overlay_dir: &Path) -> AppResult<Self> {
        let marks = settings::mission_progress(overlay_dir)?;
        Ok(Self {
            dir: overlay_dir.to_owned(),
            marks,
        })
    }

    pub fn marked(&self, season: Option<&str>, id: u64) -> bool {
        self.marks.marked(season, id)
    }

    pub fn objective_marked(&self, season: Option<&str>, mission: u64, goal: u64) -> bool {
        self.marked(season, mission)
            || self
                .marks
                .objectives(season, mission)
                .is_some_and(|goals| goals.contains(&goal))
    }

    pub fn accepted_fate(&self, season: &str) -> Option<u64> {
        self.marks.accepted_fate.get(season).copied()
    }

    pub fn accept_fate(
        &mut self,
        catalog: &Catalog,
        season: &str,
        id: Option<u64>,
    ) -> AppResult<()> {
        self.update(|marks| {
            if let Some(id) = id {
                let row = catalog
                    .data
                    .season_missions
                    .iter()
                    .find(|row| row.quest_id == id && row.quest_type == catalog.rules.fate_type)
                    .ok_or("운명의 계약을 찾을 수 없습니다.")?;
                let unlocks = Unlocks::from_marks(catalog, marks, season);
                if marks.marked(Some(season), id)
                    || !unlocks.prerequisites_met(catalog, row.quest_id)
                {
                    return Err("이 계약은 수락할 수 없습니다.".into());
                }
            }
            let previous = marks.accepted_fate.get(season).copied();
            if previous == id {
                return Ok(());
            }

            for quest in previous.into_iter().chain(id) {
                if !marks.marked(Some(season), quest)
                    && let Some(goals) = marks.season_objectives.get_mut(season)
                {
                    goals.remove(&quest);
                }
            }
            if let Some(id) = id {
                marks.accepted_fate.insert(season.to_owned(), id);
            } else {
                marks.accepted_fate.remove(season);
            }
            Ok(())
        })
    }

    pub fn save_objectives(
        &mut self,
        catalog: &Catalog,
        season: &str,
        draft: &mut ObjectiveDraft,
    ) -> AppResult<()> {
        let changed: BTreeSet<_> = [
            (None, &catalog.data.department_missions),
            (Some(season), &catalog.data.season_missions),
        ]
        .into_iter()
        .flat_map(|(scope, rows)| rows.iter().map(move |row| (scope, row)))
        .filter(|(scope, row)| draft.change_count(row, self, *scope) > 0)
        .map(|(_, row)| row.quest_id)
        .collect();
        if changed.is_empty() {
            return Ok(());
        }
        let mut cleared = BTreeSet::new();
        let mut reopened = BTreeSet::new();
        self.update(|marks| {
            for (scope, rows) in [
                (None, &catalog.data.department_missions),
                (Some(season), &catalog.data.season_missions),
            ] {
                for row in rows {
                    let id = row.quest_id;
                    if changed.contains(&id)
                        && marks.marked(scope, id)
                        && row
                            .objectives
                            .iter()
                            .any(|goal| !goal.map_ids.is_empty() && !draft.marked(id, goal.id))
                    {
                        cleared.extend(Self::clear_branch(marks, catalog, season, id)?);
                        reopened.insert(id);
                    }
                }
            }
            let unlocks = Unlocks::from_marks(catalog, marks, season);
            for (scope, rows) in [
                (None, &catalog.data.department_missions),
                (Some(season), &catalog.data.season_missions),
            ] {
                for row in rows {
                    if !changed.contains(&row.quest_id)
                        || (cleared.contains(&row.quest_id) && !reopened.contains(&row.quest_id))
                        || marks.marked(scope, row.quest_id)
                        || !unlocks.prerequisites_met(catalog, row.quest_id)
                    {
                        continue;
                    }
                    if scope.is_some()
                        && row.quest_type == catalog.rules.fate_type
                        && marks.accepted_fate.get(season) != Some(&row.quest_id)
                    {
                        continue;
                    }
                    if scope.is_some() {
                        let group = catalog.data.season_menu.iter().position(|group| {
                            group.kind == "group"
                                && serde_json::from_str::<Vec<u64>>(&group.quest_ids)
                                    .is_ok_and(|ids| ids.contains(&row.quest_id))
                        });
                        if !unlocks.season_open(catalog, group) {
                            continue;
                        }
                    }
                    let Some(checked) = draft.goals.get(&row.quest_id) else {
                        continue;
                    };

                    if row.single_match
                        && !row.objectives.iter().all(|goal| checked.contains(&goal.id))
                    {
                        continue;
                    }
                    let valid: BTreeSet<_> = row
                        .objectives
                        .iter()
                        .filter(|goal| !goal.map_ids.is_empty() && checked.contains(&goal.id))
                        .map(|goal| goal.id)
                        .collect();

                    let goals = match scope {
                        Some(season) => marks
                            .season_objectives
                            .entry(season.to_owned())
                            .or_default(),
                        None => &mut marks.department_objectives,
                    };
                    if valid.is_empty() {
                        goals.remove(&row.quest_id);
                        continue;
                    }
                    let saved = goals.entry(row.quest_id).or_default();
                    *saved = valid;
                    if row.objectives.iter().all(|goal| saved.contains(&goal.id)) {
                        marks.set_mission(scope, row.quest_id, true);
                    }
                    marks.record_conditions(scope, row);
                }
            }
            Ok(())
        })?;
        for (scope, rows) in [
            (None, &catalog.data.department_missions),
            (Some(season), &catalog.data.season_missions),
        ] {
            for row in rows {
                if cleared.contains(&row.quest_id) || !changed.contains(&row.quest_id) {
                    draft.reset_mission(row, self, scope);
                }
            }
        }
        Ok(())
    }

    pub fn complete(
        &mut self,
        season: Option<&str>,
        mission: &df_overlay::schema::Mission,
    ) -> AppResult<()> {
        self.update(|marks| {
            marks.set_mission(season, mission.quest_id, true);
            marks.record_conditions(season, mission);
            Ok(())
        })
    }

    pub fn undo_branch(
        &mut self,
        catalog: &Catalog,
        season: &str,
        id: u64,
        draft: Option<&mut ObjectiveDraft>,
    ) -> AppResult<()> {
        let mut affected = BTreeSet::new();
        self.update(|marks| {
            affected = Self::clear_branch(marks, catalog, season, id)?;
            Ok(())
        })?;
        if let Some(draft) = draft {
            draft.goals.retain(|id, _| !affected.contains(id));
        }
        Ok(())
    }

    fn clear_branch(
        marks: &mut Marks,
        catalog: &Catalog,
        season: &str,
        id: u64,
    ) -> AppResult<BTreeSet<u64>> {
        let season_ids: BTreeSet<_> = catalog
            .data
            .season_missions
            .iter()
            .map(|row| row.quest_id)
            .collect();

        let before = Unlocks::from_marks(catalog, marks, season);
        let mut cleared = BTreeSet::from([id]);
        loop {
            include_dependents(&catalog.mission_previous, &mut cleared);
            for &id in &cleared {
                marks.set_mission(season_ids.contains(&id).then_some(season), id, false);
            }
            let after = Unlocks::from_marks(catalog, marks, season);
            let previous_count = cleared.len();
            for group in catalog
                .data
                .season_menu
                .iter()
                .filter(|row| row.kind == "group")
            {
                if group
                    .stage_id
                    .as_deref()
                    .is_some_and(|stage| before.stage_open(stage) && !after.stage_open(stage))
                {
                    cleared.extend(
                        serde_json::from_str::<Vec<u64>>(&group.quest_ids)?
                            .into_iter()
                            .filter(|id| season_ids.contains(id)),
                    );
                }
            }
            if cleared.len() == previous_count {
                return Ok(cleared);
            }
        }
    }

    fn update(&mut self, update: impl FnOnce(&mut Marks) -> AppResult<()>) -> AppResult<()> {
        self.marks = settings::update_mission_progress(&self.dir, update)?;
        Ok(())
    }
}

fn condition_signature(mission: &df_overlay::schema::Mission) -> String {
    use sha2::{Digest, Sha256};
    let goals: Vec<_> = mission
        .objectives
        .iter()
        .map(|goal| {
            let terms: Vec<_> = goal.requirements.iter().map(|term| &term.cn_text).collect();
            (goal.id, goal.count, goal.independent, terms)
        })
        .collect();
    let warnings: Vec<_> = mission
        .warnings
        .iter()
        .map(|warning| &warning.cn_text)
        .collect();
    let bytes = serde_json::to_vec(&(
        goals,
        warnings,
        mission.single_match,
        &mission.cn_objectives,
    ))
    .expect("mission conditions contain only strings and numbers");
    format!("{:x}", Sha256::digest(bytes))
}

impl Marks {
    fn record_conditions(&mut self, scope: Option<&str>, mission: &df_overlay::schema::Mission) {
        self.conditions
            .entry(scope.unwrap_or("department").to_owned())
            .or_default()
            .insert(mission.quest_id, condition_signature(mission));
    }

    fn baseline(&self) -> String {
        use sha2::{Digest, Sha256};
        let bytes = serde_json::to_vec(&(
            &self.department,
            &self.seasons,
            &self.department_objectives,
            &self.season_objectives,
            &self.accepted_fate,
        ))
        .expect("progress contains only numeric and string keys");
        format!("{:x}", Sha256::digest(bytes))
    }
}

#[derive(Deserialize, Serialize)]
struct SavedDraft {
    revision: String,
    baseline: String,
    checks: ObjectiveDraft,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct ObjectiveDraft {
    goals: BTreeMap<u64, BTreeSet<u64>>,
}

impl ObjectiveDraft {
    pub fn unsaved_count(&self, catalog: &Catalog, progress: &Progress, season: &str) -> usize {
        [
            (None, &catalog.data.department_missions),
            (Some(season), &catalog.data.season_missions),
        ]
        .into_iter()
        .flat_map(|(scope, rows)| rows.iter().map(move |row| (scope, row)))
        .map(|(scope, row)| self.change_count(row, progress, scope))
        .sum()
    }

    fn change_count(
        &self,
        row: &df_overlay::schema::Mission,
        progress: &Progress,
        scope: Option<&str>,
    ) -> usize {
        row.objectives
            .iter()
            .filter(|goal| {
                !goal.map_ids.is_empty()
                    && self.marked(row.quest_id, goal.id)
                        != progress.objective_marked(scope, row.quest_id, goal.id)
            })
            .count()
    }

    pub fn reset_mission(
        &mut self,
        row: &df_overlay::schema::Mission,
        progress: &Progress,
        season: Option<&str>,
    ) {
        let saved: BTreeSet<_> = row
            .objectives
            .iter()
            .filter(|goal| progress.objective_marked(season, row.quest_id, goal.id))
            .map(|goal| goal.id)
            .collect();
        if saved.is_empty() {
            self.goals.remove(&row.quest_id);
        } else {
            self.goals.insert(row.quest_id, saved);
        }
    }
    pub fn from_progress(catalog: &Catalog, progress: &Progress, season: &str) -> Self {
        let mut draft = Self::default();
        for (scope, rows) in [
            (None, &catalog.data.department_missions),
            (Some(season), &catalog.data.season_missions),
        ] {
            for row in rows {
                for goal in &row.objectives {
                    if progress.objective_marked(scope, row.quest_id, goal.id) {
                        draft.toggle(row.quest_id, goal.id);
                    }
                }
            }
        }
        draft
    }

    pub fn marked(&self, mission: u64, goal: u64) -> bool {
        self.goals
            .get(&mission)
            .is_some_and(|goals| goals.contains(&goal))
    }

    pub fn toggle(&mut self, mission: u64, goal: u64) {
        let goals = self.goals.entry(mission).or_default();
        if !goals.insert(goal) {
            goals.remove(&goal);
        }
    }
}

pub(crate) fn validate_settings(value: &serde_json::Value) -> AppResult<()> {
    let marks = serde_json::from_value::<Marks>(value.clone())?;
    if marks
        .accepted_fate
        .iter()
        .any(|(season, &id)| id == 0 || marks.marked(Some(season), id))
    {
        return Err("잘못된 운명의 계약 수락 상태입니다.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_survives_restart_only_with_matching_data_and_progress() {
        let mut marks = Marks::default();
        let mut checks = ObjectiveDraft::default();
        checks.toggle(1, 2);
        marks.draft = Some(SavedDraft {
            revision: "original".into(),
            baseline: marks.baseline(),
            checks,
        });
        let mut progress = Progress {
            dir: PathBuf::new(),
            marks: serde_json::from_slice(&serde_json::to_vec(&marks).unwrap()).unwrap(),
        };
        progress.marks.last_map = Some(3);
        assert!(progress.restore_draft("original").unwrap().marked(1, 2));
        assert!(progress.restore_draft("changed").is_none());
        progress.marks.set_mission(None, 1, true);
        assert!(progress.restore_draft("original").is_none());
    }
}
