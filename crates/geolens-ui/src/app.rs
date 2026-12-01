//! 应用外壳：顶部一条安静的工具条 + 左画板 / 右单卡（窄屏上下分栏）。
//!
//! 「每次只展示一件事」在这里是硬约束：右侧卡片同一屏只有一个步骤、
//! 一句说明、一组可点控件；章节树、目录、知识点列表一律不出现在学习界面里。
//!
//! 卡片被切成两层：
//! * 上半 **内容层**——可滚动，说明 + 交互 + 反馈；
//! * 下半 **操作层**——固定高度常驻，`给点小提示` / `直接演示` / `下一步` 永远在
//!   同一个位置，手机上不会因为内容变长而把求助按钮挤出屏幕。

use std::path::PathBuf;
use std::sync::Arc;

use egui::{Align, Layout, RichText, ScrollArea, Ui, Vec2};
use geolens_core::{Feedback, ProgressStore, Session, StepKind};

use crate::board::Board;
use crate::layout::{Breakpoint, Split};
use crate::theme::Theme;
use crate::widgets::{self, ChipState};

pub struct GeoLensApp {
    theme: Theme,
    session: Session,
    board: Board,
    progress: ProgressStore,
    /// 字体装载说明（出问题时可自查，正常使用时不打扰）。
    font_note: String,
    /// 当前展开的提示文案。
    hint_open: Option<String>,
    /// 选择题里已经点过的选项（仅用于把正确项点亮）。
    chosen: Option<usize>,
    /// 是否已经把这一关写进进度。
    recorded: bool,
    /// 上一次渲染时所在的步骤，用于切换步骤时清理瞬时状态。
    last_cursor: usize,
}

impl GeoLensApp {
    pub fn new(cc: &eframe::CreationContext<'_>, data_dir: Option<PathBuf>) -> Self {
        let report = crate::fonts::install(&cc.egui_ctx);

        let level = Arc::new(geolens_core::first_level());
        let store_path = data_dir.map(|d| d.join("geolens-progress.json"));
        let progress = ProgressStore::load(store_path);

        Self {
            theme: Theme::default(),
            session: Session::new(level),
            board: Board::new(),
            progress,
            font_note: report.source,
            hint_open: None,
            chosen: None,
            recorded: false,
            last_cursor: 0,
        }
    }

    /// 切换护眼深色（自检与快捷设置用）。
    pub fn set_dark(&mut self, dark: bool) {
        if self.theme.palette().is_dark() != dark {
            self.theme.toggle();
        }
    }

    /// 开发 / 自检用：把第一个可拖顶点拖到指定位置（验证拖动后的角标记是否还贴合）。
    pub fn preview_drag(&mut self, to: (f32, f32)) -> bool {
        let Some(handle) = self.session.fig.handles().first().copied() else {
            return false;
        };
        self.session
            .drag_to(handle, geolens_core::Pt::new(to.0, to.1), 0.0)
            .is_some()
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
        self.board.reset();
        self.recorded = false;
        self.last_cursor = 0;
        self.hint_open = None;
        self.chosen = None;
    }

    /// 开发 / 自检用：按 id 直接加载某一关。
    pub fn preview_level(&mut self, id: &str) -> bool {
        match geolens_core::level_by_id(id) {
            Some(level) => {
                self.load_level(level);
                true
            }
            None => false,
        }
    }

    /// 开发 / 自检用：进入微变式对照。
    pub fn preview_variant(&mut self) {
        self.session.toggle_variant();
    }

    /// 开发 / 自检用：跳到第 `n` 步（1 起）。
    pub fn jump_to_step(&mut self, n: usize) {
        self.session.goto(n.saturating_sub(1));
        self.board.reset();
        self.last_cursor = self.session.cursor;
        self.hint_open = None;
        self.chosen = None;
    }

    /// 开发 / 自检用：直接跳到结束页（按正确答案自动答题，不写进度文件）。
    pub fn jump_to_finish(&mut self) {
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
        self.recorded = false;
        self.last_cursor = self.session.cursor;
    }

    // ------------------------------------------------------------ 顶栏

    fn header(&mut self, ui: &mut Ui, bp: Breakpoint) {
        let pal = self.theme.palette();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("GeoLens")
                    .size(17.0)
                    .color(pal.text)
                    .family(crate::fonts::strong_family()),
            );
            ui.add_space(2.0);
            ui.label(RichText::new("几何透镜").size(13.0).color(pal.text_dim));

            if bp.is_wide() {
                ui.add_space(14.0);
                let label = match self.level_position() {
                    Some((cur, total)) if total > 1 => {
                        format!("平行线 · 第 {cur} / {total} 关")
                    }
                    _ => "慢慢来，一关一关来".to_string(),
                };
                ui.label(RichText::new(label).size(12.5).color(pal.text_dim));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let xray = self.session.xray;
                if widgets::pill_button(ui, "X 光", xray, pal).clicked() {
                    self.session.toggle_xray();
                }
                let night = pal.is_dark();
                if widgets::pill_button(ui, if night { "护眼：开" } else { "护眼" }, night, pal)
                    .clicked()
                {
                    self.theme.toggle();
                }
                if bp.is_wide() {
                    ui.label(
                        RichText::new(format!("字体：{}", self.font_note))
                            .size(11.5)
                            .color(pal.text_dim),
                    );
                }
            });
        });
    }

    // ------------------------------------------------------------ 画板

    fn board_area(&mut self, ui: &mut Ui, bp: Breakpoint, size: Vec2) {
        let pal = *self.theme.palette();
        egui::Frame::new()
            .fill(pal.canvas)
            .stroke(egui::Stroke::new(1.0, pal.hairline))
            .corner_radius(egui::CornerRadius::same(16))
            .inner_margin(egui::Margin::same(0))
            .show(ui, |ui| {
                ui.set_min_size(size);
                ui.set_max_size(size);
                self.board.show(ui, &mut self.session, &pal, bp);
            });
    }

    // ------------------------------------------------------------ 卡片

    fn panel_area(&mut self, ui: &mut Ui, bp: Breakpoint, size: Vec2) {
        let pal = *self.theme.palette();

        if self.last_cursor != self.session.cursor {
            self.last_cursor = self.session.cursor;
            self.hint_open = None;
            self.chosen = None;
        }

        egui::Frame::new()
            .fill(pal.card)
            .stroke(egui::Stroke::new(1.0, pal.hairline))
            .corner_radius(egui::CornerRadius::same(16))
            .inner_margin(egui::Margin::same(18))
            .show(ui, |ui| {
                ui.set_min_size(size - Vec2::new(36.0, 36.0));
                ui.set_max_size(size - Vec2::new(36.0, 36.0));

                if self.session.finished {
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.finish_card(ui, bp));
                    return;
                }

                let footer_h = bp.footer_height();
                // 窄屏高度寸土寸金：那行关卡说明只在宽屏出现，
                // 优先把空间留给“说明 + 交互”，免得按钮被挤出卡片
                let note_h = if bp.is_wide() { 34.0 } else { 0.0 };
                let content_h =
                    (ui.available_height() - footer_h - note_h - 8.0).max(48.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), content_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .max_height(content_h)
                            .show(ui, |ui| self.step_content(ui, bp));
                    },
                );
                ui.add_space(4.0);
                if note_h > 0.0 {
                    // 卡片底部一行安静的小字：这一关练的是什么。
                    // 它不催进度、不列目录，只是让人随时知道自己在哪儿。
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), note_h - 4.0),
                        Layout::bottom_up(Align::Min),
                        |ui| {
                            // 只放关卡名，保证一行不换行；一句话说明留给课程树
                            ui.label(
                                RichText::new(format!("本关：{}", self.session.level.title))
                                    .size(11.5)
                                    .color(pal.text_dim),
                            );
                        },
                    );
                    ui.add_space(4.0);
                }
                self.step_footer(ui, bp);
            });
    }

    fn step_content(&mut self, ui: &mut Ui, bp: Breakpoint) {
        let pal = *self.theme.palette();
        // 正文宽度上限：宽屏上不让一句话拉得太长，读起来才不费劲
        ui.set_max_width(bp.text_width(ui.available_width()));
        let (cur, total) = self.session.dots();

        ui.horizontal(|ui| {
            widgets::step_dots(ui, &pal, total, cur);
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

        // 图文联动：点条件标签，图里对应的线立刻柔和发光
        let conds = self.session.step().conditions.clone();
        if !conds.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (i, c) in conds.iter().enumerate() {
                    let active = self.session.pinned == Some(i);
                    let state = if active { ChipState::Armed } else { ChipState::Idle };
                    if widgets::chip(ui, &c.label, state, &pal).clicked() {
                        self.session.pin_condition(i);
                    }
                }
            });
            ui.add_space(8.0);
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
                if widgets::soft_button(ui, if on { "收起演示" } else { "再看一遍演示" }, &pal)
                    .clicked()
                {
                    self.session.toggle_demo();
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
            StepKind::Choice { options, correct } => {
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
                        if i != correct {
                            // 温和提示已由状态机给出，这里不追加任何说教
                        }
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

    fn step_footer(&mut self, ui: &mut Ui, bp: Breakpoint) {
        let pal = *self.theme.palette();
        let width = bp.text_width(ui.available_width());

        ui.horizontal(|ui| {
            let gap = 10.0;
            let half = (width.min(ui.available_width()) - gap) * 0.5;
            if widgets::soft_button_sized(ui, "给点小提示", &pal, Vec2::new(half, 42.0)).clicked() {
                let hint = self.session.hint();
                self.hint_open = Some(hint);
            }
            if widgets::help_button_sized(ui, "直接演示", &pal, Vec2::new(half, 42.0)).clicked() {
                self.session.toggle_demo();
            }
        });
        ui.add_space(8.0);

        let label = if self.session.is_last_step() {
            "完成这一关"
        } else {
            "下一步"
        };
        let can = self.session.can_advance();
        let btn = egui::Button::new(
            RichText::new(label)
                .size(16.0)
                .color(if can {
                    egui::Color32::WHITE
                } else {
                    pal.text_dim
                })
                .family(crate::fonts::strong_family()),
        )
        .fill(if can {
            pal.given
        } else {
            pal.chip_fill
        })
        .stroke(if can {
            egui::Stroke::NONE
        } else {
            egui::Stroke::new(1.0, pal.chip_border)
        })
        .corner_radius(egui::CornerRadius::same(12))
        .min_size(Vec2::new(ui.available_width(), 46.0));

        if ui.add(btn).clicked() && can {
            self.advance();
        }
    }

    fn finish_card(&mut self, ui: &mut Ui, _bp: Breakpoint) {
        let pal = *self.theme.palette();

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

        if let Some(v) = self.session.level.variant.clone() {
            if widgets::soft_button(
                ui,
                if self.session.variant_on {
                    "换回原来的摆法"
                } else {
                    &v.caption
                },
                &pal,
            )
            .clicked()
            {
                self.session.toggle_variant();
                if self.session.variant_on {
                    let id = self.session.level.id.clone();
                    self.progress.mark_variant_seen(&id);
                    let _ = self.progress.save();
                }
            }
            if self.session.variant_on {
                ui.add_space(8.0);
                widgets::gentle_note(ui, &v.note, &pal);
            }
            ui.add_space(12.0);
        }

        if let Some(next) = self.next_level() {
            // 按钮里只放短标题（全名带括号太长了，一行放不下）
            let short = next.title.split('（').next().unwrap_or(next.title.as_str());
            let label = format!("下一关：{short}");
            if widgets::primary_button(ui, &label, &pal).clicked() {
                self.load_level(next);
            }
            ui.add_space(8.0);
            if widgets::soft_button(ui, "再来一遍这一关", &pal).clicked() {
                self.session.restart();
                self.board.reset();
                self.recorded = false;
                self.last_cursor = 0;
                self.hint_open = None;
                self.chosen = None;
            }
        } else if widgets::primary_button(ui, "再来一遍", &pal).clicked() {
            self.session.restart();
            self.board.reset();
            self.recorded = false;
            self.last_cursor = 0;
            self.hint_open = None;
            self.chosen = None;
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

    fn advance(&mut self) {
        let finished = self.session.advance();
        if finished {
            self.board.reset();
            if !self.recorded {
                let id = self.session.level.id.clone();
                self.progress.mark_cleared(
                    &id,
                    self.session.hint_level,
                    self.session.gentle_count,
                );
                let _ = self.progress.save();
                self.recorded = true;
            }
        }
    }
}

impl eframe::App for GeoLensApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.theme.apply(ui.ctx());
        let pal = *self.theme.palette();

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
                            |ui| self.header(ui, bp),
                        );

                        let body_h = ui.available_height();
                        let split = Split::compute(ui.available_width(), body_h, bp);
                        if bp.is_wide() {
                            ui.horizontal_top(|ui| {
                                ui.allocate_ui_with_layout(
                                    split.board,
                                    Layout::top_down(Align::Min),
                                    |ui| self.board_area(ui, bp, split.board),
                                );
                                ui.allocate_ui_with_layout(
                                    split.panel,
                                    Layout::top_down(Align::Min),
                                    |ui| self.panel_area(ui, bp, split.panel),
                                );
                            });
                        } else {
                            ui.vertical(|ui| {
                                ui.allocate_ui_with_layout(
                                    split.board,
                                    Layout::top_down(Align::Min),
                                    |ui| self.board_area(ui, bp, split.board),
                                );
                                ui.allocate_ui_with_layout(
                                    split.panel,
                                    Layout::top_down(Align::Min),
                                    |ui| self.panel_area(ui, bp, split.panel),
                                );
                            });
                        }
                    });
            });

        // 阻尼动画期间保持重绘节奏（16ms 一帧），静止时自动降频
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
}
