use super::*;

fn settings_pages() -> SettingsPages {
    let mut tabs = vec![(String::new(), vec![(String::new(), SettingsPage::Hidden)]); 9];
    tabs[1].1 = vec![(String::new(), SettingsPage::Mouse); 4];
    SettingsPages {
        tabs,
        tab_left: 127.0,
        tab_width: 130.0,
        main_sample: [97.0, 6.0],
        sub_sample: [148.0, 3.0],
        scroll_x: 1165.0,
        list_bottom: 981.0,
        key_list_top: 200.0,
        ..Default::default()
    }
}

fn capture(
    sampler: &mut ChromeSampler,
    pixels: &image::RgbaImage,
    width: i32,
    height: i32,
) -> Sample {
    let mut bits = null_mut();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let dc = unsafe { CreateCompatibleDC(null_mut()) };
    assert!(!dc.is_null());
    let bitmap = unsafe { CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
    assert!(!bitmap.is_null() && !bits.is_null());
    let old = unsafe { SelectObject(dc, bitmap) };
    let frame =
        unsafe { std::slice::from_raw_parts_mut(bits.cast::<u32>(), (width * height) as usize) };
    frame.fill(0);
    for (dst, src) in frame.iter_mut().zip(pixels.pixels()) {
        let [r, g, b, _] = src.0;
        *dst = u32::from_le_bytes([b, g, r, 0]);
    }
    let result = sampler.sample_from(dc, [0, 0, width, height], &settings_pages());
    unsafe {
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
    result
}

#[test]
fn detects_main_tab_when_switching_between_supported_aspect_ratios() {
    let source = image::load_from_memory(include_bytes!(
        "../../../assets/screenshots/setting-overlay.png"
    ))
    .unwrap()
    .into_rgba8();
    let mut sampler = ChromeSampler::new().unwrap();
    for (width, height) in [
        (1920, 1080),
        (1920, 1200),
        (1440, 1080),
        (1280, 720),
        (1280, 800),
        (1280, 960),
    ] {
        let pixels = image::imageops::resize(
            &source,
            width,
            width * 9 / 16,
            image::imageops::FilterType::Triangle,
        );
        let tab = capture(&mut sampler, &pixels, width as i32, height).unwrap();
        assert_eq!(tab.frame.0, [0, 0, width as i32, height]);
        assert_eq!(tab.main, 1);
        if (width, height) == (1920, 1080) {
            assert_eq!(tab.sub, Some(0));
            assert!(tab.scroll.is_some());
        }
    }
}

#[test]
fn rejects_missing_header_and_ambiguous_tabs() {
    let mut pixels = [0; TAB_SAMPLES * TAB_HEIGHT];
    assert!(!settings_tab_rule(&pixels, 9));
    assert_eq!(active_tab(&pixels, 9), None);
    pixels[0..16].fill(0x0067daa8);
    assert_eq!(active_tab(&pixels, 9), Some(0));
    pixels[16..32].fill(0x0067daa8);
    assert_eq!(active_tab(&pixels, 9), None);
}
