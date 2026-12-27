#![windows_subsystem = "windows"]

mod app_update;
mod art;
mod bindings;
mod launcher;
mod overlay;
mod platform;
mod progress;
mod translation;

use df_overlay::{AppResult, game, paths};
use eframe::egui;
use launcher::window;
use platform::windows::{self, Gate, Instance, log};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::OsString;
use std::path::PathBuf;

fn native_handle(context: &eframe::CreationContext<'_>) -> AppResult<usize> {
    let RawWindowHandle::Win32(window) = context.window_handle()?.as_raw() else {
        return Err("Windows 창 핸들이 필요합니다.".into());
    };
    Ok(window.hwnd.get() as usize)
}

fn run_launcher(dir: PathBuf, supervisor: u32, start_failed: bool) -> AppResult<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([420.0, 480.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(art::window_icon()),
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        window::TITLE,
        options,
        Box::new(move |context| {
            overlay::configure(&context.egui_ctx, None);
            let hwnd = native_handle(context)?;
            Ok(Box::new(launcher::Launcher::new(
                &context.egui_ctx,
                dir,
                hwnd,
                supervisor,
                start_failed,
            )?))
        }),
    )
    .map_err(|error| error.to_string().into())
}

fn run_overlay(dir: PathBuf, parent: u32) -> AppResult<()> {
    let Some(instance) = Instance::acquire()? else {
        return Err("DFO 오버레이가 이미 실행 중입니다.".into());
    };
    let configured_exe = game::config(&dir)?
        .game_executable
        .as_deref()
        .map(game::validate_game)
        .transpose()?;
    let (manifest, mut catalog) = translation::load(&dir)?;
    let progress = progress::Progress::load(&dir)?;
    let bindings = bindings::Bindings::load(&dir)?;
    let viewport = egui::ViewportBuilder::default()
        .with_decorations(false)
        .with_resizable(false)
        .with_icon(art::window_icon())
        .with_taskbar(false)
        .with_transparent(true)
        .with_inner_size([1080.0, 740.0])
        .with_visible(false)
        .with_active(false)
        .with_always_on_top();
    let options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "DF 한국어 번역 오버레이",
        options,
        Box::new(move |context| {
            overlay::configure(
                &context.egui_ctx,
                Some(std::mem::take(&mut catalog.chinese_font)),
            );
            let hwnd = native_handle(context)?;
            let gate = Gate::spawn(
                context.egui_ctx.clone(),
                hwnd,
                configured_exe,
                instance,
                dir.clone(),
                parent,
                bindings,
            )?;
            let app = overlay::OverlayApp::new(dir, manifest, catalog, progress, gate, hwnd);
            launcher::session::overlay_ready(parent);
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

fn run(dir: PathBuf, mut args: Vec<OsString>) -> AppResult<()> {
    if !windows::prepare_launch(&mut args)? {
        return Ok(());
    }
    if let [mode, parent, version, digest] = args.as_slice()
        && mode == "--apply-update"
    {
        return app_update::apply(
            &dir,
            parent.to_str().ok_or("Invalid supervisor")?.parse()?,
            version.to_str().ok_or("Invalid version")?,
            digest.to_str().ok_or("Invalid digest")?,
        );
    }
    if let [mode, pid] = args.as_slice()
        && mode == "--recover-update"
    {
        return app_update::recover(&dir, pid.to_str().ok_or("Invalid supervisor")?.parse()?);
    }
    let trial = if let [mode, pid] = args.as_slice()
        && mode == "--update-start"
    {
        app_update::join_startup(pid.to_str().ok_or("Invalid helper")?.parse()?)?;
        true
    } else {
        false
    };
    if args.is_empty() {
        match app_update::retry_recovery(&dir) {
            Ok(true) => return Ok(()),
            Ok(false) => (),
            Err(error) => log(&dir, &format!("업데이트 복구 보류: {error}")),
        }
    }
    df_overlay::settings::prepare(&dir, launcher::validate_document)?;
    df_overlay::logging::prune(&dir);
    match args.as_slice() {
        [] => launcher::session::run(dir),
        _ if trial => launcher::session::run(dir),
        [mode, parent, start_failed] if mode == "--launcher" => {
            let parent = parent
                .to_str()
                .ok_or("프로세스 ID를 읽을 수 없습니다.")?
                .parse()?;
            run_launcher(dir, parent, start_failed == "1")
        }
        [mode, parent] if mode == "--overlay" => {
            let parent = parent
                .to_str()
                .ok_or("프로세스 ID를 읽을 수 없습니다.")?
                .parse()?;
            run_overlay(dir, parent)
        }
        _ => Err("지원하지 않는 실행 옵션입니다.".into()),
    }
}

fn main() {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args == ["--quit"] {
        windows::request_quit();
        window::request_exit();
        return;
    }
    let Ok(dir) = paths::local_directory() else {
        std::process::exit(1);
    };
    if let [mode, file] = args.as_slice()
        && mode == "--verify-data"
    {
        if let Err(error) = df_overlay::updates::verify_local_data(&dir, std::path::Path::new(file))
        {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    windows::install_panic_hook(dir.clone());
    if let Err(error) = run(dir.clone(), args) {
        log(&dir, &format!("실행 실패: {error}"));
        std::process::exit(1);
    }
}
