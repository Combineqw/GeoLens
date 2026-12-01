//! # geolens-core
//!
//! GeoLens 的**纯计算内核**：不依赖 egui、不碰任何窗口系统，
//! 因此可以单独跑测试、单独在 CI 里验证课程内容。
//!
//! 分层：
//! * [`geom`] 点 / 向量 / 线段 / 角度 / 包围盒；
//! * [`figure`] 可渲染图元与语义角色（已知 / 关注 / 辅助 / 骨架）；
//! * [`model`] 微关卡数据模型 + 内容自检 `MicroLevel::validate`；
//! * [`state`] 微关卡状态机（零计时、零惩罚、随时可求助）；
//! * [`progress`] 本地进度记录（单 JSON 文件、原子写入）；
//! * [`curriculum`] 课程骨架与样例关；
//! * [`subject`] 四门学科身份（几何 / 函数 / 物理 / 化学）。
//!
//! 设计上刻意**不提供**的 API：倒计时、生命值、连续打卡、排行榜。
//! 想要加这些功能的人，得先改这个文件里的注释——这是一种有意的摩擦。

#![forbid(unsafe_code)]

pub mod curriculum;
pub mod figure;
pub mod geom;
pub mod model;
pub mod progress;
pub mod state;
pub mod subject;

pub use curriculum::{
    advanced_units, basic_units, first_level, level_by_id, pigfoot_level, sample_level, UnitSpec,
    UnitStatus,
};
pub use figure::{Figure, Role, Shape, ShapeId, Xform};
pub use geom::Pt;
pub use model::{ArcDep, Condition, DragBinding, MicroLevel, PtRef, Step, StepKind, Variant, BRIEF_LIMIT};
pub use progress::{LevelRecord, Progress, ProgressStore};
pub use state::{DragOutcome, Feedback, Session, Submit};
pub use subject::Subject;

/// 一句话说明是否合格（≤ [`BRIEF_LIMIT`] 字）。
pub fn brief_ok(text: &str) -> bool {
    model::is_brief(text)
}
