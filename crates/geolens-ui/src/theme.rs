//! 低刺激极简主题。
//!
//! 两条硬规矩：
//! 1. **不用 egui 默认外观**——默认的深灰工程师界面会让人一进来就紧绷；
//! 2. **不做毛玻璃 / 模糊 / 渐变叠层**——这类效果在低端安卓 GPU 上容易糊成一片，
//!    这里的“高级感”靠留白、圆角、极细边框和克制的语义色来撑。
//!
//! 语义色只表达四种意思：已知（湖蓝）、关注/目标（珊瑚）、辅助（琥珀）、达成（翡翠）。

use egui::{
    Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Stroke, Style, TextStyle,
    Theme as EguiTheme, Visuals,
};
use geolens_core::Role;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 默认：柔暖浅灰白，长时间看不累。
    Soft,
    /// 护眼深灰蓝：夜里或强光环境下用。
    Night,
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub mode: Mode,
    /// 画布底色。
    pub canvas: Color32,
    /// 极淡点阵。
    pub grid_dot: Color32,
    /// 卡片表面。
    pub card: Color32,
    /// 1px 极细边框。
    pub hairline: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    /// 已知条件。
    pub given: Color32,
    /// 当前关注 / 目标。
    pub focus: Color32,
    /// 辅助线。
    pub aux: Color32,
    /// 达成。
    pub success: Color32,
    /// 柔和提示（琥珀）。
    pub amber: Color32,
    pub chip_fill: Color32,
    pub chip_border: Color32,
    /// 被选中 / 被按住时的浅底。
    pub chip_lifted: Color32,
}

impl Palette {
    pub const SOFT: Palette = Palette {
        mode: Mode::Soft,
        canvas: Color32::from_rgb(0xF6, 0xF2, 0xE9),
        grid_dot: Color32::from_rgb(0xE2, 0xDA, 0xCB),
        card: Color32::from_rgb(0xFB, 0xF9, 0xF4),
        hairline: Color32::from_rgb(0xE4, 0xDD, 0xD0),
        text: Color32::from_rgb(0x2D, 0x2A, 0x24),
        text_dim: Color32::from_rgb(0x76, 0x70, 0x66),
        given: Color32::from_rgb(0x2B, 0x5B, 0x84),
        focus: Color32::from_rgb(0xC8, 0x5A, 0x48),
        aux: Color32::from_rgb(0xC9, 0x7A, 0x16),
        success: Color32::from_rgb(0x2F, 0x6F, 0x4E),
        amber: Color32::from_rgb(0xB0, 0x65, 0x18),
        chip_fill: Color32::from_rgb(0xEB, 0xE6, 0xDB),
        chip_border: Color32::from_rgb(0xE4, 0xDD, 0xD0),
        chip_lifted: Color32::from_rgb(0xE4, 0xDC, 0xCE),
    };

    pub const NIGHT: Palette = Palette {
        mode: Mode::Night,
        canvas: Color32::from_rgb(0x09, 0x0C, 0x14),
        grid_dot: Color32::from_rgb(0x1B, 0x22, 0x2E),
        card: Color32::from_rgb(0x11, 0x16, 0x22),
        hairline: Color32::from_rgb(0x2A, 0x32, 0x40),
        text: Color32::from_rgb(0xEE, 0xE9, 0xDF),
        text_dim: Color32::from_rgb(0xA4, 0x9E, 0x91),
        given: Color32::from_rgb(0x7F, 0xAE, 0xD8),
        focus: Color32::from_rgb(0xE0, 0x83, 0x70),
        aux: Color32::from_rgb(0xE0, 0xA8, 0x54),
        success: Color32::from_rgb(0x63, 0xC3, 0x93),
        amber: Color32::from_rgb(0xE0, 0xA8, 0x54),
        chip_fill: Color32::from_rgb(0x19, 0x20, 0x2B),
        chip_border: Color32::from_rgb(0x30, 0x38, 0x47),
        chip_lifted: Color32::from_rgb(0x22, 0x2B, 0x38),
    };

    pub fn of(mode: Mode) -> &'static Palette {
        match mode {
            Mode::Soft => &Palette::SOFT,
            Mode::Night => &Palette::NIGHT,
        }
    }

    pub fn is_dark(&self) -> bool {
        self.mode == Mode::Night
    }

    /// 两套纸感/暗室色板之间插值，供 300ms 全局过渡使用。
    fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: Color32, b: Color32| {
            Color32::from_rgb(
                (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
                (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
                (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
            )
        };
        Self {
            mode: other.mode,
            canvas: mix(self.canvas, other.canvas),
            grid_dot: mix(self.grid_dot, other.grid_dot),
            card: mix(self.card, other.card),
            hairline: mix(self.hairline, other.hairline),
            text: mix(self.text, other.text),
            text_dim: mix(self.text_dim, other.text_dim),
            given: mix(self.given, other.given),
            focus: mix(self.focus, other.focus),
            aux: mix(self.aux, other.aux),
            success: mix(self.success, other.success),
            amber: mix(self.amber, other.amber),
            chip_fill: mix(self.chip_fill, other.chip_fill),
            chip_border: mix(self.chip_border, other.chip_border),
            chip_lifted: mix(self.chip_lifted, other.chip_lifted),
        }
    }

    /// 几何语义色。
    pub fn role(&self, role: Role) -> Color32 {
        match role {
            Role::Given => self.given,
            Role::Focus | Role::Target => self.focus,
            Role::Aux => self.aux,
            Role::Success => self.success,
            Role::Ghost => self.text_dim,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// 目标模式，顶栏开关显示这一项。
    pub mode: Mode,
    from: Palette,
    progress: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            mode: Mode::Soft,
            from: Palette::SOFT,
            progress: 1.0,
        }
    }
}

impl Theme {
    pub const fn soft() -> Self {
        Self {
            mode: Mode::Soft,
            from: Palette::SOFT,
            progress: 1.0,
        }
    }

    pub fn palette(&self) -> &'static Palette {
        Palette::of(self.mode)
    }

    fn current(&self) -> Palette {
        if self.progress >= 1.0 {
            return *self.palette();
        }
        let t = crate::anim::smoothstep(self.progress);
        self.from.lerp(*self.palette(), t)
    }

    /// 推进 300ms 过渡；返回这一帧实际使用的色板和是否仍在过渡。
    pub fn render_palette(&mut self, dt: f32) -> (Palette, bool) {
        if self.progress >= 1.0 {
            return (*self.palette(), false);
        }
        self.progress = (self.progress + dt.max(0.0) / 0.30).min(1.0);
        let active = self.progress < 1.0;
        (self.current(), active)
    }

    pub fn toggle(&mut self) {
        self.from = self.current();
        self.mode = match self.mode {
            Mode::Soft => Mode::Night,
            Mode::Night => Mode::Soft,
        };
        self.progress = 0.0;
    }

    /// 每帧调用一次即可：egui 的样式是“提交式”的，改写代价很低。
    pub fn apply(&self, ctx: &egui::Context) {
        self.apply_to(ctx, self.palette());
    }

    /// 用当前插值色板提交样式，保证文字、卡片与背景一起过渡。
    pub fn apply_to(&self, ctx: &egui::Context, p: &Palette) {
        let dark = p.is_dark();
        // 0.37 起样式按主题分别保存：先切主题，再写该主题的样式，
        // 这样系统切换深色 / 浅色时不会把我们的定制样式冲掉。
        let target = if dark {
            EguiTheme::Dark
        } else {
            EguiTheme::Light
        };
        ctx.set_theme(target);

        let mut style: Style = (*ctx.style_of(target)).clone();
        style.visuals = visuals(p);

        let mut text_styles = BTreeMap::new();
        text_styles.insert(
            TextStyle::Heading,
            FontId::new(21.0, FontFamily::Proportional),
        );
        text_styles.insert(TextStyle::Body, FontId::new(16.0, FontFamily::Proportional));
        text_styles.insert(
            TextStyle::Button,
            FontId::new(15.0, FontFamily::Proportional),
        );
        text_styles.insert(
            TextStyle::Small,
            FontId::new(13.0, FontFamily::Proportional),
        );
        text_styles.insert(
            TextStyle::Monospace,
            FontId::new(14.0, FontFamily::Monospace),
        );
        style.text_styles = text_styles;

        // 充裕留白：按钮间距、内边距都比默认大一圈。
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(16.0, 10.0);
        style.spacing.interact_size = egui::vec2(44.0, 42.0);
        style.spacing.window_margin = Margin::same(16);
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        ctx.set_style_of(target, style);
    }

    /// 卡片：米白纸面或暗室深墨蓝、16px 大圆角、1px 极细边框。
    pub fn card(&self) -> Frame {
        let p = self.palette();
        Frame::new()
            .fill(p.card)
            .stroke(Stroke::new(1.0, p.hairline))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::same(18))
    }

    /// 画布卡片：比普通卡片内边距小一点，把空间让给图形。
    pub fn board_frame(&self) -> Frame {
        let p = self.palette();
        Frame::new()
            .fill(p.canvas)
            .stroke(Stroke::new(1.0, p.hairline))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::same(0))
    }

    /// 悬浮工具条的极淡外阴影：只用 egui 的轻量阴影，不做高斯模糊或渐变叠层。
    pub fn floating_shadow(&self) -> egui::Shadow {
        let alpha = if self.palette().is_dark() { 44 } else { 16 };
        egui::Shadow {
            offset: [0, 5],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(alpha),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 暗室过渡持续三百毫秒后停止() {
        let mut theme = Theme::default();
        theme.toggle();
        let (_, active) = theme.render_palette(0.10);
        assert!(active);
        let (mut pal, active) = theme.render_palette(0.10);
        assert!(active);
        for _ in 0..4 {
            (pal, _) = theme.render_palette(0.10);
        }
        assert_eq!(pal.mode, Mode::Night);
        assert!(!theme.render_palette(0.10).1);
    }
}

fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.is_dark() {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    v.panel_fill = p.canvas;
    v.window_fill = p.card;
    v.extreme_bg_color = p.canvas;
    v.faint_bg_color = p.chip_fill;
    v.code_bg_color = p.chip_fill;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.given;
    v.warn_fg_color = p.amber;
    v.error_fg_color = p.amber; // 故意不用刺眼的红
    v.window_corner_radius = CornerRadius::same(16);
    v.menu_corner_radius = CornerRadius::same(12);
    v.window_stroke = Stroke::new(1.0, p.hairline);
    v.selection.bg_fill = p.given.gamma_multiply(0.20);
    v.selection.stroke = Stroke::new(1.0, p.given);
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);

    let corner = CornerRadius::same(12);
    v.widgets.noninteractive.corner_radius = corner;
    v.widgets.noninteractive.bg_fill = p.card;
    v.widgets.noninteractive.weak_bg_fill = p.card;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.hairline);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);

    v.widgets.inactive.corner_radius = corner;
    v.widgets.inactive.bg_fill = p.chip_fill;
    v.widgets.inactive.weak_bg_fill = p.chip_fill;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.chip_border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);

    v.widgets.hovered.corner_radius = corner;
    v.widgets.hovered.bg_fill = p.chip_lifted;
    v.widgets.hovered.weak_bg_fill = p.chip_lifted;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.given.gamma_multiply(0.55));
    v.widgets.hovered.fg_stroke = Stroke::new(1.4, p.text);

    v.widgets.active.corner_radius = corner;
    v.widgets.active.bg_fill = p.chip_lifted;
    v.widgets.active.weak_bg_fill = p.chip_lifted;
    v.widgets.active.bg_stroke = Stroke::new(1.2, p.given);
    v.widgets.active.fg_stroke = Stroke::new(1.4, p.text);

    v.widgets.open.corner_radius = corner;
    v.widgets.open.bg_fill = p.chip_lifted;
    v.widgets.open.weak_bg_fill = p.chip_lifted;
    v.widgets.open.bg_stroke = Stroke::new(1.0, p.chip_border);
    v.widgets.open.fg_stroke = Stroke::new(1.0, p.text);

    v
}

// ---------------------------------------------------------------- 文案样式

/// 正文：16px，行距松一点，避免一整块字压过来。
pub fn body(p: &Palette, text: &str) -> egui::RichText {
    egui::RichText::new(text).size(16.0).color(p.text)
}

pub fn dim(p: &Palette, text: &str) -> egui::RichText {
    egui::RichText::new(text).size(13.0).color(p.text_dim)
}

/// 卡片主标题（一步一件事，字号够大但不吼人）。
pub fn step_text(p: &Palette, text: &str) -> egui::RichText {
    egui::RichText::new(text).size(20.0).color(p.text)
}

pub fn success_text(p: &Palette, text: &str) -> egui::RichText {
    egui::RichText::new(text).size(15.0).color(p.success)
}

pub fn amber_text(p: &Palette, text: &str) -> egui::RichText {
    egui::RichText::new(text).size(15.0).color(p.amber)
}
