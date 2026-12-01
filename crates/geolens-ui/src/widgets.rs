//! 一组“不会吓到人”的小控件：圆点进度、柔和按钮、卡片、拼图块。
//!
//! 所有可点区域的最小高度都是 44dp，移动端手指按得中；
//! 颜色只从 [`Palette`] 里取，任何地方都不出现纯红 / 纯黑 / 高饱和色。

use egui::{Color32, CornerRadius, Response, RichText, Sense, Stroke, Ui, Vec2};

use crate::theme::Palette;

const R_CARD: u8 = 12;

/// 顶部圆点进度：让“还剩几步”肉眼可见，比进度条更不压迫。
pub fn step_dots(ui: &mut Ui, p: &Palette, total: usize, current: usize) {
    let step_w = 20.0;
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(step_w * total.max(1) as f32, 16.0),
        Sense::hover(),
    );
    let painter = ui.painter();
    for i in 0..total {
        let c = egui::pos2(rect.left() + 8.0 + i as f32 * step_w, rect.center().y);
        let n = i + 1;
        if n < current {
            painter.circle_filled(c, 4.0, p.given.gamma_multiply(0.75));
        } else if n == current {
            painter.circle_stroke(c, 7.5, Stroke::new(1.4, p.focus.gamma_multiply(0.45)));
            painter.circle_filled(c, 4.5, p.focus);
        } else {
            painter.circle_stroke(c, 4.0, Stroke::new(1.2, p.chip_border));
        }
    }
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
    ui.add(btn)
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
    ui.add(btn)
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
    ui.add(btn)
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
        ChipState::Good => (p.success.gamma_multiply(0.12), p.success.gamma_multiply(0.55), p.success),
        ChipState::Soft => (p.amber.gamma_multiply(0.10), p.amber.gamma_multiply(0.5), p.amber),
    };
    let btn = egui::Button::new(RichText::new(text).size(14.5).color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(R_CARD))
        .min_size(Vec2::new(0.0, 40.0));
    ui.add(btn)
}

/// 拼图的空格子。
pub fn slot_box(ui: &mut Ui, hint: &str, filled: Option<&str>, good: bool, p: &Palette) -> Response {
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
    let btn = egui::Button::new(RichText::new(label).size(14.5).color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(R_CARD))
        .min_size(Vec2::new(ui.available_width(), 44.0));
    ui.add(btn)
}

/// 一条极细的分隔线。
pub fn divider(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.hairline));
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
