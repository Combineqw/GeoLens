//! 低刺激极简主题。
//!
//! 两条硬规矩：
//! 1. **不用 egui 默认外观**——默认的深灰工程师界面会让人一进来就紧绷；
//! 2. **不做毛玻璃 / 模糊 / 渐变叠层**——这类效果在低端安卓 GPU 上容易糊成一片，
//!    这里的“高级感”靠留白、圆角、极细边框和克制的语义色来撑。
//!
//! 语义色只表达四种意思：已知（湖蓝）、关注/目标（珊瑚）、辅助（琥珀）、达成（翡翠）。

use egui::{
    Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Stroke, Style, TextStyle, Theme as EguiTheme,
    Visuals,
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

#[derive(Clone, Copy)]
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
        canvas: Color32::from_rgb(0xF8, 0xFA, 0xFC),
        grid_dot: Color32::from_rgb(0xE5, 0xE9, 0xF0),
        card: Color32::from_rgb(0xFF, 0xFF, 0xFF),
        hairline: Color32::from_rgb(0xE2, 0xE8, 0xF0),
        text: Color32::from_rgb(0x1E, 0x2A, 0x38),
        text_dim: Color32::from_rgb(0x64, 0x74, 0x8B),
        given: Color32::from_rgb(0x2B, 0x6C, 0xB0),
        focus: Color32::from_rgb(0xD6, 0x5A, 0x4F),
        aux: Color32::from_rgb(0xD9, 0x77, 0x06),
        success: Color32::from_rgb(0x0F, 0x9D, 0x76),
        amber: Color32::from_rgb(0xB4, 0x53, 0x09),
        chip_fill: Color32::from_rgb(0xF3, 0xF6, 0xFA),
        chip_border: Color32::from_rgb(0xE2, 0xE8, 0xF0),
        chip_lifted: Color32::from_rgb(0xE8, 0xF0, 0xFA),
    };

    pub const NIGHT: Palette = Palette {
        mode: Mode::Night,
        canvas: Color32::from_rgb(0x11, 0x17, 0x1F),
        grid_dot: Color32::from_rgb(0x22, 0x2A, 0x35),
        card: Color32::from_rgb(0x1A, 0x21, 0x2B),
        hairline: Color32::from_rgb(0x2C, 0x35, 0x44),
        text: Color32::from_rgb(0xE6, 0xED, 0xF5),
        text_dim: Color32::from_rgb(0x93, 0xA1, 0xB4),
        given: Color32::from_rgb(0x8C, 0xBC, 0xEC),
        focus: Color32::from_rgb(0xE8, 0x90, 0x7F),
        aux: Color32::from_rgb(0xE0, 0xA8, 0x54),
        success: Color32::from_rgb(0x4F, 0xC3, 0xA1),
        amber: Color32::from_rgb(0xE0, 0xA8, 0x54),
        chip_fill: Color32::from_rgb(0x21, 0x2A, 0x36),
        chip_border: Color32::from_rgb(0x2F, 0x3A, 0x4A),
        chip_lifted: Color32::from_rgb(0x27, 0x33, 0x42),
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
    pub mode: Mode,
}

impl Default for Theme {
    fn default() -> Self {
        Self { mode: Mode::Soft }
    }
}

impl Theme {
    pub const fn soft() -> Self {
        Self { mode: Mode::Soft }
    }

    pub fn palette(&self) -> &'static Palette {
        Palette::of(self.mode)
    }

    pub fn toggle(&mut self) {
        self.mode = match self.mode {
            Mode::Soft => Mode::Night,
            Mode::Night => Mode::Soft,
        };
    }

    /// 每帧调用一次即可：egui 的样式是“提交式”的，改写代价很低。
    pub fn apply(&self, ctx: &egui::Context) {
        let p = self.palette();
        let dark = p.is_dark();
        // 0.37 起样式按主题分别保存：先切主题，再写该主题的样式，
        // 这样系统切换深色 / 浅色时不会把我们的定制样式冲掉。
        let target = if dark { EguiTheme::Dark } else { EguiTheme::Light };
        ctx.set_theme(target);

        let mut style: Style = (*ctx.style_of(target)).clone();
        style.visuals = visuals(p);

        let mut text_styles = BTreeMap::new();
        text_styles.insert(TextStyle::Heading, FontId::new(21.0, FontFamily::Proportional));
        text_styles.insert(TextStyle::Body, FontId::new(16.0, FontFamily::Proportional));
        text_styles.insert(TextStyle::Button, FontId::new(15.0, FontFamily::Proportional));
        text_styles.insert(TextStyle::Small, FontId::new(13.0, FontFamily::Proportional));
        text_styles.insert(TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace));
        style.text_styles = text_styles;

        // 充裕留白：按钮间距、内边距都比默认大一圈。
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(16.0, 10.0);
        style.spacing.interact_size = egui::vec2(44.0, 42.0);
        style.spacing.window_margin = Margin::same(16);
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        ctx.set_style_of(target, style);
    }

    /// 卡片：纯白（或深灰蓝）、16px 大圆角、1px 极细边框。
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
