use super::*;

impl Launcher {
    pub(super) fn draw_header(&mut self, ui: &mut Ui) {
        let title = match self.page {
            Page::Home => return,
            Page::Settings => "설정",
            Page::Setting(tab) => tab.label(),
        };

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                let (rect, back) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
                back.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "뒤로"));
                let highlighted = back.hovered() || back.has_focus();
                if highlighted {
                    ui.painter().rect(
                        rect,
                        2.0,
                        SURFACE,
                        Stroke::new(1.0, LINE),
                        StrokeKind::Inside,
                    );
                }
                art::back_arrow(
                    ui.painter(),
                    rect.center(),
                    17.0,
                    if highlighted { MINT } else { DIM },
                );
                if back.clicked() && !self.updates.restarting() {
                    self.cancel_binding_capture();
                    self.page = if matches!(self.page, Page::Setting(_)) {
                        Page::Settings
                    } else {
                        Page::Home
                    };
                    self.notice = None;
                }
                ui.add_space(6.0);
                ui.label(RichText::new(title).size(24.0).strong());
            });

            ui.add_space(11.0);
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
            ui.painter().hline(
                line.x_range(),
                line.center().y,
                Stroke::new(2.0, Color32::from_rgb(104, 125, 137)),
            );
            if self.page != Page::Settings {
                ui.add_space(8.0);
            }
        });
    }

    pub(super) fn home_notice(&mut self, ui: &mut Ui) {
        if let Some((text, error)) = &self.notice {
            centered_notice(ui, Some((text, if *error { AMBER } else { MINT })));
        } else if self.updates.available() {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            let link = ui
                .scope_builder(
                    egui::UiBuilder::new().max_rect(rect).layout(
                        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                    ),
                    |ui| {
                        ui.visuals_mut().hyperlink_color = MINT;
                        ui.link(
                            RichText::new(if self.updates.prepared() {
                                "앱 업데이트 준비 완료 - 재시작하기"
                            } else {
                                "새로운 업데이트가 있습니다."
                            })
                            .size(SETTINGS_TEXT_SIZE)
                            .color(MINT)
                            .underline(),
                        )
                    },
                )
                .inner;
            if link.clicked() {
                self.page = Page::Setting(SettingsTab::Updates);
            }
        }
        if self.updates.game_missing() {
            if game_path_notice(ui) {
                self.open_setting(SettingsTab::Game, ui.ctx());
            }
        } else if let Some(percent) = self.updates.initial_progress() {
            download_notice(ui, "데이터", percent, true);
        } else if let Some((text, color)) = self.updates.initial_message() {
            centered_notice(ui, Some((text, color)));
        } else if self.notice.is_none() && !self.updates.available() {
            centered_notice(ui, None);
        }
    }

    pub(super) fn settings_notice(&self, ui: &mut Ui) {
        ui.add_space(8.0);
        centered_notice(
            ui,
            self.notice
                .as_ref()
                .map(|(text, error)| (text.as_str(), if *error { AMBER } else { MINT })),
        );
    }

    pub(super) fn draw_launcher(&mut self, ui: &mut Ui) {
        if !self.window.can_paint() {
            return;
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BACK).inner_margin(26))
            .show(ui, |ui| {
                let gap = ui.spacing().item_spacing.y;
                ui.spacing_mut().item_spacing.y = 0.0;
                self.header(ui);
                ui.spacing_mut().item_spacing.y = gap;
                match self.page {
                    Page::Home => self.home(ui),
                    Page::Settings => self.settings(ui),
                    Page::Setting(tab) => {
                        if matches!(tab, SettingsTab::Game | SettingsTab::Keys) {
                            egui::Panel::bottom("launcher-settings-actions")
                                .resizable(false)
                                .show_separator_line(false)
                                .exact_size(CONTROL_HEIGHT)
                                .frame(Frame::new())
                                .show(ui, |ui| self.settings_actions(ui, tab));
                        }
                        self.setting(ui, tab);
                        if tab != SettingsTab::Updates {
                            let notice = self
                                .notice
                                .as_ref()
                                .map(|(text, error)| {
                                    (text.as_str(), if *error { AMBER } else { MINT })
                                })
                                .or_else(|| {
                                    (tab == SettingsTab::Management && self.overlay_running)
                                        .then_some((
                                            "설정 가져오기는 오버레이 시작 전에 설정 가능합니다.",
                                            DIM,
                                        ))
                                });
                            if let Some((text, color)) = notice {
                                ui.add_space(14.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(text).size(SETTINGS_TEXT_SIZE).color(color),
                                    )
                                    .truncate(),
                                );
                            }
                        }
                    }
                }
            });
    }
}

fn game_path_notice(ui: &mut Ui) -> bool {
    centered_notice(ui, Some((updates::GAME_MISSING, AMBER)));
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let font = FontId::proportional(SETTINGS_TEXT_SIZE);
    let parts = ["게임을 실행하거나 ", "경로를 지정", "해 주세요."];
    let widths = parts.map(|text| {
        ui.painter()
            .layout_no_wrap(text.into(), font.clone(), AMBER)
            .size()
            .x
    });
    let start = row.center().x - widths.iter().sum::<f32>() / 2.0;
    let link_rect = egui::Rect::from_min_size(
        egui::pos2(start + widths[0], row.top()),
        vec2(widths[1], row.height()),
    );
    let link = ui
        .interact(link_rect, ui.scope_id().with("game-path"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    link.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, parts[1]));
    let color = if link.hovered() || link.has_focus() {
        MINT
    } else {
        AMBER
    };
    let mut x = start;
    for ((text, width), tint) in parts.into_iter().zip(widths).zip([AMBER, color, AMBER]) {
        ui.painter().text(
            egui::pos2(x, row.center().y),
            Align2::LEFT_CENTER,
            text,
            font.clone(),
            tint,
        );
        x += width;
    }
    ui.painter().hline(
        link_rect.x_range(),
        row.bottom() - 2.0,
        Stroke::new(1.0, color),
    );
    link.clicked()
}

pub(super) fn download_notice(ui: &mut Ui, name: &str, percent: Option<u8>, centered: bool) {
    let font = FontId::proportional(SETTINGS_TEXT_SIZE);
    let prefix = ui
        .painter()
        .layout_no_wrap(format!("{name} 다운로드 중..."), font.clone(), DIM);
    let counter_width = ui
        .painter()
        .layout_no_wrap("100%".into(), font.clone(), DIM)
        .size()
        .x;
    let width = prefix.size().x + 6.0 + counter_width;
    let height = if centered { 24.0 } else { prefix.size().y };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let left = if centered {
        rect.center().x - width / 2.0
    } else {
        rect.left()
    };
    let painter = ui.painter_at(rect);
    painter.galley(
        egui::pos2(left, rect.center().y - prefix.size().y / 2.0),
        prefix,
        DIM,
    );
    painter.text(
        egui::pos2(left + width, rect.center().y),
        Align2::RIGHT_CENTER,
        percent.map_or_else(String::new, |value| format!("{}%", value.min(100))),
        font,
        DIM,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Label,
            true,
            format!(
                "{name} 다운로드 중... {}",
                percent.map_or_else(String::new, |value| format!("{value}%"))
            ),
        )
    });
}

fn centered_notice(ui: &mut Ui, message: Option<(&str, Color32)>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    if let Some((text, color)) = message {
        ui.put(
            rect,
            egui::Label::new(RichText::new(text).size(SETTINGS_TEXT_SIZE).color(color))
                .truncate()
                .halign(egui::Align::Center),
        );
    }
}
