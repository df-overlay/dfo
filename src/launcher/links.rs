use super::{DIM, MINT};
use crate::platform::windows;
use df_overlay::updates;
use eframe::egui::{
    self, Align2, Color32, ColorImage, Context, FontId, Rect, Sense, TextureHandle, Ui, vec2,
};
use std::path::Path;

pub(super) struct Links {
    github: TextureHandle,
    kofi: TextureHandle,
    repository: Option<String>,
}

impl Links {
    pub fn new(ctx: &Context) -> Self {
        Self {
            github: icon(
                ctx,
                "github-link",
                include_bytes!("../../assets/links/github.png"),
            ),
            kofi: icon(
                ctx,
                "kofi-link",
                include_bytes!("../../assets/links/kofi.png"),
            ),
            repository: updates::app_repository_url(),
        }
    }

    pub fn show(&self, ui: &mut Ui, width: f32, log_dir: &Path) {
        let (row, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
        link(
            ui,
            row,
            false,
            "소스코드",
            &self.github,
            self.repository.as_deref(),
            log_dir,
        );
        link(
            ui,
            row,
            true,
            "후원하기",
            &self.kofi,
            Some("https://ko-fi.com/manbo"),
            log_dir,
        );
    }
}

fn icon(ctx: &Context, name: &str, bytes: &[u8]) -> TextureHandle {
    let image = image::load_from_memory(bytes)
        .expect("embedded link icon")
        .thumbnail(64, 64)
        .into_rgba8();
    let pixels = ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        &image,
    );
    ctx.load_texture(name, pixels, egui::TextureOptions::LINEAR)
}

fn link(
    ui: &mut Ui,
    row: Rect,
    right: bool,
    label: &str,
    icon: &TextureHandle,
    url: Option<&str>,
    log_dir: &Path,
) {
    let font = FontId::proportional(14.0);
    let text_width = ui
        .painter()
        .layout_no_wrap(label.into(), font.clone(), DIM)
        .size()
        .x;
    let width = 20.0 + 7.0 + text_width;
    let left = if right {
        row.right() - width
    } else {
        row.left()
    };
    let rect = Rect::from_min_size(egui::pos2(left, row.top()), vec2(width, row.height()));
    let response = ui.interact(
        rect,
        ui.scope_id().with(label),
        if url.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, url.is_some(), label));
    let highlighted = url.is_some() && (response.hovered() || response.has_focus());
    let color = if highlighted { MINT } else { DIM };
    let size = vec2(20.0, 20.0 / icon.aspect_ratio());
    ui.painter().image(
        icon.id(),
        Rect::from_center_size(egui::pos2(left + 10.0, row.center().y), size),
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    let text_left = left + 27.0;
    ui.painter().text(
        egui::pos2(text_left, row.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        color,
    );
    if highlighted {
        ui.painter().hline(
            text_left..=rect.right(),
            row.bottom() - 2.0,
            egui::Stroke::new(1.0, color),
        );
    }
    if let Some(url) = url {
        let response = response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(url);
        if response.clicked() {
            if let Err(error) = super::window::open_website(url) {
                windows::log(log_dir, &format!("외부 링크 열기 실패: {error}"));
            }
        }
    }
}
