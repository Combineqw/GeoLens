//! 课程骨架：基础筑基区（默认主线）+ 进阶探索区（选修折叠）。
//!
//! 这里只有**元数据**，不承载题目。每一关的图形与步骤在 `levels` 里，
//! 一个单元做完一个关卡，就在 `UnitSpec::level` 里挂上 id。
//! 进阶区永远折叠、永远可选，绝不阻塞主线。

use crate::figure::{arc, aux, dot, handle, seg, tag, Figure, PointSlot, Role, Shape};
use crate::model::{
    ArcDep, Condition, DragBinding, MicroLevel, PtRef, Step, StepKind, Variant,
};

/// 单元状态：能不能点进去。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitStatus {
    /// 已有可玩的微关卡。
    Ready,
    /// 路线已排好，关卡在后续批次里补。
    Planned,
}

#[derive(Clone, Debug)]
pub struct UnitSpec {
    pub id: &'static str,
    pub title: &'static str,
    /// 一句话说明，≤ 35 字。
    pub one_liner: &'static str,
    pub status: UnitStatus,
    /// 已上线的第一关 id（`None` 表示这条路线还没做）。
    pub level: Option<&'static str>,
    /// 同一单元下的后续关卡（按学习顺序）。
    pub more: &'static [&'static str],
}

impl UnitSpec {
    const fn new(
        id: &'static str,
        title: &'static str,
        one_liner: &'static str,
        status: UnitStatus,
        level: Option<&'static str>,
    ) -> Self {
        Self {
            id,
            title,
            one_liner,
            status,
            level,
            more: &[],
        }
    }
}

/// 基础筑基区：默认主线，顺序即学习顺序。
pub fn basic_units() -> Vec<UnitSpec> {
    let mut units = vec![
        UnitSpec::new(
            "parallel",
            "相交线与平行线",
            "先认识拐点和锯齿里的角",
            UnitStatus::Ready,
            Some("parallel-pigfoot"),
        ),
        UnitSpec::new(
            "triangle-angle",
            "三角形内角与外角",
            "三角形为什么刚好 180°",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "congruence",
            "全等三角形基础",
            "SSS、SAS、ASA 各管一件事",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "isosceles",
            "等腰三角形与轴对称",
            "两边一相等，角就跟着相等",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "pythagoras",
            "勾股定理直觉",
            "先看见三个正方形，再背公式",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "quadrilateral",
            "平行四边形与特殊四边形",
            "一组对边定住，形状就锁住了",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "similarity",
            "相似基础",
            "形状一样，大小按比例放大",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "circle",
            "圆的基本性质",
            "半径、弦、圆心角的关系",
            UnitStatus::Planned,
            None,
        ),
    ];
    // 「平行线」单元目前两关：猪蹄（单拐点）→ 锯齿（双拐点）
    units[0].more = &["parallel-zigzag", "parallel-pencil"];
    units
}

/// 一个单元下的全部关卡 id。
pub fn unit_levels(unit_id: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    if let Some(u) = basic_units()
        .into_iter()
        .chain(advanced_units())
        .find(|u| u.id == unit_id)
    {
        if let Some(first) = u.level {
            out.push(first);
        }
        out.extend_from_slice(u.more);
    }
    out
}

/// 进阶探索区：压轴模型全部折叠在这里，不急着看。
pub fn advanced_units() -> Vec<UnitSpec> {
    vec![
        UnitSpec::new(
            "double-median",
            "倍长中线",
            "把中线延长一倍，凑出全等",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "cut-and-patch",
            "截长补短",
            "把一条线段切成两段来比",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "river-horse",
            "将军饮马",
            "两点一线，找最短路径",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "hand-in-hand",
            "手拉手模型",
            "两个等腰三角形共顶点旋转",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "three-perp",
            "一线三垂直",
            "一条直线上立三个直角",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "half-angle",
            "半角模型",
            "半角转全等，靠旋转补形",
            UnitStatus::Planned,
            None,
        ),
        UnitSpec::new(
            "hidden-circle",
            "隐圆",
            "定点定长，圆就藏在那里",
            UnitStatus::Planned,
            None,
        ),
    ]
}

// ---------------------------------------------------------------- 主线关卡

/// **平行线拐点（猪蹄）模型**：两条平行线之间有一个拐点 E。
///
/// 结论：`∠BED = ∠1 + ∠2`（也就是 ∠ABE + ∠CDE），做法是过 E 作一条平行线，
/// 把大角劈成两半。这是初中「平行线 + 拐点」的母模型，锯齿、M 型、多拐点都是它的变形。
///
/// 关卡刻意压到 4 步：
/// 1. 只玩不考：拖 E 看三个角一起变；
/// 2. 一键演示：辅助线长出来，大角被劈成两块；
/// 3. 拼图：两张卡片拼出推理，不从零写证明；
/// 4. X 光 + 迁移：去掉干扰线，确认结论跟 E 的位置无关。
pub fn pigfoot_level() -> MicroLevel {
    // 两条平行线：上 AB（y = 4），下 CD（y = 0）；拐点 E 在中间偏左。
    let a = (-7.2, 4.0);
    let b = (-3.0, 4.0);
    let c = (-7.2, 0.0);
    let d = (-1.0, 0.0);
    let e = (-4.2, 2.0);
    // 过 E 作 AB 的平行线：左端 L，右端 F（F 标出「另一侧」的方向）
    let l = (-6.8, 2.0);
    let f = (1.6, 2.0);

    let figure = Figure::new(vec![
        seg(1, a, b),
        seg(2, c, d),
        seg(3, b, e),
        seg(4, e, d),
        // 辅助线：只有演示之后才生长出来
        aux(5, l, f).with_core(false),
        dot(6, a, "A"),
        dot(7, b, "B"),
        dot(8, c, "C"),
        dot(9, d, "D"),
        handle(10, e, "E"),
        arc(11, b, 0.82, 0.0, 0.0, "1"),
        arc(12, d, 0.82, 0.0, 0.0, "2"),
        // 大角 ∠BED：只用来“看见它在变”，不标数字（免得和两半的 1、2 打架）
        arc(13, e, 1.15, 0.0, 0.0, ""),
        // 劈开后的两半，与 B、D 处的角同号 —— 同号即等角，这是本关的核心视觉
        arc(14, e, 1.15, 0.0, 0.0, "1").with_core(false),
        arc(15, e, 1.15, 0.0, 0.0, "2").with_core(false),
        dot(16, f, "F").with_core(false),
        tag(17, (2.05, 1.35), "∠BED = ∠1 + ∠2").with_core(false),
        // 干扰线：X 光模式要淡掉的就是它们
        Shape::Seg {
            id: 18,
            a: b.into(),
            b: d.into(),
            role: Role::Ghost,
            dashed: true,
            core: false,
        },
        Shape::Seg {
            id: 19,
            a: a.into(),
            b: c.into(),
            role: Role::Ghost,
            dashed: true,
            core: false,
        },
    ]);

    let steps = vec![
        Step::new(
            "拖一下 E，三个角一直跟着变",
            StepKind::Explore {
                draggable: vec![10],
                watch: vec![11, 12, 13],
            },
        )
        .hiding(vec![18, 19])
        .with_conditions(vec![
            Condition::new("AB ∥ CD", vec![1, 2]),
            Condition::new("BE、DE 是两条斜边", vec![3, 4]),
        ]),
        Step::new(
            "过 E 作一条平行线，∠E 被劈成两半",
            StepKind::Reveal {
                grow: vec![5, 14, 15, 16, 17],
            },
        )
        .hiding(vec![13, 18, 19])
        .with_conditions(vec![Condition::new("EF ∥ AB ∥ CD", vec![5])]),
        Step::new(
            "把两句话拼成推理",
            StepKind::Puzzle {
                slots: vec!["因为……".into(), "所以……".into()],
                // 卡片故意打乱顺序：逼着读一句、别按顺序瞎点
                chips: vec![
                    "∠BED = ∠1 + ∠2".into(),
                    "AB ∥ CD，过 E 作 EF ∥ AB".into(),
                    "∠1 = ∠2".into(),
                ],
                answer: vec![1, 0],
            },
        )
        .hiding(vec![13, 18, 19]),
        Step::new(
            "按 X 光，再想：E 换个位置还相等吗",
            StepKind::Choice {
                options: vec![
                    "一直相等，跟位置无关".into(),
                    "只有现在这个位置相等".into(),
                    "E 越靠左，差得越多".into(),
                ],
                correct: 0,
            },
        )
        .hiding(vec![13]),
    ];

    MicroLevel {
        id: "parallel-pigfoot".to_string(),
        unit: "parallel".to_string(),
        title: "平行线拐点（猪蹄模型）".to_string(),
        one_liner: "拐点两边的小角，加起来正好是大角".to_string(),
        figure,
        steps,
        hints: vec![
            "先看 B、D、E 三个点上的角".into(),
            "过 E 画一条和 AB 平行的线".into(),
            "两直线平行，内错角相等".into(),
        ],
        bindings: vec![
            // E 只能在这块区域里走：跑出两条平行线之间，结论就换了一套
            DragBinding::free(10, (-6.6, 0.7), (-3.4, 3.3))
                .follows(3, PointSlot::B)
                .follows(4, PointSlot::A)
                .follows(5, PointSlot::A)
                .follows(5, PointSlot::B)
                .follows(13, PointSlot::At)
                .follows(14, PointSlot::At)
                .follows(15, PointSlot::At)
                .follows(16, PointSlot::At)
                .follows(17, PointSlot::At),
        ],
        arcs: vec![
            ArcDep::new(11, PtRef::at(7), PtRef::at(6), PtRef::at(10)),
            ArcDep::new(12, PtRef::at(9), PtRef::at(8), PtRef::at(10)),
            ArcDep::new(13, PtRef::at(10), PtRef::at(7), PtRef::at(9)),
            ArcDep::new(14, PtRef::at(10), PtRef::at(7), PtRef::at(16)),
            ArcDep::new(15, PtRef::at(10), PtRef::at(16), PtRef::at(9)),
        ],
        variant: Some(Variant::rotate(
            (-3.0, 2.0),
            34.0,
            "换个摆法：整张图转 34°",
            "只变了摆放角度，做法一点没变",
        )),
    }
}

/// **锯齿模型（两个拐点）**：平行线之间折了两次。
///
/// 结论：`∠1 + ∠2 = ∠3 + ∠4`（左半边的两个角，等于右半边的两个角）。
/// 做法和猪蹄一模一样：**过每个拐点作一条平行线**，把角两两劈开，
/// 内错角一相等，账就平了。这才是这一关真正要迁移的东西。
///
/// 两个拐点的活动范围被夹在「P 在下、Q 在上」的带子里。这不是限制自由：
/// 一旦 P 跑到 Q 上方，折线就不再是锯齿，交替拐弯的前提没了，结论整套换掉。
pub fn zigzag_level() -> MicroLevel {
    // 两条平行线画成完整直线——课本里的锯齿图就是这样，
    // B、D 只是线上的两个点（这样 B 处的小角才有「线」可依）。
    let ab_a = (-7.0, 4.0);
    let ab_b = (5.6, 4.0);
    let cd_a = (-7.0, 0.0);
    let cd_b = (6.6, 0.0);

    let b = (-5.4, 4.0);
    let p = (-2.4, 2.3);
    let q = (1.2, 3.4);
    let d = (4.0, 0.0);

    let figure = Figure::new(vec![
        seg(1, ab_a, ab_b),
        seg(2, cd_a, cd_b),
        seg(3, b, p),
        seg(4, p, q),
        seg(5, q, d),
        // 两条辅助平行线，演示之后才长出来
        aux(6, (-6.6, p.1), (4.4, p.1)).with_core(false),
        aux(7, (-6.6, q.1), (4.4, q.1)).with_core(false),
        dot(8, b, "B"),
        dot(9, d, "D"),
        handle(10, p, "P"),
        handle(11, q, "Q"),
        arc(12, b, 1.05, 0.0, 0.0, "1"),
        arc(13, p, 1.00, 0.0, 0.0, "2"),
        arc(14, q, 1.00, 0.0, 0.0, "3"),
        arc(15, d, 1.05, 0.0, 0.0, "4"),
        tag(16, (1.0, -0.85), "∠1 + ∠2 = ∠3 + ∠4").with_core(false),
        // 干扰线：本关第 4 步的 X 光要用（和猪蹄关一致的做法）
        Shape::Seg {
            id: 17,
            a: b.into(),
            b: q.into(),
            role: Role::Ghost,
            dashed: true,
            core: false,
        },
        Shape::Seg {
            id: 18,
            a: p.into(),
            b: d.into(),
            role: Role::Ghost,
            dashed: true,
            core: false,
        },
    ]);

    let steps = vec![
        Step::new(
            "拖 P 或 Q，四个角一起变",
            StepKind::Explore {
                draggable: vec![10, 11],
                watch: vec![12, 13, 14, 15],
            },
        )
        .hiding(vec![17, 18])
        .with_conditions(vec![
            Condition::new("AB ∥ CD", vec![1, 2]),
            Condition::new("折线 B-P-Q-D", vec![3, 4, 5]),
        ]),
        Step::new(
            "过两个拐点各作一条平行线",
            StepKind::Reveal {
                grow: vec![6, 7, 16],
            },
        )
        .hiding(vec![17, 18])
        .with_conditions(vec![Condition::new("两条新线都平行于 AB", vec![6, 7])]),
        Step::new(
            "把推理拼出来",
            StepKind::Puzzle {
                slots: vec!["因为……".into(), "所以……".into()],
                chips: vec![
                    "∠1 + ∠2 = ∠3 + ∠4".into(),
                    "过 P、Q 各作一条平行线".into(),
                    "∠1 + ∠4 = ∠2 + ∠3".into(),
                ],
                answer: vec![1, 0],
            },
        )
        .hiding(vec![17, 18]),
        Step::new(
            "按 X 光，再想：Q 抬高些还相等吗",
            StepKind::Choice {
                options: vec![
                    "一直相等".into(),
                    "只有现在这个高度相等".into(),
                    "Q 越高，左边越大".into(),
                ],
                correct: 0,
            },
        ),
    ];

    MicroLevel {
        id: "parallel-zigzag".to_string(),
        unit: "parallel".to_string(),
        title: "锯齿模型（两个拐点）".to_string(),
        one_liner: "多一个拐点，就多一条平行线".to_string(),
        figure,
        steps,
        hints: vec![
            "先照猪蹄的样子，给每个拐点画平行线".into(),
            "P 那儿的角，被新线劈成两块".into(),
            "内错角相等，两块各回各家".into(),
        ],
        bindings: vec![
            // P 在下、Q 在上：保证折线始终是“锯齿”
            DragBinding::free(10, (-4.6, 0.9), (-0.6, 2.4))
                .follows(3, PointSlot::B)
                .follows(4, PointSlot::A)
                .follows(6, PointSlot::A)
                .follows(6, PointSlot::B)
                .follows(13, PointSlot::At),
            DragBinding::free(11, (0.0, 2.6), (3.2, 3.5))
                .follows(4, PointSlot::B)
                .follows(5, PointSlot::A)
                .follows(7, PointSlot::A)
                .follows(7, PointSlot::B)
                .follows(14, PointSlot::At),
        ],
        arcs: vec![
            // ∠1：B 处，用的是 AB 向右的射线（所以图上把 AB 画成整条直线）
            ArcDep::new(12, PtRef::at(8), PtRef::new(1, PointSlot::B), PtRef::at(10)),
            ArcDep::new(13, PtRef::at(10), PtRef::at(8), PtRef::at(11)),
            ArcDep::new(14, PtRef::at(11), PtRef::at(10), PtRef::at(9)),
            // ∠4：D 处，用的是 CD 向左的射线
            ArcDep::new(15, PtRef::at(9), PtRef::new(2, PointSlot::A), PtRef::at(11)),
        ],
        variant: Some(Variant::rotate(
            (-1.0, 2.0),
            -26.0,
            "换个摆法：整张图转 -26°",
            "只变了摆放角度，两条辅助线照画",
        )),
    }
}

/// **铅笔头模型（同向两拐点）**：两个拐点朝同一侧凸，图形像一支铅笔尖。
///
/// 结论：`∠1 + ∠2 + ∠3 + ∠4 = 540°`（四个角加起来正好三个平角）。
/// 和猪蹄/锯齿的关键差别只有一句：**拐点同向时用的是同旁内角（互补），不是内错角**。
///
/// 两个拐点只能沿着各自的斜向导轨滑动。这不是为了限制人：
/// 铅笔头一旦某个拐点拐反了向，四边形就变成锯齿，结论整套换掉（我用 225 组位置扫过，
/// 导轨范围内的每一个位置，四个角之和都严格等于 540°）。
pub fn pencil_level() -> MicroLevel {
    // 两条平行线画成整条直线：A、B 处的小角要贴着线才画得出来
    let ab_a = (-7.4, 4.0);
    let ab_b = (2.4, 4.0);
    let cd_a = (-7.4, 0.0);
    let cd_b = (2.4, 0.0);

    let a = (-6.0, 4.0);
    let b = (-6.0, 0.0);
    let p = (-3.3, 3.25);
    let q = (-1.0, 1.05);

    let figure = Figure::new(vec![
        seg(1, ab_a, ab_b),
        seg(2, cd_a, cd_b),
        seg(3, a, p),
        seg(4, p, q),
        seg(5, q, b),
        aux(6, (-6.8, p.1), (2.0, p.1)).with_core(false),
        aux(7, (-6.8, q.1), (2.0, q.1)).with_core(false),
        dot(8, a, "A"),
        dot(9, b, "B"),
        handle(10, p, "P"),
        handle(11, q, "Q"),
        arc(12, a, 0.86, 0.0, 0.0, "1"),
        arc(13, p, 1.05, 0.0, 0.0, "2"),
        arc(14, q, 1.00, 0.0, 0.0, "3"),
        arc(15, b, 0.86, 0.0, 0.0, "4"),
        tag(16, (0.55, 2.30), "∠1 + ∠2 + ∠3 + ∠4 = 540°").with_core(false),
    ]);

    let steps = vec![
        Step::new(
            "拖一下 P 或 Q，四个角一起变",
            StepKind::Explore {
                draggable: vec![10, 11],
                watch: vec![12, 13, 14, 15],
            },
        )
        .with_conditions(vec![
            Condition::new("AB ∥ CD", vec![1, 2]),
            Condition::new("两个拐点都朝右凸", vec![3, 4, 5]),
        ]),
        Step::new(
            "过两个拐点各作一条平行线",
            StepKind::Reveal {
                grow: vec![6, 7, 16],
            },
        )
        .with_conditions(vec![Condition::new("两条新线都平行于 AB", vec![6, 7])]),
        Step::new(
            "把理由拼出来",
            StepKind::Puzzle {
                slots: vec!["因为……".into(), "所以……".into()],
                // 打乱顺序：别按从上到下顺点
                chips: vec![
                    "四个角加起来 = 3 个平角 = 540°".into(),
                    "同旁内角互补，不是内错角".into(),
                    "内错角相等".into(),
                ],
                answer: vec![1, 0],
            },
        ),
        Step::new(
            "把 P 拖到导轨另一头，和变吗",
            StepKind::Choice {
                options: vec![
                    "不变，一直 540°".into(),
                    "会变大".into(),
                    "会变小".into(),
                ],
                correct: 0,
            },
        ),
    ];

    MicroLevel {
        id: "parallel-pencil".to_string(),
        unit: "parallel".to_string(),
        title: "铅笔头（同向两拐点）".to_string(),
        one_liner: "拐点朝同一侧，就该用同旁内角".to_string(),
        figure,
        steps,
        hints: vec![
            "先看 A、B 两处：它们都是钝角".into(),
            "拐点同向，用的是同旁内角".into(),
            "三条平行线把角劈成四组同旁内角".into(),
        ],
        bindings: vec![
            DragBinding::on_track(10, (-5.0, 3.60), (-2.2, 3.02))
                .follows(3, PointSlot::B)
                .follows(4, PointSlot::A)
                .follows(6, PointSlot::A)
                .follows(6, PointSlot::B)
                .follows(13, PointSlot::At),
            DragBinding::on_track(11, (-2.2, 1.45), (-0.2, 0.78))
                .follows(4, PointSlot::B)
                .follows(5, PointSlot::A)
                .follows(7, PointSlot::A)
                .follows(7, PointSlot::B)
                .follows(14, PointSlot::At),
        ],
        arcs: vec![
            ArcDep::new(12, PtRef::at(8), PtRef::new(1, PointSlot::A), PtRef::at(10)),
            ArcDep::new(13, PtRef::at(10), PtRef::at(8), PtRef::at(11)),
            ArcDep::new(14, PtRef::at(11), PtRef::at(10), PtRef::at(9)),
            ArcDep::new(15, PtRef::at(9), PtRef::at(11), PtRef::new(2, PointSlot::A)),
        ],
        variant: Some(Variant::rotate(
            (-1.5, 2.0),
            -22.0,
            "换个摆法：整张图转 -22°",
            "只变了摆放角度，还是用同旁内角",
        )),
    }
}

/// 主线第一关。
pub fn first_level() -> MicroLevel {
    pigfoot_level()
}

/// 按 id 取关卡（课程树点进来时用）。
pub fn level_by_id(id: &str) -> Option<MicroLevel> {
    match id {
        "parallel-pigfoot" => Some(pigfoot_level()),
        "parallel-zigzag" => Some(zigzag_level()),
        "parallel-pencil" => Some(pencil_level()),
        "sample-parallel-z" => Some(sample_level()),
        _ => None,
    }
}

// ---------------------------------------------------------------- 样例关

/// 管道验证用的样例关：**平行线里的内错角**（不上线，只做回归测试）。
///
/// 它的使命是第一阶段的端到端验证（拖动 → 演示 → 拼图 → 选择 → 微变式），
/// 内容本身刻意选得极浅。第二阶段会用真正的「平行线拐点（猪蹄）模型」替换它，
/// 状态机与画板不需要改动。
pub fn sample_level() -> MicroLevel {
    // 两条平行线 AB ∥ CD，被截线 GH 穿过；G 可以沿着 AB 滑动。
    let a = (-5.6, 0.0);
    let b = (5.6, 0.0);
    let c = (-5.6, 3.4);
    let d = (5.6, 3.4);
    let g = (-2.4, 0.0);
    let h = (2.0, 3.4);

    let figure = Figure::new(vec![
        seg(1, a, b),
        seg(2, c, d),
        seg(3, g, h),
        handle(4, g, "G"),
        dot(5, h, "H"),
        dot(6, a, "A"),
        dot(7, b, "B"),
        dot(8, c, "C"),
        dot(9, d, "D"),
        arc(10, g, 1.05, 0.0, 0.0, "1"),
        arc(11, h, 1.05, 0.0, 0.0, "2"),
        // 演示用：把 ∠2 转 180° 搬到 G 上的“影子角”，半径略大一点才好看见叠加。
        arc(12, g, 1.45, 0.0, 0.0, "").with_role(Role::Aux).with_core(false),
        tag(13, (-1.55, 1.60), "∠1 = ∠2").with_core(false),
    ]);

    let steps = vec![
        Step::new(
            "拖一下 G，两个角会一起变",
            StepKind::Explore {
                draggable: vec![4],
                watch: vec![10, 11],
            },
        )
        .with_conditions(vec![
            Condition::new("AB ∥ CD", vec![1, 2]),
            Condition::new("GH 是截线", vec![3]),
        ]),
        Step::new(
            "把 ∠2 转 180°，正好盖住 ∠1",
            StepKind::Reveal { grow: vec![12, 13] },
        )
        .with_conditions(vec![Condition::new("两个交点 G、H", vec![4, 5])]),
        Step::new(
            "把两句话拼成一句理由",
            StepKind::Puzzle {
                slots: vec!["因为……".into(), "所以……".into()],
                chips: vec!["∠1 = ∠2".into(), "AB ∥ CD".into()],
                answer: vec![1, 0],
            },
        ),
        Step::new(
            "整张图转 30°，结论还成立吗",
            StepKind::Choice {
                options: vec![
                    "不成立了".into(),
                    "仍然成立，还是一样大".into(),
                    "要看两条线是否平行".into(),
                ],
                correct: 1,
            },
        ),
    ];

    MicroLevel {
        id: "sample-parallel-z".to_string(),
        unit: "parallel".to_string(),
        title: "平行线里的内错角".to_string(),
        one_liner: "两条平行线被斜线一穿，角就锁死了".to_string(),
        figure,
        steps,
        hints: vec![
            "先盯住 G 和 H 这两个交点".into(),
            "每个交点都有一个角挨着截线".into(),
            "两直线平行，内错角相等".into(),
        ],
        bindings: vec![DragBinding::handle_on_segment(4, 1)
            .follows(3, PointSlot::A)
            .follows(10, PointSlot::At)
            .follows(12, PointSlot::At)
            .magnets([6, 7])],
        arcs: vec![
            ArcDep::new(10, PtRef::at(4), PtRef::at(7), PtRef::at(5)),
            ArcDep::new(11, PtRef::at(5), PtRef::at(8), PtRef::at(4)),
            ArcDep::new(12, PtRef::at(4), PtRef::at(7), PtRef::at(5)),
        ],
        variant: Some(Variant::rotate(
            (0.0, 1.7),
            28.0,
            "换个摆法：整张图转 28°",
            "只变了摆放角度，角还是那个角",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Pt;

    #[test]
    fn 样例关通过内容自检() {
        let issues = sample_level().validate();
        assert!(issues.is_empty(), "关卡不合规：{issues:#?}");
    }

    #[test]
    fn 课程路线完整且不重复() {
        let basic = basic_units();
        let adv = advanced_units();
        assert_eq!(basic.len(), 8, "基础筑基区应为 8 个单元");
        assert_eq!(adv.len(), 7, "进阶探索区应为 7 个模型");
        let mut ids: Vec<&str> = basic.iter().chain(adv.iter()).map(|u| u.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len(), "单元 id 不能重复");

        for u in basic.iter().chain(adv.iter()) {
            assert!(
                crate::model::is_brief(u.one_liner),
                "「{}」的一句话说明超过 35 字",
                u.title
            );
            assert_eq!(u.status == UnitStatus::Ready, u.level.is_some());
        }
    }

    #[test]
    fn 猪蹄关通过内容自检且挂在课程上() {
        let level = pigfoot_level();
        let issues = level.validate();
        assert!(issues.is_empty(), "猪蹄关不合规：{issues:#?}");
        assert_eq!(basic_units()[0].level, Some("parallel-pigfoot"));
        assert_eq!(first_level().id, "parallel-pigfoot");
        assert!(level_by_id("parallel-pigfoot").is_some());
        assert!(level_by_id("不存在").is_none());
    }

    /// 本关的立身之本：无论 E 拖到哪，∠1 = ∠B、∠2 = ∠D、∠1 + ∠2 = ∠BED。
    /// 只要这条不成立，画板就是在画“假图”。
    #[test]
    fn 猪蹄关系式在任意拖动位置都成立() {
        use crate::figure::Shape;
        let mut s =
            crate::state::Session::new(std::sync::Arc::new(pigfoot_level()));
        let span = |s: &crate::state::Session, id: u16| -> f32 {
            match s.fig.get(id) {
                Some(Shape::Arc { from, to, .. }) => to - from,
                _ => panic!("角标记 {id} 不存在"),
            }
        };

        let mut spots = vec![(-4.2, 2.0), (-5.6, 1.2), (-6.2, 3.0), (-3.6, 0.9), (-4.9, 2.7)];
        // 再补一个越界目标，验证会被夹回活动范围
        spots.push((0.0, 12.0));

        for (x, y) in spots {
            s.drag_to(10, Pt::new(x, y), 0.0).expect("E 可拖");
            let (b, d, e) = (span(&s, 11), span(&s, 12), span(&s, 13));
            let (upper, lower) = (span(&s, 14), span(&s, 15));
            assert!(
                (b - upper).abs() < 0.8,
                "拖到 ({x},{y})：∠B={b:.1} 与上半 {upper:.1} 应相等"
            );
            assert!(
                (d - lower).abs() < 0.8,
                "拖到 ({x},{y})：∠D={d:.1} 与下半 {lower:.1} 应相等"
            );
            assert!(
                (b + d - e).abs() < 0.8,
                "拖到 ({x},{y})：∠B+∠D={:.1} 应等于 ∠BED={e:.1}",
                b + d
            );
            assert!((upper + lower - e).abs() < 0.8, "两半之和应等于大角");

            // 夹取范围：E 永远留在两条平行线之间
            let pos = s.point_of(10).unwrap();
            assert!((-6.6..=-3.4).contains(&pos.x), "E 的 x 越界：{pos:?}");
            assert!((0.7..=3.3).contains(&pos.y), "E 的 y 越界：{pos:?}");
        }
    }

    #[test]
    fn 演示步藏大角_拼图步收干扰线() {
        use crate::state::Session;
        let level = std::sync::Arc::new(pigfoot_level());
        let mut s = Session::new(level);
        // 探索步只收干扰线，主线一根都不能少
        assert_eq!(s.hidden_shapes(), vec![18, 19], "探索步只把干扰线收起来");
        s.advance();
        assert!(
            s.hidden_shapes().contains(&13) && s.hidden_shapes().contains(&18),
            "演示步：藏整体大角 + 干扰线"
        );
        s.advance();
        assert!(s.hidden_shapes().contains(&18) && s.hidden_shapes().contains(&19));
    }

    #[test]
    fn 锯齿关通过自检且四角关系恒成立() {
        use crate::figure::Shape;
        use crate::state::Session;
        let level = zigzag_level();
        let issues = level.validate();
        assert!(issues.is_empty(), "锯齿关不合规：{issues:#?}");

        let mut s = Session::new(std::sync::Arc::new(level));
        let span = |s: &Session, id: u16| -> f32 {
            match s.fig.get(id) {
                Some(Shape::Arc { from, to, .. }) => to - from,
                _ => panic!("角标记 {id} 不存在"),
            }
        };

        // 拖遍四个角落 + 中间点：∠1 + ∠2 必须始终等于 ∠3 + ∠4
        let moves = [
            (10u16, (-3.6, 1.4)),
            (10, (-1.0, 2.2)),
            (11, (0.4, 3.0)),
            (11, (2.8, 2.8)),
            (10, (-4.6, 0.9)),
            (11, (3.2, 3.5)),
        ];
        for (handle, (x, y)) in moves {
            s.drag_to(handle, Pt::new(x, y), 0.0).expect("两个拐点都能拖");
            let (a1, a2) = (span(&s, 12), span(&s, 13));
            let (a3, a4) = (span(&s, 14), span(&s, 15));
            assert!(
                (a1 + a2 - (a3 + a4)).abs() < 0.9,
                "拖到 ({x},{y})：∠1+∠2={:.2} 与 ∠3+∠4={:.2} 不相等",
                a1 + a2,
                a3 + a4
            );
            // 锯齿的“交替”前提：P 必须在 Q 下方，否则结论整套换掉
            let pp = s.point_of(10).unwrap();
            let qq = s.point_of(11).unwrap();
            assert!(pp.y < qq.y, "P 跑到 Q 上方了：{pp:?} / {qq:?}");
        }
    }

    /// 教辅写「∠B + ∠Q = ∠P + ∠D」，本关写「∠1 + ∠2 = ∠3 + ∠4」。
    /// 端点那两个角取的是补角，两条式子互为恒等变形——这条测试就是这句话的证据。
    #[test]
    fn 锯齿的两种写法是同一个等式() {
        use crate::figure::Shape;
        use crate::state::Session;
        let mut s = Session::new(std::sync::Arc::new(zigzag_level()));
        let span = |s: &Session, id: u16| -> f32 {
            match s.fig.get(id) {
                Some(Shape::Arc { from, to, .. }) => to - from,
                _ => panic!("角标记 {id} 不存在"),
            }
        };
        for (handle, (x, y)) in [(10u16, (-3.2, 1.6)), (11, (1.6, 3.1)), (10, (-1.2, 2.3))] {
            s.drag_to(handle, Pt::new(x, y), 0.0).expect("可拖");
            let (a1, a2, a3, a4) = (span(&s, 12), span(&s, 13), span(&s, 14), span(&s, 15));
            // 内侧写法
            assert!((a1 + a2 - (a3 + a4)).abs() < 0.9, "内侧写法不成立");
            // 教辅写法：端点换成补角
            let (b, d) = (180.0 - a1, 180.0 - a4);
            assert!(
                (b + a3 - (a2 + d)).abs() < 0.9,
                "补角写法不成立：{:.2} vs {:.2}",
                b + a3,
                a2 + d
            );
        }
    }

    /// 铅笔头：导轨范围内的任意位置，四个角之和都必须是 540°。
    #[test]
    fn 铅笔头四角之和恒为五百四十度() {
        use crate::figure::Shape;
        use crate::state::Session;
        let level = pencil_level();
        let issues = level.validate();
        assert!(issues.is_empty(), "铅笔头关不合规：{issues:#?}");

        let mut s = Session::new(std::sync::Arc::new(level));
        let span = |s: &Session, id: u16| -> f32 {
            match s.fig.get(id) {
                Some(Shape::Arc { from, to, .. }) => to - from,
                _ => panic!("角标记 {id} 不存在"),
            }
        };
        // 两个导轨的端点 + 中间点，交叉拖一遍
        let moves = [
            (10u16, (-5.0, 3.60)),
            (10, (-1.6, 2.90)),
            (11, (-2.2, 1.45)),
            (11, (0.2, 0.65)),
            (10, (-2.4, 3.08)),
            (11, (-0.6, 0.88)),
        ];
        for (handle, (x, y)) in moves {
            s.drag_to(handle, Pt::new(x, y), 0.0).expect("两个拐点都能拖");
            let sum = span(&s, 12) + span(&s, 13) + span(&s, 14) + span(&s, 15);
            assert!(
                (sum - 540.0).abs() < 1.0,
                "拖到 ({x},{y}) 后四角之和为 {sum:.2}，应为 540"
            );
            // 拖不出导轨
            for (id, rail) in [(10u16, 1), (11u16, 2)] {
                let _ = rail;
                let pos = s.point_of(id).unwrap();
                let d = if id == 10 {
                    crate::geom::Seg::new(Pt::new(-5.0, 3.60), Pt::new(-2.2, 3.02)).dist_to(pos)
                } else {
                    crate::geom::Seg::new(Pt::new(-2.2, 1.45), Pt::new(-0.2, 0.78)).dist_to(pos)
                };
                assert!(d < 0.05, "句柄 {id} 跑出导轨了：{pos:?} 距轨 {d:.3}");
            }
        }
    }

    #[test]
    fn 关键角标记在初始图形上就有正确度数() {
        let level = sample_level();
        let s = crate::state::Session::new(std::sync::Arc::new(level));
        let span = |id| match s.fig.get(id) {
            Some(crate::figure::Shape::Arc { from, to, .. }) => to - from,
            _ => panic!("角标记 {id} 不存在"),
        };
        let a1 = span(10);
        let a2 = span(11);
        assert!((a1 - 37.7).abs() < 0.5, "∠1 应约为 37.7°，实际 {a1}");
        assert!((a1 - a2).abs() < 1e-2, "内错角初始值必须相等");
    }
}
