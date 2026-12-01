//! 可渲染的几何图元，以及“哪些线是骨架”的语义标记。
//!
//! 图元只描述**几何与语义**，不含任何颜色：颜色映射在 `geolens-ui::theme` 里完成。
//! 语义色约定：
//!
//! | Role      | 含义                     | 对应 UI 颜色        |
//! |-----------|--------------------------|---------------------|
//! | `Given`   | 已知条件（题目给的线）   | 柔和湖蓝 `#2B6CB0`  |
//! | `Focus`   | 当前正在关注的对象       | 柔珊瑚 `#D65A4F`    |
//! | `Target`  | 待求 / 目标              | 柔珊瑚（虚线）      |
//! | `Aux`     | 辅助线                   | 暖琥珀 `#D97706`    |
//! | `Ghost`   | 干扰线（X 光模式下淡化） | 灰蓝、低透明        |
//! | `Success` | 结论 / 达成面            | 翡翠绿（18% 透明）  |

use crate::geom::{Aabb, Pt, Vec2};

pub type ShapeId = u16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Given,
    Focus,
    Target,
    Aux,
    Ghost,
    Success,
}

impl Role {
    /// 是否属于“骨架线”（X 光模式保留的部分）。
    pub fn is_aux(self) -> bool {
        matches!(self, Role::Aux)
    }
}

/// 点在图形上的位置槽位，供拖动求解器复用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointSlot {
    A,
    B,
    At,
}

/// 一个可绘制的图元。
#[derive(Clone, Debug)]
pub enum Shape {
    Seg {
        id: ShapeId,
        a: Pt,
        b: Pt,
        role: Role,
        dashed: bool,
        core: bool,
    },
    Arc {
        id: ShapeId,
        at: Pt,
        radius: f32,
        /// 起始角（度，逆时针，0° 指向 +x）。
        from: f32,
        /// 终止角（度），要求 `to > from`。
        to: f32,
        role: Role,
        label: Option<String>,
        core: bool,
    },
    Dot {
        id: ShapeId,
        at: Pt,
        label: Option<String>,
        role: Role,
        draggable: bool,
        core: bool,
    },
    Tag {
        id: ShapeId,
        at: Pt,
        text: String,
        role: Role,
        core: bool,
    },
    Circ {
        id: ShapeId,
        at: Pt,
        radius: f32,
        role: Role,
        core: bool,
    },
    Poly {
        id: ShapeId,
        pts: Vec<Pt>,
        role: Role,
        core: bool,
    },
}

impl Shape {
    pub fn id(&self) -> ShapeId {
        match self {
            Shape::Seg { id, .. }
            | Shape::Arc { id, .. }
            | Shape::Dot { id, .. }
            | Shape::Tag { id, .. }
            | Shape::Circ { id, .. }
            | Shape::Poly { id, .. } => *id,
        }
    }

    pub fn role(&self) -> Role {
        match self {
            Shape::Seg { role, .. }
            | Shape::Arc { role, .. }
            | Shape::Dot { role, .. }
            | Shape::Tag { role, .. }
            | Shape::Circ { role, .. }
            | Shape::Poly { role, .. } => *role,
        }
    }

    pub fn set_role(&mut self, new_role: Role) {
        match self {
            Shape::Seg { role, .. }
            | Shape::Arc { role, .. }
            | Shape::Dot { role, .. }
            | Shape::Tag { role, .. }
            | Shape::Circ { role, .. }
            | Shape::Poly { role, .. } => *role = new_role,
        }
    }

    pub fn core(&self) -> bool {
        match self {
            Shape::Seg { core, .. }
            | Shape::Arc { core, .. }
            | Shape::Dot { core, .. }
            | Shape::Tag { core, .. }
            | Shape::Circ { core, .. }
            | Shape::Poly { core, .. } => *core,
        }
    }

    pub fn with_core(mut self, core: bool) -> Self {
        match &mut self {
            Shape::Seg { core: c, .. }
            | Shape::Arc { core: c, .. }
            | Shape::Dot { core: c, .. }
            | Shape::Tag { core: c, .. }
            | Shape::Circ { core: c, .. }
            | Shape::Poly { core: c, .. } => *c = core,
        }
        self
    }

    pub fn with_role(mut self, role: Role) -> Self {
        self.set_role(role);
        self
    }

    pub fn is_draggable(&self) -> bool {
        matches!(self, Shape::Dot { draggable: true, .. })
    }

    /// 平移图形上的某个点（拖动求解器使用）。
    pub fn move_slot(&mut self, slot: PointSlot, delta: Vec2) {
        match (self, slot) {
            (Shape::Seg { a, .. }, PointSlot::A) => *a = a.offset(delta),
            (Shape::Seg { b, .. }, PointSlot::B) => *b = b.offset(delta),
            (Shape::Seg { a, .. }, PointSlot::At) => *a = a.offset(delta),
            (Shape::Arc { at, .. }, _) => *at = at.offset(delta),
            (Shape::Dot { at, .. }, _) => *at = at.offset(delta),
            (Shape::Tag { at, .. }, _) => *at = at.offset(delta),
            (Shape::Circ { at, .. }, _) => *at = at.offset(delta),
            (Shape::Poly { pts, .. }, PointSlot::A) => {
                if let Some(p) = pts.first_mut() {
                    *p = p.offset(delta);
                }
            }
            (Shape::Poly { pts, .. }, PointSlot::B) => {
                if let Some(p) = pts.last_mut() {
                    *p = p.offset(delta);
                }
            }
            (Shape::Poly { .. }, PointSlot::At) => {}
        }
    }

    /// 取出用于包围盒的点（弧用外接正方形近似）。
    pub fn points(&self) -> Vec<Pt> {
        match self {
            Shape::Seg { a, b, .. } => vec![*a, *b],
            Shape::Arc { at, radius, .. } | Shape::Circ { at, radius, .. } => {
                let r = *radius;
                vec![
                    Pt::new(at.x - r, at.y - r),
                    Pt::new(at.x + r, at.y + r),
                ]
            }
            Shape::Dot { at, .. } | Shape::Tag { at, .. } => vec![*at],
            Shape::Poly { pts, .. } => pts.clone(),
        }
    }
}

// ---------------------------------------------------------------- 便捷构造

pub fn seg(id: ShapeId, a: impl Into<Pt>, b: impl Into<Pt>) -> Shape {
    Shape::Seg {
        id,
        a: a.into(),
        b: b.into(),
        role: Role::Given,
        dashed: false,
        core: true,
    }
}

/// 辅助线：暖琥珀、虚线，默认不参与 X 光骨架。
pub fn aux(id: ShapeId, a: impl Into<Pt>, b: impl Into<Pt>) -> Shape {
    Shape::Seg {
        id,
        a: a.into(),
        b: b.into(),
        role: Role::Aux,
        dashed: true,
        core: false,
    }
}

pub fn dot(id: ShapeId, at: impl Into<Pt>, label: impl Into<String>) -> Shape {
    Shape::Dot {
        id,
        at: at.into(),
        label: Some(label.into()),
        role: Role::Given,
        draggable: false,
        core: true,
    }
}

/// 可拖动的顶点（触控吸附半径由 UI 按 dp 放大）。
pub fn handle(id: ShapeId, at: impl Into<Pt>, label: impl Into<String>) -> Shape {
    Shape::Dot {
        id,
        at: at.into(),
        label: Some(label.into()),
        role: Role::Given,
        draggable: true,
        core: true,
    }
}

pub fn arc(
    id: ShapeId,
    at: impl Into<Pt>,
    radius: f32,
    from: f32,
    to: f32,
    label: impl Into<String>,
) -> Shape {
    Shape::Arc {
        id,
        at: at.into(),
        radius,
        from,
        to,
        role: Role::Focus,
        label: Some(label.into()),
        core: true,
    }
}

pub fn tag(id: ShapeId, at: impl Into<Pt>, text: impl Into<String>) -> Shape {
    Shape::Tag {
        id,
        at: at.into(),
        text: text.into(),
        role: Role::Given,
        core: false,
    }
}

pub fn poly(id: ShapeId, pts: Vec<Pt>) -> Shape {
    Shape::Poly {
        id,
        pts,
        role: Role::Success,
        core: false,
    }
}

// ---------------------------------------------------------------- 变换

/// 微变式用的单变量变换。
///
/// 约束：**只改一个要素**（这里只允许整体旋转 / 整体平移），
/// 保证「只变了摆放角度，核心做法完全一样」这句话是诚实的。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Xform {
    None,
    Rotate { about: Pt, deg: f32 },
    Translate(Vec2),
}

impl Xform {
    pub fn apply(&self, p: Pt) -> Pt {
        match self {
            Xform::None => p,
            Xform::Rotate { about, deg } => about.offset(about.to(p).rotated_deg(*deg)),
            Xform::Translate(v) => p.offset(*v),
        }
    }

    /// 角度增量（弧的起止角也要跟着转）。
    pub fn angle_delta(&self) -> f32 {
        match self {
            Xform::Rotate { deg, .. } => *deg,
            _ => 0.0,
        }
    }
}

// ---------------------------------------------------------------- 图形集合

#[derive(Clone, Debug, Default)]
pub struct Figure {
    pub shapes: Vec<Shape>,
}

impl Figure {
    pub fn new(shapes: Vec<Shape>) -> Self {
        Self { shapes }
    }

    pub fn get(&self, id: ShapeId) -> Option<&Shape> {
        self.shapes.iter().find(|s| s.id() == id)
    }

    pub fn get_mut(&mut self, id: ShapeId) -> Option<&mut Shape> {
        self.shapes.iter_mut().find(|s| s.id() == id)
    }

    pub fn contains(&self, id: ShapeId) -> bool {
        self.get(id).is_some()
    }

    pub fn handles(&self) -> Vec<ShapeId> {
        self.shapes
            .iter()
            .filter(|s| s.is_draggable())
            .map(|s| s.id())
            .collect()
    }

    pub fn bbox(&self) -> Aabb {
        let pts = self.shapes.iter().flat_map(|s| s.points()).collect::<Vec<_>>();
        Aabb::from_points(pts).unwrap_or(Aabb {
            min: Pt::new(-1.0, -1.0),
            max: Pt::new(1.0, 1.0),
        })
    }

    /// 整体变换（微变式）：点跟着走，弧的角度也跟着转。
    pub fn transformed(&self, x: &Xform) -> Figure {
        let d = x.angle_delta();
        Figure {
            shapes: self
                .shapes
                .iter()
                .map(|s| match s {
                    Shape::Seg { id, a, b, role, dashed, core } => Shape::Seg {
                        id: *id,
                        a: x.apply(*a),
                        b: x.apply(*b),
                        role: *role,
                        dashed: *dashed,
                        core: *core,
                    },
                    Shape::Arc { id, at, radius, from, to, role, label, core } => Shape::Arc {
                        id: *id,
                        at: x.apply(*at),
                        radius: *radius,
                        from: *from + d,
                        to: *to + d,
                        role: *role,
                        label: label.clone(),
                        core: *core,
                    },
                    Shape::Dot { id, at, label, role, draggable, core } => Shape::Dot {
                        id: *id,
                        at: x.apply(*at),
                        label: label.clone(),
                        role: *role,
                        draggable: *draggable,
                        core: *core,
                    },
                    Shape::Tag { id, at, text, role, core } => Shape::Tag {
                        id: *id,
                        at: x.apply(*at),
                        text: text.clone(),
                        role: *role,
                        core: *core,
                    },
                    Shape::Circ { id, at, radius, role, core } => Shape::Circ {
                        id: *id,
                        at: x.apply(*at),
                        radius: *radius,
                        role: *role,
                        core: *core,
                    },
                    Shape::Poly { id, pts, role, core } => Shape::Poly {
                        id: *id,
                        pts: pts.iter().map(|p| x.apply(*p)).collect(),
                        role: *role,
                        core: *core,
                    },
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::angle_at;

    #[test]
    fn 平移后角度不变_旋转后角度也不变() {
        let fig = Figure::new(vec![
            seg(1, (0.0, 0.0), (3.0, 0.0)),
            seg(2, (0.0, 0.0), (0.0, 4.0)),
        ]);
        let before = angle_at(
            Pt::new(3.0, 0.0),
            Pt::ORIGIN,
            Pt::new(0.0, 4.0),
        );
        for x in [
            Xform::Translate(Vec2::new(7.0, -2.0)),
            Xform::Rotate { about: Pt::new(1.0, 1.0), deg: 37.0 },
        ] {
            let t = fig.transformed(&x);
            let s1 = match t.get(1) {
                Some(Shape::Seg { a, b, .. }) => (*a, *b),
                _ => panic!("形状丢失"),
            };
            let s2 = match t.get(2) {
                Some(Shape::Seg { a, b, .. }) => (*a, *b),
                _ => panic!("形状丢失"),
            };
            let after = angle_at(s1.1, s1.0, s2.1);
            assert!((before - after).abs() < 1e-2, "{} vs {}", before, after);
        }
    }

    #[test]
    fn 弧的起止角会跟着转() {
        let fig = Figure::new(vec![arc(9, (0.0, 0.0), 1.0, 0.0, 40.0, "1")]);
        let t = fig.transformed(&Xform::Rotate { about: Pt::ORIGIN, deg: 30.0 });
        match t.get(9) {
            Some(Shape::Arc { from, to, .. }) => {
                assert!((*from - 30.0).abs() < 1e-3);
                assert!((*to - 70.0).abs() < 1e-3);
            }
            _ => panic!("弧丢失"),
        }
    }

    #[test]
    fn 拖动槽位能移动端点() {
        let mut s = seg(1, (0.0, 0.0), (2.0, 0.0));
        s.move_slot(PointSlot::A, Vec2::new(1.0, 1.0));
        match s {
            Shape::Seg { a, b, .. } => {
                assert!(a.close(Pt::new(1.0, 1.0), 1e-4));
                assert!(b.close(Pt::new(2.0, 0.0), 1e-4));
            }
            _ => unreachable!(),
        }
    }
}
