//! 平面几何基础：点、向量、线段、角度与包围盒。
//!
//! # 坐标约定
//! 内核统一使用**数学坐标系**（y 轴向上），角度单位为「度」，逆时针为正。
//! 屏幕坐标的 y 翻转只发生在 UI 层（`geolens_ui::board::View`）。
//! 这样「∠ABC = 60°」这类判断与课本完全一致，做题时不需要在脑子里做翻转。

use std::f32::consts::PI;

/// 几何比较使用的统一容差。
pub const EPS: f32 = 1e-3;

// ---------------------------------------------------------------- 角度工具

#[inline]
pub fn deg_to_rad(deg: f32) -> f32 {
    deg * PI / 180.0
}

#[inline]
pub fn rad_to_deg(rad: f32) -> f32 {
    rad * 180.0 / PI
}

// ---------------------------------------------------------------- 点与向量

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

impl Default for Pt {
    fn default() -> Self {
        Self::ORIGIN
    }
}

impl From<(f32, f32)> for Pt {
    fn from((x, y): (f32, f32)) -> Self {
        Self::new(x, y)
    }
}

impl Pt {
    pub const ORIGIN: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// 指向 `other` 的向量。
    pub fn to(self, other: Self) -> Vec2 {
        Vec2::new(other.x - self.x, other.y - self.y)
    }

    pub fn dist(self, other: Self) -> f32 {
        self.to(other).len()
    }

    pub fn dist_sq(self, other: Self) -> f32 {
        self.to(other).len_sq()
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self::new(self.x + (other.x - self.x) * t, self.y + (other.y - self.y) * t)
    }

    pub fn offset(self, v: Vec2) -> Self {
        Self::new(self.x + v.x, self.y + v.y)
    }

    pub fn close(self, other: Self, eps: f32) -> bool {
        self.dist(other) <= eps
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl From<(f32, f32)> for Vec2 {
    fn from((x, y): (f32, f32)) -> Self {
        Self::new(x, y)
    }
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn len(self) -> f32 {
        self.len_sq().sqrt()
    }

    pub fn len_sq(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    /// 行列式（叉积的 z 分量），用于判断左右与共线。
    pub fn cross(self, other: Self) -> f32 {
        self.x * other.y - self.y * other.x
    }

    pub fn scaled(self, k: f32) -> Self {
        Self::new(self.x * k, self.y * k)
    }

    /// 逆时针旋转 90°。
    pub fn perp(self) -> Self {
        Self::new(-self.y, self.x)
    }

    pub fn normalized(self) -> Self {
        let len = self.len();
        if len <= EPS {
            Self::ZERO
        } else {
            self.scaled(1.0 / len)
        }
    }

    /// 方向角，范围 (-180°, 180°]。
    pub fn angle_deg(self) -> f32 {
        rad_to_deg(self.y.atan2(self.x))
    }

    pub fn rotated_deg(self, deg: f32) -> Self {
        let (s, c) = deg_to_rad(deg).sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }
}

// ---------------------------------------------------------------- 角度

/// ∠ABC 的度数，范围 [0°, 180°]；任一边退化为零向量时返回 0。
pub fn angle_at(a: Pt, vertex: Pt, b: Pt) -> f32 {
    angle_between(vertex.to(a), vertex.to(b))
}

/// 两个向量之间的夹角，范围 [0°, 180°]。
pub fn angle_between(u: Vec2, v: Vec2) -> f32 {
    let (lu, lv) = (u.len(), v.len());
    if lu <= EPS || lv <= EPS {
        return 0.0;
    }
    let cos = (u.dot(v) / (lu * lv)).clamp(-1.0, 1.0);
    rad_to_deg(cos.acos())
}

pub fn is_parallel(u: Vec2, v: Vec2, tol_deg: f32) -> bool {
    let a = angle_between(u, v);
    a <= tol_deg || (180.0 - a) <= tol_deg
}

pub fn is_perpendicular(u: Vec2, v: Vec2, tol_deg: f32) -> bool {
    (angle_between(u, v) - 90.0).abs() <= tol_deg
}

// ---------------------------------------------------------------- 线段

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub a: Pt,
    pub b: Pt,
}

impl Seg {
    pub const fn new(a: Pt, b: Pt) -> Self {
        Self { a, b }
    }

    pub fn len(self) -> f32 {
        self.a.dist(self.b)
    }

    pub fn mid(self) -> Pt {
        self.a.lerp(self.b, 0.5)
    }

    /// 单位方向向量；退化线段返回零向量。
    pub fn dir(self) -> Vec2 {
        self.a.to(self.b).normalized()
    }

    pub fn angle_deg(self) -> f32 {
        self.a.to(self.b).angle_deg()
    }

    pub fn point_at(self, t: f32) -> Pt {
        self.a.lerp(self.b, t)
    }

    /// 投影：返回 (夹在 0..1 的参数, 投影点)。
    pub fn project(self, p: Pt) -> (f32, Pt) {
        let ab = self.a.to(self.b);
        let len_sq = ab.len_sq();
        if len_sq <= EPS {
            return (0.0, self.a);
        }
        let t = (self.a.to(p).dot(ab) / len_sq).clamp(0.0, 1.0);
        (t, self.point_at(t))
    }

    pub fn dist_to(self, p: Pt) -> f32 {
        let (_, q) = self.project(p);
        q.dist(p)
    }

    pub fn is_parallel_to(self, other: Self, tol_deg: f32) -> bool {
        is_parallel(self.a.to(self.b), other.a.to(other.b), tol_deg)
    }

    /// 沿法向平移 `d`（正方向为行进方向的左侧）。
    pub fn offset(self, d: f32) -> Self {
        let n = self.dir().perp().scaled(d);
        Self::new(self.a.offset(n), self.b.offset(n))
    }
}

/// 两条**直线**的交点；平行或退化时返回 None。
pub fn line_intersect(a1: Pt, a2: Pt, b1: Pt, b2: Pt) -> Option<Pt> {
    let r = a1.to(a2);
    let s = b1.to(b2);
    let den = r.cross(s);
    if den.abs() <= 1e-6 {
        return None;
    }
    // t = ((b1 - a1) × s) / (r × s)
    let t = a1.to(b1).cross(s) / den;
    Some(a1.offset(r.scaled(t)))
}

// ---------------------------------------------------------------- 包围盒

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Pt,
    pub max: Pt,
}

impl Aabb {
    pub fn from_points(points: impl IntoIterator<Item = Pt>) -> Option<Self> {
        let mut it = points.into_iter();
        let first = it.next()?;
        let mut bb = Self { min: first, max: first };
        for p in it {
            bb = bb.union_point(p);
        }
        Some(bb)
    }

    pub fn union_point(self, p: Pt) -> Self {
        Self {
            min: Pt::new(self.min.x.min(p.x), self.min.y.min(p.y)),
            max: Pt::new(self.max.x.max(p.x), self.max.y.max(p.y)),
        }
    }

    pub fn expand(self, m: f32) -> Self {
        Self {
            min: Pt::new(self.min.x - m, self.min.y - m),
            max: Pt::new(self.max.x + m, self.max.y + m),
        }
    }

    pub fn center(self) -> Pt {
        Pt::new((self.min.x + self.max.x) * 0.5, (self.min.y + self.max.y) * 0.5)
    }

    pub fn width(self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn height(self) -> f32 {
        self.max.y - self.min.y
    }
}

// ---------------------------------------------------------------- 测试

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-2
    }

    #[test]
    fn 直角与平角都算得对() {
        let a = Pt::new(0.0, 1.0);
        let v = Pt::ORIGIN;
        let b = Pt::new(1.0, 0.0);
        assert!(close(angle_at(a, v, b), 90.0));

        let c = Pt::new(-1.0, 0.0);
        assert!(close(angle_at(b, v, c), 180.0));

        // 退化边不应 panic
        assert_eq!(angle_at(v, v, b), 0.0);
    }

    #[test]
    fn 平行与垂直判定() {
        let s1 = Seg::new(Pt::new(0.0, 0.0), Pt::new(4.0, 0.0));
        let s2 = Seg::new(Pt::new(0.0, 2.0), Pt::new(-3.0, 2.0));
        let s3 = Seg::new(Pt::new(1.0, -1.0), Pt::new(1.0, 5.0));
        assert!(s1.is_parallel_to(s2, 0.5));
        assert!(!s1.is_parallel_to(s3, 0.5));
        assert!(is_perpendicular(s1.dir(), s3.dir(), 0.5));
    }

    #[test]
    fn 点到线段投影会被夹住() {
        let s = Seg::new(Pt::new(0.0, 0.0), Pt::new(2.0, 0.0));
        let (t, q) = s.project(Pt::new(1.0, 3.0));
        assert!(close(t, 0.5));
        assert!(q.close(Pt::new(1.0, 0.0), 1e-3));

        // 超出端点时夹到端点，距离按端点算
        let (t2, q2) = s.project(Pt::new(5.0, 0.0));
        assert!(close(t2, 1.0));
        assert!(q2.close(Pt::new(2.0, 0.0), 1e-3));
    }

    #[test]
    fn 直线相交() {
        let p = line_intersect(
            Pt::new(0.0, 0.0),
            Pt::new(2.0, 2.0),
            Pt::new(0.0, 2.0),
            Pt::new(2.0, 0.0),
        )
        .expect("应当相交");
        assert!(p.close(Pt::new(1.0, 1.0), 1e-3));

        assert!(line_intersect(
            Pt::new(0.0, 0.0),
            Pt::new(2.0, 0.0),
            Pt::new(0.0, 1.0),
            Pt::new(2.0, 1.0),
        )
        .is_none());
    }

    #[test]
    fn 包围盒与法向平移() {
        let bb = Aabb::from_points([Pt::new(-1.0, 0.0), Pt::new(3.0, 4.0)]).unwrap();
        assert!(close(bb.width(), 4.0));
        assert!(close(bb.center().x, 1.0));

        let s = Seg::new(Pt::new(0.0, 0.0), Pt::new(2.0, 0.0));
        let up = s.offset(1.0);
        assert!(close(up.a.y, 1.0), "左侧法向应当朝 +y");
    }
}
