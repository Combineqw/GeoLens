//! 多学科交互仿真引擎的统一契约。
//!
//! 这一层刻意放在 `geolens-ui`：`LabEngine` 的渲染方法需要 `egui::Ui`，
//! 而 `geolens-core` 必须保持零 UI 依赖、可单独测试。学科身份 [`Subject`]
//! 仍由 `geolens-core` 提供，避免配置与界面使用两套枚举。
//!
//! 隔离规则：
//! * 应用外壳只认识 `Box<dyn LabEngine>`，不认识任何具体引擎；
//! * 画板、右侧内容、读数、不变量、按钮动作全部由引擎自己负责；
//! * 新引擎只需新增一个文件，并在本文件底部的注册宏里加一行。
//!
//! 几何引擎仍复用原有 `Session` 与 `Board`，因此这次重构不会重写求解器，
//! 也不会改变已经调好的动效时序。

use std::path::PathBuf;

use egui::{Context, Ui};

use crate::app_bus::{AppCommand, EngineSnapshot, ReactionRecord, ThoughtPrompt};
use crate::layout::Breakpoint;
use crate::theme::Palette;

pub use geolens_core::Subject;

/// 一条实时读数。值已经格式化好，通用 UI 不假设它是角度、速度还是浓度。
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Readout {
    pub label: String,
    pub value: String,
}

impl Readout {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }
}

/// 绿色不变量横幅：标题写恒等关系，说明写当前实测值。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvariantBanner {
    pub title: String,
    pub caption: String,
}

impl InvariantBanner {
    pub fn new(title: impl Into<String>, caption: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            caption: caption.into(),
        }
    }
}

/// 按钮视觉层级。应用外壳与引擎内部都按同一套语义渲染。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    Soft,
    Help,
    Primary,
    /// 顶栏胶囊（如几何的 X 光），带激活态。
    Header,
}

/// 一个可分发动作。`id` 由引擎自己定义，外壳不需要维护全局动作枚举。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionSpec {
    pub id: &'static str,
    pub label: String,
    pub kind: ActionKind,
    pub enabled: bool,
    pub active: bool,
}

impl ActionSpec {
    pub fn new(
        id: &'static str,
        label: impl Into<String>,
        kind: ActionKind,
        enabled: bool,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            kind,
            enabled,
            active: false,
        }
    }

    pub fn soft(id: &'static str, label: impl Into<String>, enabled: bool) -> Self {
        Self::new(id, label, ActionKind::Soft, enabled)
    }

    pub fn help(id: &'static str, label: impl Into<String>, enabled: bool) -> Self {
        Self::new(id, label, ActionKind::Help, enabled)
    }

    pub fn primary(id: &'static str, label: impl Into<String>, enabled: bool) -> Self {
        Self::new(id, label, ActionKind::Primary, enabled)
    }

    pub fn header(id: &'static str, label: impl Into<String>, active: bool) -> Self {
        let mut action = Self::new(id, label, ActionKind::Header, true);
        action.active = active;
        action
    }
}

/// 动作分发结果。外壳据此决定是否重绘；具体状态仍留在引擎内部。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EngineOutcome {
    pub changed: bool,
    pub needs_repaint: bool,
}

impl EngineOutcome {
    pub const IGNORED: Self = Self {
        changed: false,
        needs_repaint: false,
    };

    pub const CHANGED: Self = Self {
        changed: true,
        needs_repaint: true,
    };

    pub fn changed(changed: bool) -> Self {
        Self {
            changed,
            needs_repaint: changed,
        }
    }
}

/// 渲染引擎时由外壳注入的跨学科环境。
#[derive(Clone, Copy)]
pub struct EngineCtx<'a> {
    pub pal: &'a Palette,
    pub bp: Breakpoint,
    pub quiet: bool,
    /// 暗室目标态：化学 WGSL 曝光倍率会从 1.0x 提到 1.8x。
    pub darkroom: bool,
}

/// 多学科仿真引擎的统一接口。
///
/// 几何现有动画在 `Board::show` 内部自行推进，`update` 仍每帧调用，
/// 负责引擎级状态（如彩屑生命周期）；物理 / 化学可以在这里积分仿真。
pub trait LabEngine {
    fn subject(&self) -> Subject;

    /// 顶栏标题旁的短说明，例如“平行线 · 第 3 / 3 关”。
    fn header_caption(&self) -> String;

    /// 每帧推进一次。返回 `true` 表示引擎仍有未收敛动画，需要下一帧。
    fn update(&mut self, _dt: f32) -> bool {
        false
    }

    /// 画板渲染（输入、拖动、动画、绘制都由引擎自理）。
    fn render_board(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>);

    /// 右侧单卡渲染（内容、反馈、底部动作都在这里）。
    fn render_panel(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>);

    /// 实时读数；几何返回四个角，物理可返回速度 / 电压，化学可返回浓度。
    fn live_readouts(&self) -> Vec<Readout>;

    /// 绿色不变量横幅；没有不变量时返回 `None`。
    fn invariant_banner(&self) -> Option<InvariantBanner>;

    /// 右侧主操作区的动作列表（提示 / 演示 / 下一步等）。
    fn actions(&self) -> Vec<ActionSpec> {
        Vec::new()
    }

    /// 顶栏引擎专属工具（几何的 X 光；其他学科可返回空格 / 求解器等）。
    fn header_actions(&self) -> Vec<ActionSpec> {
        Vec::new()
    }

    /// 统一动作分发。未知 id 必须安全地返回 [`EngineOutcome::IGNORED`]。
    fn dispatch(&mut self, _action: &str) -> EngineOutcome {
        EngineOutcome::IGNORED
    }

    /// 处理统一指令总线派发过来的命令；返回状态是否改变。
    fn handle_command(&mut self, _command: &AppCommand) -> bool {
        false
    }

    /// 引擎 UI 在渲染期间产生的命令，交给主 App 在下一帧入队。
    fn drain_commands(&mut self) -> Vec<AppCommand> {
        Vec::new()
    }

    /// 当前引擎的可读快照，供 MCP 一键导出。
    fn snapshot(&self) -> EngineSnapshot;

    /// 近期反应记录；只有化学等反应型引擎需要覆盖。
    fn recent_reactions(&self) -> Vec<ReactionRecord> {
        Vec::new()
    }

    /// 当前思考提示卡；只有化学等反应型引擎需要覆盖。
    fn thought_prompt(&self) -> Option<ThoughtPrompt> {
        None
    }

    /// 卡片之外的覆盖层（几何通关彩屑）。默认不画任何东西。
    fn overlay(&mut self, _ctx: &Context, _pal: &Palette, _quiet: bool) {}

    /// 重置到初始状态；切换学科时不清空，供以后做“回到起点”。
    fn reset(&mut self) {}

    // ---------------------------------------------------------------- 开发自检
    // 默认空实现，让外壳不需要知道具体引擎类型，也不破坏“只加一行注册”的规则。

    fn preview_level(&mut self, _id: &str) -> bool {
        false
    }

    fn preview_drag(&mut self, _to: (f32, f32)) -> bool {
        false
    }

    fn preview_variant(&mut self) {}

    fn jump_to_step(&mut self, _n: usize) {}

    fn jump_to_finish(&mut self) {}
}

/// “新增引擎只改一行”的注册表。
///
/// 每个条目声明一个模块与一个工厂函数；模块声明由宏自动生成。
/// 工厂统一接收 `Option<PathBuf>`，需要持久化的引擎自己取用。
/// 以后加入物理光学，只需新增 `physics_optics.rs`，并在下面加：
/// `physics_optics: physics_optics::build,`
macro_rules! register_engines {
    ($( $module:ident : $factory:path ),* $(,)?) => {
        $( mod $module; )*

        /// 创建内置引擎。切换学科时这些实例会保留各自状态。
        pub fn builtins(data_dir: Option<PathBuf>) -> Vec<Box<dyn LabEngine>> {
            vec![$( Box::new($factory(data_dir.clone())) ),*]
        }
    };
}

// 三科占位引擎共用同一份实现；注册表只负责给它们不同的学科身份。
mod placeholder;

register_engines! {
    geometry: geometry::build,
    algebra: algebra::build,
    physics: physics::build,
    chemistry: chemistry::build,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 注册表包含四科且不重复() {
        let engines = builtins(None);
        assert_eq!(engines.len(), Subject::ALL.len());
        for subject in Subject::ALL {
            assert_eq!(
                engines.iter().filter(|e| e.subject() == subject).count(),
                1,
                "{} 应恰好注册一次",
                subject.label()
            );
        }
    }

    #[test]
    fn 占位引擎动作可分发() {
        let mut engine = placeholder::PlaceholderEngine::new(Subject::Physics);
        assert!(engine.dispatch("unknown").changed == false);
        assert!(engine.dispatch("reset").changed);
    }
}
