//! # geolens-ui
//!
//! 纯 Rust 的界面与画板层：`egui` + `egui::Painter`，没有 WebView、没有前端框架。
//!
//! 模块分工：
//! * [`theme`] —— 低刺激极简主题（浅色 / 护眼深灰蓝两套色板）；
//! * [`fonts`] —— 中文字体装载（内置 Vivo Sans，缺资源时退回系统字体）；
//! * [`layout`] —— 720dp 断点：宽屏左右分栏 / 窄屏上下分栏；
//! * [`widgets`] —— 圆点进度、学科切换器、读数卡、柔和按钮等小控件；
//! * [`anim`] —— 阻尼弹簧、指数平滑、水波纹、光笔与微彩屑；
//! * [`app_bus`] —— MCP 统一指令队列与全状态快照；
//! * [`fluid_sim`] —— 空间哈希多相 PBF/SPH 流体；
//! * [`gpu_lab_renderer`] —— 单通道 WGSL metaball + HDR 化学画布；
//! * [`engines`] —— 多学科统一 `LabEngine` 契约、几何/化学/占位引擎；
//! * [`board`] —— 2D 几何画板（拖动、磁吸、水波纹、X 光、阻尼动效）；
//! * [`app`] —— 不认识具体学科的应用外壳（顶栏 + 布局 + 引擎委托）。
//!
//! 三条视觉铁律：不用 egui 默认灰暗外观、不做易翻车的毛玻璃、不用刺眼的纯红。

#![forbid(unsafe_code)]

pub mod anim;
pub mod app;
pub mod app_bus;
pub mod board;
pub mod engines;
pub mod fluid_sim;
pub mod fonts;
pub mod gpu_lab_renderer;
pub mod layout;
pub mod theme;
pub mod widgets;

pub use app::GeoLensApp;
pub use app_bus::{AppCommand, AppSnapshot, ChemistryCommand};
pub use engines::{ActionSpec, EngineCtx, InvariantBanner, LabEngine, Readout};
pub use layout::{Breakpoint, Split};
pub use theme::{Mode, Palette, Theme};
