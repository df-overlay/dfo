use super::*;

impl OverlayApp {
    pub(in crate::overlay) fn season_overview(
        &mut self,
        ui: &mut Ui,
        l: ReferenceLayout,
        regions: &mut Vec<Rect>,
    ) {
        let heading = l.rect(88.0, 152.0, 900.0, 68.0);
        regions.push(heading);
        let season = self
            .catalog
            .season_id
            .as_deref()
            .and_then(|id| self.catalog.season_title(id));
        let title = season.map_or_else(
            || "시즌 임무".into(),
            |season| format!("시즌 임무  {season}"),
        );
        ui.painter_at(heading).text(
            heading.left_top(),
            Align2::LEFT_TOP,
            title,
            l.font(42.0),
            TEXT,
        );
        if self.catalog.data.season_missions.is_empty() {
            let notice = l.rect(88.0, 270.0, 1744.0, 152.0);
            regions.push(notice);
            let painter = ui.painter_at(notice);
            painter.text(
                notice.left_top(),
                Align2::LEFT_TOP,
                "시즌 임무 번역 준비 중",
                l.font(29.0),
                ACCENT,
            );
            painter.text(
                notice.left_top() + vec2(0.0, l.size(54.0)),
                Align2::LEFT_TOP,
                "공식 한국어 번역이 준비되면 데이터 업데이트를 통해 표시됩니다.",
                l.font(20.0),
                MUTED,
            );
            return;
        }
        let stages: Vec<_> = self
            .catalog
            .data
            .season_menu
            .iter()
            .filter(|entry| entry.kind == "stage")
            .collect();
        let current = stages
            .iter()
            .rposition(|stage| self.unlocks.stage_open(&stage.id));
        let mut chosen = None;
        for (section, title, rect) in [
            (
                Some(SeasonSection::Operation),
                "작전 계획",
                l.rect(88.0, 240.0, 600.0, 712.0),
            ),
            (None, "수집 임무", l.rect(704.0, 240.0, 600.0, 352.0)),
            (
                Some(SeasonSection::Fate),
                "운명의 계약",
                l.rect(704.0, 600.0, 600.0, 352.0),
            ),
        ] {
            regions.push(rect);
            let response = section.map(|section| {
                ui.interact(
                    rect,
                    ui.scope_id().with(("season-card", section as u8)),
                    Sense::click(),
                )
            });
            let painter = ui.painter_at(rect);
            let background = match section {
                Some(section) => section.background(ui.ctx()),
                None => crate::art::lobby_texture(
                    ui.ctx(),
                    "season-collection",
                    include_bytes!("../../../assets/season/collection.png"),
                ),
            };
            painter.image(
                background.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            let operation = section == Some(SeasonSection::Operation);
            let caption_height = if operation { 114.0 } else { 62.0 };
            let caption = Rect::from_min_size(rect.min, vec2(rect.width(), l.size(caption_height)));
            let shade = Color32::from_black_alpha(176);
            painter.rect_filled(caption, 0.0, shade);
            let fade = Rect::from_min_size(
                caption.left_bottom(),
                vec2(rect.width(), l.size(if operation { 136.0 } else { 56.0 })),
            );
            vertical_fade(&painter, fade, shade, Color32::TRANSPARENT);
            border(
                &painter,
                rect,
                response.as_ref().is_some_and(Response::hovered),
            );
            let header = rect.left_top() + vec2(l.size(22.0), l.size(20.0));
            painter.text(header, Align2::LEFT_TOP, title, l.font(27.0), TEXT);
            if operation && let Some(index) = current {
                let stage = stages[index];
                let number = format!("{}단계", index + 1);
                let name = preferred(&stage.ko_name, &stage.cn_name, &number);
                painter.text(
                    header + vec2(0.0, l.size(45.0)),
                    Align2::LEFT_TOP,
                    name,
                    l.font(19.0),
                    TEXT,
                );

                let rail = header + vec2(0.0, l.size(73.0));
                let step = l.size((228.0 / stages.len() as f32).min(57.0));
                for (i, entry) in stages.iter().enumerate() {
                    let open = self.unlocks.stage_open(&entry.id);
                    let active = i == index;
                    let start = rail + vec2(i as f32 * step, 0.0);
                    let segment =
                        Rect::from_min_size(start, vec2(step - l.size(3.0), l.size(22.0)));
                    let tip = l.size(7.0);
                    let fill = if active {
                        Color32::from_rgb(175, 192, 198)
                    } else if open {
                        SELECTED
                    } else {
                        Color32::from_rgba_unmultiplied(15, 23, 28, 215)
                    };
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            segment.left_top(),
                            segment.right_top() - vec2(tip, 0.0),
                            segment.right_center(),
                            segment.right_bottom() - vec2(tip, 0.0),
                            segment.left_bottom(),
                        ],
                        fill,
                        Stroke::NONE,
                    ));
                    let center = segment.center() - vec2(tip * 0.35, 0.0);
                    if open {
                        let text = if active {
                            Color32::from_rgb(16, 27, 33)
                        } else {
                            TEXT
                        };
                        painter.text(
                            center,
                            Align2::CENTER_CENTER,
                            format!("{:02}", i + 1),
                            l.font(15.0),
                            text,
                        );
                    } else {
                        MissionIcon::Lock.paint(&painter, center, l.size(17.0), MUTED);
                    }
                }

                let progress = self.unlocks.stage_progress(&self.catalog, &stage.id);
                let heading = if index + 1 < stages.len() {
                    "다음 단계 해금 조건"
                } else {
                    "마지막 단계 진행도"
                };
                painter.text(
                    header + vec2(0.0, l.size(124.0)),
                    Align2::LEFT_TOP,
                    heading,
                    l.font(18.0),
                    TEXT,
                );
                for (row, label, icon, count) in [
                    (
                        0,
                        "메인 임무",
                        MissionIcon::Diamond,
                        format!("{}/{}", progress.main_done, progress.main_total),
                    ),
                    (1, "별", MissionIcon::Star, progress.star_label()),
                ] {
                    let origin = header + vec2(0.0, l.size(161.0 + row as f32 * 30.0));
                    painter.text(origin, Align2::LEFT_CENTER, label, l.font(16.0), MUTED);
                    season_count(
                        &painter,
                        origin + vec2(l.size(109.0), 0.0),
                        l,
                        icon,
                        &count,
                        TEXT,
                    );
                }
            }
            if response.is_some_and(|response| response.clicked()) {
                chosen = section;
            }
        }
        if let Some(section) = chosen {
            self.season_section = section;
            self.stage = current
                .filter(|_| section == SeasonSection::Operation)
                .map(|index| stages[index].id.clone());
            self.overview = false;
            self.reset_mission_list();
        }
    }

    pub(in crate::overlay) fn season_detail(
        &mut self,
        ui: &mut Ui,
        l: ReferenceLayout,
        regions: &mut Vec<Rect>,
    ) {
        let has_rail = self.season_section == SeasonSection::Operation;
        let mut stage = None;
        if has_rail {
            let rows: Vec<_> = self
                .catalog
                .data
                .season_menu
                .iter()
                .filter(|entry| entry.kind == "stage")
                .collect();
            let height =
                (827.0 - (rows.len().saturating_sub(1) as f32 * 6.0)) / rows.len().max(1) as f32;
            for (index, entry) in rows.into_iter().enumerate() {
                let rect = l.rect(88.0, 154.0 + (height + 6.0) * index as f32, 82.0, height);
                regions.push(rect);
                let active = self.stage.as_ref() == Some(&entry.id);
                let open = self.unlocks.stage_open(&entry.id);
                let sense = if open { Sense::click() } else { Sense::hover() };
                let response = ui.interact(rect, ui.scope_id().with(("stage", &entry.id)), sense);
                let painter = ui.painter_at(rect);
                let foreground = if active {
                    Color32::from_rgb(24, 41, 48)
                } else {
                    MUTED
                };
                painter.rect_filled(
                    rect,
                    0.0,
                    if active {
                        Color32::from_rgb(188, 207, 210)
                    } else if open && response.hovered() {
                        SELECTED
                    } else {
                        ROW
                    },
                );
                border(&painter, rect, active);
                let center = rect.center() - vec2(0.0, l.size(if open { 27.0 } else { 15.0 }));
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    format!("{:02}", index + 1),
                    l.font(29.0),
                    foreground,
                );
                if open {
                    let progress = self.unlocks.stage_progress(&self.catalog, &entry.id);
                    let divider = rect.shrink2(vec2(l.size(13.0), 0.0));
                    painter.hline(
                        divider.x_range(),
                        center.y + l.size(22.0),
                        Stroke::new(1.0_f32, foreground),
                    );
                    season_count(
                        &painter,
                        center + vec2(-l.size(22.0), l.size(40.0)),
                        l,
                        MissionIcon::Diamond,
                        &format!("{}/{}", progress.main_done, progress.main_total),
                        foreground,
                    );
                    season_count(
                        &painter,
                        center + vec2(-l.size(22.0), l.size(60.0)),
                        l,
                        MissionIcon::Star,
                        &progress.star_label(),
                        foreground,
                    );
                    if active {
                        chevron(
                            &painter,
                            rect.center_bottom() - vec2(0.0, l.size(14.0)),
                            false,
                            l.size(9.0),
                            foreground,
                        );
                    }
                } else {
                    MissionIcon::Lock.paint(
                        &painter,
                        center + vec2(0.0, l.size(37.0)),
                        l.size(36.0),
                        MUTED,
                    );
                }
                if open && response.clicked() {
                    stage = Some(entry.id.clone());
                }
            }
        }
        if let Some(stage) = stage {
            self.stage = Some(stage);
            self.reset_mission_list();
        }
        let x = if has_rail { 201.0 } else { 88.0 };
        area(
            ui,
            l.rect(x, 154.0, MISSION_LIST_WIDTH, 763.0),
            "season-list",
            regions,
            |ui| self.mission_list(ui, l),
        );
        self.all_missions(ui, l.rect(x, 946.0, 442.0, 35.0), l, regions);
        self.mission_detail(ui, l, regions, true);
    }
}
