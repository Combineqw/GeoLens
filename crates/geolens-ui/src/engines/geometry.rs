//! 几何引擎：把原有 `Session` + `Board` + 单步卡片原样封装起来。
//!
//! 关键约束：求解、拖动、角标记、动效时序全部复用既有实现，
//! 这次只改变“谁持有这些状态”，不改变它们怎么工作。

use std::path::PathBuf;
use std::sync::Arc;

use egui::{Align, Id, LayerId, Layout, Order, RichText, ScrollArea, Ui, Vec2};
use geolens_core::{Feedback, ProgressStore, Session, Shape, StepKind};

use super::{
    ActionKind, ActionSpec, EngineCtx, EngineOutcome, EngineSnapshot, InvariantBanner, LabEngine,
    Readout, Subject,
};
use crate::anim::{request_if_animating, ConfettiBurst, StepDotsAnim};
use crate::app_bus::{
    AppCommand, GeometryAngleSnapshot, GeometryPointSnapshot, GeometrySnapshot,
};
use crate::board::Board;
use crate::theme::Palette;
use crate::widgets::{self, ChipState};

const ACT_HINT: &str = "hint";
const ACT_DEMO: &str = "demo";
const ACT_ADVANCE: &str = "advance";
const ACT_VARIANT: &str = "variant";
const ACT_NEXT: &str = "next-level";
const ACT_RESTART: &str = "restart";
const ACT_XRAY: &str = "xray";

/// 注册表工厂入口。新增几何之外的引擎时不需要改这里。
pub fn build(data_dir: Option<PathBuf>) -> GeometryEngine {
    GeometryEngine::new(data_dir)
}

pub struct GeometryEngine {
    session: Session,
    board: Board,
    progress: ProgressStore,
    step_anim: StepDotsAnim,
    confetti: ConfettiBurst,
    hint_open: Option<String>,
    chosen: Option<usize>,
    recorded: bool,
    last_cursor: usize,
    /// 引擎级时钟：彩屑生命周期按它推进，避免依赖窗口绝对时间。
    clock: f64,
}

impl GeometryEngine {
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        let level = Arc::new(geolens_core::first_level());
        let store_path = data_dir.map(|d| d.join("geolens-progress.json"));
        let progress = ProgressStore::load(store_path);

        Self {
            session: Session::new(level),
            board: Board::new(),
            progress,
            step_anim: StepDotsAnim::default(),
            confetti: ConfettiBurst::default(),
            hint_open: None,
            chosen: None,
            recorded: false,
            last_cursor: 0,
            clock: 0.0,
        }
    }

    /// 当前关卡在单元里的位置：(第几关, 共几关)。
    fn level_position(&self) -> Option<(usize, usize)> {
        let ids = geolens_core::curriculum::unit_levels(&self.session.level.unit);
        let pos = ids.iter().position(|id| *id == self.session.level.id)?;
        Some((pos + 1, ids.len()))
    }

    /// 同一单元里的下一关（没有就返回 None）。
    fn next_level(&self) -> Option<geolens_core::MicroLevel> {
        let ids = geolens_core::curriculum::unit_levels(&self.session.level.unit);
        let pos = ids.iter().position(|id| *id == self.session.level.id)?;
        let next = *ids.get(pos + 1)?;
        geolens_core::level_by_id(next)
    }

    /// 换一关：重置会话与画板动效，但不动本机进度。
    fn load_level(&mut self, level: geolens_core::MicroLevel) {
        self.session = Session::new(Arc::new(level));
        self.reset_transient();
    }

    fn reset_transient(&mut self) {
        self.board.reset();
        self.step_anim = StepDotsAnim::default();
        self.confetti.clear();
        self.recorded = false;
        self.last_cursor = 0;
        self.hint_open = None;
        self.chosen = None;
    }

    fn restart_level(&mut self) {
        self.session.restart();
        self.reset_transient();
    }

    fn advance(&mut self) {
        let finished = self.session.advance();
        if finished {
            self.board.reset();
            if !self.recorded {
                let id = self.session.level.id.clone();
                self.progress
                    .mark_cleared(&id, self.session.hint_level, self.session.gentle_count);
                let _ = self.progress.save();
                self.recorded = true;
            }
        }
    }

    // ------------------------------------------------------------ 右侧单卡

    fn render_panel_inner(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let pal = *cx.pal;
        let bp = cx.bp;

        if self.last_cursor != self.session.cursor {
            self.last_cursor = self.session.cursor;
            self.hint_open = None;
            self.chosen = None;
        }

        if self.session.finished {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| self.finish_card(ui, cx));
            return;
        }

        let footer_h = bp.footer_height();
        // 窄屏高度寸土寸金：那行关卡说明只在宽屏出现，
        // 优先把空间留给“说明 + 交互”，免得按钮被挤出卡片。
        let note_h = if bp.is_wide() { 34.0 } else { 0.0 };
        let content_h = (ui.available_height() - footer_h - note_h - 8.0).max(48.0);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), content_h),
            Layout::top_down(Align::Min),
            |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(content_h)
                    .show(ui, |ui| self.step_content(ui, cx));
            },
        );
        ui.add_space(4.0);
        if note_h > 0.0 {
            // 卡片底部一行安静的小字：这一关练的是什么。
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), note_h - 4.0),
                Layout::bottom_up(Align::Min),
                |ui| {
                    ui.label(
                        RichText::new(format!("本关：{}", self.session.level.title))
                            .size(11.5)
                            .color(pal.text_dim),
                    );
                },
            );
            ui.add_space(4.0);
        }
        self.step_footer(ui, cx);
    }

    fn step_content(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let pal = *cx.pal;
        ui.set_max_width(cx.bp.text_width(ui.available_width()));
        let (cur, total) = self.session.dots();

        ui.horizontal(|ui| {
            widgets::step_dots(ui, &pal, total, cur, &mut self.step_anim, cx.quiet);
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("第 {cur} / {total} 步"))
                    .size(12.5)
                    .color(pal.text_dim),
            );
        });
        ui.add_space(12.0);

        let text = self.session.step().text.clone();
        ui.label(
            RichText::new(text)
                .size(19.5)
                .color(pal.text)
                .family(crate::fonts::strong_family()),
        );
        ui.add_space(10.0);

        // 图文联动：点条件标签，图里对应的线立刻柔和发光。
        let conds = self.session.step().conditions.clone();
        if !conds.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (i, condition) in conds.iter().enumerate() {
                    let active = self.session.pinned == Some(i);
                    let state = if active {
                        ChipState::Armed
                    } else {
                        ChipState::Idle
                    };
                    let label = display_condition_label(&self.session.level.id, &condition.label);
                    if widgets::chip(ui, &label, state, &pal).clicked() {
                        self.session.pin_condition(i);
                    }
                }
            });
            ui.add_space(8.0);
        }

        let readings = self.live_readouts();
        let banner = self.invariant_banner();
        widgets::readout_card(
            ui,
            "实时角度",
            "拖一拖，数字会变",
            &readings,
            banner.as_ref(),
            &pal,
        );
        if !readings.is_empty() {
            ui.add_space(10.0);
        }

        match self.session.kind().clone() {
            StepKind::Explore { .. } => {
                ui.label(
                    RichText::new("拖着板子上的圆点试试，不会有任何扣分")
                        .size(13.5)
                        .color(pal.text_dim),
                );
            }
            StepKind::Reveal { .. } => {
                let on = self.session.demo;
                if widgets::soft_button(
                    ui,
                    if on {
                        "收起演示"
                    } else {
                        "再看一遍演示"
                    },
                    &pal,
                )
                .clicked()
                {
                    self.dispatch(ACT_DEMO);
                }
            }
            StepKind::Puzzle { slots, chips, .. } => {
                let good = self.session.feedback == Feedback::Success;
                for (i, hint) in slots.iter().enumerate() {
                    let filled = self
                        .session
                        .placements
                        .get(i)
                        .and_then(|p| p.map(|idx| chips[idx].as_str()));
                    if widgets::slot_box(ui, hint, filled, good, &pal).clicked() {
                        self.session.tap_slot(i);
                    }
                    ui.add_space(6.0);
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (i, chip_text) in chips.iter().enumerate() {
                        let placed = self.session.placements.iter().any(|p| *p == Some(i));
                        let state = if placed {
                            ChipState::Placed
                        } else if self.session.armed == Some(i) {
                            ChipState::Armed
                        } else {
                            ChipState::Idle
                        };
                        if widgets::chip(ui, chip_text, state, &pal).clicked() && !placed {
                            self.session.arm_chip(i);
                        }
                    }
                });
            }
            StepKind::Choice { options, .. } => {
                for (i, option) in options.iter().enumerate() {
                    let solved = self.session.feedback == Feedback::Success;
                    let here = self.chosen == Some(i);
                    let state = if solved && here {
                        ChipState::Good
                    } else if here {
                        ChipState::Soft
                    } else {
                        ChipState::Idle
                    };
                    let (fill, stroke, fg) = match state {
                        ChipState::Good => (
                            pal.success.gamma_multiply(0.10),
                            pal.success.gamma_multiply(0.5),
                            pal.success,
                        ),
                        ChipState::Soft => (
                            pal.amber.gamma_multiply(0.08),
                            pal.amber.gamma_multiply(0.4),
                            pal.amber,
                        ),
                        _ => (pal.chip_fill, pal.chip_border, pal.text),
                    };
                    let btn = egui::Button::new(RichText::new(option).size(14.5).color(fg))
                        .fill(fill)
                        .stroke(egui::Stroke::new(1.0, stroke))
                        .corner_radius(egui::CornerRadius::same(12))
                        .min_size(Vec2::new(ui.available_width(), 46.0));
                    if ui.add(btn).clicked() && !solved {
                        self.chosen = Some(i);
                        self.session.choose(i);
                    }
                    ui.add_space(6.0);
                }
            }
        }

        ui.add_space(8.0);
        match self.session.feedback.clone() {
            Feedback::Gentle { text, .. } => widgets::gentle_note(ui, &text, &pal),
            Feedback::Success => widgets::success_note(ui, "就是这样，可以继续", &pal),
            Feedback::None => {}
        }
        if let Some(hint) = self.hint_open.clone() {
            ui.add_space(6.0);
            widgets::gentle_note(ui, &hint, &pal);
        }
    }

    fn step_footer(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let pal = *cx.pal;
        let shadow = egui::Shadow {
            offset: [0, 5],
            blur: 16,
            spread: 0,
            color: egui::Color32::from_black_alpha(if pal.is_dark() { 44 } else { 16 }),
        };
        let width = cx.bp.text_width(ui.available_width());
        let actions = self.actions();

        egui::Frame::new()
            .fill(pal.card.gamma_multiply(0.88))
            .stroke(egui::Stroke::new(1.0, pal.hairline))
            .corner_radius(egui::CornerRadius::same(14))
            .shadow(shadow)
            .inner_margin(10)
            .show(ui, |ui| {
                let inner_w = width.min(ui.available_width());
                ui.set_max_width(inner_w);

                let secondary: Vec<_> = actions
                    .iter()
                    .filter(|a| a.kind != ActionKind::Primary)
                    .collect();
                if !secondary.is_empty() {
                    ui.horizontal(|ui| {
                        let gap = 10.0;
                        let each = (inner_w - gap * (secondary.len() as f32 - 1.0))
                            / secondary.len() as f32;
                        for action in secondary {
                            let size = Vec2::new(each, 42.0);
                            let response = match action.kind {
                                ActionKind::Help => {
                                    widgets::help_button_sized(ui, &action.label, &pal, size)
                                }
                                _ => widgets::soft_button_sized(ui, &action.label, &pal, size),
                            };
                            if response.clicked() {
                                let outcome = self.dispatch(action.id);
                                if outcome.needs_repaint {
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                    });
                    ui.add_space(8.0);
                }

                if let Some(primary) = actions.iter().find(|a| a.kind == ActionKind::Primary) {
                    let size = Vec2::new(inner_w, 46.0);
                    let btn = egui::Button::new(
                        RichText::new(&primary.label)
                            .size(16.0)
                            .color(if primary.enabled {
                                egui::Color32::WHITE
                            } else {
                                pal.text_dim
                            })
                            .family(crate::fonts::strong_family()),
                    )
                    .fill(if primary.enabled {
                        pal.given
                    } else {
                        pal.chip_fill
                    })
                    .stroke(if primary.enabled {
                        egui::Stroke::NONE
                    } else {
                        egui::Stroke::new(1.0, pal.chip_border)
                    })
                    .corner_radius(egui::CornerRadius::same(12))
                    .min_size(size);

                    let response = widgets::add_centered_button(ui, btn, size);
                    if response.clicked() && primary.enabled {
                        if !cx.quiet {
                            self.confetti.spawn(
                                response.rect,
                                self.clock,
                                [pal.given, pal.focus, pal.success, pal.aux],
                            );
                        }
                        self.dispatch(primary.id);
                    }
                }
            });
    }

    fn finish_card(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let pal = *cx.pal;

        ui.label(
            RichText::new("这一小关走完了")
                .size(20.0)
                .color(pal.text)
                .family(crate::fonts::strong_family()),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("不用赶进度，随时可以停下来")
                .size(13.5)
                .color(pal.text_dim),
        );
        ui.add_space(16.0);

        if let Some(variant) = self.session.level.variant.clone() {
            if widgets::soft_button(
                ui,
                if self.session.variant_on {
                    "换回原来的摆法"
                } else {
                    &variant.caption
                },
                &pal,
            )
            .clicked()
            {
                self.dispatch(ACT_VARIANT);
            }
            if self.session.variant_on {
                ui.add_space(8.0);
                widgets::gentle_note(ui, &variant.note, &pal);
            }
            ui.add_space(12.0);
        }

        if let Some(next) = self.next_level() {
            let short = next.title.split('（').next().unwrap_or(next.title.as_str());
            let label = format!("下一关：{short}");
            if widgets::primary_button(ui, &label, &pal).clicked() {
                self.dispatch(ACT_NEXT);
            }
            ui.add_space(8.0);
            if widgets::soft_button(ui, "再来一遍这一关", &pal).clicked() {
                self.dispatch(ACT_RESTART);
            }
        } else if widgets::primary_button(ui, "再来一遍", &pal).clicked() {
            self.dispatch(ACT_RESTART);
        }

        ui.add_space(12.0);
        if self.recorded {
            ui.label(
                RichText::new("进度只存在这台电脑上，不上传")
                    .size(12.0)
                    .color(pal.text_dim),
            );
        }
    }
}

impl LabEngine for GeometryEngine {
    fn subject(&self) -> Subject {
        Subject::Geometry
    }

    fn header_caption(&self) -> String {
        match self.level_position() {
            Some((cur, total)) if total > 1 => format!("平行线 · 第 {cur} / {total} 关"),
            _ => "慢慢来，一关一关来".to_string(),
        }
    }

    fn update(&mut self, dt: f32) -> bool {
        self.clock += dt.clamp(0.0, 0.05) as f64;
        self.confetti.retain_active(self.clock);
        !self.confetti.is_empty()
    }

    fn render_board(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        self.board
            .show(ui, &mut self.session, cx.pal, cx.bp, cx.quiet);
    }

    fn render_panel(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        if cx.quiet {
            self.confetti.clear();
        }
        self.render_panel_inner(ui, cx);
    }

    fn live_readouts(&self) -> Vec<Readout> {
        angle_readings(&self.session)
            .into_iter()
            .map(|(label, degrees)| Readout::new(format!("∠{label}"), format!("{degrees:.0}°")))
            .collect()
    }

    fn invariant_banner(&self) -> Option<InvariantBanner> {
        let readings = angle_readings(&self.session);
        angle_summary(&self.session, &readings)
            .map(|(title, caption)| InvariantBanner::new(title, caption))
    }

    fn actions(&self) -> Vec<ActionSpec> {
        if self.session.finished {
            return Vec::new();
        }
        let primary_label = if self.session.is_last_step() {
            "完成这一关"
        } else {
            "下一步"
        };
        vec![
            ActionSpec::soft(ACT_HINT, "给点小提示", true),
            ActionSpec::help(
                ACT_DEMO,
                if self.session.demo {
                    "收起演示"
                } else {
                    "直接演示"
                },
                true,
            ),
            ActionSpec::primary(ACT_ADVANCE, primary_label, self.session.can_advance()),
        ]
    }

    fn header_actions(&self) -> Vec<ActionSpec> {
        vec![ActionSpec::header(ACT_XRAY, "X 光", self.session.xray)]
    }

    fn dispatch(&mut self, action: &str) -> EngineOutcome {
        match action {
            ACT_HINT => {
                self.hint_open = Some(self.session.hint());
                EngineOutcome::CHANGED
            }
            ACT_DEMO => {
                self.session.toggle_demo();
                EngineOutcome::CHANGED
            }
            ACT_ADVANCE if self.session.can_advance() => {
                self.advance();
                EngineOutcome::CHANGED
            }
            ACT_VARIANT => {
                self.session.toggle_variant();
                if self.session.variant_on {
                    let id = self.session.level.id.clone();
                    self.progress.mark_variant_seen(&id);
                    let _ = self.progress.save();
                }
                EngineOutcome::CHANGED
            }
            ACT_NEXT => {
                if let Some(next) = self.next_level() {
                    self.load_level(next);
                    EngineOutcome::CHANGED
                } else {
                    EngineOutcome::IGNORED
                }
            }
            ACT_RESTART => {
                self.restart_level();
                EngineOutcome::CHANGED
            }
            ACT_XRAY => {
                self.session.toggle_xray();
                EngineOutcome::CHANGED
            }
            _ => EngineOutcome::IGNORED,
        }
    }

    fn overlay(&mut self, ctx: &egui::Context, _pal: &Palette, quiet: bool) {
        if quiet {
            self.confetti.clear();
            return;
        }
        if !self.confetti.is_empty() {
            let painter = ctx.layer_painter(LayerId::new(
                Order::Foreground,
                Id::unique("geolens-confetti"),
            ));
            self.confetti.paint(&painter, self.clock);
            request_if_animating(ctx, true);
        }
    }

    fn reset(&mut self) {
        self.restart_level();
    }

    fn handle_command(&mut self, command: &AppCommand) -> bool {
        match command {
            AppCommand::SetXray(on) => {
                if self.session.xray != *on {
                    self.session.toggle_xray();
                    return true;
                }
                false
            }
            AppCommand::SetDemo(on) => {
                if self.session.demo != *on {
                    self.session.toggle_demo();
                    return true;
                }
                false
            }
            AppCommand::MoveGeometryPoint { index, x, y } => {
                let Some(handle) = self.session.fig.handles().get(*index).copied() else {
                    return false;
                };
                self.session
                    .drag_to(handle, geolens_core::Pt::new(*x, *y), 0.0)
                    .is_some()
            }
            _ => false,
        }
    }

    fn snapshot(&self) -> EngineSnapshot {
        let points = self
            .session
            .fig
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Dot { at, label, .. } => Some(GeometryPointSnapshot {
                    index: shape.id() as usize,
                    label: label.clone(),
                    x: at.x,
                    y: at.y,
                }),
                _ => None,
            })
            .collect();
        let angles = angle_readings(&self.session)
            .into_iter()
            .map(|(label, degrees)| GeometryAngleSnapshot { label, degrees })
            .collect();
        EngineSnapshot {
            subject: Subject::Geometry,
            geometry: Some(GeometrySnapshot {
                level_id: self.session.level.id.clone(),
                title: self.session.level.title.clone(),
                step_index: self.session.cursor,
                step_text: self.session.step().text.clone(),
                finished: self.session.finished,
                xray: self.session.xray,
                demo: self.session.demo,
                points,
                angles,
            }),
            chemistry: None,
            raw: serde_json::json!({}),
        }
    }

    fn preview_level(&mut self, id: &str) -> bool {
        match geolens_core::level_by_id(id) {
            Some(level) => {
                self.load_level(level);
                true
            }
            None => false,
        }
    }

    fn preview_drag(&mut self, to: (f32, f32)) -> bool {
        let Some(handle) = self.session.fig.handles().first().copied() else {
            return false;
        };
        self.session
            .drag_to(handle, geolens_core::Pt::new(to.0, to.1), 0.0)
            .is_some()
    }

    fn preview_variant(&mut self) {
        self.session.toggle_variant();
    }

    fn jump_to_step(&mut self, n: usize) {
        self.session.goto(n.saturating_sub(1));
        self.board.reset();
        self.step_anim = StepDotsAnim::default();
        self.confetti.clear();
        self.last_cursor = self.session.cursor;
        self.hint_open = None;
        self.chosen = None;
    }

    fn jump_to_finish(&mut self) {
        let last = self.session.level.steps.len().saturating_sub(1);
        self.session.goto(last);
        match self.session.kind().clone() {
            StepKind::Choice { correct, .. } => {
                self.session.choose(correct);
            }
            StepKind::Puzzle { answer, .. } => {
                for (slot, chip) in answer.iter().enumerate() {
                    self.session.arm_chip(*chip);
                    self.session.tap_slot(slot);
                }
            }
            _ => {}
        }
        self.session.advance();
        self.board.reset();
        self.step_anim = StepDotsAnim::default();
        self.confetti.clear();
        self.recorded = false;
        self.last_cursor = self.session.cursor;
    }
}

/// 只在 UI 层修正缺少端点字母的平行线命名，不改课程数据与求解内核。
fn display_condition_label(level_id: &str, raw: &str) -> String {
    if matches!(level_id, "parallel-zigzag" | "parallel-pencil") {
        raw.replace("AB", "l₁").replace("CD", "l₂")
    } else {
        raw.to_string()
    }
}

/// 取当前关卡的核心角标；演示步新增的辅助角不重复进入读数卡片。
fn angle_readings(session: &Session) -> Vec<(String, f32)> {
    session
        .fig
        .shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Arc {
                label: Some(label),
                from,
                to,
                core: true,
                ..
            } if !label.is_empty() => Some((label.clone(), *to - *from)),
            _ => None,
        })
        .collect()
}

/// 每个关卡只展示与本关结论一致的不变量，避免把“会变的和”说成 540°。
fn angle_summary(session: &Session, readings: &[(String, f32)]) -> Option<(String, String)> {
    match session.level.id.as_str() {
        "parallel-pencil" if readings.len() >= 4 => {
            let sum: f32 = readings.iter().take(4).map(|(_, degrees)| degrees).sum();
            Some((
                format!("总和 = {sum:.0}° · 拖来拖去都不变"),
                "四个角一直在变，总和没变".to_string(),
            ))
        }
        "parallel-zigzag" if readings.len() >= 4 => {
            let left = readings[0].1 + readings[1].1;
            let right = readings[2].1 + readings[3].1;
            Some((
                "∠1 + ∠2 = ∠3 + ∠4".to_string(),
                format!("左 {left:.0}° · 右 {right:.0}°，始终相等"),
            ))
        }
        "parallel-pigfoot" if readings.len() >= 2 => {
            let sum = readings[0].1 + readings[1].1;
            Some((
                format!("∠1 + ∠2 = {sum:.0}°"),
                "始终等于大角 ∠BED".to_string(),
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 平行线条件文案与图上别名一致() {
        assert_eq!(
            display_condition_label("parallel-zigzag", "AB ∥ CD"),
            "l₁ ∥ l₂"
        );
        assert_eq!(
            display_condition_label("parallel-pencil", "两条新线都平行于 AB"),
            "两条新线都平行于 l₁"
        );
        assert_eq!(
            display_condition_label("parallel-pigfoot", "AB ∥ CD"),
            "AB ∥ CD"
        );
    }

    #[test]
    fn 铅笔头实时四角变化但总和始终五百四十度() {
        let level = geolens_core::level_by_id("parallel-pencil").expect("铅笔头关存在");
        let mut session = Session::new(Arc::new(level));
        let before = angle_readings(&session);
        assert_eq!(before.len(), 4);
        assert!((before.iter().map(|(_, degrees)| degrees).sum::<f32>() - 540.0).abs() < 1.0);
        assert!(angle_summary(&session, &before).unwrap().0.contains("540°"));

        session
            .drag_to(10, geolens_core::Pt::new(-4.5, 3.5), 0.0)
            .expect("P 可拖");
        let after = angle_readings(&session);
        assert_ne!(before[0].1, after[0].1, "拖动后角读数必须实时变化");
        assert!((after.iter().map(|(_, degrees)| degrees).sum::<f32>() - 540.0).abs() < 1.0);
    }

    #[test]
    fn 几何引擎通过统一接口暴露读数和动作() {
        let mut engine = GeometryEngine::new(None);
        assert!(engine.preview_level("parallel-pencil"));
        assert_eq!(engine.subject(), Subject::Geometry);
        assert_eq!(engine.live_readouts().len(), 4);
        assert!(engine
            .invariant_banner()
            .expect("铅笔头有不变量")
            .title
            .contains("540°"));
        assert!(engine.actions().iter().any(|a| a.id == ACT_ADVANCE));
        assert!(engine.dispatch(ACT_XRAY).changed);
        assert!(engine.header_actions()[0].active);
    }

    #[test]
    fn 统一指令可以移动几何点并导出快照() {
        let mut engine = GeometryEngine::new(None);
        assert!(engine.preview_level("parallel-pencil"));
        assert!(engine.handle_command(&AppCommand::MoveGeometryPoint {
            index: 0,
            x: -4.5,
            y: 3.5,
        }));
        let snapshot = engine.snapshot();
        let geometry = snapshot.geometry.expect("几何快照");
        assert_eq!(geometry.angles.len(), 4);
        assert!((geometry.angles.iter().map(|a| a.degrees).sum::<f32>() - 540.0).abs() < 1.0);
        assert!(!geometry.points.is_empty());
    }
}
