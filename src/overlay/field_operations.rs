use super::{ACCENT, EDGE, MUTED, TEXT};
use df_format::field_operations::Queue;
use eframe::egui::{self, Align2, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

#[derive(Default)]
pub(super) struct OperationStrip {
    offset: Vec2,
    grab: Option<Vec2>,
    collapsed: bool,
    position_dirty: bool,
}

impl OperationStrip {
    pub(super) fn toggle_collapsed(&mut self) {
        self.collapsed = !self.collapsed;
    }

    pub(super) fn restore_position(&mut self, position: Option<df_overlay::game::PanelPosition>) {
        self.offset = position
            .map(|position| Vec2::from(<[f32; 2]>::from(position)))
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

    pub fn dragging(&self) -> bool {
        self.grab.is_some()
    }
    pub fn cancel_drag(&mut self) {
        self.grab = None;
    }

    pub fn render(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        selected: Option<&Queue>,
        pointer: Option<Pos2>,
    ) -> Rect {
        let scale = (viewport.width() / 1920.0)
            .min(viewport.height() / 1080.0)
            .clamp(0.8, 1.5);
        let font_cn = FontId::new(17.0 * scale, egui::FontFamily::Name("Chinese".into()));
        let font_ko = FontId::proportional(15.0 * scale);
        let pairs: Vec<_> = selected
            .into_iter()
            .flat_map(|q| &q.operations)
            .map(|op| {
                let cn = ui
                    .painter()
                    .layout_no_wrap(op.cn.clone(), font_cn.clone(), TEXT);
                let ko = ui.painter().layout_no_wrap(
                    if op.unclassified {
                        format!("{} · 미분류", op.ko)
                    } else {
                        op.ko.clone()
                    },
                    font_ko.clone(),
                    if op.high_value && !op.normal && !op.unclassified {
                        ACCENT
                    } else {
                        MUTED
                    },
                );
                let width = cn.size().x.max(ko.size().x) + 32.0 * scale;
                (cn, ko, width)
            })
            .collect();
        let natural_width = pairs.iter().map(|x| x.2).sum::<f32>().max(340.0 * scale);
        let width = natural_width.min((viewport.width() - 32.0).max(100.0));
        let overflow = natural_width > width + 0.5;
        let was_collapsed = self.collapsed;
        let height = if was_collapsed {
            25.0 * scale
        } else {
            (78.0 + if overflow { 12.0 } else { 0.0 }) * scale
        };
        let base = pos2(
            viewport.center().x - width * 0.5,
            viewport.top() + 24.0 * scale,
        );
        if let Some(grab) = self.grab {
            if let Some(pointer) = pointer {
                self.offset = (pointer - base - grab) / scale;
            } else {
                self.cancel_drag();
            }
        }
        let lower = (viewport.min - base) / scale;
        let upper = (viewport.max - base - vec2(width, height)) / scale;
        self.offset = self.offset.clamp(lower, upper.max(lower));
        let panel = Rect::from_min_size(base + self.offset * scale, vec2(width, height));
        ui.painter()
            .rect_filled(panel, 0.0, egui::Color32::from_black_alpha(202));
        let header = Rect::from_min_size(panel.min, vec2(width, 25.0 * scale));
        ui.painter()
            .rect_filled(header, 0.0, egui::Color32::from_white_alpha(11));
        ui.painter().hline(
            header.x_range(),
            header.bottom(),
            Stroke::new(1.0_f32, EDGE),
        );
        let drag = ui.interact(
            header,
            ui.scope_id().with("operation-strip-drag"),
            Sense::click_and_drag(),
        );
        let toggle = Rect::from_center_size(header.center(), vec2(48.0 * scale, header.height()));
        if drag.clicked()
            && drag
                .interact_pointer_pos()
                .is_some_and(|point| toggle.contains(point))
        {
            self.toggle_collapsed();
            ui.ctx().request_repaint();
        }
        drag.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Label, true, "현장 작전 표시줄 이동")
        });
        if drag.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = ui.input(|input| input.pointer.press_origin())
        {
            let grab = origin - panel.min;
            self.position_dirty = true;
            self.grab = Some(grab);

            if let Some(current) = ui.input(|input| input.pointer.interact_pos()) {
                self.offset = ((current - base - grab) / scale).clamp(lower, upper.max(lower));
            }
            ui.ctx().request_repaint();
        }
        if drag.hovered() || self.dragging() {
            ui.ctx().set_cursor_icon(if self.dragging() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        for y in [-2.0, 2.0] {
            let center = header.center() + vec2(0.0, y * scale);
            ui.painter().line_segment(
                [
                    center - vec2(10.0 * scale, 0.0),
                    center + vec2(10.0 * scale, 0.0),
                ],
                Stroke::new(1.0_f32, MUTED),
            );
        }
        if self.collapsed || was_collapsed {
            let collapsed = Rect::from_min_max(panel.min, header.max);
            super::missions::map_panel_border(ui.painter(), collapsed);
            return collapsed;
        }
        let body = Rect::from_min_max(pos2(panel.left(), header.bottom() + 1.0), panel.max);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("operation-strip-content")
                .max_rect(body),
        );
        child.set_clip_rect(body);
        child.spacing_mut().item_spacing = Vec2::ZERO;
        if pairs.is_empty() {
            child.painter().text(
                body.center(),
                Align2::CENTER_CENTER,
                "맵을 선택하면 작전을 표시합니다.",
                font_ko,
                MUTED,
            );
        } else {
            egui::ScrollArea::horizontal()
                .id_salt(("operation-strip", selected.map(|q| q.id)))
                .auto_shrink([false, false])
                .max_height(body.height())
                .show(&mut child, |ui| {
                    ui.horizontal(|ui| {
                        for (index, (cn, ko, width)) in pairs.into_iter().enumerate() {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(width, 51.0 * scale), Sense::hover());
                            if index != 0 {
                                ui.painter().vline(
                                    rect.left(),
                                    (rect.top() + 10.0 * scale)..=(rect.bottom() - 10.0 * scale),
                                    Stroke::new(1.0_f32, EDGE),
                                );
                            }
                            ui.painter().galley(
                                pos2(
                                    rect.center().x - cn.size().x * 0.5,
                                    rect.top() + 5.0 * scale,
                                ),
                                cn,
                                TEXT,
                            );
                            ui.painter().galley(
                                pos2(
                                    rect.center().x - ko.size().x * 0.5,
                                    rect.top() + 29.0 * scale,
                                ),
                                ko,
                                MUTED,
                            );
                        }
                    });
                });
        }
        super::missions::map_panel_border(ui.painter(), panel);
        panel
    }
}
