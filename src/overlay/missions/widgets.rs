use super::*;

pub(super) fn mission_list_scrollbar(ui: &mut Ui, l: ReferenceLayout) {
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating = false;
    scroll.bar_width = l.size(LIST_SCROLLBAR_WIDTH);
    scroll.bar_inner_margin = l.size(LIST_SCROLLBAR_GAP);
    scroll.bar_outer_margin = 0.0;
    scroll.foreground_color = false;
    let visuals = ui.visuals_mut();
    visuals.extreme_bg_color = Color32::from_white_alpha(21);
    for (style, alpha) in [
        (&mut visuals.widgets.inactive, 92),
        (&mut visuals.widgets.hovered, 112),
        (&mut visuals.widgets.active, 128),
    ] {
        style.corner_radius = egui::CornerRadius::ZERO;
        style.bg_fill = Color32::from_white_alpha(alpha);
    }
}

pub(in crate::overlay) fn mission_scrollbar(ui: &mut Ui, l: ReferenceLayout) {
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating = false;
    scroll.bar_width = l.size(8.0);
    scroll.bar_inner_margin = l.size(6.0);
    scroll.bar_outer_margin = 0.0;
}

pub(super) fn area(
    ui: &mut Ui,
    rect: Rect,
    id: &str,
    regions: &mut Vec<Rect>,
    add: impl FnOnce(&mut Ui),
) {
    regions.push(rect);
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(rect);
    add(&mut child);
}

pub(in crate::overlay) fn border(painter: &egui::Painter, rect: Rect, highlighted: bool) {
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0_f32, if highlighted { MUTED } else { EDGE }),
        StrokeKind::Inside,
    );
}

pub(in crate::overlay) fn map_panel_border(painter: &egui::Painter, rect: Rect) {
    border(
        painter,
        rect.shrink(1.0 / painter.ctx().pixels_per_point()),
        false,
    );
}

pub(super) fn tab(ui: &mut Ui, rect: Rect, title: &str, active: bool, font: FontId) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(("tab", title)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, title));
    let painter = ui.painter_at(rect);
    if !active && (response.hovered() || response.has_focus()) {
        painter.rect_filled(rect, 0.0, TAB_HOVER);
    }
    painter.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0_f32, EDGE));
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0_f32, EDGE),
    );
    if active {
        painter.hline(
            rect.x_range(),
            rect.bottom() - 1.0,
            Stroke::new(2.0_f32, ACCENT),
        );
    }
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        title,
        font,
        if active { TEXT } else { MUTED },
    );
    response
}

pub(super) fn mission_footer(
    ui: &Ui,
    rect: Rect,
    title: &str,
    font: FontId,
    undo: bool,
) -> Response {
    let response = ui.interact(
        rect,
        ui.scope_id().with(("mission-footer", title)),
        Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let active = response.hovered() || response.has_focus();
    let (fill, foreground) = if !ui.is_enabled() {
        (
            Color32::from_rgb(29, 39, 44),
            Color32::from_rgb(101, 116, 124),
        )
    } else if undo {
        (
            Color32::from_rgb(if active { 78 } else { 61 }, 37, 43),
            Color32::from_rgb(250, 133, 129),
        )
    } else {
        (
            Color32::from_rgb(23, if active { 62 } else { 48 }, 47),
            Color32::from_rgb(32, 203, 150),
        )
    };
    ui.painter().rect(
        rect,
        0.0,
        fill,
        Stroke::new(1.0_f32, foreground.gamma_multiply(0.72)),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        title,
        font,
        foreground,
    );
    response
}

pub(super) fn mission_description(
    description: &str,
    headings: &[String],
    font: FontId,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let label = egui::TextFormat::simple(font.clone(), TEXT);
    let body = egui::TextFormat::simple(font, DESCRIPTION_TEXT);
    for (index, line) in description.lines().enumerate() {
        if index > 0 {
            job.append("\n", 0.0, body.clone());
        }
        if let Some((prefix, text)) = line.split_once(']')
            && prefix.starts_with('[')
            && headings.iter().any(|heading| heading == prefix[1..].trim())
        {
            job.append(&line[..prefix.len() + 1], 0.0, label.clone());
            job.append(text, 0.0, body.clone());
        } else {
            job.append(line, 0.0, body.clone());
        }
    }
    job
}

#[derive(Clone, Copy)]
pub(in crate::overlay) enum RowStatus {
    Lobby(Option<bool>),
    Match,
}

pub(in crate::overlay) fn mission_title_job(
    title: &str,
    chinese: &str,
    font: FontId,
    color: Color32,
    width: f32,
    rows: usize,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        title,
        0.0,
        egui::TextFormat {
            font_id: if title.trim() == chinese.trim() {
                FontId::new(font.size, egui::FontFamily::Name("Chinese".into()))
            } else {
                font.clone()
            },
            color,
            ..Default::default()
        },
    );
    if !chinese.trim().is_empty() && chinese.trim() != title.trim() {
        job.append(
            &format!(" ({chinese})"),
            0.0,
            egui::TextFormat {
                font_id: FontId::new(font.size * 0.8, egui::FontFamily::Name("Chinese".into())),
                color: Color32::from_gray(170),
                valign: egui::Align::Center,
                ..Default::default()
            },
        );
    }
    job.wrap.max_width = width;
    job.wrap.max_rows = rows;
    job
}

pub(in crate::overlay) fn mission_row(
    ui: &mut Ui,
    l: ReferenceLayout,
    id: u64,
    title: &str,
    chinese: &str,
    tag: Option<(&str, Color32)>,
    selected: bool,
    status: RowStatus,
) -> Response {
    let match_row = matches!(status, RowStatus::Match);
    let width = if match_row {
        ui.available_width()
    } else {
        l.size(MISSION_ROW_WIDTH)
    };
    let (outer, _) = ui.allocate_exact_size(vec2(width, l.size(67.0)), Sense::hover());
    let rect = if match_row {
        outer
    } else {
        Rect::from_min_max(
            outer.left_top() + vec2(l.size(31.0), 0.0),
            outer.right_bottom() - vec2(l.size(6.0), 0.0),
        )
    };
    let icon = Rect::from_center_size(
        rect.right_center() - vec2(l.size(if match_row { 34.0 } else { 47.0 }), 0.0),
        vec2(l.size(39.0), l.size(39.0)),
    );
    let body = Rect::from_min_max(rect.min, pos2(icon.left() - l.size(2.0), rect.bottom()));
    let response = ui.interact(rect, ui.scope_id().with(("quest", id)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let painter = ui.painter_at(rect);
    let (fill, foreground) = match status {
        RowStatus::Lobby(Some(true)) => (COMPLETED_MISSION, MUTED),
        RowStatus::Lobby(None) => (LOCKED_MISSION, DESCRIPTION_TEXT),
        RowStatus::Lobby(Some(false)) | RowStatus::Match => (ACTIVE_MISSION, TEXT),
    };
    painter.rect_filled(rect, 0.0, fill);
    if response.hovered() {
        painter.rect_filled(rect, 0.0, Color32::from_white_alpha(12));
    }
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0_f32, EDGE),
    );
    if selected {
        painter.rect_stroke(
            rect,
            0.0,
            Stroke::new(l.size(1.3).max(1.0), Color32::WHITE),
            StrokeKind::Inside,
        );
    }
    let origin = rect.left_top() + vec2(l.size(22.0), l.size(13.0));
    if let Some((tag, color)) = tag {
        paint_tag(&painter, origin, tag, color, l);
        let label = Rect::from_min_max(
            origin + vec2(0.0, l.size(19.0)),
            body.max - vec2(l.size(8.0), l.size(4.0)),
        );
        let text = painter.layout_job(mission_title_job(
            title,
            chinese,
            l.font(18.0),
            foreground,
            label.width(),
            1,
        ));
        painter
            .with_clip_rect(label)
            .galley(label.min, text, foreground);
    } else {
        let label = Rect::from_min_max(
            pos2(origin.x, rect.center().y - l.size(11.0)),
            pos2(body.right() - l.size(8.0), rect.bottom()),
        );
        let text = painter.layout_job(mission_title_job(
            title,
            chinese,
            l.font(18.0),
            foreground,
            label.width(),
            1,
        ));
        painter
            .with_clip_rect(label)
            .galley(label.min, text, foreground);
    }
    match status {
        RowStatus::Match => {
            let color = if response.hovered() || response.has_focus() {
                TEXT
            } else {
                MUTED
            };
            chevron(&painter, icon.center(), selected, l.size(9.0), color);
        }
        RowStatus::Lobby(checked) => {
            mission_status_icon(
                &painter,
                icon,
                checked,
                if checked.is_none() {
                    DESCRIPTION_TEXT
                } else {
                    MUTED
                },
            );
        }
    }
    response
}

pub(in crate::overlay) fn mission_status_icon(
    painter: &egui::Painter,
    rect: Rect,
    checked: Option<bool>,
    color: Color32,
) {
    let icon = match checked {
        Some(true) => MissionIcon::Complete,
        Some(false) => MissionIcon::Pending,
        None => MissionIcon::Lock,
    };
    icon.paint(
        painter,
        rect.center(),
        rect.width().min(rect.height()) * 1.06,
        if checked == Some(true) { ACCENT } else { color },
    );
}

pub(in crate::overlay) fn season_count(
    painter: &egui::Painter,
    origin: Pos2,
    l: ReferenceLayout,
    icon: MissionIcon,
    text: &str,
    color: Color32,
) {
    icon.paint(
        painter,
        origin + vec2(l.size(8.0), 0.0),
        l.size(16.0),
        color,
    );
    painter.text(
        origin + vec2(l.size(19.0), 0.0),
        Align2::LEFT_CENTER,
        text,
        l.font(15.0),
        color,
    );
}

pub(super) fn paint_tag(
    painter: &egui::Painter,
    point: Pos2,
    text: &str,
    color: Color32,
    l: ReferenceLayout,
) {
    let text = painter.layout_no_wrap(text.to_owned(), l.font(13.0), Color32::from_rgb(14, 30, 31));
    let rect = Rect::from_min_size(point, text.size() + vec2(l.size(9.0), l.size(3.0)));
    painter.rect_filled(rect, 0.0, color);
    painter.galley(point + vec2(l.size(4.0), l.size(1.0)), text, Color32::BLACK);
}

pub(super) fn chevron(
    painter: &egui::Painter,
    center: Pos2,
    expanded: bool,
    width: f32,
    color: Color32,
) {
    MissionIcon::Chevron.paint_flipped(painter, center, width * (128.0 / 55.0), color, expanded);
}

pub(super) fn objective_lines(row: &Mission) -> impl Iterator<Item = &str> + Clone {
    row.objective_text()
        .lines()
        .filter(|line| !line.trim().is_empty())
}

pub(in crate::overlay) fn mission_warnings(
    ui: &mut Ui,
    l: ReferenceLayout,
    row: &Mission,
    compact: bool,
) {
    if row.warnings.is_empty() {
        return;
    }
    let fill = if compact {
        OBJECTIVE_FILL
    } else {
        Color32::from_rgba_unmultiplied(141, 45, 53, 65)
    };
    Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::symmetric(
            l.size(13.0) as i8,
            l.size(7.0) as i8,
        ))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            for warning in &row.warnings {
                ui.horizontal_top(|ui| {
                    let (icon, _) =
                        ui.allocate_exact_size(vec2(l.size(22.0), l.size(21.0)), Sense::hover());
                    let center = icon.center();
                    let p = |x, y| center + vec2(l.size(x), l.size(y));
                    let red = Color32::from_rgb(220, 53, 62);
                    let cutout = Color32::from_rgb(67, 39, 44);
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![p(0.0, -9.0), p(9.0, 0.0), p(0.0, 9.0), p(-9.0, 0.0)],
                        red,
                        Stroke::NONE,
                    ));
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![p(-1.3, -4.8), p(1.3, -4.8), p(0.8, 1.0), p(-0.8, 1.0)],
                        cutout,
                        Stroke::NONE,
                    ));
                    ui.painter().circle_filled(p(0.0, 4.0), l.size(1.2), cutout);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&warning.ko_text)
                                .font(l.font(16.0))
                                .strong()
                                .color(Color32::from_rgb(183, 177, 180)),
                        )
                        .wrap(),
                    );
                });
            }
        });
}

pub(in crate::overlay) fn objective_rows_with_checks(
    ui: &mut Ui,
    l: ReferenceLayout,
    row: &Mission,
    mission_complete: bool,
    map: Option<u64>,
    checked: impl Fn(u64) -> bool,
    editable: bool,
) -> Option<u64> {
    let mut toggled = None;
    let lines = objective_lines(row);
    let goals = &row.objectives;
    let aligned = lines.clone().filter(|line| !objective_note(line)).count() == goals.len();
    let mut index = 0;
    let mut last_matches = map.is_none();
    for line in lines {
        let note = objective_note(line);
        let goal = (aligned && !note).then(|| goals.get(index)).flatten();
        let details = goal.filter(|_| line != df_overlay::schema::PENDING_OBJECTIVE);
        let quantity = details.and_then(|goal| (goal.count > 0).then_some(goal.count));
        let completed = !note && (mission_complete || goal.is_some_and(|goal| checked(goal.id)));
        let fill = if completed {
            COMPLETED_OBJECTIVE_FILL
        } else {
            OBJECTIVE_FILL
        };
        let emphasis = goal.map_or(&[][..], |goal| goal.emphasis.as_slice());
        index += usize::from(!note);

        if !note {
            last_matches =
                map.is_none_or(|map| goal.is_some_and(|goal| goal.map_ids.contains(&map)));
        }
        if !last_matches {
            continue;
        }
        Frame::new()
            .fill(fill)
            .inner_margin(l.size(13.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(l.size(22.0), l.size(23.0)), Sense::hover());
                    if completed {
                        crate::art::objective_complete(ui.painter(), rect.center(), rect.width());
                    } else if !note {
                        MissionIcon::Objective.paint(
                            ui.painter(),
                            rect.center(),
                            l.size(28.0),
                            OBJECTIVE_BLUE,
                        );
                    }
                    ui.vertical(|ui| {
                        ui.add(
                            egui::Label::new(objective_text(line, emphasis, l, note, completed))
                                .wrap(),
                        );
                        if let Some(goal) = details {
                            for (kind, heading) in [
                                (RequirementKind::Attribute, "속성 요구사항"),
                                (RequirementKind::Attachment, "부착물 조건"),
                            ] {
                                let terms: Vec<_> = goal
                                    .requirements
                                    .iter()
                                    .filter(|term| term.kind == kind)
                                    .collect();
                                if terms.is_empty() {
                                    continue;
                                }
                                ui.add_space(l.size(9.0));
                                ui.label(RichText::new(heading).font(l.font(15.0)).color(MUTED));
                                for term in terms {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("· {}", term.ko_text))
                                                .font(l.font(16.0))
                                                .color(if completed {
                                                    COMPLETED_OBJECTIVE_TEXT
                                                } else {
                                                    MUTED
                                                }),
                                        )
                                        .wrap(),
                                    );
                                }
                            }
                        }
                        ui.horizontal(|ui| {
                            if let Some(quantity) = quantity {
                                let color = if completed {
                                    COMPLETED_OBJECTIVE_TEXT
                                } else {
                                    MUTED
                                };
                                ui.label(
                                    RichText::new(format!("×{quantity}"))
                                        .size(l.size(15.0))
                                        .color(color),
                                );
                            }
                            if editable && let Some(goal) = goal {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let color = if completed {
                                            Color32::from_rgb(250, 133, 129)
                                        } else {
                                            Color32::from_rgb(32, 203, 150)
                                        };
                                        let fill = if completed {
                                            Color32::from_rgb(61, 37, 43)
                                        } else {
                                            Color32::from_rgb(23, 48, 47)
                                        };
                                        let button = egui::Button::new(
                                            RichText::new(if completed {
                                                "해제"
                                            } else {
                                                "완료"
                                            })
                                            .font(l.font(14.0))
                                            .color(color),
                                        )
                                        .fill(fill)
                                        .stroke(Stroke::new(1.0, color.gamma_multiply(0.72)))
                                        .min_size(vec2(l.size(58.0), l.size(27.0)));
                                        if ui.push_id(goal.id, |ui| ui.add(button)).inner.clicked()
                                        {
                                            toggled = Some(goal.id);
                                        }
                                    },
                                );
                            }
                        });
                    });
                });
            });
    }
    toggled
}

pub(super) fn objective_text(
    line: &str,
    emphasis: &[ObjectiveEmphasis],
    l: ReferenceLayout,
    note: bool,
    completed: bool,
) -> egui::text::LayoutJob {
    let mut spans = Vec::new();
    for item in emphasis {
        spans.extend(
            line.match_indices(&item.phrase)
                .map(|(start, text)| (start, start + text.len(), item.underline)),
        );
    }
    spans.sort_unstable_by_key(|&(start, end, underline)| {
        (start, std::cmp::Reverse(underline), std::cmp::Reverse(end))
    });
    let mut job = egui::text::LayoutJob::default();
    let font = l.font(if note { 15.0 } else { 17.0 });
    let normal = if completed {
        COMPLETED_OBJECTIVE_TEXT
    } else if note {
        MUTED
    } else {
        TEXT
    };
    let accent = if completed {
        COMPLETED_OBJECTIVE_GOLD
    } else {
        GOLD
    };
    let mut end = 0;
    for (start, stop, underline) in spans {
        if start < end {
            continue;
        }
        job.append(
            &line[end..start],
            0.0,
            egui::TextFormat::simple(font.clone(), normal),
        );
        let mut format = egui::TextFormat::simple(font.clone(), accent);
        if underline {
            format.underline = Stroke::new(1.0_f32, accent);
        }
        job.append(&line[start..stop], 0.0, format);
        end = stop;
    }
    job.append(&line[end..], 0.0, egui::TextFormat::simple(font, normal));
    job
}
