use super::missions::{RowStatus, map_panel_border, mission_row};
use super::*;
use egui::{Layout, Pos2, Sense, UiBuilder, scroll_area::ScrollBarVisibility};
use std::rc::Rc;

const MATCH_LEFT: f32 = 21.0;
const MATCH_TOP: f32 = 100.0;
const MATCH_WIDTH: f32 = 398.0;

const MATCH_HEIGHT: f32 = 815.0;
const MATCH_HEADER: f32 = 32.0;
const MATCH_CONTROLS_TOP: f32 = MATCH_TOP + MATCH_HEADER + 11.0;

pub(super) struct MatchRows {
    map: u64,
    rows: Rc<[(Tab, usize)]>,
}

#[derive(Default)]
pub(super) struct MatchPanelPosition {
    offset: egui::Vec2,
    grab: Option<egui::Vec2>,
    collapsed: bool,
    height: f32,
    position_dirty: bool,
}

impl MatchPanelPosition {
    pub(super) fn toggle_collapsed(&mut self) {
        self.collapsed = !self.collapsed;
    }

    pub(super) fn restore_position(&mut self, position: Option<df_overlay::game::PanelPosition>) {
        self.offset = position
            .map(|position| egui::Vec2::from(<[f32; 2]>::from(position)))
            .unwrap_or_default();
        self.position_dirty = false;
    }

    pub(super) fn take_position_change(&mut self) -> Option<[f32; 2]> {
        if self.dragging() || !self.position_dirty {
            return None;
        }
        self.position_dirty = false;
        Some(self.offset.into())
    }

    pub(super) fn dragging(&self) -> bool {
        self.grab.is_some()
    }

    pub(super) fn cancel_drag(&mut self) {
        self.grab = None;
    }

    fn start_drag(&mut self, layout: ReferenceLayout, origin: Pos2, current: Pos2) {
        self.position_dirty = true;
        self.grab = Some(layout.to_reference(origin) - pos2(MATCH_LEFT, MATCH_TOP));

        self.offset += (current - origin) / layout.scale;
    }

    pub(super) fn layout(
        &mut self,
        layout: ReferenceLayout,
        viewport: Rect,
        pointer: Option<Pos2>,
    ) -> ReferenceLayout {
        if let Some(grab) = self.grab {
            if let Some(pointer) = pointer {
                self.offset = layout.to_reference(pointer) - pos2(MATCH_LEFT, MATCH_TOP) - grab;
            } else {
                self.cancel_drag();
            }
        }
        self.height = if self.collapsed {
            MATCH_HEADER
        } else {
            viewport.height() / layout.scale * (MATCH_HEIGHT / 1080.0)
        };
        let panel = layout.rect(MATCH_LEFT, MATCH_TOP, MATCH_WIDTH, self.height);
        self.offset = self.offset.clamp(
            (viewport.min - panel.min) / layout.scale,
            (viewport.max - panel.max) / layout.scale,
        );
        ReferenceLayout {
            origin: layout.origin + self.offset * layout.scale,
            ..layout
        }
    }
}

pub(super) struct MatchOptions {
    maps: Vec<String>,
    difficulties: Vec<String>,
    repeated: HashMap<String, HashSet<String>>,
}

impl MatchOptions {
    pub(super) fn new(catalog: &df_format::field_operations::Catalog) -> Self {
        let mut options = Self {
            maps: Vec::new(),
            difficulties: Vec::new(),
            repeated: HashMap::new(),
        };
        let mut pairs = HashSet::new();
        for queue in &catalog.queues {
            if !pairs.insert((&queue.map, &queue.difficulty)) {
                options
                    .repeated
                    .entry(queue.map.clone())
                    .or_default()
                    .insert(queue.difficulty.clone());
            }
            if !options.maps.contains(&queue.map) {
                options.maps.push(queue.map.clone());
            }
            if !options.difficulties.contains(&queue.difficulty) {
                options.difficulties.push(queue.difficulty.clone());
            }
        }
        options
    }
}

fn include_popup(ui: &Ui, response: &egui::Response, regions: &mut Vec<Rect>) {
    let id = egui::Popup::default_response_id(response);
    if egui::Popup::is_id_open(ui.ctx(), id)
        && let Some(rect) = ui.memory(|memory| memory.area_rect(id))
    {
        regions.push(rect);
    }
}

impl OverlayApp {
    pub(super) fn match_panel(&mut self, ui: &mut Ui, l: ReferenceLayout, regions: &mut Vec<Rect>) {
        if self.match_draft.is_none() {
            self.match_draft = Some(ObjectiveDraft::from_progress(
                &self.catalog,
                &self.progress,
                &self.season_key,
            ));
        }
        let list_top = MATCH_TOP + MATCH_HEADER + 58.0;
        let bottom = MATCH_TOP + self.match_position.height;
        let mut panel = l.rect(
            MATCH_LEFT,
            MATCH_TOP,
            MATCH_WIDTH,
            self.match_position.height,
        );
        let background = ui.painter().add(egui::Shape::Noop);
        let was_collapsed = self.match_position.collapsed;
        self.match_header(ui, l);
        if self.match_position.collapsed || was_collapsed {
            panel.max.y = panel.top() + l.size(MATCH_HEADER);
            ui.painter().set(
                background,
                egui::Shape::rect_filled(panel, 0.0, Color32::from_black_alpha(202)),
            );
            map_panel_border(ui.painter(), panel);
            regions.push(panel);
            return;
        }
        self.match_controls(ui, l, regions);
        let content = l.rect(34.0, list_top, 372.0, bottom - 11.0 - list_top);
        let mut list = ui.new_child(
            UiBuilder::new()
                .id_salt("match-content")
                .max_rect(content)
                .layout(Layout::top_down(egui::Align::Min)),
        );
        list.set_clip_rect(content);
        list.spacing_mut().item_spacing.y = l.size(6.0);
        if let Some(error) = self.match_error {
            list.label(
                RichText::new(error)
                    .font(l.font(15.0))
                    .color(missions::GOLD),
            );
        }
        if let Some(map) = self.match_map {
            if self.unsaved_map_goals > 0 {
                list.label(
                    RichText::new(format!("저장 전 목표 {}개", self.unsaved_map_goals))
                        .font(l.font(15.0))
                        .color(missions::GOLD),
                );
            }
            let rows = self.match_rows_for(map);
            if rows.is_empty() {
                list.label(
                    RichText::new("이 맵에서 열린 미완료 임무가 없습니다.")
                        .font(l.font(16.0))
                        .color(MUTED),
                );
            } else {
                let mut scroll = ScrollArea::vertical()
                    .id_salt("match-missions")
                    .auto_shrink([false, true])
                    .max_height(list.available_height())
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
                if std::mem::take(&mut self.match_scroll_top) {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                let _result = scroll.show(&mut list, |ui| {
                    for &(tab, index) in rows.iter() {
                        self.match_mission_row(ui, l, tab, index);
                    }
                });
            }
        }
        panel.max.y = if list.min_rect().height() > 0.0 {
            (list.min_rect().bottom() + l.size(11.0)).min(panel.bottom())
        } else {
            content.top()
        };
        ui.painter().set(
            background,
            egui::Shape::rect_filled(panel, 0.0, Color32::from_black_alpha(202)),
        );
        map_panel_border(ui.painter(), panel);
        regions.push(panel);
    }

    fn match_rows_for(&mut self, map: u64) -> Rc<[(Tab, usize)]> {
        if let Some(cached) = &self.match_rows
            && cached.map == map
        {
            return Rc::clone(&cached.rows);
        }
        let mut rows = Vec::new();
        for tab in [Tab::Season, Tab::Department] {
            rows.extend(self.missions_for(tab).iter().enumerate().filter_map(
                |(index, mission)| {
                    self.match_available(tab, mission, map)
                        .then_some((tab, index))
                },
            ));
        }
        rows.sort_by_key(|&(tab, index)| {
            let mission = &self.missions_for(tab)[index];
            let main = self
                .season_groups
                .get(&mission.quest_id)
                .is_some_and(|&group| self.catalog.data.season_menu[group].group_type == 1);
            let scope = (tab == Tab::Season).then_some(self.season_key.as_str());
            let complete = mission
                .objectives
                .iter()
                .filter(|goal| goal.map_ids.contains(&map))
                .all(|goal| {
                    self.progress
                        .objective_marked(scope, mission.quest_id, goal.id)
                });
            (
                complete,
                missions::map_mission_order(
                    tab,
                    mission.quest_type,
                    &self.catalog.rules,
                    main,
                    mission.quest_id,
                ),
            )
        });
        let rows: Rc<[_]> = rows.into();
        self.match_rows = Some(MatchRows {
            map,
            rows: Rc::clone(&rows),
        });
        rows
    }

    fn refresh_match(&mut self) {
        match Progress::load(&self.dir) {
            Ok(progress) => {
                self.progress = progress;
                self.unlocks = Unlocks::new(&self.catalog, &self.progress, &self.season_key);
                self.match_draft = Some(ObjectiveDraft::from_progress(
                    &self.catalog,
                    &self.progress,
                    &self.season_key,
                ));
                self.match_rows = None;
                self.unsaved_map_goals = 0;
                self.match_scroll_top = true;
                self.match_error = None;
                self.mission_save_error = None;
                self.recount_map_goals();
            }
            Err(error) => {
                log(&self.dir, &format!("맵 목표 새로고침 실패: {error}"));
                self.match_error = Some("진행 기록을 불러오지 못했습니다.");
            }
        }
    }

    fn match_header(&mut self, ui: &mut Ui, l: ReferenceLayout) {
        let header = l.rect(MATCH_LEFT, MATCH_TOP, MATCH_WIDTH, MATCH_HEADER);
        let grip = ui.interact(
            header,
            ui.scope_id().with("match-drag"),
            Sense::click_and_drag(),
        );
        let toggle = Rect::from_center_size(header.center(), vec2(l.size(48.0), header.height()));
        if grip.clicked()
            && grip
                .interact_pointer_pos()
                .is_some_and(|point| toggle.contains(point))
        {
            self.match_position.toggle_collapsed();
            ui.ctx().request_repaint();
        }
        if grip.drag_started_by(egui::PointerButton::Primary)
            && let Some(pointer) = ui.input(|input| input.pointer.press_origin())
        {
            let current = ui
                .input(|input| input.pointer.interact_pos())
                .unwrap_or(pointer);
            self.match_position.start_drag(l, pointer, current);
            ui.ctx().request_repaint();
        }
        if grip.hovered() || self.match_position.dragging() {
            let cursor = if self.match_position.dragging() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            };
            ui.ctx().set_cursor_icon(cursor);
        }
        let painter = ui.painter_at(header);
        painter.rect_filled(header, 0.0, Color32::from_white_alpha(11));
        painter.hline(
            header.x_range(),
            header.bottom() - 0.5,
            Stroke::new(1.0_f32, EDGE),
        );
        let grip_color = if grip.hovered() { TEXT } else { MUTED };
        for y in [-2.5, 2.5] {
            let center = header.center() + vec2(0.0, l.size(y));
            painter.line_segment(
                [
                    center - vec2(l.size(11.0), 0.0),
                    center + vec2(l.size(11.0), 0.0),
                ],
                Stroke::new(l.size(1.3).max(0.75), grip_color),
            );
        }
    }

    fn match_mission_row(&mut self, ui: &mut Ui, l: ReferenceLayout, tab: Tab, index: usize) {
        let row = &self.missions_for(tab)[index];
        let id = row.quest_id;
        let expanded = self.match_expanded.contains(&id);
        let (tag, color) = self.mission_tag(tab, row);
        let response = mission_row(
            ui,
            l,
            id,
            preferred(&row.ko_name, &row.cn_name, "임무"),
            &row.cn_name,
            Some((&tag, color)),
            expanded,
            RowStatus::Match,
        );
        if response.clicked() {
            if expanded {
                self.match_expanded.remove(&id);
            } else {
                self.match_expanded.insert(id);
            }
        }
        if self.match_expanded.contains(&id) {
            let row = &self.missions_for(tab)[index];
            missions::mission_warnings(ui, l, row, true);
            let draft = self.match_draft.as_ref().expect("map draft initialized");
            if let Some(goal) = missions::objective_rows_with_checks(
                ui,
                l,
                row,
                false,
                self.match_map,
                |goal| draft.marked(id, goal),
                true,
            ) {
                self.match_draft.as_mut().unwrap().toggle(id, goal);
                self.recount_map_goals();
                self.mission_save_error = None;
                ui.ctx().request_repaint();
            }
        }
    }

    fn match_controls(&mut self, ui: &mut Ui, l: ReferenceLayout, regions: &mut Vec<Rect>) {
        let previous = self.match_map;
        let queues = &self.catalog.field_operations;
        let current = previous.and_then(|id| queues.queue(id));
        let mut map = current.map(|q| q.map.as_str());

        let picker_width = 128.0;
        let gap = 4.0;
        let icon_width = 34.0;
        let rect = l.rect(34.0, MATCH_CONTROLS_TOP, picker_width, 39.0);
        let mut picker_ui = ui.new_child(
            UiBuilder::new()
                .id_salt("match-map")
                .max_rect(rect)
                .layout(Layout::top_down(egui::Align::Min)),
        );
        picker_ui.spacing_mut().button_padding = vec2(l.size(9.0), l.size(8.0));
        picker_ui.spacing_mut().icon_width = l.size(14.0);
        picker_ui.spacing_mut().icon_spacing = l.size(4.0);
        let picker = egui::ComboBox::from_id_salt("map")
            .selected_text(RichText::new(map.unwrap_or("맵 선택")).font(l.font(16.0)))
            .width(rect.width())
            .height(l.size(245.0))
            .wrap_mode(egui::TextWrapMode::Truncate)
            .show_ui(&mut picker_ui, |ui| {
                for option in &self.match_options.maps {
                    ui.selectable_value(
                        &mut map,
                        Some(option.as_str()),
                        RichText::new(option).font(l.font(16.0)),
                    );
                }
            });
        include_popup(ui, &picker.response, regions);
        let choices = || queues.queues.iter().filter(|q| Some(q.map.as_str()) == map);
        let mut selected = current
            .filter(|q| Some(q.map.as_str()) == map)
            .or_else(|| {
                choices().find(|q| current.is_some_and(|old| old.difficulty == q.difficulty))
            })
            .or_else(|| choices().next())
            .map(|q| q.id);
        let tiers = &self.match_options.difficulties;
        let area_width = 372.0 - picker_width - icon_width * 2.0 - gap * 3.0;
        let repeated = map.and_then(|name| self.match_options.repeated.get(name));
        let use_picker = tiers.len() > 3 || repeated.is_some();
        if use_picker {
            let rect = l.rect(
                34.0 + picker_width + gap,
                MATCH_CONTROLS_TOP,
                area_width,
                39.0,
            );
            let mut slot = ui.new_child(UiBuilder::new().id_salt("match-tiers").max_rect(rect));
            slot.spacing_mut().button_padding = picker_ui.spacing().button_padding;
            if map.is_none() {
                slot.disable();
            }
            let label = |q: &df_format::field_operations::Queue| {
                if repeated.is_some_and(|names| names.contains(&q.difficulty)) {
                    format!("{} ({})", q.difficulty, q.id)
                } else {
                    q.difficulty.clone()
                }
            };
            let title = selected
                .and_then(|id| queues.queue(id))
                .map(label)
                .unwrap_or_else(|| "난이도 선택".into());
            let picker = egui::ComboBox::from_id_salt("tier")
                .width(rect.width())
                .selected_text(RichText::new(title).font(l.font(15.0)))
                .wrap_mode(egui::TextWrapMode::Truncate)
                .show_ui(&mut slot, |ui| {
                    for q in choices() {
                        ui.selectable_value(&mut selected, Some(q.id), label(q));
                    }
                });
            include_popup(ui, &picker.response, regions);
        } else {
            let count = tiers.len().max(1) as f32;
            let tier_width = (area_width - gap * (count - 1.0)) / count;
            for (index, title) in tiers.iter().enumerate() {
                let id = choices().find(|q| q.difficulty == *title).map(|q| q.id);
                let mut rect = l.rect(
                    34.0 + picker_width + gap + (tier_width + gap) * index as f32,
                    MATCH_CONTROLS_TOP,
                    tier_width,
                    0.0,
                );
                rect.max.y = rect.top() + picker.response.rect.height();
                let mut slot = ui.new_child(
                    UiBuilder::new()
                        .id_salt(("difficulty", index))
                        .max_rect(rect),
                );
                slot.spacing_mut().button_padding = vec2(l.size(6.0), l.size(6.0));
                if id.is_none() {
                    slot.disable();
                }
                let active = id.is_some() && selected == id;
                let response = slot.put(
                    rect,
                    egui::Button::new(RichText::new(title).font(l.font(15.0)))
                        .selected(active)
                        .wrap_mode(egui::TextWrapMode::Truncate),
                );
                if response.clicked() {
                    selected = id;
                }
            }
        }
        self.match_map = selected;
        if selected != previous {
            if let Err(error) = self.progress.remember_map(selected) {
                log(&self.dir, &format!("맵 선택 저장 실패: {error}"));
            }
            self.match_scroll_top = true;
            self.match_rows = None;
        }
        for (index, label) in ["저장", "새로고침"].into_iter().enumerate() {
            let x = 34.0 + 372.0 - icon_width * 2.0 - gap + (icon_width + gap) * index as f32;
            let mut rect = l.rect(x, MATCH_CONTROLS_TOP, icon_width, 0.0);
            rect.max.y = rect.top() + picker.response.rect.height();
            let response = map_action_button(
                ui,
                rect,
                l,
                index == 0,
                label,
                &mut self.match_refresh_animation,
            );
            if response.clicked() {
                if index == 0 {
                    self.save_map_progress();
                } else {
                    self.refresh_match();
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct RefreshAnimation {
    started: Option<f64>,
    from: f32,
}

impl RefreshAnimation {
    fn start(&mut self, now: f64) {
        self.from = self.angle(now);
        self.started = Some(now);
    }

    fn angle(&mut self, now: f64) -> f32 {
        let Some(started) = self.started else {
            return 0.0;
        };
        let t = ((now - started) / 0.45).clamp(0.0, 1.0) as f32;
        if t >= 1.0 {
            self.started = None;
            return 0.0;
        }
        self.from + (std::f32::consts::TAU - self.from) * (1.0 - (1.0 - t).powi(3))
    }
}

pub(super) fn save_icon(painter: &egui::Painter, center: Pos2, scale: f32, color: Color32) {
    let point = |x, y| center + vec2(x, y) * scale;
    let stroke = Stroke::new((scale * 1.5).max(1.0), color);
    painter.add(egui::Shape::closed_line(
        vec![
            point(-8.0, -8.0),
            point(5.0, -8.0),
            point(8.0, -5.0),
            point(8.0, 8.0),
            point(-8.0, 8.0),
        ],
        stroke,
    ));
    painter.rect_stroke(
        Rect::from_min_max(point(-4.0, 1.0), point(4.0, 8.0)),
        0.0,
        stroke,
        egui::StrokeKind::Inside,
    );
    for (a, b) in [
        ((-4.0, -8.0), (-4.0, -3.0)),
        ((-4.0, -3.0), (3.0, -3.0)),
        ((3.0, -3.0), (3.0, -8.0)),
    ] {
        painter.line_segment([point(a.0, a.1), point(b.0, b.1)], stroke);
    }
}

fn map_action_button(
    ui: &mut Ui,
    rect: Rect,
    l: ReferenceLayout,
    save: bool,
    label: &str,
    animation: &mut RefreshAnimation,
) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(label), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let color = if response.hovered() { ACCENT } else { TEXT };
    let painter = ui.painter();
    painter.rect(
        rect,
        0.0,
        if response.hovered() {
            missions::SELECTED
        } else {
            ROW
        },
        Stroke::new(1.0, EDGE),
        egui::StrokeKind::Inside,
    );
    let center = rect.center();
    let point = |x, y| center + vec2(l.size(x), l.size(y));
    let stroke = Stroke::new(l.size(1.5).max(1.0), color);
    if save {
        save_icon(painter, center, l.size(1.0), color);
    } else {
        let now = ui.input(|input| input.time);
        if response.clicked() {
            animation.start(now);
        }
        let rotation = animation.angle(now);
        if animation.started.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
        for start in [-140.0_f32, 40.0] {
            let arc = (0..=20)
                .map(|step| {
                    let angle = (start + step as f32 * 150.0 / 20.0).to_radians() + rotation;
                    point(angle.cos() * 8.0, angle.sin() * 8.0)
                })
                .collect();
            painter.add(egui::Shape::line(arc, stroke));
            let end = (start + 150.0).to_radians() + rotation;
            let radial = vec2(end.cos(), end.sin());
            let tangent = vec2(-end.sin(), end.cos());
            let tip = radial * 8.0;
            let back = tip - tangent * 4.0;
            painter.add(egui::Shape::line(
                vec![
                    point((back + radial * 3.0).x, (back + radial * 3.0).y),
                    point(tip.x, tip.y),
                    point((back - radial * 3.0).x, (back - radial * 3.0).y),
                ],
                stroke,
            ));
        }
    }
    response
}
