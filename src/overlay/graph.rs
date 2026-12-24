mod layout;

use super::*;
use crate::art::MissionIcon;
use egui::{Align2, Pos2, Sense, StrokeKind, Vec2};

const NODE_SIZE: Vec2 = vec2(238.0, 70.0);
const LOCKED_NODE_SIZE: Vec2 = vec2(50.0, 50.0);
const GROUP_SIZE: Vec2 = vec2(300.0, 95.0);
const COLUMN_GAP: f32 = 56.0;
const GROUP_GAP: f32 = 68.0;
const GROUP_ROW_STEP: f32 = 126.0;
const MAIN_ROW_GAP: f32 = 32.0;
const ROW_STEP: f32 = 114.0;
const MARGIN: f32 = 18.0;
const LEGEND_HEIGHT: f32 = 39.0;
const CANVAS: Color32 = Color32::from_rgb(18, 29, 36);
const LINK: Color32 = Color32::from_rgb(112, 130, 140);

struct Drag {
    start: Pos2,
    initial_pan: Vec2,
    moved: bool,
}

struct Node {
    row: usize,
    position: Pos2,
    state: NodeState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeState {
    Open,
    Locked,
    CompactLock,
}

impl Node {
    fn size(&self) -> Vec2 {
        if self.state == NodeState::CompactLock {
            LOCKED_NODE_SIZE
        } else {
            NODE_SIZE
        }
    }
}

struct Group {
    title: String,
    badge: Option<(String, Color32)>,
    count: Option<(MissionIcon, u64)>,
    first: usize,
    top: f32,
}

impl Group {
    fn is_main(&self) -> bool {
        matches!(self.count, Some((MissionIcon::Diamond, _)))
    }
}

pub(super) struct MissionGraph {
    title: String,
    stage: Option<String>,
    nodes: Vec<Node>,
    edges: Vec<(usize, usize)>,
    groups: Vec<Group>,
    extent: Vec2,
    pan: Option<Vec2>,
    drag: Option<Drag>,
}

pub(super) struct GraphBookmark {
    stage: Option<String>,
    pan: Option<Vec2>,
}

fn canvas_input(
    events: &[egui::Event],
    canvas: Rect,
    scale: f32,
    max_pan: Vec2,
    pan: &mut Vec2,
    drag: &mut Option<Drag>,
) -> Option<Pos2> {
    let mut click = None;
    for event in events {
        match *event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } if canvas.contains(pos) => {
                *drag = Some(Drag {
                    start: pos,
                    initial_pan: *pan,
                    moved: false,
                });
            }
            egui::Event::PointerMoved(pos) => {
                if let Some(active) = drag {
                    active.pan_to(pos, scale, max_pan, pan);
                }
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => {
                if let Some(mut active) = drag.take() {
                    active.pan_to(pos, scale, max_pan, pan);
                    if !active.moved && canvas.contains(pos) {
                        click = Some(pos);
                    }
                }
            }
            egui::Event::PointerGone => {
                *drag = None;
            }
            _ => {}
        }
    }
    click
}

impl Drag {
    fn pan_to(&mut self, position: Pos2, scale: f32, max_pan: Vec2, pan: &mut Vec2) {
        let movement = position - self.start;
        self.moved |= movement.length_sq() > 25.0;
        if self.moved {
            *pan = (self.initial_pan - movement / scale).clamp(Vec2::ZERO, max_pan);
        }
    }
}

impl OverlayApp {
    pub(super) fn open_mission_graph(&mut self) {
        let stage = if self.tab == Tab::Season {
            self.stage.clone()
        } else {
            None
        };
        self.open_graph_at(stage);
    }

    pub(super) fn refresh_mission_graph(&mut self) {
        if let Some(graph) = self.mission_graph.take() {
            let pan = graph.pan;
            self.open_graph_at(graph.stage);
            if let Some(graph) = &mut self.mission_graph {
                graph.pan = pan;
            }
        }
    }

    pub(super) fn suspend_mission_graph(&mut self) {
        if let Some(graph) = self.mission_graph.take() {
            self.suspended_graph = self.remember_mission_screen.then_some(GraphBookmark {
                stage: graph.stage,
                pan: graph.pan,
            });
        }
    }

    pub(super) fn restore_mission_graph(&mut self) {
        if let Some(bookmark) = self.suspended_graph.take() {
            self.open_graph_at(bookmark.stage);
            if let Some(graph) = &mut self.mission_graph {
                graph.pan = bookmark.pan;
            }
        }
        if let Some(graph) = &mut self.mission_graph {
            graph.drag = None;
        }
    }

    fn open_graph_at(&mut self, stage: Option<String>) {
        if self.tab == Tab::Season
            && self.season_section == SeasonSection::Operation
            && self.stage != stage
        {
            self.stage = stage.clone();
            self.filter();
        }
        let title = if self.tab == Tab::Department {
            self.catalog
                .data
                .department_lines
                .iter()
                .find(|line| Some(line.line_id) == self.department)
                .map(|line| {
                    preferred(
                        &line.ko_name,
                        &line.cn_name,
                        self.catalog.rules.department_name(line.merchant_id),
                    )
                })
                .unwrap_or("분과 임무")
        } else {
            match self.season_section {
                SeasonSection::Operation => self
                    .catalog
                    .data
                    .season_menu
                    .iter()
                    .find(|entry| stage.as_ref() == Some(&entry.id))
                    .map(|entry| preferred(&entry.ko_name, &entry.cn_name, "시즌 임무"))
                    .unwrap_or("시즌 임무"),
                SeasonSection::Fate => "운명의 계약",
            }
        };
        let rows: Vec<_> = self
            .visible_rows
            .iter()
            .copied()
            .filter(|&index| {
                self.tab == Tab::Department
                    || stage.as_ref().is_none_or(|id| {
                        self.unlocks.stage_open(id)
                            && self
                                .season_groups
                                .get(&self.missions()[index].quest_id)
                                .is_some_and(|&group| {
                                    self.catalog.data.season_menu[group].stage_id.as_ref()
                                        == Some(id)
                                })
                    })
            })
            .collect();
        let mut graph =
            MissionGraph::new(title.into(), stage, self.missions(), &rows, &self.catalog);
        if self.tab == Tab::Department {
            graph.layout_department(self.missions(), self.catalog.rules.main_type, |id| {
                self.mission_open(id)
            });
        } else {
            graph.layout_season(self);
        }
        graph.finish_layout();
        self.mission_graph = Some(graph);
    }

    pub(super) fn render_mission_graph(&mut self, ui: &mut Ui, l: ReferenceLayout) {
        let Some(mut graph) = self.mission_graph.take() else {
            return;
        };
        let bounds = l.rect(88.0, 154.0, 1744.0, 826.0);
        let has_legend = self.tab == Tab::Department || graph.stage.is_some();
        let legend_height = if has_legend {
            l.size(LEGEND_HEIGHT)
        } else {
            0.0
        };
        let canvas = Rect::from_min_max(bounds.min, bounds.max - vec2(0.0, legend_height));
        ui.interact(
            canvas,
            ui.scope_id().with("mission-graph"),
            Sense::click_and_drag(),
        );
        let viewport = canvas.size() / l.scale;
        let max_pan = (graph.extent - viewport).max(Vec2::ZERO);
        let pan = graph.pan.get_or_insert_with(|| {
            let Some(node) = graph
                .nodes
                .iter()
                .find(|node| node.state == NodeState::Open && Some(node.row) == self.selected)
                .or_else(|| {
                    graph
                        .nodes
                        .iter()
                        .find(|node| node.state == NodeState::Open)
                })
            else {
                return Vec2::ZERO;
            };
            let end = node.position.to_vec2() + node.size() + Vec2::splat(MARGIN);
            vec2(
                if end.x > viewport.x {
                    node.position.x - viewport.x * 0.32
                } else {
                    0.0
                },
                if end.y > viewport.y {
                    node.position.y - viewport.y * 0.48
                } else {
                    0.0
                },
            )
        });
        *pan = pan.clamp(Vec2::ZERO, max_pan);
        let clicked_at = ui.input(|input| {
            canvas_input(
                &input.events,
                canvas,
                l.scale,
                max_pan,
                pan,
                &mut graph.drag,
            )
        });
        let padding = if self.tab == Tab::Department {
            ((viewport.y - graph.extent.y) * 0.5).max(0.0)
        } else {
            0.0
        };
        let origin = canvas.min + (vec2(0.0, padding) - *pan) * l.scale;
        let to_screen = |point: Pos2| origin + point.to_vec2() * l.scale;
        let pointer = ui
            .input(|input| input.pointer.hover_pos())
            .filter(|&point| canvas.contains(point));
        let frame = ui.painter_at(bounds);
        frame.rect_filled(bounds, 0.0, CANVAS);
        frame.rect_stroke(bounds, 0.0, Stroke::new(1.0_f32, EDGE), StrokeKind::Inside);
        if has_legend {
            self.graph_legend(
                &frame,
                pos2(
                    bounds.left() + l.size(MARGIN),
                    (bounds.bottom() + canvas.bottom()) * 0.5,
                ),
                l,
                &graph,
            );
        }
        let painter = ui.painter_at(canvas);

        let stages_visible = self.tab == Tab::Season && graph.stage.is_some();
        let title = l.rect(88.0, if stages_visible { 37.0 } else { 81.0 }, 1400.0, 50.0);
        ui.painter_at(title).text(
            title.left_center(),
            Align2::LEFT_CENTER,
            format!("전체 임무  /  {}", graph.title),
            l.font(29.0),
            TEXT,
        );

        if stages_visible && let Some(stage) = self.graph_stage_tabs(ui, l, graph.stage.as_deref())
        {
            self.open_graph_at(Some(stage));
            return;
        }

        if graph.nodes.is_empty() {
            let message = if graph
                .stage
                .as_deref()
                .is_some_and(|stage| !self.unlocks.stage_open(stage))
            {
                "이전 단계의 메인 임무와 필요 별을 완료하면 열립니다."
            } else {
                "표시할 임무가 없습니다"
            };
            painter.text(
                canvas.center(),
                Align2::CENTER_CENTER,
                message,
                l.font(20.0),
                MUTED,
            );
        }
        let node_rect = |node: usize| {
            let node = &graph.nodes[node];
            Rect::from_min_size(to_screen(node.position), node.size() * l.scale)
        };
        for &(from, to) in &graph.edges {
            let from = node_rect(from);
            let to = node_rect(to);
            if from.union(to).expand(l.size(24.0)).intersects(canvas) {
                connect(&painter, from, to, l);
            }
        }
        for (index, group) in graph.groups.iter().enumerate() {
            let first = node_rect(group.first);
            let rect =
                Rect::from_min_size(to_screen(pos2(MARGIN, group.top)), GROUP_SIZE * l.scale);
            if rect.union(first).intersects(canvas) {
                connect(&painter, rect, first, l);
            }
            if !rect.intersects(canvas) {
                continue;
            }
            painter.rect_filled(rect, 0.0, ROW);
            painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, EDGE), StrokeKind::Inside);
            let mut label = rect.shrink2(vec2(l.size(18.0), l.size(13.0)));
            if let Some((badge, color)) = &group.badge {
                let text = painter.layout_no_wrap(badge.clone(), l.font(14.0), Color32::BLACK);
                let badge =
                    Rect::from_min_size(label.min, text.size() + vec2(l.size(8.0), l.size(2.0)));
                painter.rect_filled(badge, 0.0, *color);
                painter.galley(
                    badge.min + vec2(l.size(4.0), l.size(1.0)),
                    text,
                    Color32::BLACK,
                );
                label.min.y = badge.bottom() + l.size(5.0);
            }
            if let Some((icon, quantity)) = group.count {
                missions::season_count(
                    &painter,
                    label.left_bottom() - vec2(0.0, l.size(7.0)),
                    l,
                    icon,
                    &format!("×{quantity}"),
                    MUTED,
                );
                label.max.y -= l.size(19.0);
            }
            wrapped_label(
                &painter,
                label,
                &group.title,
                l.font(20.0),
                TEXT,
                if group.badge.is_some() { 1 } else { 2 },
            );
            if group.is_main() && index + 1 < graph.groups.len() {
                painter.hline(
                    rect.x_range(),
                    rect.bottom() + l.size(32.0),
                    Stroke::new(1.0_f32, LINK),
                );
            }
        }

        let mut chosen = None;
        for (index, node) in graph.nodes.iter().enumerate() {
            let rect = node_rect(index);
            if !rect.intersects(canvas) {
                continue;
            }
            if node.state == NodeState::CompactLock {
                painter.rect(
                    rect,
                    0.0,
                    ROW,
                    Stroke::new(1.0_f32, EDGE),
                    StrokeKind::Inside,
                );
                MissionIcon::Lock.paint(&painter, rect.center(), l.size(36.0), MUTED);
                continue;
            }
            let mission = &self.missions()[node.row];
            let name = preferred(&mission.ko_name, &mission.cn_name, "임무");
            let hover = pointer.is_some_and(|point| rect.contains(point));
            let selected = self.selected == Some(node.row);
            let (_, color) = self.mission_tag(self.tab, mission);
            let available = self.mission_open(mission.quest_id);
            let edge = if hover || selected { color } else { EDGE };
            let marker = if !available && !hover && !selected {
                color.gamma_multiply(0.65)
            } else {
                color
            };
            painter.rect_filled(
                rect,
                0.0,
                if hover || selected {
                    missions::SELECTED
                } else {
                    ROW
                },
            );
            painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
            painter.rect_filled(
                Rect::from_min_size(rect.min, vec2(l.size(3.0), rect.height())),
                0.0,
                marker,
            );
            let status = Rect::from_center_size(
                rect.left_center() + vec2(l.size(36.0), 0.0),
                Vec2::splat(l.size(44.0)),
            );
            painter.rect(
                status,
                0.0,
                CANVAS,
                Stroke::new(1.0_f32, EDGE),
                StrokeKind::Inside,
            );
            let checked = available.then(|| self.marked(mission.quest_id));
            missions::mission_status_icon(&painter, status.shrink(l.size(6.0)), checked, MUTED);
            let title = Rect::from_min_max(
                pos2(status.right() + l.size(11.0), rect.top()),
                rect.right_bottom() - vec2(l.size(11.0), 0.0),
            );
            let foreground = if !available && !hover && !selected {
                MUTED
            } else {
                TEXT
            };
            let chinese = mission.cn_name.trim();
            let show_chinese = !chinese.is_empty() && chinese != name.trim();
            let korean = painter.layout_job(graph_title_line(
                name,
                l.font(18.0),
                foreground,
                title.width(),
            ));
            let chinese = show_chinese.then(|| {
                painter.layout_job(graph_title_line(
                    chinese,
                    FontId::new(l.size(18.0 * 0.8), egui::FontFamily::Name("Chinese".into())),
                    Color32::from_gray(170),
                    title.width(),
                ))
            });
            let gap = if chinese.is_some() { l.size(3.0) } else { 0.0 };
            let height = korean.size().y + chinese.as_ref().map_or(0.0, |text| text.size().y) + gap;
            let origin = pos2(title.left(), title.center().y - height / 2.0);
            let chinese_origin = origin + vec2(0.0, korean.size().y + gap);
            let painter = painter.with_clip_rect(title);
            painter.galley(origin, korean, foreground);
            if let Some(chinese) = chinese {
                painter.galley(chinese_origin, chinese, Color32::from_gray(170));
            }
            if clicked_at.is_some_and(|point| rect.contains(point) && !status.contains(point)) {
                chosen = Some(node.row);
            }
        }
        if let Some(index) = chosen {
            self.focus_mission(index);
        } else {
            self.mission_graph = Some(graph);
        }
    }

    fn graph_legend(
        &self,
        painter: &egui::Painter,
        mut point: Pos2,
        l: ReferenceLayout,
        graph: &MissionGraph,
    ) {
        let categories = if self.tab == Tab::Department {
            [("메인", missions::DEPARTMENT_MAIN_TAG), ("서브", MUTED)]
        } else {
            if let Some(stage) = graph.stage.as_deref() {
                let total: u64 = graph
                    .groups
                    .iter()
                    .filter_map(|group| match group.count {
                        Some((MissionIcon::Star, count)) => Some(count),
                        _ => None,
                    })
                    .sum();
                if total > 0 {
                    let stars = self.unlocks.stage_progress(&self.catalog, stage).stars;
                    MissionIcon::Star.paint(
                        painter,
                        point + vec2(l.size(9.0), 0.0),
                        l.size(20.0),
                        MUTED,
                    );
                    let label = painter.text(
                        point + vec2(l.size(24.0), 0.0),
                        Align2::LEFT_CENTER,
                        "총 별",
                        l.font(16.0),
                        MUTED,
                    );
                    let count = painter.text(
                        label.right_center() + vec2(l.size(7.0), 0.0),
                        Align2::LEFT_CENTER,
                        format!("{stars}/{total}"),
                        l.font(17.0),
                        missions::GOLD,
                    );
                    point.x = count.right() + l.size(25.0);
                }
            }
            [
                ("시즌 메인", missions::SEASON_MAIN_TAG),
                ("시즌 서브", missions::SEASON_TAG),
            ]
        };
        for (text, color) in categories {
            let marker =
                Rect::from_center_size(point + vec2(l.size(5.0), 0.0), Vec2::splat(l.size(10.0)));
            painter.rect_filled(marker, 0.0, color);
            let label = painter.text(
                point + vec2(l.size(16.0), 0.0),
                Align2::LEFT_CENTER,
                text,
                l.font(15.0),
                MUTED,
            );
            point.x = label.right() + l.size(17.0);
        }
    }

    fn graph_stage_tabs(
        &self,
        ui: &mut Ui,
        l: ReferenceLayout,
        selected: Option<&str>,
    ) -> Option<String> {
        let stages: Vec<_> = self
            .catalog
            .data
            .season_menu
            .iter()
            .filter(|entry| entry.kind == "stage")
            .collect();
        let step = (1310.0 / stages.len().max(1) as f32).min(315.0);
        for (index, entry) in stages.into_iter().enumerate() {
            let rect = l.rect(88.0 + index as f32 * step, 98.0, step - 8.0, 37.0);
            let open = self.unlocks.stage_open(&entry.id);
            let active = selected == Some(&entry.id);
            let sense = if open { Sense::click() } else { Sense::hover() };
            let response = ui.interact(rect, ui.scope_id().with(("graph-stage", &entry.id)), sense);
            let painter = ui.painter_at(rect);
            painter.rect_filled(
                rect,
                0.0,
                if active || response.hovered() && open {
                    missions::SELECTED
                } else {
                    ROW
                },
            );
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0_f32, if active { ACCENT } else { EDGE }),
                StrokeKind::Inside,
            );
            let color = if open { TEXT } else { MUTED };
            let start = rect.left_center() + vec2(l.size(13.0), 0.0);
            painter.text(
                start,
                Align2::LEFT_CENTER,
                format!("{:02}", index + 1),
                l.font(16.0),
                color,
            );
            if open {
                let progress = self.unlocks.stage_progress(&self.catalog, &entry.id);
                missions::season_count(
                    &painter,
                    start + vec2(l.size(36.0), 0.0),
                    l,
                    MissionIcon::Diamond,
                    &format!("{}/{}", progress.main_done, progress.main_total),
                    color,
                );
                missions::season_count(
                    &painter,
                    start + vec2(l.size(105.0), 0.0),
                    l,
                    MissionIcon::Star,
                    &progress.star_label(),
                    color,
                );
            } else {
                MissionIcon::Lock.paint(
                    &painter,
                    rect.right_center() - vec2(l.size(18.0), 0.0),
                    l.size(33.0),
                    color,
                );
            }
            if open && response.clicked() {
                return Some(entry.id.clone());
            }
        }
        None
    }
}

fn connect(painter: &egui::Painter, from: Rect, to: Rect, l: ReferenceLayout) {
    let inset = vec2(l.size(6.0), 0.0);
    let start = from.right_center() + inset;
    let end = to.left_center() - inset;
    let stroke = Stroke::new(1.0_f32, LINK);
    let path = if start.x < end.x {
        let mid = (start.x + end.x) * 0.5;
        vec![start, pos2(mid, start.y), pos2(mid, end.y), end]
    } else {
        let gap = l.size(16.0);
        let route = to.top() - gap;
        vec![
            start,
            pos2(start.x + gap, start.y),
            pos2(start.x + gap, route),
            pos2(end.x - gap, route),
            pos2(end.x - gap, end.y),
            end,
        ]
    };
    painter.add(egui::Shape::line(path, stroke));
}

fn graph_title_line(text: &str, font: FontId, color: Color32, width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple(text.into(), font, color, width);
    job.wrap.max_rows = 1;
    job
}

pub(super) fn wrapped_label(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    rows: usize,
) {
    let mut layout = egui::text::LayoutJob::simple(text.into(), font, color, rect.width());
    layout.wrap.max_rows = rows;
    let galley = painter.layout_job(layout);
    painter.with_clip_rect(rect).galley(rect.min, galley, color);
}
