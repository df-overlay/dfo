use super::*;

impl OverlayApp {
    pub(in crate::overlay) fn all_missions(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        l: ReferenceLayout,
        regions: &mut Vec<Rect>,
    ) {
        regions.push(rect);
        if mission_footer(ui, rect, "전체 임무", l.font(17.0), false).clicked() {
            self.open_mission_graph();
        }
    }

    pub(in crate::overlay) fn mission_list(&mut self, ui: &mut Ui, l: ReferenceLayout) {
        mission_list_scrollbar(ui, l);
        let groups = self.mission_groups();
        let gap = l.size(if self.tab == Tab::Season { 12.0 } else { 6.0 });
        let id = (
            "mission-list",
            self.tab as u8,
            self.department,
            self.stage.as_deref(),
            self.season_section as u8,
        );
        ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = gap;
                for (name, rows) in groups {
                    if self.tab == Tab::Department
                        && !rows.iter().any(|&index| {
                            self.unlocks
                                .prerequisites_met(&self.catalog, self.missions()[index].quest_id)
                        })
                    {
                        continue;
                    }
                    if self.tab == Tab::Season
                        && let Some(&group) =
                            self.season_groups.get(&self.missions()[rows[0]].quest_id)
                        && !self.catalog.data.season_menu[group].show_before_unlock
                        && !self.unlocks.season_open(&self.catalog, Some(group))
                    {
                        continue;
                    }
                    ui.scope_builder(UiBuilder::new().id_salt(("mission-group", &name)), |ui| {
                        self.mission_group(ui, l, &name, &rows);
                    });
                }
            });
    }

    pub(in crate::overlay) fn mission_group(
        &mut self,
        ui: &mut Ui,
        l: ReferenceLayout,
        name: &str,
        rows: &[usize],
    ) {
        ui.spacing_mut().item_spacing.y = l.size(1.0);
        let season = self.tab == Tab::Season;
        let mut expanded = self.expanded_groups.contains(name);
        let width = ui.available_width().min(l.size(442.0));
        let height = 94.0;
        let (rect, response) = ui.allocate_exact_size(vec2(width, l.size(height)), Sense::click());
        if response.clicked() {
            expanded = !expanded;
            if expanded {
                self.expanded_groups.insert(name.to_owned());
                if let Some(index) = rows
                    .iter()
                    .copied()
                    .filter(|&index| self.mission_open(self.missions()[index].quest_id))
                    .min_by_key(|&index| self.marked(self.missions()[index].quest_id))
                {
                    self.selected = Some(index);
                }
            } else {
                self.expanded_groups.remove(name);
            }
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(
            rect,
            0.0,
            if expanded || response.hovered() {
                SELECTED
            } else {
                ROW
            },
        );
        if !season && let Some(texture) = crate::art::department_map_background(ui.ctx(), name) {
            let width = (rect.height() * texture.aspect_ratio()).min(rect.width());
            let artwork = Rect::from_min_max(pos2(rect.right() - width, rect.top()), rect.max);
            paint_cover(&painter, artwork, &texture);
        }
        border(&painter, rect, expanded || response.hovered());
        let start = rect.min + vec2(l.size(20.0), l.size(if season { 12.0 } else { 21.0 }));
        let mut locked = false;
        let mut hide_undiscovered_rows = !season;
        if season
            && let Some(&first) = rows.first()
            && let Some(&group) = self.season_groups.get(&self.missions()[first].quest_id)
        {
            let (tag, color) = self.mission_tag(self.tab, &self.missions()[first]);
            paint_tag(&painter, start, &tag, color, l);
            let label = Rect::from_min_max(
                start + vec2(0.0, l.size(21.0)),
                rect.max - vec2(l.size(52.0), 0.0),
            );
            graph::wrapped_label(&painter, label, name, l.font(18.0), TEXT, 1);
            let entry = &self.catalog.data.season_menu[group];
            locked = !self.unlocks.season_open(&self.catalog, Some(group));
            let main = entry.group_type == 1;
            hide_undiscovered_rows = main;
            let amount = if main {
                rows.len() as u64
            } else {
                entry.required_stars
            };
            if !locked && amount > 0 {
                let icon = if main {
                    MissionIcon::Diamond
                } else {
                    MissionIcon::Star
                };
                season_count(
                    &painter,
                    start + vec2(0.0, l.size(58.0)),
                    l,
                    icon,
                    &format!("×{amount}"),
                    MUTED,
                );
            }
            if !locked {
                let complete = rows
                    .iter()
                    .filter(|&&index| self.unlocks.completed(self.missions()[index].quest_id))
                    .count();
                painter.text(
                    rect.right_bottom() - vec2(l.size(31.0), l.size(10.0)),
                    Align2::RIGHT_BOTTOM,
                    format!("{complete}/{}", rows.len()),
                    l.font(16.0),
                    MUTED,
                );
            }
        } else {
            let label = Rect::from_min_max(start, rect.max - vec2(l.size(52.0), 0.0));
            graph::wrapped_label(&painter, label, name, l.font(18.0), TEXT, 1);
            if !season {
                let unfinished = rows
                    .iter()
                    .map(|&index| self.missions()[index].quest_id)
                    .filter(|&id| !self.marked(id));
                let status = department_group_status(unfinished, |id| self.mission_open(id));
                painter.text(
                    start + vec2(0.0, l.size(31.0)),
                    Align2::LEFT_TOP,
                    status,
                    l.font(15.0),
                    MUTED,
                );
            }
        }
        let arrow =
            rect.right_center() - vec2(l.size(47.0), l.size(if season { 11.0 } else { 0.0 }));
        if locked {
            MissionIcon::Lock.paint(&painter, arrow, l.size(36.0), MUTED);
        } else {
            chevron(
                &painter,
                arrow,
                expanded,
                l.size(16.0),
                if expanded { TEXT } else { MUTED },
            );
        }
        if expanded {
            let mut first = true;
            for &index in rows {
                let mission = &self.missions()[index];
                let id = mission.quest_id;
                let open = self.mission_open(id);

                if hide_undiscovered_rows && !self.unlocks.prerequisites_met(&self.catalog, id) {
                    continue;
                }
                if first {
                    ui.add_space(l.size(5.0));
                    first = false;
                }
                let checked = open.then(|| self.marked(id));
                let (tag, color) = self.mission_tag(self.tab, mission);
                let label = preferred(&mission.ko_name, &mission.cn_name, "임무");
                let row = mission_row(
                    ui,
                    l,
                    id,
                    label,
                    &mission.cn_name,
                    (!season).then_some((tag.as_str(), color)),
                    self.selected == Some(index),
                    RowStatus::Lobby(checked),
                );
                if self.reveal_selected && self.selected == Some(index) {
                    row.scroll_to_me(Some(egui::Align::Center));
                    self.reveal_selected = false;
                }
                if row.clicked() {
                    self.selected = Some(index);
                }
            }
        }
    }
}
