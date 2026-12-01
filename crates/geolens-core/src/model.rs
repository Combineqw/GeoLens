//! 微关卡的数据模型：一步一件事，一步一两句短句。
//!
//! 设计约束（会被 `MicroLevel::validate` 强制检查，不合规的关卡进不了产品）：
//! * 每步文案 ≤ [`BRIEF_LIMIT`] 字（1~2 句短句）；
//! * 每关 3~5 步，顶部圆点数量肉眼可见；
//! * 每个知识点以 `Explore`（只玩不考）开头，且第一屏不出现任何公式；
//! * 拼图推导只给 2~3 张卡片，永远不需要在空白框里从零写证明。

use crate::figure::{Figure, PointSlot, ShapeId, Xform};
use crate::geom::{Pt, Seg};

/// 单步说明的字数上限（中文字符数）。
pub const BRIEF_LIMIT: usize = 35;

pub fn is_brief(text: &str) -> bool {
    text.chars().count() <= BRIEF_LIMIT
}

/// 图文联动的“条件标签”：点一下，图里对应的线就柔和发光。
#[derive(Clone, Debug)]
pub struct Condition {
    pub label: String,
    pub shapes: Vec<ShapeId>,
}

impl Condition {
    pub fn new(label: impl Into<String>, shapes: impl Into<Vec<ShapeId>>) -> Self {
        Self {
            label: label.into(),
            shapes: shapes.into(),
        }
    }
}

/// 拖动绑定：把“移动一个顶点”翻译成“哪些图形跟着动、被什么约束”。
///
/// 内核只做两件事：**沿线段投影** + **磁吸到关键点**。
/// 这已经覆盖了初中几何里绝大多数「拖动看变化」的场景，
/// 比引入完整约束求解器便宜得多，也永远不会让图形“散架”。
#[derive(Clone, Debug)]
pub struct DragBinding {
    /// 被拖的句柄（`Shape::Dot { draggable: true }`）。
    pub handle: ShapeId,
    /// 只能沿这条线段滑动（投影约束）；`None` 表示二维自由拖动。
    pub on: Option<ShapeId>,
    /// 跟它一起动的点（线段另一端、角的顶点等）。
    pub follows: Vec<(ShapeId, PointSlot)>,
    /// 磁吸目标：靠近时轻轻吸住并触发水波纹。
    pub magnets: Vec<ShapeId>,
    /// 固定的拖动导轨：句柄只能沿这条线段滑动。
    ///
    /// 和 `on` 的区别：`on` 指的是**图上的**某条线段（跟着图形动），
    /// `track` 是纯约束（不在图里画线，但画板会给它描一条极淡的虚影，
    /// 让人看得见"这个点能往哪儿拖"）。
    pub track: Option<Seg>,
    /// 活动范围（左下、右上）。点被夹在这个矩形里，图形不会被拖散架。
    ///
    /// 对「拐点」这类题目尤其重要：E 一旦跑出两条平行线之间，
    /// 结论就从 ∠B + ∠D = ∠E 变成三百六十度那一套，直觉就断了。
    pub clamp: Option<(Pt, Pt)>,
}

impl DragBinding {
    pub fn handle_on_segment(handle: ShapeId, on: ShapeId) -> Self {
        Self {
            handle,
            on: Some(on),
            follows: Vec::new(),
            magnets: Vec::new(),
            clamp: None,
            track: None,
        }
    }

    /// 沿一条固定导轨滑动（导轨不必是图里的图形）。
    pub fn on_track(handle: ShapeId, from: impl Into<Pt>, to: impl Into<Pt>) -> Self {
        Self {
            handle,
            on: None,
            follows: Vec::new(),
            magnets: Vec::new(),
            clamp: None,
            track: Some(Seg::new(from.into(), to.into())),
        }
    }

    /// 二维自由拖动（但仍然被夹在给定范围内）。
    pub fn free(handle: ShapeId, min: impl Into<Pt>, max: impl Into<Pt>) -> Self {
        Self {
            handle,
            on: None,
            follows: Vec::new(),
            magnets: Vec::new(),
            clamp: Some((min.into(), max.into())),
            track: None,
        }
    }

    pub fn clamp_to(mut self, min: impl Into<Pt>, max: impl Into<Pt>) -> Self {
        self.clamp = Some((min.into(), max.into()));
        self
    }

    pub fn follows(mut self, id: ShapeId, slot: PointSlot) -> Self {
        self.follows.push((id, slot));
        self
    }

    pub fn magnets(mut self, ids: impl IntoIterator<Item = ShapeId>) -> Self {
        self.magnets.extend(ids);
        self
    }
}

/// 图形上的一个具名位置，供「随动重算」引用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PtRef {
    pub shape: ShapeId,
    pub slot: PointSlot,
}

impl PtRef {
    pub const fn new(shape: ShapeId, slot: PointSlot) -> Self {
        Self { shape, slot }
    }

    pub const fn at(shape: ShapeId) -> Self {
        Self::new(shape, PointSlot::At)
    }
}

/// 角标记的“随动重算”规则。
///
/// 拖动顶点后，静态写死的起止角必然对不上真实几何（这是很多几何 App 的通病，
/// 拖两下就露出假图）。这里把「角由哪三个点决定」声明出来，
/// 每次拖动后按真实坐标重算，保证图上看到的角永远是真的。
#[derive(Clone, Debug)]
pub struct ArcDep {
    pub arc: ShapeId,
    pub vertex: PtRef,
    /// 决定起始角的那条边。
    pub arm_from: PtRef,
    /// 决定终止角的那条边。
    pub arm_to: PtRef,
}

impl ArcDep {
    pub fn new(arc: ShapeId, vertex: PtRef, arm_from: PtRef, arm_to: PtRef) -> Self {
        Self {
            arc,
            vertex,
            arm_from,
            arm_to,
        }
    }
}

/// 单个微步骤。
#[derive(Clone, Debug)]
pub struct Step {
    /// 1~2 句短句，≤ 35 字。
    pub text: String,
    /// 可点的条件短句，点击后图里对应的线发光（图文联动）。
    pub conditions: Vec<Condition>,
    /// 这一步要**藏起来**的图形（比如把整体的 ∠E 收起来，
    /// 换成被辅助线劈开的两半，避免一堆弧线叠在同一处）。
    pub hidden: Vec<ShapeId>,
    pub kind: StepKind,
}

impl Step {
    pub fn new(text: impl Into<String>, kind: StepKind) -> Self {
        Self {
            text: text.into(),
            conditions: Vec::new(),
            hidden: Vec::new(),
            kind,
        }
    }

    pub fn hiding(mut self, ids: impl IntoIterator<Item = ShapeId>) -> Self {
        self.hidden.extend(ids);
        self
    }

    pub fn with_conditions(mut self, conds: Vec<Condition>) -> Self {
        self.conditions = conds;
        self
    }

    /// 当前步需要高亮的所有图形。
    pub fn highlighted(&self) -> Vec<ShapeId> {
        let mut ids = Vec::new();
        for c in &self.conditions {
            ids.extend_from_slice(&c.shapes);
        }
        match &self.kind {
            StepKind::Explore { draggable, watch } => {
                ids.extend(draggable.iter().copied());
                ids.extend(watch.iter().copied());
            }
            StepKind::Reveal { grow } => ids.extend(grow.iter().copied()),
            StepKind::Puzzle { .. } | StepKind::Choice { .. } => {}
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// 这一步是否只需要“看一看”（不需要作答，不会卡住人）。
    pub fn is_exploratory(&self) -> bool {
        matches!(self.kind, StepKind::Explore { .. } | StepKind::Reveal { .. })
    }
}

#[derive(Clone, Debug)]
pub enum StepKind {
    /// Step 0：只玩不考。拖动句柄看变化，先建立直觉与掌控感。
    Explore {
        draggable: Vec<ShapeId>,
        /// 随拖动而变化、值得盯住的对象（比如两个同步变化的角）。
        watch: Vec<ShapeId>,
    },
    /// 一键让辅助线 / 标记生长出来，只演示，不提问。
    Reveal { grow: Vec<ShapeId> },
    /// 拼图式推导：点卡片填空，代替从零写证明。
    Puzzle {
        /// 槽位提示文案（如「因为……」），长度决定槽位数。
        slots: Vec<String>,
        /// 可点的卡片。
        chips: Vec<String>,
        /// 每个槽位对应的正确卡片下标。
        answer: Vec<usize>,
    },
    /// 单选题（3 选 1 以内），选错只给柔和提示。
    Choice { options: Vec<String>, correct: usize },
}

/// 温和版「举一反三」：只改一个要素，并明确告诉学生“变的是什么”。
#[derive(Clone, Debug)]
pub struct Variant {
    /// 如「把图形转 30°」
    pub caption: String,
    /// 如「只变了摆放角度，核心做法完全一样」
    pub note: String,
    pub xform: Xform,
}

impl Variant {
    pub fn rotate(about: impl Into<crate::geom::Pt>, deg: f32, caption: impl Into<String>, note: impl Into<String>) -> Self {
        Self {
            caption: caption.into(),
            note: note.into(),
            xform: Xform::Rotate {
                about: about.into(),
                deg,
            },
        }
    }
}

/// 一个 2~3 分钟就能走完的微关卡。
#[derive(Clone, Debug)]
pub struct MicroLevel {
    pub id: String,
    /// 所属单元（用于进度归档与课程树）。
    pub unit: String,
    pub title: String,
    /// 一句话说明，≤ 35 字。
    pub one_liner: String,
    pub figure: Figure,
    pub steps: Vec<Step>,
    /// 求助台阶：1~3 条，越往后越具体；永不计分、永不记录“羞耻”。
    pub hints: Vec<String>,
    pub bindings: Vec<DragBinding>,
    /// 角标记的随动规则（拖动后重算真实角度）。
    pub arcs: Vec<ArcDep>,
    pub variant: Option<Variant>,
}

impl MicroLevel {
    pub fn binding_for(&self, handle: ShapeId) -> Option<&DragBinding> {
        self.bindings.iter().find(|b| b.handle == handle)
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    /// 内容自检。返回空 Vec 表示这一关可以进产品。
    pub fn validate(&self) -> Vec<String> {
        let mut issues = Vec::new();

        for (field, value) in [
            ("id", &self.id),
            ("unit", &self.unit),
            ("title", &self.title),
            ("one_liner", &self.one_liner),
        ] {
            if value.trim().is_empty() {
                issues.push(format!("{field} 不能为空"));
            }
        }
        if !is_brief(&self.one_liner) {
            issues.push(format!(
                "one_liner 超过 {} 字：{}",
                BRIEF_LIMIT, self.one_liner
            ));
        }

        if !(3..=5).contains(&self.steps.len()) {
            issues.push(format!("步骤数应为 3~5，当前 {}", self.steps.len()));
        }
        if !matches!(self.steps.first().map(|s| &s.kind), Some(StepKind::Explore { .. })) {
            issues.push("第一步必须是 Explore（只玩不考）".into());
        }
        if self.hints.is_empty() || self.hints.len() > 3 {
            issues.push(format!("提示应为 1~3 条，当前 {}", self.hints.len()));
        }
        for h in &self.hints {
            if h.chars().count() > 40 {
                issues.push(format!("提示过长：{h}"));
            }
        }

        for (i, step) in self.steps.iter().enumerate() {
            let at = format!("第 {} 步", i + 1);
            if step.text.trim().is_empty() {
                issues.push(format!("{at} 文案为空"));
            }
            if !is_brief(&step.text) {
                issues.push(format!(
                    "{at} 文案超过 {} 字（{} 字）：{}",
                    BRIEF_LIMIT,
                    step.text.chars().count(),
                    step.text
                ));
            }
            for id in &step.hidden {
                if !self.figure.contains(*id) {
                    issues.push(format!("{at} 要藏起来的图形 {id} 不存在"));
                }
            }
            for c in &step.conditions {
                for id in &c.shapes {
                    if !self.figure.contains(*id) {
                        issues.push(format!("{at} 条件「{}」引用了不存在的图形 {id}", c.label));
                    }
                }
            }
            match &step.kind {
                StepKind::Explore { draggable, watch } => {
                    if draggable.is_empty() {
                        issues.push(format!("{at} Explore 没有可拖动的顶点"));
                    }
                    for id in draggable.iter().chain(watch.iter()) {
                        if !self.figure.contains(*id) {
                            issues.push(format!("{at} 引用了不存在的图形 {id}"));
                        }
                    }
                    for id in draggable {
                        if !self
                            .figure
                            .get(*id)
                            .map(|s| s.is_draggable())
                            .unwrap_or(false)
                        {
                            issues.push(format!("{at} 图形 {id} 不是可拖动句柄"));
                        }
                    }
                }
                StepKind::Reveal { grow } => {
                    if grow.is_empty() {
                        issues.push(format!("{at} Reveal 没有可生长的对象"));
                    }
                    for id in grow {
                        if !self.figure.contains(*id) {
                            issues.push(format!("{at} 引用了不存在的图形 {id}"));
                        }
                    }
                }
                StepKind::Puzzle { slots, chips, answer } => {
                    if !(2..=3).contains(&chips.len()) {
                        issues.push(format!("{at} 拼图卡片应为 2~3 张，当前 {}", chips.len()));
                    }
                    if slots.is_empty() {
                        issues.push(format!("{at} 拼图没有槽位"));
                    }
                    if answer.len() != slots.len() {
                        issues.push(format!("{at} 答案数与槽位数不一致"));
                    }
                    let mut seen = vec![false; chips.len()];
                    for a in answer {
                        if *a >= chips.len() {
                            issues.push(format!("{at} 答案下标越界：{a}"));
                        } else if std::mem::replace(&mut seen[*a], true) {
                            issues.push(format!("{at} 卡片 {a} 被重复使用"));
                        }
                    }
                }
                StepKind::Choice { options, correct } => {
                    if !(2..=3).contains(&options.len()) {
                        issues.push(format!("{at} 选项应为 2~3 个，当前 {}", options.len()));
                    }
                    if *correct >= options.len() {
                        issues.push(format!("{at} 正确项下标越界"));
                    }
                }
            }
        }

        for b in &self.bindings {
            if !self
                .figure
                .get(b.handle)
                .map(|s| s.is_draggable())
                .unwrap_or(false)
            {
                issues.push(format!("拖动绑定的句柄 {} 不存在或不可拖", b.handle));
            }
            if let Some(on) = b.on {
                if !self.figure.contains(on) {
                    issues.push(format!("拖动约束引用了不存在的图形 {on}"));
                }
            }
            for (id, _) in &b.follows {
                if !self.figure.contains(*id) {
                    issues.push(format!("随动图形 {id} 不存在"));
                }
            }
        }

        for dep in &self.arcs {
            if !matches!(self.figure.get(dep.arc), Some(crate::figure::Shape::Arc { .. })) {
                issues.push(format!("随动规则里的 {} 不是角标记", dep.arc));
            }
            for r in [dep.vertex, dep.arm_from, dep.arm_to] {
                if !self.figure.contains(r.shape) {
                    issues.push(format!("角标记 {} 引用了不存在的图形 {}", dep.arc, r.shape));
                }
            }
        }

        issues
    }
}
