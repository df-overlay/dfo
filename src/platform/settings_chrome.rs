use df_overlay::schema::{SettingsPage, SettingsPages};
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLORONCOLOR, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HDC, HGDIOBJ, ReleaseDC, SRCCOPY,
    SelectObject, SetStretchBltMode, StretchBlt,
};

const TAB_HEIGHT: usize = 4;
const TAB_SAMPLES: usize = 144;
const SCROLL_WIDTH: usize = 9;
const SCROLL_SAMPLES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsChrome {
    pub main: usize,
    pub sub: Option<usize>,
    pub scroll: Option<ScrollThumb>,
    pub frame: SettingsFrame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsFrame(pub [i32; 4]);

impl Default for SettingsFrame {
    fn default() -> Self {
        Self([0, 0, 1920, 1080])
    }
}

impl SettingsFrame {
    fn for_ratio(width: i32, height: i32, numerator: i32, denominator: i32) -> Self {
        let w = width.min(height * numerator / denominator);
        let h = height.min(width * denominator / numerator);
        let (x, y) = ((width - w) / 2, (height - h) / 2);
        Self([x, y, x + w, y + h])
    }

    pub fn geometry(self, list_bottom: f32) -> ([f32; 2], f32, f32) {
        let [left, top, right, bottom] = self.0;
        let (width, height) = ((right - left) as f32, (bottom - top) as f32);
        let scale = (width / 1920.0).min(height / 1080.0).max(0.001);

        (
            [left as f32 + (width - 1920.0 * scale) / 2.0, top as f32],
            scale,
            height / scale - (1080.0 - list_bottom),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollThumb {
    start: usize,
    length: usize,
}

impl ScrollThumb {
    pub fn fraction(self) -> f32 {
        let travel = SCROLL_SAMPLES - self.length;

        let edge = (travel / 3).min(6);
        if travel == 0 || self.start <= edge {
            return 0.0;
        }
        if self.start + edge >= travel {
            return 1.0;
        }
        self.start as f32 / travel as f32
    }

    pub fn estimated_range(self, viewport: f32) -> f32 {
        viewport * (SCROLL_SAMPLES as f32 / self.length as f32 - 1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    NoHeader,
    NoActiveTab,
    CaptureFailed,
}

pub type Sample = Result<SettingsChrome, Miss>;

pub struct ChromeSampler {
    dc: HDC,
    bitmap: HGDIOBJ,
    previous: HGDIOBJ,
    pixels: *const u32,
    last_ratio: usize,
}

impl ChromeSampler {
    pub fn new() -> Option<Self> {
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        if dc.is_null() {
            return None;
        }
        let mut bits = null_mut();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: TAB_SAMPLES as i32,
                biHeight: -((SCROLL_SAMPLES + TAB_HEIGHT) as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let bitmap =
            unsafe { CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
        if bitmap.is_null() || bits.is_null() {
            unsafe {
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                DeleteDC(dc);
            }
            return None;
        }
        let previous = unsafe { SelectObject(dc, bitmap) };
        if previous.is_null() {
            unsafe {
                DeleteObject(bitmap);
                DeleteDC(dc);
            }
            return None;
        }
        unsafe {
            SetStretchBltMode(dc, COLORONCOLOR);
        }
        Some(Self {
            dc,
            bitmap,
            previous,
            pixels: bits.cast(),
            last_ratio: 0,
        })
    }

    pub fn sample(&mut self, client: [i32; 4], pages: &SettingsPages) -> Sample {
        let screen = ScreenDc::new().ok_or(Miss::CaptureFailed)?;
        self.sample_from(screen.0, client, pages)
    }

    fn sample_from(
        &mut self,
        screen: HDC,
        [left, top, right, bottom]: [i32; 4],
        pages: &SettingsPages,
    ) -> Sample {
        let mut miss = Miss::NoHeader;
        let ratios = [(16, 9), (16, 10), (4, 3)];

        let order = [
            self.last_ratio,
            (self.last_ratio + 1) % 3,
            (self.last_ratio + 2) % 3,
        ];
        for index in order {
            let (n, d) = ratios[index];
            let frame = SettingsFrame::for_ratio(right - left, bottom - top, n, d);
            match self.sample_frame(screen, [left, top], frame, pages) {
                Ok(chrome) => {
                    self.last_ratio = index;
                    return Ok(chrome);
                }
                Err(Miss::NoActiveTab) if index == self.last_ratio => miss = Miss::NoActiveTab,
                Err(Miss::CaptureFailed) if miss == Miss::NoHeader => miss = Miss::CaptureFailed,
                Err(_) => {}
            }
        }
        Err(miss)
    }

    fn sample_frame(
        &self,
        screen: HDC,
        [left, top]: [i32; 2],
        frame: SettingsFrame,
        pages: &SettingsPages,
    ) -> Sample {
        let ([x, y], scale, list_bottom) = frame.geometry(pages.list_bottom);
        if scale < 0.25 {
            return Err(Miss::CaptureFailed);
        }
        let (x, y) = (left as f32 + x, top as f32 + y);
        let copy = |[sx, sy, sw, sh]: [f32; 4], [dy, dw, dh]: [usize; 3]| unsafe {
            StretchBlt(
                self.dc,
                0,
                dy as i32,
                dw as i32,
                dh as i32,
                screen,
                (x + sx * scale).round() as i32,
                (y + sy * scale).round() as i32,
                (sw * scale).round().max(1.0) as i32,
                (sh * scale).round().max(1.0) as i32,
                SRCCOPY,
            ) != 0
        };
        let main_count = pages.tabs.len();
        let [y_main, h_main] = pages.main_sample;
        let [y_sub, h_sub] = pages.sub_sample;
        if !copy(
            [
                pages.tab_left,
                y_main,
                pages.tab_width * main_count as f32,
                h_main,
            ],
            [0, TAB_SAMPLES, TAB_HEIGHT],
        ) {
            return Err(Miss::CaptureFailed);
        }
        if unsafe { GdiFlush() } == 0 {
            return Err(Miss::CaptureFailed);
        }
        let tabs = self.pixels();
        if !settings_tab_rule(tabs, main_count) {
            return Err(Miss::NoHeader);
        }
        let main = active_tab(tabs, main_count).ok_or(Miss::NoActiveTab)?;
        let children = &pages.tabs[main].1;
        let sub_count = pages
            .tabs
            .iter()
            .map(|(_, sub)| sub.len())
            .max()
            .ok_or(Miss::NoActiveTab)?;
        let sub = if children.len() > 1
            && copy(
                [
                    pages.tab_left,
                    y_sub,
                    pages.tab_width * sub_count as f32,
                    h_sub,
                ],
                [0, TAB_SAMPLES, TAB_HEIGHT],
            ) {
            unsafe {
                GdiFlush();
            }
            active_tab(self.pixels(), sub_count).filter(|&index| index < children.len())
        } else {
            None
        };
        let page = children[sub.unwrap_or(0)].1;
        let list_top = pages.list_top(page);
        let has_list = page != SettingsPage::Hidden;
        let scroll = if has_list
            && copy(
                [
                    pages.scroll_x,
                    list_top,
                    SCROLL_WIDTH as f32,
                    list_bottom - list_top,
                ],
                [TAB_HEIGHT, SCROLL_WIDTH, SCROLL_SAMPLES],
            ) {
            unsafe {
                GdiFlush();
            }
            scrollbar(self.pixels())
        } else {
            None
        };
        Ok(SettingsChrome {
            main,
            sub,
            scroll,
            frame,
        })
    }

    fn pixels(&self) -> &[u32] {
        unsafe {
            std::slice::from_raw_parts(self.pixels, TAB_SAMPLES * (TAB_HEIGHT + SCROLL_SAMPLES))
        }
    }
}

impl Drop for ChromeSampler {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

struct ScreenDc(HDC);

impl ScreenDc {
    fn new() -> Option<Self> {
        let dc = unsafe { GetDC(null_mut()) };
        (!dc.is_null()).then_some(Self(dc))
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe {
            ReleaseDC(null_mut(), self.0);
        }
    }
}

fn rgb(pixel: u32) -> (i32, i32, i32) {
    (
        ((pixel >> 16) & 255) as i32,
        ((pixel >> 8) & 255) as i32,
        (pixel & 255) as i32,
    )
}

fn luma(pixel: u32) -> i32 {
    let (red, green, blue) = rgb(pixel);
    (red + green * 2 + blue) / 4
}

fn settings_tab_rule(pixels: &[u32], main_count: usize) -> bool {
    let columns = (TAB_SAMPLES * main_count.saturating_sub(2) / main_count + 1)..(TAB_SAMPLES - 1);
    let matching = columns
        .clone()
        .filter(|&column| {
            let below = luma(pixels[(TAB_HEIGHT - 1) * TAB_SAMPLES + column]);
            (0..TAB_HEIGHT - 1).any(|row| {
                let line = luma(pixels[row * TAB_SAMPLES + column]);
                line >= 55 && line - below >= 21
            })
        })
        .count();
    matching * 4 >= columns.len() * 3
}

fn active_tab(pixels: &[u32], tabs: usize) -> Option<usize> {
    let mut best = None;
    let mut best_score = 0;
    let mut second = 0;
    for index in 0..tabs {
        let start = (index * TAB_SAMPLES + TAB_SAMPLES / 5) / tabs;
        let end = ((index + 1) * TAB_SAMPLES - TAB_SAMPLES / 5) / tabs;
        let score = (0..TAB_HEIGHT)
            .map(|row| {
                pixels[row * TAB_SAMPLES + start..row * TAB_SAMPLES + end]
                    .iter()
                    .filter(|&&pixel| {
                        let (red, green, blue) = rgb(pixel);
                        green >= 115 && green - red >= 32 && green - blue >= 25
                    })
                    .count()
            })
            .max()
            .unwrap_or(0);
        if score > best_score {
            second = best_score;
            best_score = score;
            best = Some(index);
        } else {
            second = second.max(score);
        }
    }
    best.filter(|_| best_score >= TAB_SAMPLES / tabs * 2 / 5 && second * 2 < best_score)
}

fn scrollbar(pixels: &[u32]) -> Option<ScrollThumb> {
    let mut start = 0;
    let mut length = 0;
    let mut longest = ScrollThumb {
        start: 0,
        length: 0,
    };
    for line in 0..SCROLL_SAMPLES {
        let row = (line + TAB_HEIGHT) * TAB_SAMPLES;
        let outside = luma(pixels[row]).max(luma(pixels[row + SCROLL_WIDTH - 1]));
        let bar = luma(pixels[row + 4]).min(luma(pixels[row + 5]));
        if bar >= 69 && bar - outside >= 26 {
            if length == 0 {
                start = line;
            }
            length += 1;
            if length > longest.length {
                longest = ScrollThumb { start, length };
            }
        } else {
            length = 0;
        }
    }
    (longest.length >= 12).then_some(longest)
}

#[cfg(test)]
mod tests;
