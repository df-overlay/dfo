use eframe::egui::{self, Color32, ColorImage, Context, TextureHandle};
use std::sync::Arc;

pub const LOGO: &[u8] = include_bytes!("../assets/dfo.png");

#[derive(Clone, Copy)]
pub enum MissionIcon {
    Pending,
    Complete,
    Lock,
    Diamond,
    Star,
    Objective,
    Chevron,
}

impl MissionIcon {
    pub fn paint(self, painter: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
        if matches!(self, Self::Objective) {
            objective_marker(painter, center, size, color);
        } else {
            self.paint_flipped(painter, center, size, color, false);
        }
    }

    pub fn paint_flipped(
        self,
        painter: &egui::Painter,
        center: egui::Pos2,
        size: f32,
        color: Color32,
        flip: bool,
    ) {
        let texture = mission_texture(
            painter.ctx(),
            "mission-icons",
            include_bytes!("../assets/mission-icons.png"),
        );
        let index = self as u8 as f32;
        let (top, bottom) = if flip { (1.0, 0.0) } else { (0.0, 1.0) };
        let uv = egui::Rect::from_min_max(
            egui::pos2(index / 7.0, top),
            egui::pos2((index + 1.0) / 7.0, bottom),
        );
        painter.image(
            texture.id(),
            egui::Rect::from_center_size(center, egui::Vec2::splat(size)),
            uv,
            color,
        );
    }
}

fn objective_marker(painter: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    let scale = size / 28.0;
    let point = |x, y| center + egui::vec2(x, y) * scale;
    let outline = Color32::from_rgb(
        (color.r() as f32 * 0.81) as u8,
        (color.g() as f32 * 0.77) as u8,
        (color.b() as f32 * 0.76) as u8,
    );
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 12);
    painter.add(egui::Shape::convex_polygon(
        vec![
            point(0.0, -10.0),
            point(10.2, 0.1),
            point(0.0, 10.2),
            point(-10.2, 0.1),
        ],
        fill,
        egui::Stroke::new((1.1 * scale).max(0.65), outline),
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            point(-1.35, -4.4),
            point(1.35, -4.4),
            point(0.8, 1.5),
            point(-0.8, 1.5),
        ],
        color,
        egui::Stroke::NONE,
    ));
    painter.circle_filled(point(0.0, 4.2), 1.2 * scale, color);
}

pub fn objective_complete(painter: &egui::Painter, center: egui::Pos2, width: f32) {
    let texture = mission_texture(
        painter.ctx(),
        "objective-complete",
        include_bytes!("../assets/objective-complete.png"),
    );
    let size = egui::vec2(width, width / texture.aspect_ratio());
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    painter.image(
        texture.id(),
        egui::Rect::from_center_size(center, size),
        uv,
        Color32::WHITE,
    );
}

pub fn mission_emblem(painter: &egui::Painter, rect: egui::Rect) {
    let texture = mission_texture(
        painter.ctx(),
        "mission-emblem",
        include_bytes!("../assets/mission-emblem.png"),
    );
    let width = rect.width().min(rect.height() * texture.aspect_ratio());
    let size = egui::vec2(width, width / texture.aspect_ratio());
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    painter.image(
        texture.id(),
        egui::Rect::from_center_size(rect.center(), size),
        uv,
        Color32::from_rgb(152, 166, 174),
    );
}

fn mission_texture(ctx: &Context, name: &str, bytes: &[u8]) -> TextureHandle {
    cached_texture(ctx, name, bytes, false)
}

pub(crate) fn lobby_texture(ctx: &Context, name: &str, bytes: &[u8]) -> TextureHandle {
    cached_texture(ctx, name, bytes, true)
}

pub(crate) fn release_lobby_textures(ctx: &Context) {
    ctx.data_mut(|data| {
        data.remove::<LobbyCache>(egui::Id::unique("lobby-textures"));
    });
}

const LOBBY_TEXTURE_BUDGET: usize = 24 * 1024 * 1024;
#[derive(Clone, Default)]
struct LobbyCache {
    textures: Vec<(egui::Id, TextureHandle, usize, u64)>,
    clock: u64,
}

fn cached_texture(ctx: &Context, name: &str, bytes: &[u8], lobby: bool) -> TextureHandle {
    let max_side =
        ((ctx.content_rect().height() * ctx.pixels_per_point() * 0.85 / 128.0).ceil() as u32 * 128)
            .clamp(512, 2048);
    let id = if lobby {
        egui::Id::unique((name, max_side))
    } else {
        egui::Id::unique(name)
    };
    let cached = if lobby {
        ctx.data_mut(|data| {
            let cache =
                data.get_temp_mut_or_default::<LobbyCache>(egui::Id::unique("lobby-textures"));
            cache.clock += 1;
            let entry = cache.textures.iter_mut().find(|entry| entry.0 == id)?;
            entry.3 = cache.clock;
            Some(entry.1.clone())
        })
    } else {
        ctx.data(|data| data.get_temp::<TextureHandle>(id))
    };
    cached.unwrap_or_else(|| {
        let image = image::load_from_memory(bytes).expect("embedded mission art");
        let image = if lobby && image.width().max(image.height()) > max_side {
            image.thumbnail(max_side, max_side)
        } else {
            image
        };
        let image = image.into_rgba8();
        let bytes = image.len();
        let pixels = ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            &image,
        );
        let texture = ctx.load_texture(name, pixels, egui::TextureOptions::LINEAR);
        ctx.data_mut(|data| {
            if lobby {
                let cache =
                    data.get_temp_mut_or_default::<LobbyCache>(egui::Id::unique("lobby-textures"));
                while !cache.textures.is_empty()
                    && cache.textures.iter().map(|entry| entry.2).sum::<usize>() + bytes
                        > LOBBY_TEXTURE_BUDGET
                {
                    let oldest = cache
                        .textures
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, entry)| entry.3)
                        .unwrap()
                        .0;
                    drop(cache.textures.swap_remove(oldest));
                }
                cache.clock += 1;
                cache
                    .textures
                    .push((id, texture.clone(), bytes, cache.clock));
            } else {
                data.insert_temp(id, texture.clone());
            }
        });
        texture
    })
}

pub fn department_background(ctx: &Context, merchant_id: u64) -> Option<TextureHandle> {
    let (name, bytes): (&str, &[u8]) = match merchant_id {
        1 => (
            "department-combat",
            include_bytes!("../assets/department/combat.png"),
        ),
        2 => (
            "department-medical",
            include_bytes!("../assets/department/medical.png"),
        ),
        4 => (
            "department-tactical",
            include_bytes!("../assets/department/tactical.png"),
        ),
        3 => (
            "department-logistics",
            include_bytes!("../assets/department/logistics.png"),
        ),
        5 => (
            "department-research",
            include_bytes!("../assets/department/research.png"),
        ),
        _ => return None,
    };
    Some(lobby_texture(ctx, name, bytes))
}

pub fn department_banner(ctx: &Context, merchant_id: u64) -> Option<TextureHandle> {
    let (name, bytes): (&str, &[u8]) = match merchant_id {
        1 => (
            "department-banner-combat",
            include_bytes!("../assets/department/banner-combat.png"),
        ),
        2 => (
            "department-banner-medical",
            include_bytes!("../assets/department/banner-medical.png"),
        ),
        4 => (
            "department-banner-tactical",
            include_bytes!("../assets/department/banner-tactical.png"),
        ),
        3 => (
            "department-banner-logistics",
            include_bytes!("../assets/department/banner-logistics.png"),
        ),
        5 => (
            "department-banner-research",
            include_bytes!("../assets/department/banner-research.png"),
        ),
        _ => return None,
    };
    Some(lobby_texture(ctx, name, bytes))
}

pub fn department_map_background(ctx: &Context, map: &str) -> Option<TextureHandle> {
    let (name, bytes): (&str, &[u8]) = match map {
        "제로 댐" => (
            "department-map-zero-dam",
            include_bytes!("../assets/department/maps/zero-dam.png"),
        ),
        "롱보우 계곡" => (
            "department-map-layali-grove",
            include_bytes!("../assets/department/maps/layali-grove.png"),
        ),
        "브락케쉬" => (
            "department-map-brakkesh",
            include_bytes!("../assets/department/maps/brakkesh.png"),
        ),
        "스페이스 시티" => (
            "department-map-space-city",
            include_bytes!("../assets/department/maps/space-city.png"),
        ),
        "타이드 교도소" => (
            "department-map-tide-prison",
            include_bytes!("../assets/department/maps/tide-prison.png"),
        ),
        "기타 임무" => (
            "department-map-other",
            include_bytes!("../assets/department/maps/other.png"),
        ),
        _ => return None,
    };
    Some(lobby_texture(ctx, name, bytes))
}

pub fn back_arrow(painter: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    let tip = center - egui::vec2(size * 0.42, 0.0);
    let stroke = egui::Stroke::new((size / 9.0).max(1.0), color);
    painter.line_segment([tip, center + egui::vec2(size * 0.42, 0.0)], stroke);
    for direction in [-1.0, 1.0] {
        painter.line_segment(
            [tip, tip + egui::vec2(size * 0.34, direction * size * 0.34)],
            stroke,
        );
    }
}

pub fn settings_gear(painter: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    let step = std::f32::consts::TAU / 8.0;
    let stroke = egui::Stroke::new((size / 13.0).max(1.0), color);
    let mut outline = Vec::with_capacity(32);
    for tooth in 0..8 {
        for (angle, radius) in [(-0.5, 0.36), (-0.22, 0.46), (0.22, 0.46), (0.5, 0.36)] {
            let angle = step * (tooth as f32 + angle);
            outline.push(center + egui::vec2(angle.cos(), angle.sin()) * (size * radius));
        }
    }
    painter.add(egui::Shape::closed_line(outline, stroke));
    painter.circle_stroke(center, size * 0.16, stroke);
}

pub fn window_icon() -> Arc<egui::IconData> {
    let image = image::load_from_memory(LOGO)
        .expect("embedded DFO icon")
        .into_rgba8();
    Arc::new(egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

pub fn logo_texture(ctx: &Context) -> TextureHandle {
    let logo = window_icon();
    let pixels =
        ColorImage::from_rgba_unmultiplied([logo.width as usize, logo.height as usize], &logo.rgba);
    ctx.load_texture("dfo-logo", pixels, egui::TextureOptions::NEAREST)
}

pub fn wordmark_texture(ctx: &Context) -> TextureHandle {
    pixel_text_texture(ctx, "dfo-wordmark", "DELTA FORCE OVERLAY")
}

pub fn version_texture(ctx: &Context) -> TextureHandle {
    pixel_text_texture(
        ctx,
        "dfo-version",
        &format!("v{}", df_overlay::updates::APP_VERSION),
    )
}

fn pixel_text_texture(ctx: &Context, name: &str, text: &str) -> TextureHandle {
    let mut pixels = ColorImage::filled([text.len() * 6 + 1, 10], Color32::TRANSPARENT);
    for (depth, color) in [
        (2, Color32::from_rgb(36, 82, 74)),
        (1, Color32::from_rgb(83, 157, 133)),
        (0, Color32::from_rgb(203, 245, 222)),
    ] {
        for (index, letter) in text.bytes().enumerate() {
            for (y, row) in letter_rows(letter).into_iter().enumerate() {
                for x in 0..5 {
                    if row & (1 << (4 - x)) != 0 {
                        pixels[(index * 6 + x + depth, y + depth)] = color;
                    }
                }
            }
        }
    }
    ctx.load_texture(name, pixels, egui::TextureOptions::NEAREST)
}

fn letter_rows(letter: u8) -> [u8; 7] {
    match letter {
        b'0' => [14, 17, 19, 21, 25, 17, 14],
        b'1' => [4, 12, 4, 4, 4, 4, 14],
        b'2' => [14, 17, 1, 2, 4, 8, 31],
        b'3' => [30, 1, 1, 14, 1, 1, 30],
        b'4' => [2, 6, 10, 18, 31, 2, 2],
        b'5' => [31, 16, 16, 30, 1, 1, 30],
        b'6' => [14, 16, 16, 30, 17, 17, 14],
        b'7' => [31, 1, 2, 4, 8, 8, 8],
        b'8' => [14, 17, 17, 14, 17, 17, 14],
        b'9' => [14, 17, 17, 15, 1, 1, 14],
        b'.' => [0, 0, 0, 0, 0, 4, 4],
        b'v' => [0, 0, 17, 17, 17, 10, 4],
        b'A' => [14, 17, 17, 31, 17, 17, 17],
        b'C' => [15, 16, 16, 16, 16, 16, 15],
        b'D' => [30, 17, 17, 17, 17, 17, 30],
        b'E' => [31, 16, 16, 30, 16, 16, 31],
        b'F' => [31, 16, 16, 30, 16, 16, 16],
        b'L' => [16, 16, 16, 16, 16, 16, 31],
        b'O' => [14, 17, 17, 17, 17, 17, 14],
        b'R' => [30, 17, 17, 30, 20, 18, 17],
        b'T' => [31, 4, 4, 4, 4, 4, 4],
        b'V' => [17, 17, 17, 17, 17, 10, 4],
        b'Y' => [17, 17, 10, 4, 4, 4, 4],
        _ => [0; 7],
    }
}
