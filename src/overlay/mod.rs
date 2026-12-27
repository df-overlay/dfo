mod field_operations;
mod graph;
mod layout;
mod match_panel;
mod missions;
mod progress_actions;
mod settings;

use crate::platform::windows::{
    Gate, OverlayView as View, drag_pointer_position, fit_overlay_surface, lobby_pointer_position,
    log, overlay_is_visible, overlay_region_needs_refresh, present_overlay, release_drag,
    screen_to_overlay,
};
use crate::progress::{ObjectiveDraft, Progress, Unlocks};
use df_overlay::{
    schema::{Mission, NumberOrText},
    store::{self, Catalog, Manifest},
};
use eframe::egui::{
    self, Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Frame, Rect, RichText,
    ScrollArea, Stroke, TextStyle, Ui, pos2, vec2,
};
use graph::{GraphBookmark, MissionGraph};
use layout::ReferenceLayout;
use match_panel::{MatchPanelPosition, MatchRows};
use missions::SeasonSection;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

const BASE: Color32 = Color32::from_rgba_premultiplied(14, 23, 30, 235);
const LOBBY_BACKGROUND: Color32 = Color32::from_rgb(18, 28, 36);
const ACCENT: Color32 = Color32::from_rgb(103, 218, 168);
const MUTED: Color32 = Color32::from_rgb(191, 206, 211);
const TEXT: Color32 = Color32::from_rgb(234, 241, 242);
const EDGE: Color32 = Color32::from_rgba_premultiplied(75, 91, 100, 177);
const ROW: Color32 = Color32::from_rgba_premultiplied(26, 39, 47, 180);

pub fn configure(ctx: &Context, chinese: Option<Vec<u8>>) {
    set_fonts(ctx, chinese);
    let mut style = (*ctx.global_style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BASE;
    style.visuals.window_fill = BASE;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.extreme_bg_color = Color32::from_rgb(12, 23, 29);
    style.visuals.selection.bg_fill = Color32::from_rgb(23, 69, 64);
    style.visuals.selection.stroke.color = ACCENT;
    for (widgets, fill) in [
        (&mut style.visuals.widgets.inactive, ROW),
        (
            &mut style.visuals.widgets.hovered,
            Color32::from_rgb(37, 62, 68),
        ),
        (
            &mut style.visuals.widgets.active,
            Color32::from_rgb(31, 76, 67),
        ),
    ] {
        widgets.bg_fill = fill;
        widgets.weak_bg_fill = fill;
        widgets.bg_stroke = Stroke::new(1.0_f32, EDGE);
        widgets.corner_radius = egui::CornerRadius::ZERO;
    }
    style.spacing.item_spacing = vec2(7.0, 7.0);
    style.spacing.button_padding = vec2(10.0, 6.0);
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(24.0));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(15.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(12.0));
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style);
}

fn set_fonts(ctx: &Context, chinese: Option<Vec<u8>>) {
    let mut fonts = FontDefinitions::default();
    let pretendard = include_bytes!("../../fonts/Pretendard-Regular.otf");
    fonts.font_data.insert(
        "pretendard".into(),
        FontData::from_static(pretendard).into(),
    );
    fonts.font_data.insert(
        "noto-cjk".into(),
        FontData::from_static(include_bytes!("../../fonts/ChineseFallback.otf")).into(),
    );
    let mut chinese_names = vec!["noto-cjk".to_owned()];
    if let Some(bytes) = chinese {
        fonts
            .font_data
            .insert("noto-extra".into(), FontData::from_owned(bytes).into());
        chinese_names.push("noto-extra".into());
    }
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    let mut chinese_family = chinese_names.clone();
    chinese_family.push("pretendard".into());
    chinese_family.extend(proportional.iter().cloned());
    proportional.splice(
        0..0,
        std::iter::once("pretendard".to_owned()).chain(chinese_names.iter().cloned()),
    );
    let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
    monospace.push("pretendard".into());
    monospace.extend(chinese_names);
    fonts
        .families
        .insert(FontFamily::Name("Chinese".into()), chinese_family);
    ctx.set_fonts(fonts);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Department,
    Season,
}

pub struct OverlayApp {
    dir: PathBuf,
    gate: Gate,
    shown_generation: u32,
    manifest: Manifest,
    catalog: Catalog,
    progress: Progress,
    unlocks: Unlocks,
    season_key: String,
    season_groups: HashMap<u64, usize>,
    season_positions: HashMap<u64, usize>,
    hwnd: usize,
    region: Vec<[i32; 4]>,
    view: View,
    tab: Tab,
    overview: bool,
    department: Option<u64>,
    stage: Option<String>,
    season_section: SeasonSection,
    expanded_groups: HashSet<String>,
    mission_graph: Option<MissionGraph>,
    suspended_graph: Option<GraphBookmark>,
    remember_mission_screen: bool,
    show_map_operations: bool,
    reveal_selected: bool,
    match_expanded: HashSet<u64>,
    match_position: MatchPanelPosition,
    operation_strip: field_operations::OperationStrip,
    match_options: match_panel::MatchOptions,
    match_map: Option<u64>,
    match_rows: Option<MatchRows>,
    match_scroll_top: bool,
    match_draft: Option<ObjectiveDraft>,
    unsaved_map_goals: usize,
    match_error: Option<&'static str>,
    mission_save_error: Option<&'static str>,
    match_refresh_animation: match_panel::RefreshAnimation,
    progress_error: bool,
    visible_rows: Vec<usize>,
    selected: Option<usize>,
    settings: settings::SettingsGuide,
}

impl OverlayApp {
    pub fn new(
        dir: PathBuf,
        manifest: Manifest,
        catalog: Catalog,
        progress: Progress,
        gate: Gate,
        hwnd: usize,
    ) -> Self {
        let season_groups = index_season_groups(&catalog);
        let season_key = season_key(&catalog, &manifest);
        let unlocks = Unlocks::new(&catalog, &progress, &season_key);
        let match_map = progress
            .last_map()
            .filter(|&id| catalog.field_operations.queue(id).is_some());
        let match_draft = progress.restore_draft(&manifest.revision);
        let unsaved_map_goals = match_draft.as_ref().map_or(0, |checks| {
            checks.unsaved_count(&catalog, &progress, &season_key)
        });
        let department = catalog
            .data
            .department_lines
            .first()
            .map(|line| line.line_id);
        let mut app = Self {
            season_positions: index_season_positions(&catalog),
            match_options: match_panel::MatchOptions::new(&catalog.field_operations),
            dir,
            gate,
            manifest,
            catalog,
            progress,
            unlocks,
            season_key,
            season_groups,
            hwnd,
            region: Vec::new(),
            shown_generation: 0,
            view: View::Lobby,
            tab: Tab::Department,
            overview: true,
            department,
            stage: None,
            season_section: SeasonSection::Operation,
            expanded_groups: HashSet::new(),
            mission_graph: None,
            suspended_graph: None,
            remember_mission_screen: true,
            show_map_operations: true,
            reveal_selected: false,
            match_expanded: HashSet::new(),
            match_position: MatchPanelPosition::default(),
            match_rows: None,
            operation_strip: field_operations::OperationStrip::default(),
            match_map,
            match_scroll_top: true,
            match_draft,
            unsaved_map_goals,
            match_error: None,
            progress_error: false,
            mission_save_error: None,
            match_refresh_animation: match_panel::RefreshAnimation::default(),
            visible_rows: Vec::new(),
            selected: None,
            settings: settings::SettingsGuide::default(),
        };
        app.reset_mission_list();
        app
    }

    fn missions(&self) -> &[Mission] {
        self.missions_for(self.tab)
    }

    fn missions_for(&self, tab: Tab) -> &[Mission] {
        if tab == Tab::Department {
            &self.catalog.data.department_missions
        } else {
            &self.catalog.data.season_missions
        }
    }

    fn reload(&mut self, ctx: &Context) {
        match crate::translation::load(&self.dir) {
            Ok((manifest, mut catalog)) => {
                set_fonts(ctx, Some(std::mem::take(&mut catalog.chinese_font)));
                self.manifest = manifest;
                self.season_groups = index_season_groups(&catalog);
                self.season_positions = index_season_positions(&catalog);
                self.season_key = season_key(&catalog, &self.manifest);
                self.unlocks = Unlocks::new(&catalog, &self.progress, &self.season_key);
                self.match_options = match_panel::MatchOptions::new(&catalog.field_operations);
                self.match_map = self
                    .match_map
                    .filter(|&id| catalog.field_operations.queue(id).is_some());
                self.catalog = catalog;
                if self.tab == Tab::Season && self.catalog.data.season_missions.is_empty() {
                    self.overview = true;
                }
                self.match_rows = None;
                self.match_draft = None;
                self.unsaved_map_goals = 0;
                self.match_scroll_top = true;
                if !self
                    .catalog
                    .data
                    .season_menu
                    .iter()
                    .any(|entry| Some(&entry.id) == self.stage.as_ref())
                {
                    self.stage = None;
                }
                if !self
                    .catalog
                    .data
                    .department_lines
                    .iter()
                    .any(|line| Some(line.line_id) == self.department)
                {
                    self.department = self
                        .catalog
                        .data
                        .department_lines
                        .first()
                        .map(|line| line.line_id);
                }
                self.reset_mission_list();
            }
            Err(error) => log(&self.dir, &format!("번역 갱신 실패: {error}")),
        }
    }

    fn filter(&mut self) {
        self.visible_rows = self
            .missions()
            .iter()
            .enumerate()
            .filter_map(|(index, mission)| {
                let included = match self.tab {
                    Tab::Department => self.department.is_none_or(|id| in_department(mission, id)),
                    Tab::Season => {
                        self.season_section
                            .includes(mission, self.catalog.rules.fate_type)
                            && self.stage.as_ref().is_none_or(|stage| {
                                self.season_groups
                                    .get(&mission.quest_id)
                                    .is_some_and(|&group| {
                                        self.catalog.data.season_menu[group].stage_id.as_ref()
                                            == Some(stage)
                                    })
                            })
                    }
                };
                included.then_some(index)
            })
            .collect();
        if self.tab == Tab::Season && self.season_section == SeasonSection::Fate {
            let missions = &self.catalog.data.season_missions;
            let layout = &self.catalog.mission_layout;
            self.visible_rows
                .sort_by_key(|&index| layout.get(&missions[index].quest_id).map(|p| p.column));
        }
        if self
            .selected
            .is_none_or(|index| !self.visible_rows.contains(&index))
        {
            self.selected = self.visible_rows.first().copied();
        }
    }

    fn select_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.overview = true;
        self.reset_mission_list();
    }

    fn change_view(&mut self, view: View) {
        if view == View::Match && self.view == view {
            return;
        }
        self.settings = settings::SettingsGuide::default();
        self.view = view;
        match view {
            View::Lobby => {
                if self.remember_mission_screen {
                    self.restore_mission_graph();
                } else {
                    self.select_tab(Tab::Department);
                }
            }
            View::Match => self.suspend_mission_graph(),
            View::Settings => {
                self.suspend_mission_graph();
                if let Some(data) = self.gate.settings_data() {
                    self.settings = settings::SettingsGuide::new(&data);
                }
            }
        }
    }

    fn reset_mission_list(&mut self) {
        self.mission_graph = None;
        self.suspended_graph = None;
        self.reveal_selected = false;
        self.selected = None;
        self.expanded_groups.clear();
        self.filter();
        if self.view == View::Lobby {
            self.selected = None;
            let groups = self.mission_groups();
            let initial = groups
                .iter()
                .flat_map(|(group, rows)| rows.iter().map(move |&index| (group, index)))
                .filter(|&(_, index)| self.mission_open(self.missions()[index].quest_id))
                .min_by_key(|&(_, index)| self.marked(self.missions()[index].quest_id));
            if let Some((group, index)) = initial {
                self.expanded_groups.insert(group.clone());
                self.selected = Some(index);
            }
        }
    }

    fn focus_mission(&mut self, index: usize) {
        if self.tab == Tab::Season && self.season_section == SeasonSection::Operation {
            let row = &self.missions()[index];
            self.stage = self
                .season_groups
                .get(&row.quest_id)
                .and_then(|&group| self.catalog.data.season_menu[group].stage_id.clone());
            self.filter();
        }
        self.overview = false;
        self.mission_graph = None;
        self.selected = Some(index);
        if let Some(group) = self
            .mission_groups()
            .into_iter()
            .find_map(|(group, rows)| rows.contains(&index).then_some(group))
        {
            self.expanded_groups.insert(group);
        }
        self.reveal_selected = true;
    }

    fn match_available(&self, tab: Tab, row: &Mission, map: u64) -> bool {
        let season = (tab == Tab::Season).then_some(self.season_key.as_str());
        !self.progress.marked(season, row.quest_id)
            && row.has_objective_on_map(map)
            && self.mission_open_for(tab, row.quest_id)
            && (tab != Tab::Season
                || row.quest_type != self.catalog.rules.fate_type
                || self.progress.accepted_fate(&self.season_key) == Some(row.quest_id))
    }

    fn mission_open(&self, id: u64) -> bool {
        self.mission_open_for(self.tab, id)
    }

    fn mission_open_for(&self, tab: Tab, id: u64) -> bool {
        self.unlocks.prerequisites_met(&self.catalog, id)
            && (tab == Tab::Department
                || self
                    .unlocks
                    .season_open(&self.catalog, self.season_groups.get(&id).copied()))
    }

    fn back(&mut self) {
        if self.view != View::Lobby {
            return;
        }
        if self.mission_graph.take().is_some() {
            return;
        }
        if self.overview {
            self.gate.hide();
        } else {
            self.overview = true;
        }
    }

    fn cancel_match_drag(&mut self, ctx: &Context) {
        if (self.match_position.dragging() || self.operation_strip.dragging())
            && ctx.input(|input| input.pointer.primary_down())
        {
            release_drag(self.hwnd);
        }
        self.match_position.cancel_drag();
        self.operation_strip.cancel_drag();
        self.save_map_positions();
    }

    fn save_map_positions(&mut self) {
        let mission = self.match_position.take_position_change();
        let operations = self.operation_strip.take_position_change();
        if (mission.is_some() || operations.is_some())
            && let Err(error) =
                df_overlay::settings::save_map_positions(&self.dir, mission, operations)
        {
            log(&self.dir, &format!("맵 창 위치 저장 실패: {error}"));
            self.match_error = Some("창 위치를 저장하지 못했습니다.".into());
        }
    }

    fn update_region(&mut self, ctx: &Context, rects: &[Rect]) {
        let scale = ctx.pixels_per_point();
        let pixels = |rect: Rect| {
            [
                (rect.left() * scale).floor() as i32,
                (rect.top() * scale).floor() as i32,
                (rect.right() * scale).ceil() as i32,
                (rect.bottom() * scale).ceil() as i32,
            ]
        };
        let rectangles = if self.view == View::Lobby {
            vec![self.gate.viewport()]
        } else if self.view == View::Match {
            let [left, top, right, bottom] = self.gate.viewport();
            rects
                .iter()
                .copied()
                .map(pixels)
                .filter_map(|[l, t, r, b]| {
                    let clipped = [l.max(left), t.max(top), r.min(right), b.min(bottom)];
                    (clipped[0] < clipped[2] && clipped[1] < clipped[3]).then_some(clipped)
                })
                .collect()
        } else {
            rects.iter().copied().map(pixels).collect::<Vec<_>>()
        };
        if self.view != View::Lobby {
            match fit_overlay_surface(self.hwnd, self.shown_generation, &rectangles) {
                Ok(true) => {
                    self.region.clear();
                    ctx.request_repaint();
                    return;
                }
                Ok(false) => (),
                Err(error) => log(&self.dir, &format!("패널 크기 조절 실패: {error}")),
            }
        }
        if self.shown_generation != 0
            && (rectangles != self.region || overlay_region_needs_refresh(self.hwnd))
        {
            match present_overlay(self.hwnd, self.shown_generation, &rectangles) {
                Ok(true) => self.region = rectangles,
                Ok(false) => (),
                Err(error) => {
                    log(&self.dir, &format!("투명 영역 설정 실패: {error}"));
                    self.gate.hide();
                }
            }
        }
    }

    fn lobby_actions(&mut self, ui: &mut Ui, l: ReferenceLayout) {
        let rect = l.rect(1532.0, missions::NAV_Y, 240.0, missions::NAV_HEIGHT);
        let enabled = self.unsaved_map_goals > 0;
        let response = ui
            .scope(|ui| {
                if !enabled {
                    ui.disable();
                }
                ui.interact(
                    rect,
                    ui.scope_id().with("save-map-progress"),
                    egui::Sense::click(),
                )
            })
            .inner;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, enabled, "임무 진행도 저장")
        });
        let active = enabled && (response.hovered() || response.has_focus());
        let color = if enabled {
            Color32::from_rgb(32, 203, 150)
        } else {
            Color32::from_rgb(125, 145, 151)
        };
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            0.0,
            if active {
                Color32::from_rgb(30, 70, 62)
            } else if enabled {
                Color32::from_rgb(23, 51, 47)
            } else {
                ROW
            },
            Stroke::new(
                1.0_f32,
                if enabled {
                    color.gamma_multiply(0.72)
                } else {
                    EDGE
                },
            ),
            egui::StrokeKind::Inside,
        );
        match_panel::save_icon(
            &painter,
            rect.left_center() + vec2(l.size(24.0), 0.0),
            l.size(1.0),
            color,
        );
        painter.text(
            rect.center() + vec2(l.size(13.0), 0.0),
            egui::Align2::CENTER_CENTER,
            if enabled {
                format!("임무 진행도 저장 ({})", self.unsaved_map_goals)
            } else {
                "임무 진행도 저장".to_owned()
            },
            l.font(18.0),
            color,
        );
        if response.clicked() {
            self.save_map_progress();
            ui.ctx().request_repaint();
        }
        if let Some(message) = self.mission_save_error {
            ui.painter().text(
                rect.right_bottom() + vec2(0.0, l.size(10.0)),
                egui::Align2::RIGHT_TOP,
                message,
                l.font(15.0),
                missions::GOLD,
            );
        }
        self.settings_button(ui, l);
    }

    fn settings_button(&self, ui: &mut Ui, l: ReferenceLayout) {
        let rect = l.rect(
            1832.0 - missions::NAV_HEIGHT,
            missions::NAV_Y,
            missions::NAV_HEIGHT,
            missions::NAV_HEIGHT,
        );
        let response = ui.interact(
            rect,
            ui.scope_id().with("settings-translation"),
            egui::Sense::click(),
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "게임 설정 번역"));
        let highlighted = response.hovered() || response.has_focus();
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            0.0,
            if highlighted { missions::SELECTED } else { ROW },
            Stroke::new(1.0_f32, if highlighted { ACCENT } else { EDGE }),
            egui::StrokeKind::Inside,
        );
        crate::art::settings_gear(
            &painter,
            rect.center(),
            l.size(22.0),
            if highlighted { ACCENT } else { TEXT },
        );
        if response.clicked() {
            self.gate.show_settings();
        }
    }
}

impl eframe::App for OverlayApp {
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut egui::RawInput) {
        let [l, t, r, b] = self.gate.viewport();
        if r > l && b > t {
            let dpi = ctx.pixels_per_point();
            input.screen_rect = Some(Rect::from_min_max(
                pos2(l as f32 / dpi, t as f32 / dpi),
                pos2(r as f32 / dpi, b as f32 / dpi),
            ));
        }
        if self.gate.view() != View::Settings && self.gate.panel_raw_wheel() {
            let generation = self.gate.generation();
            let events: Vec<_> = self.gate.settings_inputs().collect();
            apply_panel_wheel(input, events, generation, |point| {
                let [x, y] = screen_to_overlay(self.hwnd, point);
                pos2(
                    x as f32 / ctx.pixels_per_point(),
                    y as f32 / ctx.pixels_per_point(),
                )
            });
        }
    }
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if self.gate.take_resource_release() {
            crate::art::release_lobby_textures(ctx);
            self.settings = settings::SettingsGuide::default();
            self.suspend_mission_graph();

            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
        let generation = self.gate.generation();
        if generation != self.shown_generation {
            self.shown_generation = generation;
            self.region.clear();
            self.cancel_match_drag(ctx);
            match df_overlay::game::config(&self.dir) {
                Ok(config) => {
                    self.remember_mission_screen = config.remember_mission_screen;
                    self.show_map_operations = config.show_map_operations;
                    self.match_position
                        .restore_position(config.map_mission_position);
                    self.operation_strip
                        .restore_position(config.map_operations_position);
                }
                Err(error) => log(&self.dir, &format!("오버레이 표시 설정 읽기 실패: {error}")),
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            if self.unsaved_map_goals == 0
                && store::active(&self.dir).is_ok_and(|active| active != self.manifest)
            {
                self.reload(ctx);
            }
            let next_view = self.gate.view();
            if self.view == View::Lobby && next_view != View::Lobby {
                crate::art::release_lobby_textures(ctx);
            }
            self.change_view(next_view);
        }
        if self.gate.take_back_request() {
            self.back();
        }
        if self.gate.take_match_toggle() {
            self.cancel_match_drag(ctx);
            self.match_position.toggle_collapsed();
            if self.show_map_operations {
                self.operation_strip.toggle_collapsed();
            }
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if self.shown_generation == 0 || !overlay_is_visible(self.hwnd) {
            return;
        }
        let ctx = ui.ctx().clone();
        let viewport = ctx.content_rect();
        let lobby = self.view == View::Lobby;
        let settings = self.view == View::Settings;
        let settings_data = if settings {
            self.gate.settings_data()
        } else {
            None
        };

        let [left, top, right, bottom] = self.gate.canvas();
        let dpi = ctx.pixels_per_point();
        let game_canvas = Rect::from_min_max(
            pos2(left as f32 / dpi, top as f32 / dpi),
            pos2(right as f32 / dpi, bottom as f32 / dpi),
        );
        let layout = if settings {
            self.settings.layout(game_canvas, dpi)
        } else if lobby {
            ReferenceLayout::lobby(viewport)
        } else {
            ReferenceLayout::new(viewport)
        };
        if layout.scale < 0.17 {
            return;
        }
        let mut layout = if self.view == View::Match {
            let pointer = self
                .match_position
                .dragging()
                .then(|| drag_pointer_position(self.hwnd))
                .flatten()
                .map(|[x, y]| pos2(x as f32 / dpi, y as f32 / dpi));
            if self.match_position.dragging() && pointer.is_none() {
                self.cancel_match_drag(&ctx);
            }
            let positioned = self.match_position.layout(layout, viewport, pointer);
            if self.match_position.dragging() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
            positioned
        } else {
            layout
        };
        if let Some(data) = &settings_data {
            for event in self
                .gate
                .settings_inputs()
                .filter(|event| event.generation == self.shown_generation)
            {
                if let crate::platform::windows::PointerAction::Chrome(chrome) = event.action {
                    self.settings.set_frame(chrome.frame);
                    layout = self.settings.layout(game_canvas, dpi);
                }
                let point = event.position.map(|[x, y]| {
                    let [x, y] = screen_to_overlay(self.hwnd, [x, y]);
                    let dpi = ctx.pixels_per_point();
                    layout.to_reference(pos2(x as f32 / dpi, y as f32 / dpi))
                });
                self.settings.input(event.action, point, data);
            }
        }
        let mut regions = Vec::new();
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| {
                if lobby {
                    ui.painter().rect_filled(viewport, 0.0, LOBBY_BACKGROUND);
                }
                match self.view {
                    View::Settings => {
                        if let Some(data) = &settings_data {
                            self.settings.render(ui, layout, data, &mut regions);
                        }
                    }
                    View::Match => {
                        self.match_panel(ui, layout, &mut regions);
                        if self.show_map_operations {
                            let pointer = if self.operation_strip.dragging() {
                                drag_pointer_position(self.hwnd)
                                    .map(|[x, y]| pos2(x as f32 / dpi, y as f32 / dpi))
                            } else {
                                None
                            };
                            let selected = self
                                .match_map
                                .and_then(|id| self.catalog.field_operations.queue(id));
                            let rect = self.operation_strip.render(ui, viewport, selected, pointer);
                            regions.push(rect);
                            if self.operation_strip.dragging() {
                                ctx.request_repaint_after(std::time::Duration::from_millis(16));
                            }
                        }
                    }
                    View::Lobby => self.render_lobby(ui, layout, &mut regions),
                }
                if lobby && self.progress_error {
                    ui.painter().text(
                        viewport.center_bottom() - vec2(0.0, 30.0 * layout.scale),
                        egui::Align2::CENTER_BOTTOM,
                        "완료 체크를 저장하지 못했습니다. 저장 폴더를 확인하세요.",
                        FontId::proportional(16.0 * layout.scale),
                        missions::GOLD,
                    );
                }
            });
        self.save_map_positions();
        self.update_region(&ctx, &regions);
        if lobby && let Some([x, y]) = lobby_pointer_position(self.hwnd) {
            paint_lobby_cursor(&ctx, pos2(x as f32 / dpi, y as f32 / dpi));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.match_position.cancel_drag();
        self.operation_strip.cancel_drag();
        self.save_map_positions();
    }
}

fn apply_panel_wheel(
    input: &mut egui::RawInput,
    events: impl IntoIterator<Item = crate::platform::windows::SettingsInput>,
    generation: u32,
    to_local: impl Fn([i32; 2]) -> egui::Pos2,
) {
    input
        .events
        .retain(|event| !matches!(event, egui::Event::MouseWheel { .. }));
    for event in events {
        if event.generation != generation {
            continue;
        }
        if let (Some(point), crate::platform::windows::PointerAction::Wheel(delta)) =
            (event.position, event.action)
        {
            input
                .events
                .push(egui::Event::PointerMoved(to_local(point)));
            input.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, f32::from(delta) / 120.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            });
        }
    }
}

fn paint_lobby_cursor(ctx: &Context, point: egui::Pos2) {
    ctx.set_cursor_icon(egui::CursorIcon::None);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("mission-cursor"),
    ));
    let tail = [point + vec2(4.0, 9.0), point + vec2(9.0, 18.0)];
    painter.line_segment(tail, Stroke::new(5.0_f32, Color32::BLACK));
    painter.line_segment(tail, Stroke::new(2.5_f32, Color32::WHITE));
    painter.add(egui::Shape::convex_polygon(
        vec![point, point + vec2(0.0, 15.0), point + vec2(12.0, 10.0)],
        Color32::WHITE,
        Stroke::new(1.5_f32, Color32::BLACK),
    ));
}

fn preferred<'a>(ko: &'a str, _cn: &str, default: &'a str) -> &'a str {
    if !ko.trim().is_empty() { ko } else { default }
}

fn index_season_groups(catalog: &Catalog) -> HashMap<u64, usize> {
    let mut groups = HashMap::new();
    for (index, group) in catalog
        .data
        .season_menu
        .iter()
        .enumerate()
        .filter(|(_, row)| row.kind == "group")
    {
        if let Ok(ids) = serde_json::from_str::<Vec<u64>>(&group.quest_ids) {
            for id in ids {
                groups.entry(id).or_insert(index);
            }
        }
    }
    groups
}

fn index_season_positions(catalog: &Catalog) -> HashMap<u64, usize> {
    catalog
        .data
        .season_menu
        .iter()
        .filter(|row| row.kind == "group")
        .flat_map(|group| {
            serde_json::from_str::<Vec<u64>>(&group.quest_ids)
                .unwrap_or_default()
                .into_iter()
                .enumerate()
                .map(|(position, id)| (id, position))
        })
        .collect()
}

fn season_key(catalog: &Catalog, active: &Manifest) -> String {
    catalog
        .season_id
        .as_ref()
        .map(|id| format!("season:{id}"))
        .or_else(|| {
            catalog
                .data
                .season_menu
                .iter()
                .find(|entry| entry.kind == "stage")
                .map(|entry| format!("stage:{}", entry.id))
        })
        .or_else(|| catalog.season.clone())
        .unwrap_or_else(|| active.revision.clone())
}

fn in_department(mission: &Mission, id: u64) -> bool {
    match &mission.line_id {
        NumberOrText::Number(line) => line.as_u64() == Some(id),
        NumberOrText::Text(line) => line.parse::<u64>().ok() == Some(id),
    }
}
