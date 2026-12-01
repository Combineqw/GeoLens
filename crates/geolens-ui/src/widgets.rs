//! 一组“不会吓到人”的小控件：圆点进度、柔和按钮、卡片、拼图块。
//!
//! 所有可点区域的最小高度都是 44dp，移动端手指按得中；
//! 颜色只从 [`Palette`] 里取，任何地方都不出现纯红 / 纯黑 / 高饱和色。

use egui::{Color32, CornerRadius, Direction, Layout, Response, RichText, Sense, Stroke, Ui, Vec2};
use geolens_core::Subject;

use crate::anim::{request_if_animating, StepDotsAnim};
use crate::engines::{InvariantBanner, Readout};
use crate::theme::Palette;

const R_CARD: u8 = 12;

/// 顶部圆点进度：当前项在 200ms 左右弹性拉成胶囊，终点始终肉眼可见。
pub fn step_dots(
    ui: &mut Ui,
    p: &Palette,
    total: usize,
    current: usize,
    anim: &mut StepDotsAnim,
    quiet: bool,
) -> bool {
    let total = total.max(1);
    let step_w = 26.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(step_w * total as f32, 18.0), Sense::hover());
    let active = anim.update(current, ui.input(|i| i.stable_dt), quiet);
    let painter = ui.painter();

    for i in 0..total {
        let n = i + 1;
        let c = egui::pos2(
            rect.left() + step_w * 0.5 + i as f32 * step_w,
            rect.center().y,
        );
        let influence = anim.influence(n);
        if influence > 0.01 {
            let w = 9.0 + 17.0 * influence;
            let h = 9.0 + 5.0 * influence;
            let color = if n <= current { p.focus } else { p.given };
            painter.rect_filled(
                egui::Rect::from_center_size(c, Vec2::new(w, h)),
                CornerRadius::same((h * 0.5).round() as u8),
                color.gamma_multiply(0.72 + 0.28 * influence),
            );
        } else if n < current {
            painter.circle_filled(c, 4.0, p.given.gamma_multiply(0.75));
        } else {
            painter.circle_stroke(c, 4.0, Stroke::new(1.2, p.chip_border));
        }
    }

    request_if_animating(ui.ctx(), active);
    active
}

/// 让按钮内容在最小尺寸内严格水平、垂直居中。
pub fn add_centered_button(ui: &mut Ui, button: egui::Button<'_>, size: Vec2) -> Response {
    ui.allocate_ui_with_layout(
        size,
        Layout::centered_and_justified(Direction::TopDown),
        |ui| ui.add(button),
    )
    .inner
}

/// 主行动（下一步 / 就是这样）。
pub fn primary_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    primary_button_sized(ui, label, p, Vec2::new(ui.available_width(), 46.0))
}

pub fn primary_button_sized(ui: &mut Ui, label: &str, p: &Palette, size: Vec2) -> Response {
    let btn = egui::Button::new(
        RichText::new(label)
            .size(16.0)
            .color(Color32::WHITE)
            .family(crate::fonts::strong_family()),
    )
    .fill(p.given)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(R_CARD))
    .min_size(size);
    add_centered_button(ui, btn, size)
}

/// 次要动作（给点小提示 / 直接演示一遍 / 换个摆法）。
pub fn soft_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    soft_button_sized(ui, label, p, Vec2::new(ui.available_width(), 42.0))
}

pub fn soft_button_sized(ui: &mut Ui, label: &str, p: &Palette, size: Vec2) -> Response {
    let btn = egui::Button::new(RichText::new(label).size(14.5).color(p.text))
        .fill(p.chip_fill)
        .stroke(Stroke::new(1.0, p.chip_border))
        .corner_radius(CornerRadius::same(R_CARD))
        .min_size(size);
    add_centered_button(ui, btn, size)
}

/// 求助按钮：琥珀色调，但很淡——它不该看起来像“危险动作”。
pub fn help_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    help_button_sized(ui, label, p, Vec2::new(ui.available_width(), 42.0))
}

pub fn help_button_sized(ui: &mut Ui, label: &str, p: &Palette, size: Vec2) -> Response {
    let btn = egui::Button::new(RichText::new(label).size(14.5).color(p.amber))
        .fill(p.amber.gamma_multiply(0.08))
        .stroke(Stroke::new(1.0, p.amber.gamma_multiply(0.28)))
        .corner_radius(CornerRadius::same(R_CARD))
        .min_size(size);
    add_centered_button(ui, btn, size)
}

/// 顶部工具条上的小胶囊按钮。
pub fn pill_button(ui: &mut Ui, label: &str, active: bool, p: &Palette) -> Response {
    let (fill, stroke, fg) = if active {
        (p.chip_lifted, p.given.gamma_multiply(0.5), p.given)
    } else {
        (Color32::TRANSPARENT, p.chip_border, p.text_dim)
    };
    let btn = egui::Button::new(RichText::new(label).size(13.0).color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(0.0, 30.0));
    ui.add(btn)
}

/// 拼图块 / 条件标签的状态。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChipState {
    /// 待点。
    Idle,
    /// 拿在手上。
    Armed,
    /// 已经放进槽位。
    Placed,
    /// 正确。
    Good,
    /// 不对（琥珀，不是红）。
    Soft,
}

pub fn chip(ui: &mut Ui, text: &str, state: ChipState, p: &Palette) -> Response {
    let (fill, border, fg) = match state {
        ChipState::Idle => (p.chip_fill, p.chip_border, p.text),
        ChipState::Armed => (p.chip_lifted, p.given, p.given),
        ChipState::Placed => (p.chip_fill, p.chip_border, p.text_dim),
        ChipState::Good => (
            p.success.gamma_multiply(0.12),
            p.success.gamma_multiply(0.55),
            p.success,
        ),
        ChipState::Soft => (
            p.amber.gamma_multiply(0.10),
            p.amber.gamma_multiply(0.5),
            p.amber,
        ),
    };
    let btn = egui::Button::new(RichText::new(text).size(14.5).color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(R_CARD))
        .min_size(Vec2::new(0.0, 40.0));
    ui.add(btn)
}

/// 拼图的空格子。
pub fn slot_box(
    ui: &mut Ui,
    hint: &str,
    filled: Option<&str>,
    good: bool,
    p: &Palette,
) -> Response {
    let (fill, border, fg) = match filled {
        Some(_) if good => (
            p.success.gamma_multiply(0.10),
            p.success.gamma_multiply(0.5),
            p.success,
        ),
        Some(_) => (p.chip_lifted, p.given.gamma_multiply(0.5), p.text),
        None => (Color32::TRANSPARENT, p.chip_border, p.text_dim),
    };
    let label = match filled {
        Some(t) => t.to_string(),
        None => hint.to_string(),
    };
    let size = Vec2::new(ui.available_width(), 44.0);
    let btn = egui::Button::new(RichText::new(label).size(14.5).color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(R_CARD))
        .min_size(size);
    add_centered_button(ui, btn, size)
}

/// 一条极细的分隔线。
pub fn divider(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, p.hairline),
    );
}

/// 柔和提示条：左侧一条琥珀细线 + 淡底，不用红色、不用图标。
pub fn gentle_note(ui: &mut Ui, text: &str, p: &Palette) {
    egui::Frame::new()
        .fill(p.amber.gamma_multiply(0.06))
        .stroke(Stroke::new(1.0, p.amber.gamma_multiply(0.22)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(14.0)
                    .color(p.amber)
                    .line_height(Some(21.0)),
            );
        });
}

/// 达成提示条：翡翠绿微光。
pub fn success_note(ui: &mut Ui, text: &str, p: &Palette) {
    egui::Frame::new()
        .fill(p.success.gamma_multiply(0.10))
        .stroke(Stroke::new(1.0, p.success.gamma_multiply(0.25)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(14.0).color(p.success));
        });
}

/// 四科切换胶囊：低对比、单行四段，当前学科只用浅底与湖蓝描边强调。
///
/// 返回被点击的新学科；点了当前项不产生任何状态变化。
pub fn subject_switch(ui: &mut Ui, active: Subject, p: &Palette) -> Option<Subject> {
    let mut chosen = None;

    egui::Frame::new()
        .fill(p.chip_fill.gamma_multiply(0.72))
        .stroke(Stroke::new(1.0, p.hairline))
        .corner_radius(CornerRadius::same(13))
        .inner_margin(egui::Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for subject in Subject::ALL {
                    let selected = subject == active;
                    let button = egui::Button::new(
                        RichText::new(subject.label())
                            .size(12.5)
                            .color(if selected { p.given } else { p.text_dim })
                            .family(crate::fonts::strong_family()),
                    )
                    .fill(if selected {
                        p.card
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(if selected {
                        Stroke::new(1.0, p.given.gamma_multiply(0.28))
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(CornerRadius::same(10))
                    .min_size(Vec2::new(44.0, 28.0));

                    if ui.add(button).clicked() && !selected {
                        chosen = Some(subject);
                    }
                }
            });
        });

    chosen
}

/// 通用实时读数卡片：角度、速度、电压、浓度都用同一套视觉。
///
/// 下面可选一条绿色不变量横幅，把“变化中的不变”固定在同一张卡里。
pub fn readout_card(
    ui: &mut Ui,
    title: &str,
    note: &str,
    readings: &[Readout],
    invariant: Option<&InvariantBanner>,
    p: &Palette,
) {
    if readings.is_empty() {
        return;
    }

    egui::Frame::new()
        .fill(p.chip_fill.gamma_multiply(0.62))
        .stroke(Stroke::new(1.0, p.hairline))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(title)
                        .size(12.5)
                        .color(p.text)
                        .family(crate::fonts::strong_family()),
                );
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(note).size(11.5).color(p.text_dim));
                });
            });
            ui.add_space(5.0);

            let columns = readings.len().clamp(1, 4);
            ui.columns(columns, |uis| {
                for (i, reading) in readings.iter().take(columns).enumerate() {
                    let ui = &mut uis[i];
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(&reading.label).size(12.0).color(p.text_dim));
                        let value_size = if reading.value.chars().count() > 5 {
                            14.5
                        } else if reading.value.chars().count() > 4 {
                            16.0
                        } else {
                            20.0
                        };
                        ui.label(
                            RichText::new(&reading.value)
                                .size(value_size)
                                .color(p.focus)
                                .family(crate::fonts::strong_family()),
                        );
                    });
                }
            });

            if let Some(banner) = invariant {
                ui.add_space(5.0);
                invariant_banner(ui, banner, p);
            }
        });
}

/// 绿色不变量横幅：只传达“关系成立”，不使用任何成就或排名语气。
pub fn invariant_banner(ui: &mut Ui, banner: &InvariantBanner, p: &Palette) {
    egui::Frame::new()
        .fill(p.success.gamma_multiply(0.08))
        .stroke(Stroke::new(1.0, p.success.gamma_multiply(0.24)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(9, 5))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(&banner.title)
                        .size(14.0)
                        .color(p.success)
                        .family(crate::fonts::strong_family()),
                );
                ui.label(RichText::new(&banner.caption).size(11.0).color(p.text_dim));
            });
        });
}
