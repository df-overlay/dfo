use super::*;

impl Launcher {
    pub(super) fn open_setting(&mut self, tab: SettingsTab, ctx: &Context) {
        self.page = Page::Setting(tab);
        self.notice = None;
        match tab {
            SettingsTab::Game => {
                self.game_path_input = game::config(&self.dir)
                    .unwrap_or_default()
                    .game_executable
                    .as_deref()
                    .map(|path| path_text(game::installation_directory(path).unwrap_or(path)))
                    .unwrap_or_default();
                self.saved_game_path.clone_from(&self.game_path_input);
            }
            SettingsTab::Keys => self.binding_draft = self.bindings,
            SettingsTab::Management => {
                self.settings_state = user_settings::state(&self.dir, validate_document)
            }
            SettingsTab::Updates => self.updates.check(ctx, &self.dir),
        }
    }

    pub(super) fn setting(&mut self, ui: &mut Ui, tab: SettingsTab) {
        match tab {
            SettingsTab::Game => self.game_settings(ui),
            SettingsTab::Keys => self.key_settings(ui),
            SettingsTab::Management => self.manage_settings(ui),
            SettingsTab::Updates => {
                if self
                    .updates
                    .show(ui, &self.dir, self.supervisor, self.overlay_running)
                {
                    self.page = Page::Home;
                }
            }
        }
    }

    pub(super) fn game_settings(&mut self, ui: &mut Ui) {
        let automatic = self.updates.automatic_directory().map(path_text);
        let displayed = match automatic.as_deref() {
            Some(path)
                if self.game_path_input.is_empty()
                    || self.game_path_input == self.saved_game_path =>
            {
                path
            }
            _ if self.game_path_input.is_empty() => "자동 탐색",
            _ => &self.game_path_input,
        };
        if let Some(path) = path_field(ui, &self.window, displayed) {
            if optional_path(&self.saved_game_path)
                .is_some_and(|saved| same_directory(&path, &saved))
            {
                self.game_path_input.clone_from(&self.saved_game_path);
            } else {
                self.game_path_input = path_text(&path);
            }
        }
        ui.add_space(6.0);
        let version = df_overlay::updates::APP_VERSION;
        ui.add(
            egui::Label::new(
                RichText::new(format!("버전: {version}"))
                    .size(SETTINGS_TEXT_SIZE)
                    .color(DIM),
            )
            .truncate(),
        );
    }

    pub(super) fn manage_settings(&mut self, ui: &mut Ui) {
        let button_width = two_button_width(ui);
        let overlay_running = self.overlay_running;
        ui.horizontal(|ui| {
            if settings_button(
                ui,
                "설정 가져오기",
                !overlay_running && self.settings_state != user_settings::State::Newer,
                false,
                button_width,
            )
            .clicked()
            {
                self.transfer_settings(false, ui.ctx());
            }
            if settings_button(ui, "설정 내보내기", true, false, button_width).clicked() {
                self.transfer_settings(true, ui.ctx());
            }
        });
        let message = match self.settings_state {
            user_settings::State::Ready => return,
            user_settings::State::Newer => "더 최신 버전에서 저장한 설정입니다.",
            user_settings::State::Damaged { can_restore } => {
                ui.horizontal(|ui| {
                    for (label, restore) in [("초기화", false), ("백업 복원", true)] {
                        let enabled = !overlay_running && (!restore || can_restore);
                        if settings_button(ui, label, enabled, false, button_width).clicked() {
                            let result =
                                user_settings::recover(&self.dir, restore, validate_document)
                                    .and_then(|()| self.reload_settings(ui.ctx()));
                            self.notice = None;
                            if let Err(error) = result {
                                windows::log(&self.dir, &format!("설정 복구 실패: {error}"));
                                self.settings_state =
                                    user_settings::state(&self.dir, validate_document);
                            }
                        }
                    }
                });
                "설정 파일을 읽지 못했습니다."
            }
        };
        if self.settings_state != user_settings::State::Ready {
            ui.add_space(14.0);
            ui.add(
                egui::Label::new(RichText::new(message).size(SETTINGS_TEXT_SIZE).color(AMBER))
                    .truncate(),
            );
        }
    }

    fn reload_settings(&mut self, ctx: &Context) -> AppResult<()> {
        let bindings = Bindings::load(&self.dir)?;
        bindings.log_changes(&self.dir, Some(self.bindings));
        self.bindings = bindings;
        self.binding_draft = bindings;
        self.remember_mission_screen = user_settings::remember_mission_screen(&self.dir)?;
        self.show_map_operations = user_settings::show_map_operations(&self.dir)?;
        self.settings_state = user_settings::state(&self.dir, validate_document);
        self.updates.game_changed(ctx, &self.dir);
        Ok(())
    }

    pub(super) fn transfer_settings(&mut self, export: bool, ctx: &Context) {
        let result = self.window.pick_settings_file(export).and_then(|path| {
            let Some(path) = path else {
                return Ok(None);
            };
            if export {
                user_settings::export_file(&self.dir, &path)?;
                return Ok(Some("설정을 내보냈습니다."));
            }
            match user_settings::import_file(&self.dir, &path, validate_document)? {
                user_settings::Imported::Settings => {
                    self.reload_settings(ctx)?;
                    Ok(Some("설정을 가져왔습니다."))
                }
                user_settings::Imported::Progress => {
                    self.settings_state = user_settings::State::Ready;
                    Ok(Some("임무 진행도를 가져왔습니다."))
                }
            }
        });
        match result {
            Ok(Some(message)) => self.message(message, false),
            Ok(None) => (),
            Err(error) => {
                let action = if export {
                    "설정 내보내기"
                } else {
                    "설정 가져오기"
                };
                windows::log(&self.dir, &format!("{action} 실패: {error}"));
                let text = error
                    .downcast_ref::<user_settings::TransferError>()
                    .map_or("설정 파일을 읽지 못했습니다.", |error| {
                        error.kind.message()
                    });
                self.message(text, true);
            }
        }
    }

    pub(super) fn key_settings(&mut self, ui: &mut Ui) {
        self.binding_row(
            ui,
            "임무 오버레이",
            BindingField::Overlay,
            self.binding_draft.overlay,
        );
        ui.add_space(12.0);
        self.binding_row(ui, "맵 오버레이", BindingField::Map, self.binding_draft.map);
    }

    pub(super) fn settings_actions(&mut self, ui: &mut Ui, tab: SettingsTab) {
        let button_width = two_button_width(ui);
        ui.horizontal(|ui| {
            if settings_button(ui, "기본값", true, false, button_width).clicked() {
                self.reset_setting(tab);
            }
            let can_save = match tab {
                SettingsTab::Game => {
                    !self.overlay_running && self.game_path_input != self.saved_game_path
                }
                SettingsTab::Keys => {
                    self.binding_capture.is_none() && self.binding_draft != self.bindings
                }
                SettingsTab::Management | SettingsTab::Updates => false,
            };
            if settings_button(ui, "저장", can_save, true, button_width).clicked() {
                let result = match tab {
                    SettingsTab::Game => self
                        .save_game_path(ui.ctx())
                        .map(|()| "게임 설치 경로를 저장했습니다."),
                    SettingsTab::Keys => self.binding_draft.save(&self.dir).map(|()| {
                        self.bindings = self.binding_draft;
                        "단축키를 저장했습니다."
                    }),
                    SettingsTab::Management | SettingsTab::Updates => return,
                };
                match result {
                    Ok(message) => self.message(message, false),
                    Err(error) => {
                        if tab == SettingsTab::Keys {
                            windows::log(&self.dir, &format!("단축키 저장 실패: {error}"));
                        }
                        let detail = error.to_string();
                        let text = if tab == SettingsTab::Keys
                            && detail != "같은 단축키를 사용할 수 없습니다."
                        {
                            "단축키를 저장하지 못했습니다."
                        } else {
                            detail.as_str()
                        };
                        self.message(text, true);
                    }
                }
            }
        });
    }

    pub(super) fn reset_setting(&mut self, tab: SettingsTab) {
        self.notice = None;
        match tab {
            SettingsTab::Game => {
                self.game_path_input.clear();
            }
            SettingsTab::Keys => {
                self.cancel_binding_capture();
                self.binding_draft = Bindings::default();
            }
            SettingsTab::Management | SettingsTab::Updates => (),
        }
    }

    pub(super) fn save_game_path(&mut self, ctx: &Context) -> AppResult<()> {
        if let Some(path) = optional_path(&self.game_path_input) {
            game::validate_game(&path).map_err(|error| {
                windows::log(&self.dir, &format!("게임 설치 정보 검증 실패: {error}"));
                if error
                    .to_string()
                    .starts_with("델타포스 실행 파일을 찾지 못했습니다.")
                {
                    "잘못된 폴더입니다."
                } else {
                    "델타포스 설치를 확인할 수 없습니다."
                }
            })?;
            let exe = game::set_game(&self.dir, &path).map_err(|error| {
                windows::log(&self.dir, &format!("게임 설치 경로 저장 실패: {error}"));
                "게임 설치 경로를 저장하지 못했습니다."
            })?;
            self.game_path_input = path_text(game::installation_directory(&exe).unwrap_or(&path));
        } else {
            game::reset_game(&self.dir).map_err(|error| {
                windows::log(&self.dir, &format!("게임 설치 경로 저장 실패: {error}"));
                "게임 설치 경로를 저장하지 못했습니다."
            })?;
        }
        self.saved_game_path.clone_from(&self.game_path_input);
        self.updates.game_changed(ctx, &self.dir);
        Ok(())
    }

    pub(super) fn binding_row(
        &mut self,
        ui: &mut Ui,
        title: &str,
        field: BindingField,
        shortcut: Shortcut,
    ) {
        let recording = self.binding_capture == Some(field);
        ui.horizontal(|ui| {
            let label = ui.add_sized(
                [122.0, CONTROL_HEIGHT],
                egui::Label::new(RichText::new(title).size(16.0).strong()).halign(egui::Align::Min),
            );
            let chord = if recording {
                self.window
                    .capture_label()
                    .unwrap_or_else(|| "키 입력 중…".to_owned())
            } else {
                shortcut.label()
            };
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), CONTROL_HEIGHT), Sense::click());
            let response = response.labelled_by(label.id);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &chord));
            let edge = if recording || response.has_focus() {
                MINT
            } else if response.hovered() {
                DIM
            } else {
                LINE
            };
            ui.painter().rect(
                rect,
                2.0,
                SURFACE,
                Stroke::new(1.0_f32, edge),
                StrokeKind::Inside,
            );
            ui.painter_at(rect).text(
                rect.left_center() + vec2(f32::from(FIELD_PADDING), 0.0),
                Align2::LEFT_CENTER,
                chord,
                FontId::proportional(SETTINGS_TEXT_SIZE),
                if recording {
                    MINT
                } else {
                    ui.visuals().text_color()
                },
            );
            if response.secondary_clicked() {
                self.cancel_binding_capture();
                let defaults = Bindings::default();
                match field {
                    BindingField::Overlay => self.binding_draft.overlay = defaults.overlay,
                    BindingField::Map => self.binding_draft.map = defaults.map,
                }
            } else if response.clicked() {
                if recording {
                    self.cancel_binding_capture();
                } else {
                    self.notice = None;
                    self.binding_capture = Some(field);
                    self.window.begin_capture();
                }
            }
        });
    }

    pub(super) fn cancel_binding_capture(&mut self) {
        self.window.cancel_capture();
        self.binding_capture = None;
    }

    pub(super) fn read_binding_capture(&mut self) {
        let Some(result) = self.window.take_capture() else {
            return;
        };
        let Some(field) = self.binding_capture.take() else {
            return;
        };
        match result {
            RecordedShortcut::Captured(shortcut) => match field {
                BindingField::Overlay => self.binding_draft.overlay = shortcut,
                BindingField::Map => self.binding_draft.map = shortcut,
            },
            RecordedShortcut::Invalid(error) => self.message(error, true),
            RecordedShortcut::Canceled => (),
        }
    }
}

pub(crate) fn validate_document(
    bindings: &serde_json::Value,
    progress: &serde_json::Value,
) -> AppResult<()> {
    serde_json::from_value::<Bindings>(bindings.clone())?
        .validate()
        .map_err(|e| user_settings::TransferKind::Conflict.wrap(e))?;
    progress::validate_settings(progress)
}

#[cfg(test)]
mod tests {
    use super::{AppResult, progress::Progress, user_settings as settings, validate_document};
    use serde_json::{Value, json};
    use std::fs;

    #[test]
    fn web_import_replaces_progress_and_backs_up_local_settings() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        settings::prepare(root, validate_document)?;
        let path = settings::file_path(root);
        let mut original: Value = serde_json::from_slice(&fs::read(&path)?)?;
        original["config"]["gameExecutable"] = json!(r"C:\Games\DF.exe");
        original["config"]["mapMissionPosition"] = json!([10.0, 20.0]);
        original["config"]["rememberMissionScreen"] = json!(false);
        original["bindings"]["map"]["keys"] = json!([75]);
        original["other"] = json!(true);
        original["missionProgress"] = json!({
            "department":[99], "seasons":{}, "lastMap":7,
            "draft":{"revision":"old","baseline":"old","checks":{"goals":{}}}
        });
        let bytes = serde_json::to_vec(&original)?;
        fs::write(&path, &bytes)?;
        let source = root.join("dfo-progress (1).json");
        let mut progress = json!({
            "department":[1,2], "seasons":{"season:3":[5]},
            "departmentObjectives":{"3":[41]}, "seasonObjectives":{"season:3":{"6":[42]}},
            "departmentOrder":[2,1], "seasonOrder":{"season:3":[5]},
            "acceptedFate":{"season:3":6}, "conditions":{"department":{"2":"saved"}}
        });
        fs::write(
            &source,
            serde_json::to_vec(&json!({
                "type":"dfo-progress","version":1,"missionProgress":progress
            }))?,
        )?;
        assert_eq!(
            settings::import_file(root, &source, validate_document)?,
            settings::Imported::Progress
        );
        assert_eq!(
            fs::read(path.with_file_name("settings.backup.json"))?,
            bytes
        );
        progress["lastMap"] = json!(7);
        original["missionProgress"] = progress;
        assert_eq!(serde_json::from_slice::<Value>(&fs::read(path)?)?, original);
        let loaded = Progress::load(root)?;
        assert!(loaded.marked(None, 1));
        assert!(!loaded.marked(None, 99));
        assert!(loaded.objective_marked(None, 3, 41));
        assert!(loaded.marked(Some("season:3"), 5));
        assert!(loaded.objective_marked(Some("season:3"), 6, 42));
        assert_eq!(loaded.accepted_fate("season:3"), Some(6));
        assert_eq!(loaded.last_map(), Some(7));
        Ok(())
    }

    #[test]
    fn invalid_imports_leave_settings_and_backup_untouched() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        settings::prepare(root, validate_document)?;
        let path = settings::file_path(root);
        let original = fs::read(&path)?;
        let backup = path.with_file_name("settings.backup.json");
        let mut prior: Value = serde_json::from_slice(&original)?;
        prior["missionProgress"]["department"] = json!([88]);
        let prior = serde_json::to_vec(&prior)?;
        fs::write(&backup, &prior)?;
        let source = root.join("dfo-progress.json");
        for invalid in [
            json!({"type":"dfo-progress","version":2,"missionProgress":{"department":[],"seasons":{}}}),
            json!({"version":1,"missionProgress":{"department":[],"seasons":{}}}),
            json!({"type":"dfo-progress","version":1,"missionProgress":{"department":[]}}),
            json!({"type":"dfo-progress","version":1,"missionProgress":{"department":[],"seasons":{"season:1":[3]},"acceptedFate":{"season:1":3}}}),
        ] {
            fs::write(&source, serde_json::to_vec(&invalid)?)?;
            assert!(settings::import_file(root, &source, validate_document).is_err());
            assert_eq!(fs::read(&path)?, original);
            assert_eq!(fs::read(&backup)?, prior);
        }
        Ok(())
    }

    #[test]
    fn app_import_still_applies_bindings_and_keeps_local_game_path() -> AppResult<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        settings::prepare(root, validate_document)?;
        let path = settings::file_path(root);
        let mut doc: Value = serde_json::from_slice(&fs::read(&path)?)?;
        let local = json!(r"C:\Games\CN\DeltaForce.exe");
        doc["config"]["lastDetectedGameExecutable"] = local.clone();
        fs::write(&path, serde_json::to_vec(&doc)?)?;
        doc["config"]["lastDetectedGameExecutable"] = json!(r"D:\Elsewhere\CN.exe");
        doc["config"]["gameExecutable"] = json!(r"D:\Elsewhere\DF.exe");
        doc["bindings"]["map"]["keys"] = json!([75]);
        doc["missionProgress"]["department"] = json!([8]);
        let source = root.join("settings.json");
        fs::write(&source, serde_json::to_vec(&doc)?)?;
        assert_eq!(
            settings::import_file(root, &source, validate_document)?,
            settings::Imported::Settings
        );
        doc["config"]
            .as_object_mut()
            .unwrap()
            .remove("gameExecutable");
        doc["config"]["lastDetectedGameExecutable"] = local;
        assert_eq!(serde_json::from_slice::<Value>(&fs::read(path)?)?, doc);
        Ok(())
    }
}
