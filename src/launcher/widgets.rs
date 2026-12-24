use super::*;

pub(super) fn setting_toggle(
    ui: &mut Ui,
    title: &str,
    help: &str,
    enabled: &mut bool,
) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(
        vec2(ui.available_width(), SETTINGS_ROW_HEIGHT),
        Sense::click(),
    );
    if response.clicked() {
        *enabled = !*enabled;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *enabled, title));
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(rect, 0.0, SURFACE);
    }
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, LINE));
    painter.text(
        rect.left_center() + vec2(f32::from(FIELD_PADDING), 0.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(18.0),
        Color32::from_rgb(232, 240, 242),
    );
    let track =
        egui::Rect::from_center_size(rect.right_center() - vec2(25.0, 0.0), vec2(42.0, 24.0));
    painter.rect_filled(
        track,
        12.0,
        if *enabled {
            MINT
        } else {
            Color32::from_rgb(84, 92, 98)
        },
    );
    let center = egui::pos2(
        if *enabled {
            track.right() - 12.0
        } else {
            track.left() + 12.0
        },
        track.center().y,
    );
    painter.circle_filled(center, 8.0, if *enabled { BACK } else { Color32::WHITE });
    if response.has_focus() {
        painter.rect_stroke(
            track.expand(3.0),
            15.0,
            Stroke::new(1.0, MINT),
            StrokeKind::Inside,
        );
    }
    response.on_hover_text(help)
}

pub(super) fn setting_row(ui: &mut Ui, title: &str, separator: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), SETTINGS_ROW_HEIGHT),
        Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let painter = ui.painter_at(rect);
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, 0.0, SURFACE);
    }
    if separator {
        painter.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0_f32, LINE),
        );
    }
    let origin = rect.left_center() + vec2(f32::from(FIELD_PADDING), 0.0);
    painter.text(
        origin,
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(18.0),
        Color32::from_rgb(232, 240, 242),
    );
    let arrow = rect.right_center() - vec2(17.0, 0.0);
    let color = if response.hovered() || response.has_focus() {
        MINT
    } else {
        DIM
    };
    painter.line_segment(
        [arrow + vec2(-3.0, -5.0), arrow + vec2(2.0, 0.0)],
        Stroke::new(1.5_f32, color),
    );
    painter.line_segment(
        [arrow + vec2(2.0, 0.0), arrow + vec2(-3.0, 5.0)],
        Stroke::new(1.5_f32, color),
    );
    response
}

pub(super) fn primary(ui: &mut Ui, name: &str, enabled: bool, width: f32) -> egui::Response {
    home_button(ui, name, enabled, true, vec2(width, 46.0))
}

pub(super) fn home_button(
    ui: &mut Ui,
    name: &str,
    enabled: bool,
    accent: bool,
    size: egui::Vec2,
) -> egui::Response {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        let fill = if accent && enabled {
            Color32::from_rgb(34, 83, 69)
        } else {
            SURFACE
        };
        let hover = if accent {
            Color32::from_rgb(43, 107, 87)
        } else {
            Color32::from_rgb(37, 62, 68)
        };
        for (visual, background) in [
            (&mut widgets.inactive, fill),
            (&mut widgets.hovered, hover),
            (&mut widgets.active, Color32::from_rgb(31, 76, 67)),
        ] {
            visual.bg_fill = background;
            visual.weak_bg_fill = background;
        }
        let text = RichText::new(name).size(15.0);
        ui.add_enabled(
            enabled,
            egui::Button::new(if accent { text.strong() } else { text })
                .min_size(size)
                .stroke(Stroke::NONE),
        )
    })
    .inner
}

pub(super) fn settings_button(
    ui: &mut Ui,
    name: &str,
    enabled: bool,
    accent: bool,
    width: f32,
) -> egui::Response {
    let foreground = if accent && enabled {
        MINT
    } else {
        ui.visuals().text_color()
    };
    let button = egui::Button::new(
        RichText::new(name)
            .size(SETTINGS_TEXT_SIZE)
            .color(foreground),
    );
    settings_button_frame(ui, button, enabled, accent, width)
}

pub(super) fn settings_button_frame(
    ui: &mut Ui,
    button: egui::Button<'_>,
    enabled: bool,
    accent: bool,
    width: f32,
) -> egui::Response {
    let fill = if accent && enabled {
        Color32::from_rgb(31, 66, 59)
    } else {
        SURFACE
    };
    let response = ui.add_enabled(
        enabled,
        button
            .min_size(vec2(width, CONTROL_HEIGHT))
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, LINE)),
    );
    if enabled && (response.hovered() || response.has_focus()) {
        let edge = if response.has_focus() || accent {
            MINT
        } else {
            DIM
        };
        ui.painter().rect_stroke(
            response.rect,
            2.0,
            Stroke::new(1.0_f32, edge),
            StrokeKind::Inside,
        );
    }
    response
}

pub(super) fn two_button_width(ui: &Ui) -> f32 {
    (ui.available_width() - ui.spacing().item_spacing.x) / 2.0
}

pub(super) fn path_field(
    ui: &mut Ui,
    window: &LauncherWindow,
    value: &mut String,
    fallback: &str,
    dialog: &str,
) -> bool {
    ui.horizontal(|ui| {
        let field_width = ui.available_width() - ui.spacing().item_spacing.x - BROWSE_WIDTH;
        let displayed = if value.is_empty() {
            fallback
        } else {
            value.as_str()
        };
        path_display(ui, displayed, field_width);
        if settings_button(ui, "찾아보기", true, false, BROWSE_WIDTH).clicked()
            && let Some(path) = window.pick_folder(dialog)
        {
            *value = path_text(&path);
            return true;
        }
        false
    })
    .inner
}

pub(super) fn same_directory(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .canonicalize()
            .ok()
            .zip(right.canonicalize().ok())
            .is_some_and(|(left, right)| left == right)
}

pub(super) fn path_display(ui: &mut Ui, mut text: &str, width: f32) {
    ui.add_sized(
        [width, CONTROL_HEIGHT],
        egui::TextEdit::singleline(&mut text)
            .align(Align2::LEFT_CENTER)
            .margin(egui::Margin::symmetric(FIELD_PADDING, 4))
            .font(FontId::proportional(SETTINGS_TEXT_SIZE)),
    );
}

pub(super) fn path_text(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

pub(super) fn input_path(input: &str) -> PathBuf {
    PathBuf::from(input.trim().trim_matches('"'))
}

pub(super) fn optional_path(input: &str) -> Option<PathBuf> {
    let path = input_path(input);
    (!path.as_os_str().is_empty()).then_some(path)
}
