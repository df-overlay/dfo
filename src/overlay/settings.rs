mod rows;
use rows::{choice_text, page_rows, setting_descriptions};

use super::{ACCENT, EDGE, MUTED, ReferenceLayout, TEXT, preferred};
use crate::platform::settings_chrome::SettingsFrame;
use crate::platform::windows::PointerAction;
use df_overlay::{schema::Setting, store::SettingsData};
use eframe::egui::{
    self, Color32, Pos2, Rect, RichText, ScrollArea, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use std::{collections::BTreeMap, sync::Arc};

const ROW_HEIGHT: f32 = 37.0;
const PANEL: Color32 = Color32::from_rgb(21, 32, 40);

use df_overlay::schema::{SettingsPage as Page, SettingsPages};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tab {
    main: usize,
    sub: usize,
}

impl Tab {
    fn page(self, pages: &SettingsPages) -> Page {
        pages.tabs[self.main].1[self.sub].1
    }

    fn title(self, pages: &SettingsPages) -> String {
        let (main, pages) = &pages.tabs[self.main];
        let sub = &pages[self.sub].0;
        if sub.is_empty() {
            main.clone()
        } else {
            format!("{main}  /  {sub}")
        }
    }
}

trait PageLayout {
    fn panel_bounds(self, list_bottom: f32) -> (f32, f32, f32);
    fn key_layout_name(self) -> Option<&'static str>;
}
impl PageLayout for Page {
    fn panel_bounds(self, list_bottom: f32) -> (f32, f32, f32) {
        match self {
            Self::CombatKeys | Self::InterfaceKeys | Self::VehicleKeys => {
                (1213.0, 395.0, list_bottom)
            }
            Self::Video => (1213.0, 155.0, 753.0),
            _ => (1213.0, 155.0, list_bottom),
        }
    }

    fn key_layout_name(self) -> Option<&'static str> {
        Some(match self {
            Self::CombatKeys => "CombatKeys",
            Self::InterfaceKeys => "InterfaceKeys",
            Self::VehicleKeys => "VehicleKeys",
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Entry {
    Setting(usize),
    Text(usize),
    Magnification(usize),
    KeyLabel {
        page: &'static str,
        group: usize,
        row: usize,
    },
}

impl Entry {
    fn labels(self, catalog: &SettingsData) -> (&str, &str) {
        match self {
            Self::Setting(index) => {
                let row = &catalog.cn_settings_catalog[index];
                (&row.ko_title, &row.cn_title)
            }
            Self::Text(index) => {
                let row = &catalog.settings_strings[index];
                (&row.ko, &row.cn)
            }
            Self::Magnification(index) => {
                let [cn, ko] = &catalog.settings_layout().pages.magnification_labels[index];
                (ko, cn)
            }
            Self::KeyLabel { page, group, row } => {
                let [cn, ko] = &catalog.settings_layout().key_pages[page][group].1[row];
                (ko, cn)
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowAnchor {
    List,
    GameplayRoulette,
    GameplaySort,
}

struct Row {
    entry: Entry,
    center: f32,
    anchor: RowAnchor,
}

struct Details {
    geometry: (f32, f32, f32),
    rows: Vec<Vec<Arc<egui::Galley>>>,
    max_height: f32,
}

impl Details {
    fn measure(
        ui: &Ui,
        l: ReferenceLayout,
        catalog: &SettingsData,
        rows: &[Row],
        geometry: (f32, f32, f32),
    ) -> Self {
        let (width, _, _) = geometry;
        let gap = ui.spacing().item_spacing.y;
        let layout = |text: &str, size, color| {
            ui.painter()
                .layout(text.to_owned(), l.font(size), color, width)
        };
        let rows: Vec<_> = rows
            .iter()
            .map(|row| {
                let (ko, _) = row.entry.labels(catalog);
                let mut lines = vec![layout(preferred(ko, "", "번역 미확인"), 22.0, TEXT)];
                if let Entry::Setting(index) = row.entry {
                    let setting = &catalog.cn_settings_catalog[index];
                    lines.extend(
                        setting_descriptions(catalog, setting)
                            .into_iter()
                            .map(|text| layout(text, 16.0, MUTED)),
                    );
                    if let Some(options) = choice_text(catalog, setting) {
                        lines.push(layout("선택지", 14.0, ACCENT));
                        lines.push(layout(&options, 15.0, TEXT));
                    }
                }
                lines
            })
            .collect();
        let max_height = rows
            .iter()
            .map(|lines| {
                lines.iter().map(|line| line.size().y).sum::<f32>()
                    + gap * lines.len().saturating_sub(1) as f32
            })
            .fold(0.0, f32::max);
        Self {
            geometry,
            rows,
            max_height,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct ScrollPosition {
    offset: f32,
    range: f32,
}

impl ScrollPosition {
    fn fraction(self) -> f32 {
        if self.range == 0.0 {
            0.0
        } else {
            (self.offset / self.range).clamp(0.0, 1.0)
        }
    }
}

#[derive(Default)]
pub(super) struct SettingsGuide {
    pages: SettingsPages,
    frame: Option<SettingsFrame>,
    tab: Option<Tab>,
    rows: Vec<Row>,
    scrolls: BTreeMap<Page, ScrollPosition>,
    scroll_thumb_range: Option<f32>,
    gameplay_sort_body: Option<f32>,
    press: Option<Pos2>,
    selected: Option<usize>,
    sync_list: bool,
    snap_list: bool,
    details: Option<Details>,
    recognition_lost: bool,
    scrollbar_missing_since: Option<std::time::Instant>,
}

impl SettingsGuide {
    pub(super) fn set_frame(&mut self, frame: SettingsFrame) {
        if self.frame.is_some_and(|previous| previous != frame) {
            self.scrolls.clear();
            self.scroll_thumb_range = None;
            self.gameplay_sort_body = None;
            self.press = None;
            self.selected = None;
            self.details = None;
        }
        self.frame = Some(frame);
    }

    pub(super) fn layout(&self, canvas: Rect, dpi: f32) -> ReferenceLayout {
        let Some(frame) = self.frame else {
            return ReferenceLayout::new(canvas);
        };
        let ([x, y], scale, _) = frame.geometry(self.pages.list_bottom);
        ReferenceLayout {
            origin: canvas.min + vec2(x, y) / dpi,
            scale: scale / dpi,
        }
    }

    fn list_bottom(&self) -> f32 {
        self.frame.map_or(self.pages.list_bottom, |frame| {
            frame.geometry(self.pages.list_bottom).2
        })
    }

    pub(super) fn new(catalog: &SettingsData) -> Self {
        Self {
            pages: catalog.settings_layout().pages.clone(),
            ..Default::default()
        }
    }

    pub(super) fn input(
        &mut self,
        action: PointerAction,
        point: Option<Pos2>,
        catalog: &SettingsData,
    ) {
        match action {
            PointerAction::ChromeLost => {
                self.recognition_lost = true;
                self.press = None;
                self.selected = None;
                self.scroll_thumb_range = None;
            }
            PointerAction::Reset => {
                self.press = None;
                self.scroll_thumb_range = None;
                self.selected = None;
            }
            PointerAction::Move => self.follow_pointer(point),
            PointerAction::Primary(true) => self.press = point,
            PointerAction::Primary(false) => {
                let start = self.press.take();
                if let (Some(start), Some(point)) = (start, point) {
                    if let Some(tab) = clicked_tab(point, self.tab, &self.pages)
                        && clicked_tab(start, self.tab, &self.pages) == Some(tab)
                    {
                        self.select_tab(tab, catalog);
                    } else if let Some(index) = self.row_at(point)
                        && self.row_at(start) == Some(index)
                    {
                        self.selected = Some(index);
                        self.sync_list = true;
                    }
                }
            }
            PointerAction::Wheel(delta) => {
                if self
                    .scrollbar_missing_since
                    .is_some_and(|since| since.elapsed() >= std::time::Duration::from_millis(500))
                {
                    self.scroll_thumb_range = None;
                }
                if self.scroll_thumb_range.is_none()
                    && let Some(tab) = self.tab
                    && point.is_some_and(|point| {
                        list_contains(
                            &self.pages,
                            tab.page(&self.pages),
                            point,
                            self.list_bottom(),
                        )
                    })
                {
                    self.scroll(
                        tab.page(&self.pages),
                        -f32::from(delta) * self.pages.wheel_step / 120.0,
                    );
                    self.follow_pointer(point);
                }
            }
            PointerAction::Chrome(chrome) => {
                self.set_frame(chrome.frame);
                self.recognition_lost = false;
                let Some((_, pages)) = self.pages.tabs.get(chrome.main) else {
                    return;
                };
                let sub = chrome
                    .sub
                    .filter(|&sub| sub < pages.len())
                    .or_else(|| {
                        self.tab
                            .filter(|tab| tab.main == chrome.main)
                            .map(|tab| tab.sub)
                    })
                    .unwrap_or(0);
                let tab = Tab {
                    main: chrome.main,
                    sub,
                };
                self.select_tab(tab, catalog);
                if let Some(thumb) = chrome.scroll {
                    self.scrollbar_missing_since = None;
                    let page = tab.page(&self.pages);
                    self.follow_native_scroll(
                        page,
                        thumb.fraction(),
                        thumb.estimated_range(self.list_bottom() - self.pages.list_top(page)),
                    );
                } else {
                    self.scrollbar_missing_since
                        .get_or_insert_with(std::time::Instant::now);
                }
                self.follow_pointer(point);
            }
        }
    }

    fn select_tab(&mut self, tab: Tab, catalog: &SettingsData) {
        if self.tab == Some(tab) {
            return;
        }
        self.rows = page_rows(tab.page(&self.pages), catalog);
        self.details = None;
        self.tab = Some(tab);
        self.scroll_thumb_range = None;
        self.scrollbar_missing_since = None;
        self.gameplay_sort_body = None;
        self.selected = None;
        self.scroll(tab.page(&self.pages), 0.0);
        self.sync_list = true;
    }

    fn position(&self, page: Page) -> ScrollPosition {
        self.scrolls.get(&page).copied().unwrap_or_default()
    }

    fn scroll(&mut self, page: Page, delta: f32) {
        let previous = self.position(page);
        let range = if previous.range > 0.0 {
            previous.range
        } else {
            self.scroll_limit(page)
        };
        let offset = (previous.offset + delta).clamp(0.0, range);
        self.set_scroll(page, ScrollPosition { offset, range });
    }

    fn scroll_limit(&self, page: Page) -> f32 {
        match page {
            Page::Game => (self.pages.game_scroll_range + self.pages.list_bottom
                - self.list_bottom())
            .max(0.0),
            _ => self
                .rows
                .iter()
                .map(|row| row.center)
                .reduce(f32::max)
                .map_or(0.0, |last| {
                    (last + self.pages.row_height / 2.0 - self.list_bottom()).max(0.0)
                }),
        }
    }

    fn follow_native_scroll(&mut self, page: Page, fraction: f32, estimated: f32) {
        let measured = self.scroll_limit(page);
        let range = if page == Page::Game {
            self.gameplay_scroll_range(measured, estimated)
        } else {
            observed_scroll_range(measured, estimated, self.scroll_thumb_range)
        };
        let Some(range) = range else {
            return;
        };
        self.scroll_thumb_range = Some(range);
        let range = if page != Page::Game && fraction == 1.0 && measured > 0.0 {
            measured
        } else {
            range
        };
        if self.set_scroll(
            page,
            ScrollPosition {
                offset: fraction * range,
                range,
            },
        ) {
            self.snap_list = true;
        }
    }

    fn gameplay_scroll_range(&mut self, fallback: f32, estimated: f32) -> Option<f32> {
        if !(fallback * 0.5..=fallback * 2.0).contains(&estimated) {
            return None;
        }
        if let Some(previous) = self.scroll_thumb_range {
            let change = estimated - previous;
            let expected = self
                .gameplay_sort_body
                .map_or(self.pages.sort_body_height, |height| -height);
            if (change - expected).abs() <= self.pages.row_height {
                self.gameplay_sort_body = (change > 0.0).then_some(change);
                return Some(estimated);
            }
            return scroll_range_agrees(estimated, previous).then_some(previous);
        }

        let nominal_collapsed =
            self.pages.roulette_top + self.pages.roulette_height - self.list_bottom();
        self.gameplay_sort_body = (estimated
            > nominal_collapsed + self.pages.sort_body_height / 2.0)
            .then_some(self.pages.sort_body_height);
        Some(estimated)
    }

    fn set_scroll(&mut self, page: Page, position: ScrollPosition) -> bool {
        let changed = self.scrolls.insert(page, position) != Some(position);
        self.sync_list |= changed;
        changed
    }

    fn row_at(&self, point: Pos2) -> Option<usize> {
        let page = self.tab?.page(&self.pages);
        if !list_contains(&self.pages, page, point, self.list_bottom()) {
            return None;
        }
        let y = point.y + self.position(page).offset;
        let roulette_top = self
            .scroll_thumb_range
            .map_or(self.pages.roulette_top, |range| {
                self.list_bottom() + range - self.pages.roulette_height
            });
        let tolerance = if page.key_layout_name().is_some() {
            27.0
        } else {
            self.pages.row_height / 2.0
        };
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let center = match row.anchor {
                    RowAnchor::List => row.center,
                    RowAnchor::GameplayRoulette => roulette_top + row.center,
                    RowAnchor::GameplaySort => {
                        roulette_top + row.center - self.gameplay_sort_body.unwrap_or_default()
                    }
                };
                let distance = (center - y).abs();
                (distance <= tolerance).then_some((index, distance, row.anchor != RowAnchor::List))
            })
            .min_by(|left, right| {
                right
                    .2
                    .cmp(&left.2)
                    .then_with(|| left.1.total_cmp(&right.1))
            })
            .map(|(index, _, _)| index)
    }

    fn follow_pointer(&mut self, point: Option<Pos2>) {
        if let Some(index) = point.and_then(|point| self.row_at(point))
            && self.selected != Some(index)
        {
            self.selected = Some(index);
            self.sync_list = true;
        }
    }

    pub(super) fn render(
        &mut self,
        ui: &mut Ui,
        l: ReferenceLayout,
        catalog: &SettingsData,
        regions: &mut Vec<Rect>,
    ) {
        if self.frame.is_none() || self.recognition_lost {
            return;
        }
        let Some(tab) = self.tab else {
            return;
        };
        if tab.page(&self.pages) == Page::Hidden {
            return;
        }
        let (left, top, bottom) = tab.page(&self.pages).panel_bounds(self.pages.list_bottom);
        let bottom = if bottom == self.pages.list_bottom {
            self.list_bottom()
        } else {
            bottom
        };
        let panel = l.rect(left, top, 1832.0 - left, bottom - top);
        regions.push(panel);
        let visible = ui.clip_rect().intersect(panel);
        if !visible.is_positive() {
            return;
        }
        let painter = ui.painter_at(visible);
        painter.rect(
            panel,
            0.0,
            PANEL,
            Stroke::new(1.0_f32, EDGE),
            StrokeKind::Inside,
        );
        let content = panel.shrink(l.size(17.0));
        ui.scope_builder(
            UiBuilder::new().id_salt("settings-guide").max_rect(content),
            |ui| {
                ui.set_clip_rect(visible);
                ui.spacing_mut().item_spacing = vec2(l.size(7.0), l.size(7.0));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tab.title(&self.pages))
                            .size(l.size(19.0))
                            .color(ACCENT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let reset = ui.button(RichText::new("영점 조절").size(l.size(14.0)));
                        if reset
                            .on_hover_text("맨 위로 스크롤 한 뒤 클릭하여 영점을 조절하세요")
                            .clicked()
                        {
                            self.scrolls.remove(&tab.page(&self.pages));
                            self.selected = None;
                            self.scroll(tab.page(&self.pages), 0.0);
                            self.sync_list = true;
                        }
                    });
                });
                ui.separator();

                if self.rows.is_empty() {
                    ui.label(
                        RichText::new("이 탭에서 표시할 번역 항목을 찾지 못했습니다.")
                            .size(l.size(16.0))
                            .color(MUTED),
                    );
                    return;
                }
                let selected = self.selected;
                let bottom = content.bottom().min(visible.bottom());
                let geometry = (
                    (ui.available_width() - l.size(9.0)).max(1.0),
                    l.scale,
                    ui.ctx().pixels_per_point(),
                );
                if self
                    .details
                    .as_ref()
                    .is_none_or(|details| details.geometry != geometry)
                {
                    self.details = Some(Details::measure(ui, l, catalog, &self.rows, geometry));
                    self.sync_list = true;
                }
                let details = self.details.as_ref().unwrap();
                let limit = (bottom
                    - ui.available_rect_before_wrap().top()
                    - l.size((ROW_HEIGHT + 7.0) * 3.0 + 18.0))
                .max(l.size(27.0));
                let detail_height = details.max_height.min(limit).ceil();
                ui.allocate_ui(vec2(ui.available_width(), detail_height), |ui| {
                    ui.set_min_height(detail_height);
                    if let Some(index) = selected {
                        ScrollArea::vertical()
                            .id_salt(("settings-description", self.rows[index].entry))
                            .max_height(detail_height)
                            .min_scrolled_height(0.0)
                            .show(ui, |ui| {
                                for line in &details.rows[index] {
                                    ui.label(line.clone());
                                }
                            });
                    } else {
                        ui.label(
                            RichText::new("항목에 마우스를 올리거나 아래 목록에서 선택하세요.")
                                .size(l.size(16.0))
                                .color(MUTED),
                        );
                    }
                });
                ui.separator();

                let height = l.size(ROW_HEIGHT).max(ui.spacing().interact_size.y).max(
                    ui.fonts_mut(|fonts| fonts.row_height(&l.font(16.0)))
                        + 2.0 * ui.spacing().button_padding.y,
                );
                let available = (bottom - ui.available_rect_before_wrap().top()).max(0.0);
                let position = self.position(tab.page(&self.pages));
                let fraction = (position.range > 0.0).then(|| position.fraction());
                let mut sync = std::mem::take(&mut self.sync_list);
                let snap = std::mem::take(&mut self.snap_list);
                ScrollArea::vertical()
                    .id_salt(("settings-list", tab.page(&self.pages)))
                    .auto_shrink([false, false])
                    .max_height(available)
                    .min_scrolled_height(0.0)
                    .stick_to_bottom(fraction == Some(1.0))
                    .show_rows(ui, height, self.rows.len(), |ui, visible_rows| {
                        let stride = height + ui.spacing().item_spacing.y;
                        let top = ui.cursor().top() - visible_rows.start as f32 * stride;
                        for index in visible_rows {
                            let row = &self.rows[index];
                            let (ko, cn) = row.entry.labels(catalog);
                            let title = preferred(ko, cn, "번역 미확인");
                            let button = egui::Button::new(RichText::new(title).size(l.size(16.0)))
                                .selected(selected == Some(index))
                                .wrap_mode(egui::TextWrapMode::Truncate);
                            let response = ui.add_sized([ui.available_width(), height], button);
                            if response.clicked() && self.selected != Some(index) {
                                self.selected = Some(index);
                                sync = true;
                                ui.ctx().request_repaint();
                            }
                        }
                        if sync {
                            let selected_range = self.selected.filter(|_| !snap).map(|index| {
                                egui::Rangef::new(
                                    index as f32 * stride,
                                    index as f32 * stride + height,
                                )
                            });
                            let list_height = (self.rows.len() as f32 * stride
                                - ui.spacing().item_spacing.y)
                                .max(0.0);
                            let target = translation_offset(
                                fraction,
                                available,
                                list_height,
                                selected_range,
                            );

                            let center = pos2(
                                ui.max_rect().center().x,
                                top + target + ui.clip_rect().height() * 0.5,
                            );
                            let animation = if snap {
                                egui::style::ScrollAnimation::none()
                            } else {
                                egui::style::ScrollAnimation::duration(0.13)
                            };
                            ui.scroll_to_rect_animation(
                                Rect::from_min_max(center, center),
                                Some(egui::Align::Center),
                                animation,
                            );
                        }
                    });
            },
        );
    }
}

fn list_contains(pages: &SettingsPages, page: Page, point: Pos2, bottom: f32) -> bool {
    Rect::from_min_max(
        pos2(pages.list_x[0], pages.list_top(page)),
        pos2(pages.list_x[1], bottom),
    )
    .contains(point)
}

fn observed_scroll_range(measured: f32, estimated: f32, previous: Option<f32>) -> Option<f32> {
    if scroll_range_agrees(estimated, measured) {
        return Some(measured);
    }
    if let Some(range) = previous {
        return scroll_range_agrees(estimated, range).then_some(range);
    }
    (measured > 0.0 && (measured * 0.5..=measured * 2.0).contains(&estimated)).then_some(estimated)
}

fn scroll_range_agrees(estimated: f32, range: f32) -> bool {
    (estimated - range).abs() <= 0.12 * range + 32.0
}

fn translation_offset(
    fraction: Option<f32>,
    viewport: f32,
    content: f32,
    selected: Option<egui::Rangef>,
) -> f32 {
    let max = (content - viewport).max(0.0);
    match fraction {
        Some(0.0) => 0.0,
        Some(1.0) => max,
        _ => selected.map_or_else(
            || fraction.unwrap_or_default() * max,
            |row| (row.center() - viewport * 0.5).clamp(0.0, max),
        ),
    }
}

fn clicked_tab(point: Pos2, current: Option<Tab>, pages: &SettingsPages) -> Option<Tab> {
    let slot = |count: usize| {
        let x = point.x - pages.tab_left;
        (x >= 0.0 && x < pages.tab_width * count as f32).then(|| (x / pages.tab_width) as usize)
    };
    if (pages.main_tab_y[0]..pages.main_tab_y[1]).contains(&point.y) {
        let main = slot(pages.tabs.len())?;
        return Some(
            current
                .filter(|tab| tab.main == main)
                .unwrap_or(Tab { main, sub: 0 }),
        );
    }
    let current = current?;
    let children = &pages.tabs[current.main].1;
    if children.len() > 1 && (pages.sub_tab_y[0]..pages.sub_tab_y[1]).contains(&point.y) {
        return Some(Tab {
            main: current.main,
            sub: slot(children.len())?,
        });
    }
    None
}
