use super::*;

impl OverlayApp {
    pub(in crate::overlay) fn mission_detail(
        &mut self,
        ui: &mut Ui,
        l: ReferenceLayout,
        regions: &mut Vec<Rect>,
        season: bool,
    ) {
        let start: f32 = if season { 687.0 } else { 610.0 };
        let width = if season { 1131.0 } else { 871.0 };
        let Some(index) = self.selected else {
            ui.painter().text(
                l.rect(start, 166.0, width, 28.0).left_center(),
                Align2::LEFT_CENTER,
                "표시할 임무가 없습니다",
                l.font(18.0),
                MUTED,
            );
            return;
        };
        let row = &self.missions()[index];
        let (tag, color) = self.mission_tag(self.tab, row);
        let name = preferred(&row.ko_name, &row.cn_name, "임무");
        let description = preferred(&row.ko_description, &row.cn_description, "");
        let header = l.rect(start - 8.0, 154.0, 1840.0 - start, 96.0);
        regions.push(header);
        let painter = ui.painter_at(header);
        let top = l.rect(start, 154.0, 1832.0 - start, 0.0);
        painter.hline(top.x_range(), top.top(), Stroke::new(1.0_f32, EDGE));
        let divider_y = if season { 240.0 } else { 246.0 };
        let divider = l.rect(start, divider_y, width, 0.0);
        painter.hline(divider.x_range(), divider.top(), Stroke::new(1.0_f32, EDGE));
        let emblem = l.rect(start - 8.0, if season { 166.0 } else { 173.0 }, 72.0, 61.0);
        crate::art::mission_emblem(&painter, emblem);
        let title_x = start + 75.0;
        let title_y = if season { 193.0 } else { 200.0 };
        paint_tag(
            &painter,
            l.rect(title_x, title_y - 24.0, 0.0, 0.0).min,
            &tag,
            color,
            l,
        );
        let fate = self.tab == Tab::Season && row.quest_type == self.catalog.rules.fate_type;
        let accepted = fate && self.progress.accepted_fate(&self.season_key) == Some(row.quest_id);
        let title = l.rect(
            title_x,
            title_y,
            start + width - title_x - if accepted { 180.0 } else { 0.0 },
            39.0,
        );
        let job = mission_title_job(name, &row.cn_name, l.font(27.0), TEXT, title.width(), 1);
        let text = painter.layout_job(job);
        painter.with_clip_rect(title).galley(title.min, text, TEXT);

        let content_top = divider_y + 12.0;
        let scope = season.then_some(self.season_key.as_str());
        let changed = self.progress.conditions_changed(scope, row);
        let mut confirm = false;
        let panel = l.rect(start, content_top, width, 842.0 - content_top);
        area(ui, panel, "mission-detail", regions, |ui| {
            mission_scrollbar(ui, l);
            ScrollArea::vertical()
                .id_salt(row.quest_id)
                .max_height(panel.height())
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = l.size(3.0);
                    if changed {
                        ui.label(
                            RichText::new("목표 조건이 변경되었습니다. 기존 진행도를 확인하세요.")
                                .font(l.font(16.0))
                                .color(GOLD),
                        );
                        confirm = ui.button("기존 기록 유지").clicked();
                        ui.add_space(l.size(8.0));
                    }
                    if self.progress_error {
                        ui.label(
                            RichText::new("임무 진행도를 저장하지 못했습니다.")
                                .font(l.font(15.0))
                                .color(GOLD),
                        );
                    }
                    if !description.is_empty() {
                        let font = if row.ko_description.is_empty() {
                            FontId::new(l.size(16.0), egui::FontFamily::Name("Chinese".into()))
                        } else {
                            l.font(16.0)
                        };
                        ui.add(
                            egui::Label::new(mission_description(
                                description,
                                &self.catalog.rules.description_headings,
                                font,
                            ))
                            .wrap(),
                        );
                        ui.add_space(l.size(16.0));
                    }
                    self.mission_objective_rows(ui, l, self.tab, row, None);
                });
        });
        let rewards: Vec<_> = self
            .catalog
            .data
            .current_mission_rewards
            .iter()
            .filter(|reward| reward.quest_id == row.quest_id)
            .filter_map(|reward| {
                let name = preferred(&reward.ko_item_name, &reward.cn_item_name, "");
                let name = if reward.base_item_id.is_some() {
                    name.strip_suffix(" 프리셋").unwrap_or(name)
                } else {
                    name
                };
                (!name.is_empty()).then_some((name, reward.count))
            })
            .collect();
        if !rewards.is_empty() {
            area(
                ui,
                l.rect(start, 860.0, 871.0, 121.0),
                "mission-rewards",
                regions,
                |ui| {
                    ui.label(
                        RichText::new(if season {
                            "작전 보상"
                        } else {
                            "임무 보상"
                        })
                        .size(l.size(18.0))
                        .color(MUTED),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for (name, count) in rewards {
                            let text = if count == 1 {
                                name.to_owned()
                            } else {
                                format!("{name}  ×{count}")
                            };
                            Frame::new()
                                .fill(ROW)
                                .inner_margin(l.size(9.0))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(text).size(l.size(15.0)))
                                            .wrap(),
                                    );
                                });
                        }
                    });
                },
            );
        }
        let id = row.quest_id;
        if confirm {
            let row = if season {
                &self.catalog.data.season_missions[index]
            } else {
                &self.catalog.data.department_missions[index]
            };
            let result = self.progress.confirm_conditions(scope, row);
            self.record_progress(result);
        }
        let complete = self.marked(id);
        if accepted && !complete {
            let cancel = l.rect(start + width - 160.0, 169.0, 160.0, 32.0);
            regions.push(cancel);
            if mission_footer(ui, cancel, "수락 해제", l.font(16.0), true).clicked() {
                self.set_fate_accepted(id, false);
                ui.ctx().request_repaint();
            }
        }
        if self.mission_open(id) {
            let status = l.rect(1534.0, 923.0, 298.0, 58.0);
            regions.push(status);
            if fate && !complete && !accepted {
                if mission_footer(ui, status, "수락", l.font(21.0), false).clicked() {
                    self.set_fate_accepted(id, true);
                    ui.ctx().request_repaint();
                }
            } else {
                let title = if complete { "완료 해제" } else { "완료" };
                if mission_footer(ui, status, title, l.font(21.0), complete).clicked() {
                    self.set_marked(id, !complete);
                }
            }
        }
    }
}
