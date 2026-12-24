use eframe::egui::{FontId, Pos2, Rect, vec2};

#[derive(Clone, Copy)]
pub(super) struct ReferenceLayout {
    pub(super) origin: Pos2,
    pub(super) scale: f32,
}

impl ReferenceLayout {
    pub(super) fn new(viewport: Rect) -> Self {
        Self::fit(viewport, 1.0)
    }

    pub(super) fn lobby(viewport: Rect) -> Self {
        Self::fit(viewport, 0.95)
    }

    fn fit(viewport: Rect, size: f32) -> Self {
        let scale = (viewport.width() / 1920.0).min(viewport.height() / 1080.0) * size;
        Self {
            origin: viewport.center() - vec2(960.0, 540.0) * scale,
            scale,
        }
    }

    pub(super) fn rect(self, x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect::from_min_size(
            self.origin + vec2(x, y) * self.scale,
            vec2(width, height) * self.scale,
        )
    }

    pub(super) fn size(self, value: f32) -> f32 {
        value * self.scale
    }
    pub(super) fn font(self, size: f32) -> FontId {
        FontId::proportional(self.size(size))
    }
    pub(super) fn to_reference(self, point: Pos2) -> Pos2 {
        Pos2::ZERO + (point - self.origin) / self.scale
    }
}
