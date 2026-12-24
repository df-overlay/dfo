use super::*;

impl OverlayApp {
    pub(in crate::overlay) fn department_overview(
        &mut self,
        ui: &mut Ui,
        l: ReferenceLayout,
        regions: &mut Vec<Rect>,
    ) {
        let mut selected = None;
        let lines = &self.catalog.data.department_lines;
        let columns = lines.len().clamp(1, 5);
        let width = (1744.0 - (columns - 1) as f32 * 16.0) / columns as f32;
        let rows = lines.len().div_ceil(columns).max(1);
        let portrait_height = width * 1488.0 / 642.0;
        let height = portrait_height
            .min((785.0 - (rows - 1) as f32 * 16.0) / rows as f32)
            .max(122.0);
        for (index, line) in lines.iter().enumerate() {
            let x = 88.0 + (index % columns) as f32 * (width + 16.0);
            let y = 196.0 + (index / columns) as f32 * (height + 16.0);
            let rect = l.rect(x, y, width, height);
            regions.push(rect);
            let name = self.catalog.rules.department_name(line.merchant_id);
            let response = ui.interact(
                rect,
                ui.scope_id().with(("department-card", line.line_id)),
                Sense::click(),
            );
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0.0, if response.hovered() { SELECTED } else { ROW });
            if let Some(texture) = crate::art::department_background(ui.ctx(), line.merchant_id) {
                paint_cover(&painter, rect, &texture);
                let caption = l.rect(x, y + height - 144.0, width, 144.0);
                let shade = Color32::from_black_alpha(192);
                let fade = l.rect(x, y + height - 200.0, width, 56.0);
                vertical_fade(&painter, fade, Color32::TRANSPARENT, shade);
                painter.rect_filled(caption, 0.0, shade);
            }
            border(&painter, rect, response.hovered());
            let title_text = preferred(&line.ko_name, &line.cn_name, name);
            let mut title = egui::text::LayoutJob::simple(
                title_text.into(),
                l.font(25.0),
                TEXT,
                l.size(width - 36.0),
            );
            title.wrap.max_rows = 2;
            let title = painter.layout_job(title);
            let title_bottom = l.rect(x + 18.0, y + height - 86.0, 0.0, 0.0).min;
            painter.galley(title_bottom - vec2(0.0, title.size().y), title, TEXT);
            let department = l.rect(x + 18.0, y + height - 60.0, 0.0, 0.0).min;
            let divider = l.rect(x + 18.0, y + height - 73.0, width - 36.0, 0.0);
            painter.hline(divider.x_range(), divider.top(), Stroke::new(1.0_f32, EDGE));
            painter.text(department, Align2::LEFT_TOP, name, l.font(20.0), TEXT);
            if response.clicked() {
                selected = Some(line.line_id);
            }
        }
        if let Some(id) = selected {
            self.open_department(id);
        }
    }

    pub(in crate::overlay) fn open_department(&mut self, id: u64) {
        self.department = Some(id);
        self.overview = false;
        self.reset_mission_list();
    }

    pub(in crate::overlay) fn department_detail(
        &mut self,
        ui: &mut Ui,
        l: ReferenceLayout,
        regions: &mut Vec<Rect>,
    ) {
        let divisions = [126.0, 257.0, 387.0, 531.0, 674.0, 805.0];
        let mut changed = None;
        for (index, line) in self
            .catalog
            .data
            .department_lines
            .iter()
            .take(5)
            .enumerate()
        {
            let rect = l.rect(
                divisions[index],
                88.0,
                divisions[index + 1] - divisions[index],
                48.0,
            );
            regions.push(rect);
            let label = preferred(
                &line.ko_name,
                &line.cn_name,
                self.catalog.rules.department_name(line.merchant_id),
            );
            if tab(
                ui,
                rect,
                label,
                Some(line.line_id) == self.department,
                l.font(17.0),
            )
            .clicked()
            {
                changed = Some(line.line_id);
            }
        }
        if let Some(id) = changed {
            self.open_department(id);
        }

        if let Some(line) = self
            .catalog
            .data
            .department_lines
            .iter()
            .find(|line| Some(line.line_id) == self.department)
        {
            let title = l.rect(88.0, 154.0, 442.0, 100.0);
            regions.push(title);
            let painter = ui.painter_at(title);
            if let Some(texture) = crate::art::department_banner(ui.ctx(), line.merchant_id) {
                paint_list_background(&painter, title, &texture, false);
            }
            border(&painter, title, false);
            painter.text(
                title.left_center() + vec2(l.size(14.0), 0.0),
                Align2::LEFT_CENTER,
                self.catalog.rules.department_name(line.merchant_id),
                l.font(29.0),
                TEXT,
            );
        }

        let list = l.rect(88.0, 270.0, MISSION_LIST_WIDTH, 663.0);
        area(ui, list, "department-list", regions, |ui| {
            self.mission_list(ui, l)
        });
        self.all_missions(ui, l.rect(88.0, 946.0, 442.0, 35.0), l, regions);
        self.mission_detail(ui, l, regions, false);
    }
}
