//! 应用外壳：主题、顶栏、响应式分栏与学科切换。
//!
//! 这里不再认识 `Session`、`Board` 或任何具体学科。画板与右侧卡片全部交给
//! [`LabEngine`]；新增物理 / 化学引擎时，这个文件不需要改一行。
//!
//! 顶栏只保留三件公共事务：
//! 1. 四科胶囊切换器；
//! 2. 当前引擎自己的短说明与顶栏工具；
//! 3. 安静模式、护眼模式这两项全局偏好。

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc;

use egui::{Align, Layout, RichText, Ui, Vec2};
use geolens_core::Subject;

use crate::anim::request_if_animating;
use crate::app_bus::{AppCommand, AppSnapshot, PhysicsSnapshot};
use crate::engines::{builtins, ActionSpec, EngineCtx, LabEngine};
use crate::gpu_lab_renderer::sync_target_format;
use crate::layout::{Breakpoint, Split};
use crate::theme::{Palette, Theme};
use crate::widgets;

mod ai_panel;
mod mcp_server;

pub struct GeoLensApp {
    theme: Theme,
    /// 跨学科偏好：去掉水波纹、光点、彩屑与弹簧回弹。
    quiet: bool,
    /// 四科引擎常驻，切走再切回时保留各自状态。
    engines: Vec<Box<dyn LabEngine>>,
    active: Subject,
    /// 人工点击、截图工具与 MCP 共用同一队列。
    command_queue: VecDeque<AppCommand>,
    /// 后续 MCP 线程可直接发送命令，无需接触 UI。
    mcp_rx: mpsc::Receiver<AppCommand>,
    mcp_tx: mpsc::Sender<AppCommand>,
    /// 本地回环 MCP 桥；快照请求回到 UI 线程生成。
    mcp: mcp_server::McpServer,
    ai: ai_panel::AiPanel,
}

impl GeoLensApp {
    pub fn new(cc: &eframe::CreationContext<'_>, data_dir: Option<PathBuf>) -> Self {
        let _ = crate::fonts::install(&cc.egui_ctx);
        let (mcp_tx, mcp_rx) = mpsc::channel();
        let mcp = mcp_server::start(cc.egui_ctx.clone(), mcp_tx.clone());
        let ai = ai_panel::AiPanel::new(data_dir.clone());
        Self {
            theme: Theme::default(),
            quiet: false,
            engines: builtins(data_dir),
            active: Subject::Geometry,
            command_queue: VecDeque::new(),
            mcp_rx,
            mcp_tx,
            mcp,
            ai,
        }
    }

    /// `geolens.exe --mcp`：把 MCP stdio 代理到已运行的 GUI 本地桥。
    pub fn run_mcp_stdio() {
        mcp_server::run_stdio_proxy();
    }

    fn engine_index_of(&self, subject: Subject) -> Option<usize> {
        self.engines
            .iter()
            .position(|engine| engine.subject() == subject)
    }

    fn engine_index(&self) -> usize {
        self.engine_index_of(self.active).unwrap_or(0)
    }

    fn engine_mut_for(&mut self, subject: Subject) -> Option<&mut dyn LabEngine> {
        let index = self.engine_index_of(subject)?;
        Some(&mut *self.engines[index])
    }

    fn engine(&self) -> &dyn LabEngine {
        &*self.engines[self.engine_index()]
    }

    fn engine_mut(&mut self) -> &mut dyn LabEngine {
        let index = self.engine_index();
        &mut *self.engines[index]
    }

    /// 切换学科（自检与以后“恢复上次学科”共用）。
    pub fn set_subject(&mut self, subject: Subject) -> bool {
        if self
            .engines
            .iter()
            .any(|engine| engine.subject() == subject)
        {
            self.active = subject;
            true
        } else {
            false
        }
    }

    /// 切换护眼深色（自检与快捷设置用）。
    pub fn set_dark(&mut self, dark: bool) {
        if self.theme.palette().is_dark() != dark {
            self.theme.toggle();
        }
    }

    /// 安静模式（自检与快捷设置用）：引擎在下一帧同步降噪。
    pub fn set_quiet(&mut self, quiet: bool) {
        self.quiet = quiet;
    }

    /// 人工按钮、截图工具与后续 MCP 的统一入口。
    pub fn enqueue(&mut self, command: AppCommand) {
        self.command_queue.push_back(command);
    }

    /// 供未来 MCP 线程持有；发送的命令会在下一帧按顺序派发。
    pub fn mcp_sender(&self) -> mpsc::Sender<AppCommand> {
        self.mcp_tx.clone()
    }

    /// 一键导出当前软件的完整可读快照。
    pub fn snapshot(&self) -> AppSnapshot {
        let engines = self
            .engines
            .iter()
            .map(|engine| (engine.subject().key().to_string(), engine.snapshot()))
            .collect::<BTreeMap<_, _>>();
        let chemistry = self
            .engines
            .iter()
            .find(|engine| engine.subject() == Subject::Chemistry);
        let physics = self
            .engines
            .iter()
            .find(|engine| engine.subject() == Subject::Physics)
            .and_then(|engine| {
                serde_json::from_value::<PhysicsSnapshot>(engine.snapshot().raw.clone()).ok()
            });
        AppSnapshot {
            active_subject: self.active,
            darkroom: self.theme.mode == crate::theme::Mode::Night,
            quiet: self.quiet,
            engines,
            physics,
            recent_reactions: chemistry
                .map(|engine| engine.recent_reactions())
                .unwrap_or_default(),
            thought_prompt: chemistry.and_then(|engine| engine.thought_prompt()),
        }
    }

    fn drain_mcp(&mut self) {
        while let Ok(command) = self.mcp_rx.try_recv() {
            self.command_queue.push_back(command);
        }
    }

    fn dispatch_command(&mut self, command: &AppCommand) -> bool {
        match command {
            AppCommand::SetSubject(subject) => self.set_subject(*subject),
            AppCommand::SetDarkroom(dark) => {
                let changed = (self.theme.mode == crate::theme::Mode::Night) != *dark;
                if changed {
                    self.theme.toggle();
                }
                changed
            }
            AppCommand::SetQuiet(quiet) => {
                let changed = self.quiet != *quiet;
                self.quiet = *quiet;
                changed
            }
            AppCommand::LoadLevel(id) => self
                .engine_mut_for(Subject::Geometry)
                .map(|engine| engine.preview_level(id))
                .unwrap_or(false),
            AppCommand::Chemistry(_) | AppCommand::InjectReaction(_) => self
                .engine_mut_for(Subject::Chemistry)
                .map(|engine| engine.handle_command(command))
                .unwrap_or(false),
            AppCommand::Physics(_) => self
                .engine_mut_for(Subject::Physics)
                .map(|engine| engine.handle_command(command))
                .unwrap_or(false),
            AppCommand::SetXray(_)
            | AppCommand::SetDemo(_)
            | AppCommand::MoveGeometryPoint { .. } => self
                .engine_mut_for(Subject::Geometry)
                .map(|engine| engine.handle_command(command))
                .unwrap_or(false),
            AppCommand::EngineAction { subject, .. } => self
                .engine_mut_for(*subject)
                .map(|engine| engine.handle_command(command))
                .unwrap_or(false),
        }
    }

    fn process_commands(&mut self, ctx: &egui::Context) {
        self.drain_mcp();
        while let Some(command) = self.command_queue.pop_front() {
            if self.dispatch_command(&command) {
                ctx.request_repaint();
            }
        }
    }

    /// 所有 MCP 快照请求都在 UI 线程同步取一份完整 AppSnapshot 后回包。
    fn answer_mcp_requests(&mut self) {
        let requests = self.mcp.take_requests();
        if requests.is_empty() {
            return;
        }
        let snapshot = serde_json::to_string_pretty(&self.snapshot()).unwrap_or_else(|error| {
            serde_json::json!({ "error": format!("快照序列化失败：{error}") }).to_string()
        });
        for request in requests {
            let _ = request.reply.send(snapshot.clone());
        }
    }

    /// 开发 / 自检用：把第一个可拖顶点拖到指定位置。
    pub fn preview_drag(&mut self, to: (f32, f32)) -> bool {
        self.engine_mut().preview_drag(to)
    }

    /// 开发 / 自检用：按 id 直接加载某一关。
    pub fn preview_level(&mut self, id: &str) -> bool {
        self.engine_mut().preview_level(id)
    }

    /// 开发 / 自检用：进入微变式对照。
    pub fn preview_variant(&mut self) {
        self.engine_mut().preview_variant();
    }

    /// 开发 / 自检用：跳到第 `n` 步（1 起）。
    pub fn jump_to_step(&mut self, n: usize) {
        self.engine_mut().jump_to_step(n);
    }

    /// 开发 / 自检用：直接跳到结束页。
    pub fn jump_to_finish(&mut self) {
        self.engine_mut().jump_to_finish();
    }

    // ------------------------------------------------------------ 顶栏

    fn header(&mut self, ui: &mut Ui, bp: Breakpoint, pal: &Palette) {
        let caption = self.engine().header_caption();
        let tools = self.engine().header_actions();

        let mut next_subject = None;
        let mut quiet_clicked = false;
        let mut theme_clicked = false;
        let mut ai_clicked = false;
        let mut tool_clicked: Option<ActionSpec> = None;

        if bp.is_wide() {
            ui.horizontal(|ui| {
                brand(ui, pal, ui.available_width() >= 800.0);
                ui.add_space(10.0);
                next_subject = widgets::subject_switch(ui, self.active, pal);
                ui.add_space(12.0);
                ui.label(RichText::new(&caption).size(12.5).color(pal.text_dim));

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    quiet_clicked = widgets::pill_button(
                        ui,
                        if self.quiet { "安静：开" } else { "安静" },
                        self.quiet,
                        pal,
                    )
                    .clicked();
                    for tool in tools.iter().rev() {
                        if widgets::pill_button(ui, &tool.label, tool.active, pal).clicked() {
                            tool_clicked = Some(tool.clone());
                        }
                    }
                    let night = pal.is_dark();
                    theme_clicked = widgets::pill_button(
                        ui,
                        if night { "暗室：开" } else { "暗室" },
                        night,
                        pal,
                    )
                    .clicked();
                    ai_clicked = widgets::pill_button(ui, "AI 推演", self.ai.open, pal).clicked();
                });
            });
        } else {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    brand(ui, pal, false);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        quiet_clicked = widgets::pill_button(
                            ui,
                            if self.quiet { "安静：开" } else { "安静" },
                            self.quiet,
                            pal,
                        )
                        .clicked();
                        for tool in tools.iter().rev() {
                            if widgets::pill_button(ui, &tool.label, tool.active, pal).clicked() {
                                tool_clicked = Some(tool.clone());
                            }
                        }
                        let night = pal.is_dark();
                        theme_clicked = widgets::pill_button(
                            ui,
                            if night { "暗室：开" } else { "暗室" },
                            night,
                            pal,
                        )
                        .clicked();
                        ai_clicked =
                            widgets::pill_button(ui, "AI 推演", self.ai.open, pal).clicked();
                    });
                });
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    next_subject = widgets::subject_switch(ui, self.active, pal);
                    ui.add_space(4.0);
                    ui.label(RichText::new(&caption).size(11.5).color(pal.text_dim));
                });
            });
        }

        if let Some(subject) = next_subject {
            self.enqueue(AppCommand::SetSubject(subject));
        }
        if quiet_clicked {
            self.enqueue(AppCommand::SetQuiet(!self.quiet));
        }
        if theme_clicked {
            self.enqueue(AppCommand::SetDarkroom(!pal.is_dark()));
        }
        if ai_clicked {
            self.ai.open = !self.ai.open;
        }
        if let Some(tool) = tool_clicked {
            self.enqueue(AppCommand::EngineAction {
                subject: self.active,
                action: tool.id.to_string(),
                active: !tool.active,
            });
        }
    }

    // ------------------------------------------------------------ 画板与卡片

    fn board_area(&mut self, ui: &mut Ui, bp: Breakpoint, size: Vec2, pal: &Palette) {
        let darkroom = self.theme.mode == crate::theme::Mode::Night;
        let cx = EngineCtx {
            pal,
            bp,
            quiet: self.quiet,
            darkroom,
        };
        egui::Frame::new()
            .fill(pal.canvas)
            .stroke(egui::Stroke::new(1.0, pal.hairline))
            .corner_radius(egui::CornerRadius::same(16))
            .inner_margin(egui::Margin::same(0))
            .show(ui, |ui| {
                ui.set_min_size(size);
                ui.set_max_size(size);
                self.engine_mut().render_board(ui, &cx);
            });
    }

    fn panel_area(&mut self, ui: &mut Ui, bp: Breakpoint, size: Vec2, pal: &Palette) {
        let darkroom = self.theme.mode == crate::theme::Mode::Night;
        let cx = EngineCtx {
            pal,
            bp,
            quiet: self.quiet,
            darkroom,
        };
        egui::Frame::new()
            .fill(pal.card)
            .stroke(egui::Stroke::new(1.0, pal.hairline))
            .corner_radius(egui::CornerRadius::same(16))
            .inner_margin(egui::Margin::same(18))
            .show(ui, |ui| {
                ui.set_min_size(size - Vec2::new(36.0, 36.0));
                ui.set_max_size(size - Vec2::new(36.0, 36.0));
                self.engine_mut().render_panel(ui, &cx);
            });
    }
}

fn brand(ui: &mut Ui, pal: &crate::theme::Palette, subtitle: bool) {
    ui.label(
        RichText::new("GeoLens")
            .size(17.0)
            .color(pal.text)
            .family(crate::fonts::strong_family()),
    );
    if subtitle {
        ui.add_space(2.0);
        ui.label(RichText::new("数理化透镜").size(13.0).color(pal.text_dim));
    }
}

impl eframe::App for GeoLensApp {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        sync_target_format(frame);
        self.process_commands(ui.ctx());
        self.answer_mcp_requests();

        let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.05);
        let (pal, theme_animating) = self.theme.render_palette(dt);
        self.theme.apply_to(ui.ctx(), &pal);
        let engine_animating = self.engine_mut().update(dt);
        request_if_animating(ui.ctx(), theme_animating || engine_animating);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(pal.canvas)
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ui, |ui| {
                let bp0 = Breakpoint::of(ui.available_width());
                let m = bp0.margin();
                egui::Frame::NONE
                    .inner_margin(egui::Margin {
                        left: m as i8,
                        right: m as i8,
                        top: (m * 0.7) as i8,
                        bottom: m as i8,
                    })
                    .show(ui, |ui| {
                        let bp = Breakpoint::of(ui.available_width());
                        let header_h = bp.header_height();
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), header_h),
                            Layout::left_to_right(Align::Center),
                            |ui| self.header(ui, bp, &pal),
                        );

                        let body_h = ui.available_height();
                        let split = Split::compute(ui.available_width(), body_h, bp);
                        if bp.is_wide() {
                            ui.horizontal_top(|ui| {
                                ui.allocate_ui_with_layout(
                                    split.board,
                                    Layout::top_down(Align::Min),
                                    |ui| self.board_area(ui, bp, split.board, &pal),
                                );
                                ui.allocate_ui_with_layout(
                                    split.panel,
                                    Layout::top_down(Align::Min),
                                    |ui| self.panel_area(ui, bp, split.panel, &pal),
                                );
                            });
                        } else {
                            ui.vertical(|ui| {
                                ui.allocate_ui_with_layout(
                                    split.board,
                                    Layout::top_down(Align::Min),
                                    |ui| self.board_area(ui, bp, split.board, &pal),
                                );
                                ui.allocate_ui_with_layout(
                                    split.panel,
                                    Layout::top_down(Align::Min),
                                    |ui| self.panel_area(ui, bp, split.panel, &pal),
                                );
                            });
                        }
                    });
            });

        let quiet = self.quiet;
        self.engine_mut().overlay(ui.ctx(), &pal, quiet);
        let pending = self.engine_mut().drain_commands();
        self.command_queue.extend(pending);

        let mut ai_commands = Vec::new();
        self.ai.show(ui.ctx(), &pal, &mut ai_commands);
        if !ai_commands.is_empty() {
            self.command_queue.extend(ai_commands);
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::ActionSpec;

    #[test]
    fn 内置引擎覆盖四科且几何是默认入口() {
        let engines = builtins(None);
        assert_eq!(engines.len(), Subject::ALL.len());
        assert_eq!(Subject::default(), Subject::Geometry);
        assert!(engines.iter().any(|e| e.subject() == Subject::Geometry));
        for subject in Subject::ALL {
            assert_eq!(engines.iter().filter(|e| e.subject() == subject).count(), 1);
        }
    }

    #[test]
    fn 动作结构可以按引擎独立扩展() {
        let action = ActionSpec::header("xray", "X 光", true);
        assert_eq!(action.id, "xray");
        assert!(action.active);
    }
}
