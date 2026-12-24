use super::*;

impl OverlayApp {
    pub(super) fn marked(&self, id: u64) -> bool {
        self.progress.marked(
            (self.tab == Tab::Season).then_some(self.season_key.as_str()),
            id,
        )
    }

    pub(super) fn set_marked(&mut self, id: u64, complete: bool) {
        let season = (self.tab == Tab::Season).then_some(self.season_key.as_str());
        if !self.mission_open(id) || complete == self.marked(id) {
            return;
        }
        let result = if complete {
            let rows = match self.tab {
                Tab::Season => &self.catalog.data.season_missions,
                Tab::Department => &self.catalog.data.department_missions,
            };
            let Some(row) = rows.iter().find(|row| row.quest_id == id) else {
                return;
            };
            if season.is_some()
                && row.quest_type == self.catalog.rules.fate_type
                && self.progress.accepted_fate(&self.season_key) != Some(id)
            {
                return;
            }
            let saved = self.progress.complete(season, row);
            if saved.is_ok()
                && let Some(draft) = &mut self.match_draft
            {
                draft.reset_mission(row, &self.progress, season);
            }
            saved
        } else {
            self.progress.undo_branch(
                &self.catalog,
                &self.season_key,
                id,
                self.match_draft.as_mut(),
            )
        };
        if !self.record_progress(result) {
            return;
        }
        self.mission_save_error = None;
        self.match_rows = None;
        self.recount_map_goals();
        self.unlocks = Unlocks::new(&self.catalog, &self.progress, &self.season_key);
        if !complete
            && self.tab == Tab::Department
            && self
                .selected
                .is_some_and(|index| !self.mission_open(self.missions()[index].quest_id))
        {
            self.selected = self
                .visible_rows
                .iter()
                .copied()
                .find(|&index| self.mission_open(self.missions()[index].quest_id));
        }
    }

    pub(super) fn record_progress(&mut self, result: df_overlay::AppResult<()>) -> bool {
        match result {
            Ok(()) => {
                self.progress_error = false;
                true
            }
            Err(error) => {
                log(&self.dir, &format!("임무 진행도 저장 실패: {error}"));
                self.progress_error = true;
                false
            }
        }
    }

    pub(super) fn set_fate_accepted(&mut self, id: u64, accepted: bool) {
        let previous = self.progress.accepted_fate(&self.season_key);
        if !accepted && previous != Some(id) {
            return;
        }
        let result =
            self.progress
                .accept_fate(&self.catalog, &self.season_key, accepted.then_some(id));
        if !self.record_progress(result) {
            return;
        }
        if let Some(draft) = &mut self.match_draft {
            for row in &self.catalog.data.season_missions {
                if Some(row.quest_id) == previous || row.quest_id == id {
                    draft.reset_mission(row, &self.progress, Some(&self.season_key));
                }
            }
        }
        self.recount_map_goals();
        self.match_rows = None;
        self.match_scroll_top = true;
        self.mission_save_error = None;
    }

    pub(super) fn recount_map_goals(&mut self) {
        self.unsaved_map_goals = self.match_draft.as_ref().map_or(0, |draft| {
            draft.unsaved_count(&self.catalog, &self.progress, &self.season_key)
        });
        let draft = self
            .match_draft
            .as_ref()
            .filter(|_| self.unsaved_map_goals > 0);
        if let Err(error) = self.progress.save_draft(&self.manifest.revision, draft) {
            log(&self.dir, &format!("임시 체크 저장 실패: {error}"));
            self.match_error = Some("임시 체크를 저장하지 못했습니다.");
        }
    }

    pub(super) fn save_map_progress(&mut self) {
        let before = self.unsaved_map_goals;
        let Some(draft) = &mut self.match_draft else {
            return;
        };
        match self
            .progress
            .save_objectives(&self.catalog, &self.season_key, draft)
        {
            Ok(()) => {
                self.match_error = None;
                self.unlocks = Unlocks::new(&self.catalog, &self.progress, &self.season_key);
                self.refresh_mission_graph();
                self.recount_map_goals();
                let remaining = self.unsaved_map_goals;
                self.mission_save_error = (remaining > 0 && remaining == before)
                    .then_some("저장 조건을 충족한 목표가 없습니다.");
            }
            Err(error) => {
                log(&self.dir, &format!("맵 목표 저장 실패: {error}"));
                self.match_error = Some("완료 체크를 저장하지 못했습니다.");
                self.mission_save_error = Some("임무 진행도를 저장하지 못했습니다.");
            }
        }
    }
}
