mod department;
mod detail;
mod list;
mod ordering;
mod season;
mod widgets;
use ordering::lobby_order;
pub(super) use ordering::map_mission_order;
pub(super) use widgets::*;

use super::*;
use crate::art::MissionIcon;
use df_overlay::schema::{ObjectiveEmphasis, RequirementKind, objective_note};
use egui::{Align2, Layout, Pos2, Response, Sense, StrokeKind, UiBuilder};

pub(super) const SEASON_TAG: Color32 = Color32::from_rgb(224, 139, 123);
pub(super) const SEASON_MAIN_TAG: Color32 = Color32::from_rgb(220, 84, 76);
pub(super) const FATE_TAG: Color32 = Color32::from_rgb(206, 153, 67);
pub(super) const DEPARTMENT_MAIN_TAG: Color32 = Color32::from_rgb(24, 199, 139);
pub(super) const GOLD: Color32 = Color32::from_rgb(233, 197, 115);
const TAB_HOVER: Color32 = Color32::from_black_alpha(56);
const DESCRIPTION_TEXT: Color32 = Color32::from_rgb(155, 163, 169);
pub(super) const SELECTED: Color32 = Color32::from_rgb(43, 62, 72);
const OBJECTIVE_BLUE: Color32 = Color32::from_rgb(64, 132, 162);
const ACTIVE_MISSION: Color32 = Color32::from_rgba_unmultiplied_const(156, 178, 191, 62);
const COMPLETED_MISSION: Color32 = Color32::from_rgba_unmultiplied_const(130, 165, 184, 21);
const LOCKED_MISSION: Color32 = Color32::from_rgba_unmultiplied_const(104, 111, 116, 74);
const OBJECTIVE_FILL: Color32 = Color32::from_rgba_unmultiplied_const(137, 159, 171, 38);
const COMPLETED_OBJECTIVE_FILL: Color32 = Color32::from_rgba_unmultiplied_const(137, 159, 171, 13);
const COMPLETED_OBJECTIVE_TEXT: Color32 = Color32::from_rgb(145, 162, 170);
const COMPLETED_OBJECTIVE_GOLD: Color32 = Color32::from_rgb(177, 153, 105);
pub(super) const NAV_Y: f32 = 16.0;
pub(super) const NAV_HEIGHT: f32 = 48.0;
const MISSION_ROW_WIDTH: f32 = 448.0;
const LIST_SCROLLBAR_WIDTH: f32 = 4.0;
const LIST_SCROLLBAR_GAP: f32 = 11.0;
const MISSION_LIST_WIDTH: f32 = MISSION_ROW_WIDTH + LIST_SCROLLBAR_GAP + LIST_SCROLLBAR_WIDTH;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SeasonSection {
    Operation,
    Fate,
}

impl SeasonSection {
    fn background(self, ctx: &Context) -> egui::TextureHandle {
        let (name, bytes): (&str, &[u8]) = match self {
            Self::Operation => (
                "season-operation",
                include_bytes!("../../../assets/season/operation.png"),
            ),
            Self::Fate => (
                "season-fate",
                include_bytes!("../../../assets/season/fate.png"),
            ),
        };
        crate::art::lobby_texture(ctx, name, bytes)
    }

    pub(super) fn includes(self, mission: &Mission, fate_type: u64) -> bool {
        match self {
            Self::Operation => mission.quest_type != fate_type,
            Self::Fate => mission.quest_type == fate_type,
        }
    }
}

fn department_group_status(
    unfinished: impl Iterator<Item = u64>,
    is_open: impl Fn(u64) -> bool,
) -> String {
    let mut unfinished = unfinished.peekable();
    if unfinished.peek().is_none() {
        "완료함".to_owned()
    } else {
        let active = unfinished.filter(|&id| is_open(id)).count();
        format!("진행 중 {active}")
    }
}

fn gradient_fill(painter: &egui::Painter, rect: Rect, colors: [Color32; 4]) {
    let mut gradient = egui::Mesh::default();
    for (point, color) in [
        rect.left_top(),
        rect.right_top(),
        rect.left_bottom(),
        rect.right_bottom(),
    ]
    .into_iter()
    .zip(colors)
    {
        gradient.colored_vertex(point, color);
    }
    gradient.add_triangle(0, 1, 2);
    gradient.add_triangle(1, 3, 2);
    painter.add(egui::Shape::mesh(gradient));
}

fn vertical_fade(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    gradient_fill(painter, rect, [top, top, bottom, bottom]);
}

fn paint_cover(painter: &egui::Painter, rect: Rect, texture: &egui::TextureHandle) {
    let aspect = (rect.width() / rect.height()) / texture.aspect_ratio();
    let uv = Rect::from_center_size(
        pos2(0.5, 0.5),
        vec2(aspect.min(1.0), aspect.recip().min(1.0)),
    );
    painter.image(texture.id(), rect, uv, Color32::WHITE);
}

fn paint_list_background(
    painter: &egui::Painter,
    rect: Rect,
    texture: &egui::TextureHandle,
    highlighted: bool,
) {
    paint_cover(painter, rect, texture);
    let dark = Color32::from_black_alpha(208);
    let edge = Color32::from_black_alpha(if highlighted { 36 } else { 68 });
    gradient_fill(painter, rect, [dark, edge, dark, edge]);
}

impl OverlayApp {
    pub(super) fn render_lobby(
        &mut self,
        ui: &mut Ui,
        l: ReferenceLayout,
        regions: &mut Vec<Rect>,
    ) {
        if self.mission_graph.is_some() {
            self.render_mission_graph(ui, l);
        } else {
            self.overview_navigation(ui, l, regions);
            match self.tab {
                Tab::Department if !self.overview => self.department_detail(ui, l, regions),
                Tab::Season if !self.overview => self.season_detail(ui, l, regions),
                _ => match self.tab {
                    Tab::Department => self.department_overview(ui, l, regions),
                    Tab::Season => self.season_overview(ui, l, regions),
                },
            }
        }
        self.lobby_actions(ui, l);
    }

    fn overview_navigation(&mut self, ui: &mut Ui, l: ReferenceLayout, regions: &mut Vec<Rect>) {
        let left = 127.0;
        let tab_width = 150.0;
        let step = 154.0;
        for (target, title, x) in [
            (Tab::Department, "분과 임무", left),
            (Tab::Season, "시즌 임무", left + step),
        ] {
            let rect = l.rect(x, NAV_Y, tab_width, NAV_HEIGHT);
            regions.push(rect);
            if tab(ui, rect, title, self.tab == target, l.font(17.0)).clicked() {
                self.select_tab(target);
            }
        }
    }

    pub(super) fn mission_tag(&self, tab: Tab, row: &Mission) -> (String, Color32) {
        if tab == Tab::Department {
            if row.quest_type == self.catalog.rules.main_type {
                return ("메인".into(), DEPARTMENT_MAIN_TAG);
            }
            return ("서브".into(), MUTED);
        }
        let title = self
            .season_groups
            .get(&row.quest_id)
            .and_then(|&index| self.catalog.data.season_menu[index].cn_title.as_deref());
        let label = self
            .catalog
            .rules
            .season_group_tag(title)
            .unwrap_or_else(|| {
                if row.quest_type == self.catalog.rules.fate_type {
                    "운명의 계약".into()
                } else {
                    "시즌 임무".into()
                }
            });
        (
            label,
            if row.quest_type == self.catalog.rules.fate_type {
                FATE_TAG
            } else if title == Some(self.catalog.rules.season_main.as_str()) {
                SEASON_MAIN_TAG
            } else {
                SEASON_TAG
            },
        )
    }

    pub(super) fn mission_groups(&self) -> Vec<(String, Vec<usize>)> {
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        for &index in &self.visible_rows {
            let quest = &self.missions()[index];
            let label = if self.tab == Tab::Season {
                self.season_groups.get(&quest.quest_id).map_or_else(
                    || {
                        if quest.quest_type == self.catalog.rules.fate_type {
                            "운명의 계약".into()
                        } else {
                            "기타 시즌 임무".into()
                        }
                    },
                    |&group| {
                        let row = &self.catalog.data.season_menu[group];
                        preferred(&row.ko_name, &row.cn_name, &row.id).into()
                    },
                )
            } else {
                let mut maps = quest
                    .objectives
                    .iter()
                    .flat_map(|goal| &goal.map_ids)
                    .filter_map(|id| self.catalog.maps.get(id))
                    .map(|name| {
                        self.catalog
                            .rules
                            .map_groups
                            .iter()
                            .find(|(prefix, _)| name.starts_with(prefix))
                            .map_or(name.as_str(), |(_, group)| group.as_str())
                    });
                maps.next()
                    .filter(|group| maps.all(|map| map == *group))
                    .unwrap_or("기타 임무")
                    .to_owned()
            };
            if let Some((_, rows)) = groups.iter_mut().find(|(name, _)| *name == label) {
                rows.push(index);
            } else {
                groups.push((label, vec![index]));
            }
        }
        for (_, rows) in &mut groups {
            if self.tab == Tab::Season && self.season_section == SeasonSection::Fate {
                rows.sort_by_key(|&index| {
                    let id = self.missions()[index].quest_id;
                    let column = self.catalog.mission_layout.get(&id).map_or(0, |p| p.column);
                    (column, id)
                });
                continue;
            }
            rows.sort_by_key(|&index| {
                let id = self.missions()[index].quest_id;
                let group = (self.tab == Tab::Season)
                    .then(|| self.season_groups.get(&id))
                    .flatten()
                    .map(|&index| &self.catalog.data.season_menu[index]);
                lobby_order(
                    id,
                    group.is_some_and(|g| g.group_type != 1),
                    self.season_positions
                        .get(&id)
                        .copied()
                        .unwrap_or(usize::MAX),
                    self.mission_open(id),
                    self.marked(id),
                )
            });
        }
        if self.tab == Tab::Department {
            let map_groups = &self.catalog.rules.map_groups;
            groups.sort_by_key(|(name, _)| {
                (
                    name == "기타 임무",
                    map_groups
                        .iter()
                        .position(|(_, group)| name == group)
                        .unwrap_or(map_groups.len()),
                )
            });
        } else {
            groups.sort_by_key(|(_, rows)| {
                self.season_groups
                    .get(&self.missions()[rows[0]].quest_id)
                    .map_or((u64::MAX, u64::MAX, u64::MAX), |&index| {
                        let group = &self.catalog.data.season_menu[index];
                        let stage = self.catalog.data.season_menu.iter().find(|row| {
                            row.kind == "stage" && Some(&row.id) == group.stage_id.as_ref()
                        });
                        (
                            stage.map_or(u64::MAX, |stage| stage.order),
                            group.group_type,
                            group.order,
                        )
                    })
            });
        }
        groups
    }

    pub(super) fn mission_objective_rows(
        &self,
        ui: &mut Ui,
        l: ReferenceLayout,
        tab: Tab,
        row: &Mission,
        map: Option<u64>,
    ) {
        let id = row.quest_id;
        let scope = (tab == Tab::Season).then_some(self.season_key.as_str());
        if !row.warnings.is_empty() {
            mission_warnings(ui, l, row, false);
            ui.add_space(l.size(10.0));
        }
        ui.separator();
        ui.add_space(l.size(12.0));
        objective_rows_with_checks(
            ui,
            l,
            row,
            self.progress.marked(scope, id),
            map,
            |goal| self.progress.objective_marked(scope, id, goal),
            false,
        );
    }
}
