use super::{
    AMBER, DIM, LINE, MINT, SETTINGS_TEXT_SIZE, session, settings_button, settings_button_frame,
};
use crate::platform::windows;
use df_format::version::DataVersion;
use df_overlay::{
    AppResult,
    download::Control,
    game, store,
    updates::{APP_VERSION, AppUpdate, DataUpdate, FailureKind, UpdateFailure, UpdateServer},
};
use eframe::egui::{
    self, Atom, Button, Color32, Context, Rect, Response, RichText, Sense, Stroke, Ui, vec2,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};

#[derive(Default)]
pub(super) struct Updates {
    app: Status<AppUpdate>,
    data: Status<DataUpdate>,
    probe: Option<Receiver<AppResult<Probe>>>,
    game: Option<game::Installation>,
    initial_data: bool,
    installed: Option<DataVersion>,
    log_dir: PathBuf,
}

struct Probe {
    installed: store::Installation,
    game: Option<game::Installation>,
}

pub(super) const GAME_MISSING: &str = "게임 설치 경로를 찾지 못했습니다.";

#[derive(Clone, Copy)]
enum Work {
    Check,
    SyncData,
    Download(&'static str),
    Restart,
}

#[derive(Default)]
enum Status<T> {
    #[default]
    Unconfigured,
    GameMissing,
    Silent,
    Working {
        work: Work,
        receiver: Receiver<AppResult<Self>>,
        control: Control,
    },
    Checked(T),
    Prepared(T),
    Restarting(std::process::Child),
    Finished(&'static str, Option<DataVersion>),
    Failed(&'static str),
}

impl Updates {
    pub fn available(&self) -> bool {
        matches!(&self.app, Status::Checked(update) | Status::Prepared(update) if update.available())
            || matches!(&self.data, Status::Checked(update) if update.available())
    }

    pub fn app_busy(&self) -> bool {
        matches!(
            self.app,
            Status::Working {
                work: Work::Download(_) | Work::Restart,
                ..
            } | Status::Restarting(_)
        )
    }

    pub fn prepared(&self) -> bool {
        matches!(self.app, Status::Prepared(_))
    }

    pub fn needs_initial_data(&self) -> bool {
        self.probe.is_some() || self.initial_data
    }
    pub fn game_missing(&self) -> bool {
        matches!(self.data, Status::GameMissing)
    }
    pub fn automatic_directory(&self) -> Option<&Path> {
        let game = self.game.as_ref().filter(|game| !game.manual)?;
        game::installation_directory(&game.executable)
    }
    pub fn is_working(&self) -> bool {
        self.probe.is_some() || self.app.working() || self.data.working()
    }
    pub fn data_busy(&self) -> bool {
        self.probe.is_some()
            || matches!(
                self.data,
                Status::Working {
                    work: Work::Download(_) | Work::SyncData,
                    ..
                }
            )
    }
    pub fn initial_progress(&self) -> Option<Option<u8>> {
        if let Status::Working {
            work: Work::SyncData,
            control,
            ..
        } = &self.data
        {
            Some(control.percent())
        } else {
            None
        }
    }
    pub fn initial_message(&self) -> Option<(&str, Color32)> {
        if !self.initial_data {
            return None;
        }
        if let Status::Failed(text) = &self.data {
            let text = if *text == FailureKind::Incompatible.message()
                || *text == FailureKind::AppRequired.message()
            {
                *text
            } else {
                "데이터를 불러오는데 실패했습니다"
            };
            Some((text, AMBER))
        } else {
            self.data.message()
        }
    }

    pub fn check(&mut self, ctx: &Context, dir: &Path) {
        self.log_dir = dir.to_owned();
        if self.restarting() {
            return;
        }
        if !self.app.working() && !self.prepared() {
            let root = dir.to_owned();
            match UpdateServer::configured_app() {
                Ok(Some(server)) => self.app.start(ctx, Work::Check, move |control| {
                    let update = server.app_controlled(control)?;
                    Ok(if update.prepared(&root) {
                        Status::Prepared(update)
                    } else {
                        Status::Checked(update)
                    })
                }),
                Ok(None) => self.app = Status::Unconfigured,
                Err(error) => {
                    windows::log(dir, &format!("업데이트 서버 설정 실패: {error}"));
                    self.app = Status::Silent;
                }
            }
        }
        if self.probe.is_some() || self.data.working() {
            return;
        }
        self.probe_game(ctx, dir);
    }

    fn probe_game(&mut self, ctx: &Context, dir: &Path) {
        let root = dir.to_owned();
        let repaint = ctx.clone();
        let (send, receive) = std::sync::mpsc::channel();
        self.probe = Some(receive);
        std::thread::spawn(move || {
            let result = game::detect_game(&root).and_then(|game| {
                Ok(Probe {
                    installed: store::installation(&root)?,
                    game,
                })
            });
            let _ = send.send(result);
            repaint.request_repaint();
        });
    }

    fn check_data(&mut self, ctx: &Context, dir: &Path, result: AppResult<Probe>) {
        let Probe { installed, game } = match result {
            Ok(probe) => probe,
            Err(error) => {
                windows::log(dir, &format!("데이터 읽기 실패: {error}"));
                self.initial_data = true;
                self.data = Status::Failed("데이터를 불러오는데 실패했습니다");
                return;
            }
        };
        self.installed = installed.release;
        self.initial_data = !installed.usable;
        self.game = game;
        let Some(game) = &self.game else {
            self.data = Status::GameMissing;
            return;
        };
        match UpdateServer::configured_data() {
            Ok(Some(server)) => {
                let root = dir.to_owned();
                let executable = game.executable.clone();
                let work = if self.initial_data {
                    Work::SyncData
                } else {
                    Work::Check
                };
                self.data.start(ctx, work, move |control| {
                    let update =
                        server.data_for_installation(&root, installed, &executable, control)?;
                    if matches!(work, Work::SyncData) && update.available() {
                        let (manifest, _) = update.install_controlled(&root, control)?;
                        Ok(data_finished(&update, manifest.release))
                    } else {
                        Ok(Status::Checked(update))
                    }
                });
            }
            Ok(None) => self.data = Status::Unconfigured,
            Err(error) => {
                windows::log(dir, &format!("업데이트 서버 설정 실패: {error}"));
                self.data = Status::Silent;
            }
        }
    }
    pub fn game_changed(&mut self, ctx: &Context, dir: &Path) {
        if self.restarting() {
            return;
        }
        self.data.cancel();
        self.data = Status::Silent;
        self.game = None;
        self.probe_game(ctx, dir);
    }
    pub fn poll(&mut self, ctx: &Context, dir: &Path, supervisor: u32, hwnd: usize) {
        if let Some(probe) = &self.probe {
            let result = match probe.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("installation probe stopped".into())),
            };
            if let Some(result) = result {
                self.probe = None;
                self.check_data(ctx, dir, result);
            }
        }
        let waiting = matches!(self.app, Status::Restarting(_));
        self.app.poll(&self.log_dir);
        if let Status::Restarting(child) = &mut self.app {
            let approved = waiting || session::set_updater(supervisor, hwnd, child.id());
            if !approved || !matches!(child.try_wait(), Ok(None)) {
                session::set_updater(supervisor, hwnd, 0);
                self.app = Status::Failed("앱을 교체할 수 없습니다. 폴더 권한을 확인하세요.");
            }
        }
        self.data.poll(&self.log_dir);
        match &self.data {
            Status::Checked(update) => self.installed = update.installed,
            Status::Finished(_, installed) => {
                self.installed = *installed;
                self.initial_data = false;
            }
            _ => (),
        }
    }
    pub fn cancel(&self) {
        self.app.cancel();
        self.data.cancel();
    }

    pub fn restarting(&self) -> bool {
        matches!(
            self.app,
            Status::Working {
                work: Work::Restart,
                ..
            } | Status::Restarting(_)
        )
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        dir: &Path,
        supervisor: u32,
        overlay_running: bool,
    ) -> bool {
        let mut later = false;
        let (bounds, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let (app_rect, data_rect) = section_rects(bounds);
        ui.painter()
            .hline(bounds.x_range(), bounds.center().y, Stroke::new(1.0, LINE));
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("app-update")
                .max_rect(app_rect),
            |ui| {
                ui.set_clip_rect(app_rect);
                ui.label(RichText::new("앱").size(18.0).strong());
                status(ui, &format!("현재 버전 {APP_VERSION}"), DIM);
                self.app.show_message(ui);
                match &self.app {
                    Status::Checked(update) => {
                        if !update.available() {
                            status(ui, "최신 버전입니다.", DIM);
                        } else if update_button(ui, &format!("v{} 업데이트", update.version))
                            .clicked()
                        {
                            let update = update.clone();
                            let root = dir.to_owned();
                            self.app
                                .start(ui.ctx(), Work::Download("앱"), move |control| {
                                    update.prepare(&root, control)?;
                                    Ok(Status::Prepared(update))
                                });
                        }
                    }
                    Status::Prepared(update) => {
                        let busy = self.data_busy();
                        if overlay_running {
                            status(ui, "오버레이 종료 후 런처에서 재시작하세요.", AMBER);
                        } else if busy {
                            status(ui, "데이터 처리 후 재시작할 수 있습니다.", DIM);
                        } else {
                            status(
                                ui,
                                &format!("v{} 업데이트가 준비됐습니다.", update.version),
                                MINT,
                            );
                        }
                        let restart = ui
                            .horizontal(|ui| {
                                let restart = settings_button(
                                    ui,
                                    "지금 재시작",
                                    !overlay_running && !busy,
                                    true,
                                    152.0,
                                )
                                .clicked();
                                later = settings_button(ui, "나중에", true, false, 112.0).clicked();
                                restart
                            })
                            .inner;
                        if restart {
                            let root = dir.to_owned();
                            let update = update.clone();
                            self.app.start(ui.ctx(), Work::Restart, move |control| {
                                control.check()?;
                                let child = update.restart(&root, supervisor)?;
                                Ok(Status::Restarting(child))
                            });
                        }
                    }
                    _ => (),
                }
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("data-update")
                .max_rect(data_rect),
            |ui| {
                ui.set_clip_rect(data_rect);
                ui.label(RichText::new("데이터").size(18.0).strong());
                status(
                    ui,
                    &self.installed.map_or_else(
                        || "설치된 데이터 없음".to_owned(),
                        |release| format!("현재 버전 {release}"),
                    ),
                    DIM,
                );
                self.data.show_message(ui);
                if let Status::Checked(update) = &self.data {
                    if update.newer_requires_app {
                        status(
                            ui,
                            "더 최신 데이터를 사용하려면 앱을 업데이트하세요.",
                            AMBER,
                        );
                    }
                    if update.available() {
                        if !self.restarting() && update_button(ui, "업데이트").clicked() {
                            let update = update.clone();
                            let root = dir.to_owned();
                            self.data
                                .start(ui.ctx(), Work::Download("데이터"), move |control| {
                                    let (manifest, _) =
                                        update.install_controlled(&root, control)?;
                                    Ok(data_finished(&update, manifest.release))
                                });
                        }
                    } else {
                        status(ui, "호환되는 최신 버전입니다.", DIM);
                    }
                }
            },
        );
        later
    }
}
impl Drop for Updates {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn data_finished(update: &DataUpdate, release: Option<DataVersion>) -> Status<DataUpdate> {
    let message = if update.newer_requires_app {
        "호환 데이터 설치 완료 · 최신 데이터는 앱 업데이트 필요"
    } else {
        "데이터 업데이트를 완료했습니다."
    };
    Status::Finished(message, release)
}

impl<T> Status<T> {
    fn working(&self) -> bool {
        matches!(self, Self::Working { .. } | Self::Restarting(_))
    }
    fn cancel(&self) {
        if let Self::Working { control, .. } = self {
            control.cancel();
        }
    }
    fn message(&self) -> Option<(&str, Color32)> {
        Some(match self {
            Self::Unconfigured => ("서버에 연결할 수 없습니다.", AMBER),
            Self::GameMissing => (GAME_MISSING, AMBER),
            Self::Working {
                work: Work::Check, ..
            } => ("확인 중…", DIM),
            Self::Working {
                work: Work::Restart,
                ..
            }
            | Self::Restarting(_) => ("재시작 준비 중…", DIM),
            Self::Finished(text, _) => (text, MINT),
            Self::Failed(text) => (text, AMBER),
            _ => return None,
        })
    }
    fn show_message(&self, ui: &mut Ui) {
        if let Self::Working {
            work: work @ (Work::Download(_) | Work::SyncData),
            control,
            ..
        } = self
        {
            let name = match work {
                Work::Download(name) => *name,
                _ => "데이터",
            };
            super::layout::download_notice(ui, name, control.percent(), false);
        } else if let Some((text, color)) = self.message() {
            status(ui, text, color);
        }
    }
}
impl<T: Send + 'static> Status<T> {
    fn start(
        &mut self,
        ctx: &Context,
        work: Work,
        operation: impl FnOnce(&Control) -> AppResult<Self> + Send + 'static,
    ) {
        if self.working() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let control = Control::default();
        let worker = control.clone();
        let repaint = ctx.clone();
        *self = match std::thread::Builder::new()
            .name("dfo-update".into())
            .spawn(move || {
                let result = operation(&worker);
                if worker.check().is_ok() {
                    let _ = sender.send(result);
                    repaint.request_repaint();
                }
            }) {
            Ok(_) => Self::Working {
                work,
                receiver,
                control,
            },
            Err(_) => Self::Failed("업데이트 작업이 중단됐습니다."),
        };
    }
    fn poll(&mut self, dir: &Path) {
        let Self::Working {
            receiver, control, ..
        } = self
        else {
            return;
        };
        if control.check().is_err() {
            return;
        }
        *self = match receiver.try_recv() {
            Ok(Ok(status)) => status,
            Ok(Err(error)) => {
                windows::log(dir, &format!("업데이트 실패: {error}"));
                Self::Failed(
                    error
                        .downcast_ref::<UpdateFailure>()
                        .map_or("서버에 연결할 수 없습니다.", |error| {
                            error.kind.message()
                        }),
                )
            }
            Err(TryRecvError::Disconnected) => Self::Failed("업데이트 작업이 중단됐습니다."),
            Err(TryRecvError::Empty) => return,
        };
    }
}
fn section_rects(bounds: Rect) -> (Rect, Rect) {
    let middle = bounds.center().y;
    (
        Rect::from_min_max(
            bounds.min + vec2(0.0, 8.0),
            egui::pos2(bounds.right(), middle - 8.0),
        ),
        Rect::from_min_max(
            egui::pos2(bounds.left(), middle + 8.0),
            bounds.max - vec2(0.0, 8.0),
        ),
    )
}
fn status(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(SETTINGS_TEXT_SIZE).color(color)).truncate());
}
fn update_button(ui: &mut Ui, label: &str) -> Response {
    let text = RichText::new(label).size(SETTINGS_TEXT_SIZE).color(MINT);
    settings_button_frame(
        ui,
        Button::new((Atom::grow(), text, Atom::grow())),
        true,
        true,
        152.0,
    )
}
