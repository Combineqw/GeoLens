//! # geolens-ui
//!
//! 纯 Rust 的界面与画板层：`egui` + `egui::Painter`，没有 WebView、没有前端框架。
//!
//! 模块分工：
//! * [`theme`] —— 低刺激极简主题（浅色 / 护眼深灰蓝两套色板）；
//! * [`fonts`] —— 中文字体装载（内置 Noto Sans SC，缺资源时退回系统字体）；
//! * [`layout`] —— 720dp 断点：宽屏左右分栏 / 窄屏上下分栏；
//! * [`widgets`] —— 圆点进度、柔和按钮、拼图块等小控件；
//! * [`board`] —— 2D 几何画板（拖动、磁吸、水波纹、X 光、阻尼动效）；
//! * [`app`] —— 应用外壳（顶栏 + 单步卡片）。
//!
//! 三条视觉铁律：不用 egui 默认灰暗外观、不做易翻车的毛玻璃、不用刺眼的纯红。

#![forbid(unsafe_code)]

pub mod app;
pub mod board;
pub mod fonts;
pub mod layout;
pub mod theme;
pub mod widgets;

pub use app::GeoLensApp;
pub use layout::{Breakpoint, Split};
pub use theme::{Mode, Palette, Theme};
