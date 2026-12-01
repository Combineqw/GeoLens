//! 微关卡状态机。
//!
//! 三条铁律写进类型里：
//! 1. **没有计时器**——本模块不存在任何 `Instant` / 倒计时字段；
//! 2. **没有惩罚**——选错只产生 [`Feedback::Gentle`]，它在 UI 里是琥珀色，
//!    不是红色叉号，也不会减少任何分数；
//! 3. **求助不掉价**——[`Session::hint`] 可以无限次点，只记录“用过提示”，
//!    用来决定下次给不给更具体的那一条，绝不进入任何排行榜。

use std::sync::Arc;

use crate::figure::{Figure, PointSlot, Shape, ShapeId};
use crate::geom::{Pt, Seg};
use crate::model::{MicroLevel, PtRef, Step, StepKind};

/// 反馈的三种温度：无 / 琥珀（柔和提示）/ 翡翠（达成）。
#[derive(Clone, Debug, PartialEq)]
pub enum Feedback {
    None,
    Gentle { text: String, shapes: Vec<ShapeId> },
    Success,
}

impl Feedback {
    pub fn is_gentle(&self) -> bool {
        matches!(self, Feedback::Gentle { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Submit {
    /// 还没填完，什么都不说。
    Idle,
    Correct,
    /// 填错了，但只给柔和提示。
    Gentle,
}

/// 一次拖动的结果，UI 用它来放水波纹 / 磁吸音效（这里只有视觉）。
#[derive(Clone, Copy, Debug)]
pub struct DragOutcome {
    pub pos: Pt,
    /// 吸到了哪个关键点。
    pub snapped: Option<ShapeId>,
    /// 吸附强度 0..1，用于水波纹的透明度。
    pub pull: f32,
}

/// 柔和提示的文案池。轮换使用，避免同一句反复出现带来的挫败感。
const GENTLE_TEXTS: [&str; 3] = [
    "这个方向有点绕，我们换个角度看看",
    "离答案挺近了，再看一眼图",
    "没关系，慢慢来，图里就藏着线索",
];

pub struct Session {
    pub level: Arc<MicroLevel>,
    /// 当前实际图形（含拖动改动与微变式变换）。
    pub fig: Figure,
    pub cursor: usize,
    /// 每个槽位放了哪张卡片。
    pub placements: Vec<Option<usize>>,
    /// 手上拿着的卡片。
    pub armed: Option<usize>,
    pub feedback: Feedback,
    /// 已点到第几级提示（0 = 还没求助）。
    pub hint_level: u8,
    /// 是否点了「直接演示一遍」。
    pub demo: bool,
    /// X 光极简模式。
    pub xray: bool,
    /// 当前被点亮的条件标签下标（图文联动）。
    pub pinned: Option<usize>,
    pub finished: bool,
    pub variant_on: bool,
    /// 玩过多少下（只用于“这一关确实动过手”的统计，不上屏）。
    pub drag_count: u32,
    /// 错了几次（只进本地日志，不上屏、不扣分）。
    pub gentle_count: u16,
}

impl Session {
    pub fn new(level: Arc<MicroLevel>) -> Self {
        let placements = match &level.steps[0].kind {
            StepKind::Puzzle { slots, .. } => vec![None; slots.len()],
            _ => Vec::new(),
        };
        Self {
            fig: level.figure.clone(),
            level,
            cursor: 0,
            placements,
            armed: None,
            feedback: Feedback::None,
            hint_level: 0,
            demo: false,
            xray: false,
            pinned: None,
            finished: false,
            variant_on: false,
            drag_count: 0,
            gentle_count: 0,
        }
        .with_arcs_fitted()
    }

    /// 用真实坐标重算所有角标记的起止角（构造时先跑一遍，保证初始截图就是对的）。
    fn with_arcs_fitted(mut self) -> Self {
        self.refit_arcs();
        self
    }

    /// 拖动 / 变换之后必须调用：让角标记跟着真实几何走。
    pub fn refit_arcs(&mut self) {
        for dep in &self.level.arcs {
            let (vertex, p_from, p_to) = match (
                self.point_at_ref(dep.vertex),
                self.point_at_ref(dep.arm_from),
                self.point_at_ref(dep.arm_to),
            ) {
                (Some(v), Some(f), Some(t)) => (v, f, t),
                _ => continue,
            };
            let (from, to) = arc_span(vertex, p_from, p_to);
            if let Some(Shape::Arc {
                from: f, to: t, ..
            }) = self.fig.get_mut(dep.arc)
            {
                *f = from;
                *t = to;
            }
        }
    }

    fn point_at_ref(&self, r: PtRef) -> Option<Pt> {
        match self.fig.get(r.shape)? {
            Shape::Seg { a, b, .. } => Some(match r.slot {
                PointSlot::B => *b,
                _ => *a,
            }),
            Shape::Dot { at, .. } | Shape::Arc { at, .. } | Shape::Tag { at, .. }
            | Shape::Circ { at, .. } => Some(*at),
            Shape::Poly { pts, .. } => match r.slot {
                PointSlot::B => pts.last().copied(),
                _ => pts.first().copied(),
            },
        }
    }

    // ------------------------------------------------------------ 基础查询

    pub fn step(&self) -> &Step {
        &self.level.steps[self.cursor]
    }

    pub fn kind(&self) -> &StepKind {
        &self.step().kind
    }

    /// 顶部圆点：(当前第几个, 一共几个)。
    pub fn dots(&self) -> (usize, usize) {
        (self.cursor + 1, self.level.steps.len())
    }

    pub fn is_last_step(&self) -> bool {
        self.cursor + 1 >= self.level.steps.len()
    }

    /// 这一步可以直接“下一步”吗？（看一看的步骤永远可以，答题步骤要答对）
    pub fn can_advance(&self) -> bool {
        match self.kind() {
            StepKind::Explore { .. } | StepKind::Reveal { .. } => true,
            _ => self.feedback == Feedback::Success,
        }
    }

    /// 是否已经走到（或走过）演示步骤。
    ///
    /// 辅助线一旦长出来就不该再缩回去——学生拼图时要能看着辅助线说话。
    /// 所以这里用「当前步号 ≥ 第一个演示步的步号」而不是「当前步是不是演示步」。
    pub fn has_revealed(&self) -> bool {
        let first = self
            .level
            .steps
            .iter()
            .position(|s| matches!(s.kind, StepKind::Reveal { .. }));
        match first {
            Some(idx) => self.cursor >= idx,
            None => false,
        }
    }

    /// 当前步骤要藏起来的图形（淡出到 0，不是硬删——硬删会闪）。
    pub fn hidden_shapes(&self) -> Vec<ShapeId> {
        self.step().hidden.clone()
    }

    /// 整个关卡里所有“只在演示步骤出现”的图形（辅助线、结论标签）。
    /// 画板用它决定初始是否透明，避免剧透”。
    pub fn reveal_only_shapes(&self) -> Vec<ShapeId> {
        let mut ids = Vec::new();
        for step in &self.level.steps {
            if let StepKind::Reveal { grow } = &step.kind {
                ids.extend(grow.iter().copied());
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub fn pinned_shapes(&self) -> Vec<ShapeId> {
        if let Some(i) = self.pinned {
            if let Some(c) = self.step().conditions.get(i) {
                return c.shapes.clone();
            }
        }
        Vec::new()
    }

    // ------------------------------------------------------------ 求助

    /// 点「给点小提示」：返回这一级提示；用完所有台阶后引导到“演示一遍”。
    pub fn hint(&mut self) -> String {
        let total = self.level.hints.len() as u8;
        if self.hint_level < total {
            self.hint_level += 1;
            self.level.hints[(self.hint_level - 1) as usize].clone()
        } else {
            "要不要我演示一遍？点右边的「直接演示」".to_string()
        }
    }

    pub fn toggle_demo(&mut self) {
        self.demo = !self.demo;
    }

    pub fn toggle_xray(&mut self) {
        self.xray = !self.xray;
    }

    // ------------------------------------------------------------ 拼图 / 选择

    pub fn arm_chip(&mut self, chip: usize) {
        self.armed = if self.armed == Some(chip) { None } else { Some(chip) };
    }

    /// 点槽位：已填则取回；手上有卡片则放进去，并在填满时自动温和判卷。
    pub fn tap_slot(&mut self, slot: usize) -> Submit {
        if slot >= self.placements.len() {
            return Submit::Idle;
        }
        if self.placements[slot].is_some() {
            self.placements[slot] = None;
            self.armed = None;
            self.feedback = Feedback::None;
            return Submit::Idle;
        }
        let Some(chip) = self.armed.take() else {
            return Submit::Idle;
        };
        // 同一张卡不能同时占两个槽位。
        for p in self.placements.iter_mut() {
            if p.as_ref() == Some(&chip) {
                *p = None;
            }
        }
        self.placements[slot] = Some(chip);
        self.check_puzzle()
    }

    fn check_puzzle(&mut self) -> Submit {
        let StepKind::Puzzle { answer, .. } = self.kind().clone() else {
            return Submit::Idle;
        };
        if self.placements.iter().any(|p| p.is_none()) {
            return Submit::Idle;
        }
        let ok = self
            .placements
            .iter()
            .zip(answer.iter())
            .all(|(got, want)| got == &Some(*want));
        if ok {
            self.feedback = Feedback::Success;
            Submit::Correct
        } else {
            // 只把第一个不对的卡片放回手边，其余保留——不推倒重来。
            if let Some(i) = self
                .placements
                .iter()
                .zip(answer.iter())
                .position(|(got, want)| got != &Some(*want))
            {
                self.placements[i] = None;
            }
            self.gentle(0);
            Submit::Gentle
        }
    }

    /// 选择题：选对了给翠绿微光，选错了只给柔和提示。
    pub fn choose(&mut self, option: usize) -> Submit {
        let StepKind::Choice { correct, .. } = self.kind().clone() else {
            return Submit::Idle;
        };
        if option == correct {
            self.feedback = Feedback::Success;
            Submit::Correct
        } else {
            self.gentle(option as u16);
            Submit::Gentle
        }
    }

    fn gentle(&mut self, salt: u16) {
        let idx = ((self.gentle_count as usize) + salt as usize) % GENTLE_TEXTS.len();
        self.gentle_count += 1;
        self.feedback = Feedback::Gentle {
            text: GENTLE_TEXTS[idx].to_string(),
            shapes: self.step().highlighted(),
        };
    }

    /// 点条件标签：图里对应的线发光（图文联动，省掉“读字↔找图”的来回切换）。
    pub fn pin_condition(&mut self, idx: usize) -> Vec<ShapeId> {
        self.pinned = if self.pinned == Some(idx) { None } else { Some(idx) };
        self.pinned_shapes()
    }

    // ------------------------------------------------------------ 推进

    /// 进入下一步；返回 true 表示这一关走完了。
    pub fn advance(&mut self) -> bool {
        if self.finished {
            return true;
        }
        if !self.can_advance() {
            return false;
        }
        self.feedback = Feedback::None;
        self.armed = None;
        self.hint_level = 0;
        self.demo = false;
        self.pinned = None;

        if self.is_last_step() {
            self.finished = true;
            return true;
        }
        self.cursor += 1;
        self.placements = match &self.step().kind {
            StepKind::Puzzle { slots, .. } => vec![None; slots.len()],
            _ => Vec::new(),
        };
        false
    }

    /// 直接跳到第 `index` 步（0 起）。用于“回头看一遍”和开发期逐屏自检，
    /// 不做任何惩罚性重置，也不改动画状态。
    pub fn goto(&mut self, index: usize) {
        if index >= self.level.steps.len() {
            return;
        }
        self.cursor = index;
        self.finished = false;
        self.feedback = Feedback::None;
        self.armed = None;
        self.hint_level = 0;
        self.demo = false;
        self.pinned = None;
        self.placements = match &self.step().kind {
            StepKind::Puzzle { slots, .. } => vec![None; slots.len()],
            _ => Vec::new(),
        };
    }

    /// 重来一遍（不保留任何“错误记录”，这也是零惩罚的一部分）。
    pub fn restart(&mut self) {
        let level = Arc::clone(&self.level);
        *self = Session::new(level);
    }

    /// 进入/退出微变式。变式只改一个要素，并且会明确说明“只变了什么”。
    pub fn toggle_variant(&mut self) {
        let Some(v) = self.level.variant.clone() else {
            return;
        };
        self.variant_on = !self.variant_on;
        self.fig = if self.variant_on {
            self.level.figure.transformed(&v.xform)
        } else {
            self.level.figure.clone()
        };
        self.refit_arcs();
    }

    // ------------------------------------------------------------ 拖动

    /// 把「指针位置」翻译成受约束的句柄位置。
    ///
    /// 约束顺序：先沿线段投影（只能在线段上滑），再磁吸（靠近关键点轻轻吸住）。
    /// `magnet_radius` 由 UI 按 dp 换算成图形坐标，移动端会更宽，防止拖不准。
    pub fn drag_to(&mut self, handle: ShapeId, target: Pt, magnet_radius: f32) -> Option<DragOutcome> {
        let binding = self.level.binding_for(handle)?.clone();
        let old = match self.fig.get(handle) {
            Some(Shape::Dot { at, .. }) => *at,
            _ => return None,
        };

        // 1) 投影约束（固定导轨优先，其次是图上那条线）
        let mut pos = target;
        let rail = binding
            .track
            .or_else(|| match binding.on.and_then(|id| self.fig.get(id)) {
                Some(Shape::Seg { a, b, .. }) => Some(Seg::new(*a, *b)),
                _ => None,
            });
        if let Some(rail) = rail {
            // 夹在 0.04..0.96，避免顶点压到端点后线条退化成一团
            let (t, _) = rail.project(target);
            pos = rail.point_at(t.clamp(0.04, 0.96));
        }

        // 2) 活动范围：夹在允许的矩形里（拐点不能跑出两条平行线之间）
        if let Some((min, max)) = binding.clamp {
            pos = Pt::new(pos.x.clamp(min.x, max.x), pos.y.clamp(min.y, max.y));
        }

        // 3) 磁吸
        let mut snapped = None;
        let mut pull = 0.0f32;
        if magnet_radius > 0.0 {
            let mut best: Option<(ShapeId, Pt, f32)> = None;
            for id in &binding.magnets {
                if let Some(shape) = self.fig.get(*id) {
                    for p in shape.points() {
                        let d = p.dist(pos);
                        if d <= magnet_radius && best.map(|b| d < b.2).unwrap_or(true) {
                            best = Some((*id, p, d));
                        }
                    }
                }
            }
            if let Some((id, p, d)) = best {
                let k = 1.0 - (d / magnet_radius).clamp(0.0, 1.0);
                // 平滑一点：靠近一半半径时几乎完全吸住
                let k = k * k * (3.0 - 2.0 * k);
                pos = pos.lerp(p, k);
                snapped = Some(id);
                pull = k;
            }
        }

        // 4) 应用位移（句柄 + 所有随动点）
        let delta = old.to(pos);
        if let Some(Shape::Dot { at, .. }) = self.fig.get_mut(handle) {
            *at = pos;
        }
        for (id, slot) in &binding.follows {
            if let Some(shape) = self.fig.get_mut(*id) {
                shape.move_slot(*slot, delta);
            }
        }
        if delta.len() > 1e-4 {
            self.drag_count = self.drag_count.saturating_add(1);
        }

        // 角标记必须跟着真实几何重算，否则拖两下就变成“假图”。
        self.refit_arcs();

        Some(DragOutcome { pos, snapped, pull })
    }

    /// 当前图形的某个点（UI 用来放水波纹）。
    pub fn point_of(&self, id: ShapeId) -> Option<Pt> {
        self.fig.get(id).and_then(|s| s.points().first().copied())
    }
}

/// 由「顶点 + 两条边上的点」算出角标记的 (起始角, 终止角)，取较小的那一侧。
fn arc_span(vertex: Pt, p_from: Pt, p_to: Pt) -> (f32, f32) {
    let a1 = vertex.to(p_from).angle_deg();
    let a2 = vertex.to(p_to).angle_deg();
    let mut sweep = a2 - a1;
    while sweep < 0.0 {
        sweep += 360.0;
    }
    while sweep >= 360.0 {
        sweep -= 360.0;
    }
    if sweep > 180.0 {
        (a2, a2 + (360.0 - sweep))
    } else {
        (a1, a1 + sweep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Arc<MicroLevel> {
        Arc::new(crate::curriculum::sample_level())
    }

    #[test]
    fn 全程走通_并且不出现任何惩罚字段() {
        let mut s = Session::new(sample());
        assert_eq!(s.dots(), (1, 4));
        assert!(s.can_advance(), "第一步是只玩不考，应当随时能往下走");
        s.advance();

        // 第二步：演示，同样随时可走
        assert!(s.can_advance());
        s.advance();

        // 第三步：拼图
        let (chips, answer) = match s.kind().clone() {
            StepKind::Puzzle { chips, answer, .. } => (chips, answer),
            _ => panic!("第三步应当是拼图"),
        };
        assert!(!s.can_advance(), "没拼完不该放行");
        // 先故意拼错：按自然顺序摆一遍（与正确答案相反）
        let mut wrong: Vec<usize> = (0..answer.len()).collect();
        if wrong == answer {
            wrong.rotate_left(1);
        }
        assert_ne!(wrong, answer);
        for (slot, chip) in wrong.iter().enumerate() {
            s.arm_chip(*chip);
            s.tap_slot(slot);
        }
        assert!(s.gentle_count > 0, "拼错应当产生柔和提示");
        assert!(
            !s.can_advance(),
            "拼错之后不放行，但也不该崩溃或有任何分数"
        );
        // 再按正确答案拼
        for (slot, chip) in answer.iter().enumerate() {
            s.placements[slot] = None;
            s.arm_chip(*chip);
            s.tap_slot(slot);
        }
        assert_eq!(s.feedback, Feedback::Success);
        assert!(s.can_advance());
        s.advance();

        // 第四步：选择题
        let correct = match s.kind().clone() {
            StepKind::Choice { correct, .. } => correct,
            _ => panic!("第四步应当是选择题"),
        };
        let all = match s.kind() {
            StepKind::Choice { options, .. } => options.len(),
            _ => unreachable!(),
        };
        let wrong = (0..all).find(|i| *i != correct).unwrap();
        assert_eq!(s.choose(wrong), Submit::Gentle);
        assert_eq!(s.choose(correct), Submit::Correct);
        assert!(s.advance(), "最后一步推进后应当 finish");
        assert!(s.finished);
        assert!(chips.len() >= 2);
    }

    #[test]
    fn 提示可以一直点_不会锁死() {
        let mut s = Session::new(sample());
        for _ in 0..10 {
            assert!(!s.hint().is_empty());
        }
        assert!(s.hint_level as usize >= s.level.hints.len());
    }

    #[test]
    fn 拖动被约束在线段上并且会磁吸() {
        let mut s = Session::new(sample());
        let handle = match s.kind() {
            StepKind::Explore { draggable, .. } => draggable[0],
            _ => panic!(),
        };
        // 往明显离开线段方向拖：y 仍应被拉回直线
        let out = s.drag_to(handle, Pt::new(-1.0, 5.0), 0.0).expect("可拖");
        assert!(out.pos.y.abs() < 1e-3, "应当被投影回 AB 上");

        // 拖到端点附近：应当吸住
        let near = s.drag_to(handle, Pt::new(-5.4, 0.05), 1.2).expect("可拖");
        assert!(near.snapped.is_some(), "靠近端点应当磁吸");
        assert!(near.pull > 0.3);
    }

    #[test]
    fn 微变式只改摆放角度_内角不变() {
        let mut s = Session::new(sample());
        let before = angle_between_points(&s, 10);
        s.toggle_variant();
        let after = angle_between_points(&s, 10);
        assert!((before - after).abs() < 1e-2, "{before} vs {after}");
        s.toggle_variant();
        assert!(!s.variant_on);
    }

    fn angle_between_points(s: &Session, arc_id: ShapeId) -> f32 {
        match s.fig.get(arc_id) {
            Some(Shape::Arc { from, to, .. }) => to - from,
            _ => panic!("弧不存在"),
        }
    }
}
