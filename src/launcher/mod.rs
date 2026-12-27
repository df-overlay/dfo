mod settings;
pub(crate) use settings::validate_document;
mod widgets;
use widgets::*;

mod layout;
mod links;
pub(crate) mod session;
mod updates;
pub(crate) mod window;

use crate::bindings::{Bindings, Shortcut};
use crate::platform::windows;
use crate::{art, progress};
use df_overlay::{AppResult, game, settings as user_settings};
use eframe::egui::{
    self, Align2, Color32, Context, FontId, Frame, RichText, Sense, Stroke, StrokeKind,
    TextureHandle, Ui, vec2,
};
use std::path::{Path, PathBuf};
use std::time::Duration;
use window::{LauncherWindow, RecordedShortcut};

const BACK: Color32 = Color32::from_rgb(17, 25, 32);
const SURFACE: Color32 = Color32::from_rgb(26, 38, 47);
const LINE: Color32 = Color32::from_rgb(66, 83, 93);
const MINT: Color32 = Color32::from_rgb(103, 218, 168);
const DIM: Color32 = Color32::from_rgb(181, 198, 203);
const AMBER: Color32 = Color32::from_rgb(239, 194, 113);
const CONTROL_HEIGHT: f32 = 38.0;
const SETTINGS_ROW_HEIGHT: f32 = 56.0;
const SETTINGS_TEXT_SIZE: f32 = 15.0;
const FIELD_PADDING: i8 = 10;
const BROWSE_WIDTH: f32 = 82.0;
const START_FAILED: &str = "오버레이를 시작하지 못했습니다.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Settings,
    Setting(SettingsTab),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Game,
    Keys,
    Management,
    Updates,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BindingField {
    Overlay,
    Map,
}

impl SettingsTab {
    const ALL: [Self; 4] = [Self::Keys, Self::Game, Self::Management, Self::Updates];

    fn label(self) -> &'static str {
        match self {
            Self::Game => "게임 설치 경로",
            Self::Keys => "단축키",
            Self::Management => "설정 관리",
            Self::Updates => "업데이트",
        }
    }
}

struct DetectedInstallation {
    directory: String,
}

pub struct Launcher {
    dir: PathBuf,
    window: LauncherWindow,
    logo: TextureHandle,
    wordmark: TextureHandle,
    version: TextureHandle,
    links: links::Links,
    page: Page,
    bindings: Bindings,
    binding_draft: Bindings,
    binding_capture: Option<BindingField>,
    game_path_input: String,
    saved_game_path: String,
    settings_state: user_settings::State,
    discovery: Option<std::sync::mpsc::Receiver<Option<DetectedInstallation>>>,
    automatic_game: Option<DetectedInstallation>,
    updates: updates::Updates,
    supervisor: u32,
    first_frame: bool,
    supervisor_handle: std::os::windows::io::OwnedHandle,
    supervisor_failure: Option<&'static str>,
    hwnd: usize,
    overlay_running: bool,
    remember_mission_screen: bool,
    show_map_operations: bool,
    notice: Option<(String, bool)>,
}

impl Launcher {
    pub fn new(
        ctx: &Context,
        dir: PathBuf,
        hwnd: usize,
        supervisor: u32,
        start_failed: bool,
    ) -> AppResult<Self> {
        let mut notice = start_failed
            .then(|| (START_FAILED.into(), true))
            .or_else(crate::app_update::notice);
        let bindings = Bindings::load(&dir).unwrap_or_else(|error| {
            windows::log(&dir, &format!("저장된 단축키 읽기 실패: {error}"));
            notice = Some(("저장된 단축키를 읽지 못했습니다.".into(), true));
            Bindings::default()
        });
        let remember_mission_screen = user_settings::remember_mission_screen(&dir).unwrap_or(true);
        let show_map_operations = user_settings::show_map_operations(&dir).unwrap_or(true);
        let mut app = Self {
            dir,
            window: LauncherWindow::new(hwnd, ctx.clone())?,
            logo: art::logo_texture(ctx),
            wordmark: art::wordmark_texture(ctx),
            version: art::version_texture(ctx),
            links: links::Links::new(ctx),
            page: Page::Home,
            bindings,
            binding_draft: bindings,
            binding_capture: None,
            game_path_input: String::new(),
            saved_game_path: String::new(),
            settings_state: Default::default(),
            discovery: None,
            automatic_game: None,
            updates: updates::Updates::default(),
            first_frame: true,
            supervisor_handle: windows::watch_process(supervisor)?,
            supervisor_failure: None,
            supervisor,
            hwnd,
            overlay_running: session::active(supervisor).unwrap_or(false),
            remember_mission_screen,
            show_map_operations,
            notice,
        };
        game::set_running_probe(windows::running_china_game);
        app.updates.check(ctx, &app.dir);
        Ok(app)
    }

    fn detect_game(&mut self) {
        let (send, receive) = std::sync::mpsc::channel();
        self.automatic_game = None;
        self.discovery = Some(receive);
        std::thread::spawn(move || {
            let detected = game::automatic_games()
                .first()
                .map(|exe| DetectedInstallation {
                    directory: path_text(game::installation_directory(exe).unwrap_or(exe)),
                });
            let _ = send.send(detected);
        });
    }

    fn poll_discovery(&mut self) {
        let Some(worker) = &self.discovery else {
            return;
        };
        match worker.try_recv() {
            Ok(automatic) => {
                self.automatic_game = automatic;
                self.discovery = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.discovery = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => (),
        }
    }

    fn message(&mut self, message: impl Into<String>, error: bool) {
        self.notice = Some((message.into(), error));
    }

    fn start_overlay(&mut self) {
        if !self.can_start() {
            return;
        }
        if let Err(error) = Bindings::load(&self.dir) {
            windows::log(&self.dir, &format!("단축키 검증 실패: {error}"));
            self.message("단축키를 다시 저장해주세요.", true);
            return;
        }
        if let Err(error) = df_overlay::store::active(&self.dir) {
            windows::log(&self.dir, &format!("데이터 읽기 실패: {error}"));
            self.message("데이터를 불러오는데 실패했습니다", true);
            return;
        }
        match session::start(self.supervisor, self.hwnd) {
            Ok(()) => {
                self.overlay_running = true;
                self.notice = None;
            }
            Err(error) => {
                windows::log(&self.dir, &format!("오버레이 시작 실패: {error}"));
                self.message(START_FAILED, true);
            }
        }
    }

    fn can_start(&self) -> bool {
        !self.overlay_running && !self.updates.needs_initial_data() && !self.updates.app_busy()
    }

    fn header(&mut self, ui: &mut Ui) {
        self.draw_header(ui);
    }

    fn home(&mut self, ui: &mut Ui) {
        let extra_row = (self.notice.is_some() || self.updates.available())
            && (self.updates.initial_progress().is_some()
                || self.updates.initial_message().is_some());
        ui.vertical_centered(|ui| {
            ui.add_space(if extra_row { 16.0 } else { 28.0 });

            ui.add(
                egui::Image::new((self.logo.id(), vec2(216.0, 126.0)))
                    .uv(egui::Rect::from_min_max(
                        egui::pos2(4.0 / 72.0, 18.0 / 72.0),
                        egui::pos2(68.0 / 72.0, 55.0 / 72.0),
                    ))
                    .alt_text("DFO"),
            );
            ui.add_space(6.0);
            ui.add(
                egui::Image::new((self.wordmark.id(), self.wordmark.size_vec2() * 2.0))
                    .alt_text("Delta Force Overlay"),
            );
            ui.add_space(6.0);
            ui.add(
                egui::Image::new((self.version.id(), self.version.size_vec2() * 2.0))
                    .alt_text(format!("v{}", df_overlay::updates::APP_VERSION)),
            );
            ui.add_space(if extra_row { 14.0 } else { 26.0 });
            let width = ui.available_width().min(304.0);
            if self.overlay_running {
                if primary(ui, "종료", true, width).clicked() {
                    session::exit(self.supervisor);
                    self.window.exit();
                }
            } else {
                if primary(ui, "시작", self.can_start(), width).clicked() {
                    self.start_overlay();
                }
            }
            ui.add_space(3.0);
            if home_button(ui, "설정", true, false, vec2(width, 44.0)).clicked() {
                self.page = Page::Settings;
                self.notice = None;
            }
            ui.add_space(10.0);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.home_notice(ui);
                ui.add_space(12.0);
                self.links.show(ui, width, &self.dir);
            });
        });
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut remember = self.remember_mission_screen;
            if setting_toggle(
                ui,
                "이전 임무 화면 저장",
                "임무 오버레이에서 이전 화면을 표시합니다.",
                &mut remember,
            )
            .changed()
            {
                match user_settings::set_remember_mission_screen(&self.dir, remember) {
                    Ok(()) => {
                        self.remember_mission_screen = remember;
                        self.notice = None;
                    }
                    Err(error) => {
                        windows::log(&self.dir, &format!("설정 저장 실패: {error}"));
                        self.message("설정을 저장하지 못했습니다.", true);
                    }
                }
            }
            let mut operations = self.show_map_operations;
            if setting_toggle(
                ui,
                "맵 오버레이 작전 표시",
                "맵 오버레이에 작전 목록을 표시합니다.",
                &mut operations,
            )
            .changed()
            {
                match user_settings::set_show_map_operations(&self.dir, operations) {
                    Ok(()) => {
                        self.show_map_operations = operations;
                        self.notice = None;
                    }
                    Err(error) => {
                        windows::log(&self.dir, &format!("설정 저장 실패: {error}"));
                        self.message("설정을 저장하지 못했습니다.", true);
                    }
                }
            }
            for (index, tab) in SettingsTab::ALL.into_iter().enumerate() {
                if setting_row(ui, tab.label(), index + 1 < SettingsTab::ALL.len()).clicked() {
                    self.open_setting(tab, ui.ctx());
                }
            }
            self.settings_notice(ui);
        });
    }
}

impl eframe::App for Launcher {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if ctx.input(|input| input.viewport().close_requested()) {
            self.updates.cancel();
            return;
        }
        self.poll_discovery();
        self.updates
            .poll(ctx, &self.dir, self.supervisor, self.hwnd);
        self.read_binding_capture();
        match session::status(self.supervisor) {
            Some((active, failure)) => {
                self.overlay_running = active;
                if self.supervisor_failure != failure {
                    self.supervisor_failure = failure;
                    if let Some(message) = failure {
                        self.message(message, true);
                    }
                }
            }
            None if windows::process_ended(&self.supervisor_handle) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            None => (),
        }
        ctx.request_repaint_after(Duration::from_millis(if self.updates.is_working() {
            100
        } else {
            400
        }));
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw_launcher(ui);
        if self.first_frame && session::launcher_ready(self.supervisor) {
            self.first_frame = false;
        }
    }
}
