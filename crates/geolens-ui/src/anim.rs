//! 统一管理界面里的短生命周期动效。
//!
//! 这里只依赖 `egui`，不碰几何内核：
//! * [`Smooth1`]：指数平滑，用于淡入淡出、X 光、点阵和直角形变；
//! * [`Spring1`] / [`Spring2`]：阻尼弹簧，用于进度胶囊和磁吸跟手；
//! * [`LightPen`]：350ms 的辅助线光笔生长；
//! * [`Ripple`]：300ms 的触控水波纹；
//! * [`ConfettiBurst`]：通关时 8~12 颗低饱和几何碎片。
//!
//! 所有动画都以 `> 0.001` 为收敛阈值；收敛后由调用方停止请求重绘。

use egui::{Color32, Context, Painter, Pos2, Rect, Shape as EShape, Stroke, Vec2};

/// 动画收敛阈值。位置、透明度、速度都低于这个量级时视为静止。
pub const EPSILON: f32 = 0.001;

/// 指数平滑：帧率无关，永远不过冲。
pub fn damp(current: f32, target: f32, dt: f32, rate: f32) -> f32 {
    let k = 1.0 - (-rate.max(0.0) * dt.max(0.0)).exp();
    current + (target - current) * k
}

/// 0..1 的平滑阶跃。
pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 光笔使用的缓出曲线：起步柔和，收尾干净。
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// 一维指数平滑状态。
#[derive(Clone, Copy, Debug)]
pub struct Smooth1 {
    value: f32,
    target: f32,
    rate: f32,
}

impl Default for Smooth1 {
    fn default() -> Self {
        Self::new(1.0)
    }
}

impl Smooth1 {
    pub fn new(value: f32) -> Self {
        Self {
            value,
            target: value,
            rate: 12.0,
        }
    }

    pub fn with_rate(mut self, rate: f32) -> Self {
        self.rate = rate;
        self
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
    }

    /// 返回 `true` 表示还没收敛，调用方应继续请求下一帧。
    pub fn update(&mut self, dt: f32) -> bool {
        self.value = damp(self.value, self.target, dt, self.rate);
        if (self.target - self.value).abs() <= EPSILON {
            self.value = self.target;
            false
        } else {
            true
        }
    }
}

/// 一维阻尼弹簧。默认参数略有弹性，但不会来回弹很久。
#[derive(Clone, Copy, Debug)]
pub struct Spring1 {
    value: f32,
    velocity: f32,
    target: f32,
    stiffness: f32,
    damping: f32,
}

impl Spring1 {
    pub fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            stiffness: 520.0,
            damping: 30.0,
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn retarget(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn update(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0, 0.033);
        let accel = (self.target - self.value) * self.stiffness - self.velocity * self.damping;
        self.velocity += accel * dt;
        self.value += self.velocity * dt;

        if (self.target - self.value).abs() <= EPSILON && self.velocity.abs() <= 0.01 {
            self.snap(self.target);
            false
        } else {
            true
        }
    }

    /// 安静模式改用无过冲的指数平滑。
    pub fn smooth_update(&mut self, dt: f32, rate: f32) -> bool {
        self.velocity = 0.0;
        self.value = damp(self.value, self.target, dt, rate);
        if (self.target - self.value).abs() <= EPSILON {
            self.snap(self.target);
            false
        } else {
            true
        }
    }
}

/// 二维阻尼弹簧，供磁吸输入使用。
#[derive(Clone, Copy, Debug, Default)]
pub struct Spring2 {
    value: Vec2,
    velocity: Vec2,
    target: Vec2,
    stiffness: f32,
    damping: f32,
}

impl Spring2 {
    pub fn new(value: Vec2) -> Self {
        Self {
            value,
            velocity: Vec2::ZERO,
            target: value,
            stiffness: 420.0,
            damping: 30.0,
        }
    }

    pub fn value(&self) -> Vec2 {
        self.value
    }

    pub fn retarget(&mut self, target: Vec2) {
        self.target = target;
    }

    pub fn snap(&mut self, value: Vec2) {
        self.value = value;
        self.target = value;
        self.velocity = Vec2::ZERO;
    }

    pub fn update(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0, 0.033);
        let accel = (self.target - self.value) * self.stiffness - self.velocity * self.damping;
        self.velocity += accel * dt;
        self.value += self.velocity * dt;

        if (self.target - self.value).length() <= EPSILON && self.velocity.length() <= 0.02 {
            self.snap(self.target);
            false
        } else {
            true
        }
    }

    /// 安静模式改用无过冲的指数平滑，保留跟手感但去掉弹簧回弹。
    pub fn smooth_update(&mut self, dt: f32, rate: f32) -> bool {
        self.velocity = Vec2::ZERO;
        let k = 1.0 - (-rate.max(0.0) * dt.max(0.0)).exp();
        self.value += (self.target - self.value) * k;
        if (self.target - self.value).length() <= EPSILON {
            self.snap(self.target);
            false
        } else {
            true
        }
    }
}

/// 辅助线光笔：从起点到终点，固定 350ms。
#[derive(Clone, Copy, Debug)]
pub struct LightPen {
    born: f64,
    duration: f32,
}

impl LightPen {
    pub fn start(now: f64) -> Self {
        Self {
            born: now,
            duration: 0.35,
        }
    }

    /// 安静模式不使用“生长”，只让图元随着透明度淡入。
    pub fn complete(now: f64) -> Self {
        Self {
            born: now,
            duration: 0.0,
        }
    }

    pub fn progress(&self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            return 1.0;
        }
        let t = ((now - self.born) as f32 / self.duration).clamp(0.0, 1.0);
        ease_out_cubic(t)
    }

    pub fn active(&self, now: f64) -> bool {
        let age = now - self.born;
        age >= 0.0 && age < self.duration as f64
    }
}

/// 一圈 300ms 的淡色水波纹。坐标使用屏幕坐标，避免画板缩放时跳动。
#[derive(Clone, Copy, Debug)]
pub struct Ripple {
    center: Pos2,
    born: f64,
    strength: f32,
    duration: f32,
}

impl Ripple {
    pub fn new(center: Pos2, born: f64, strength: f32) -> Self {
        Self {
            center,
            born,
            strength: strength.clamp(0.0, 1.0),
            duration: 0.30,
        }
    }

    pub fn active(&self, now: f64) -> bool {
        let age = now - self.born;
        age >= 0.0 && age < self.duration as f64
    }

    pub fn paint(&self, painter: &Painter, color: Color32, now: f64) {
        let age = (now - self.born) as f32;
        if age < 0.0 || age >= self.duration {
            return;
        }
        let t = age / self.duration;
        let radius = 10.0 + 22.0 * ease_out_cubic(t);
        let alpha = 0.52 * (1.0 - t).powi(2) * self.strength;
        painter.circle_stroke(
            self.center,
            radius,
            Stroke::new(1.5, color.gamma_multiply(alpha)),
        );
    }
}

/// 顶部进度圆点的动画状态：当前项从圆点弹性拉成胶囊。
#[derive(Clone, Copy, Debug)]
pub struct StepDotsAnim {
    position: Spring1,
    current: usize,
}

impl Default for StepDotsAnim {
    fn default() -> Self {
        Self {
            position: Spring1::new(1.0),
            current: 1,
        }
    }
}

impl StepDotsAnim {
    pub fn update(&mut self, current: usize, dt: f32, quiet: bool) -> bool {
        let target = current.max(1) as f32;
        if self.current != current {
            self.position.retarget(target);
            self.current = current;
        }
        if quiet {
            self.position.smooth_update(dt, 14.0)
        } else {
            self.position.update(dt)
        }
    }

    /// 第 `step` 项（1 起）此刻的胶囊程度 0..1。
    pub fn influence(&self, step: usize) -> f32 {
        let d = (self.position.value() - step as f32).abs();
        smoothstep(1.0 - d)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fragment {
    Dot,
    Triangle,
    Square,
}

#[derive(Clone, Copy, Debug)]
struct Particle {
    origin: Pos2,
    velocity: Vec2,
    born: f64,
    life: f32,
    size: f32,
    angle: f32,
    spin: f32,
    color: Color32,
    fragment: Fragment,
}

/// 通关时的一次性微彩屑。不阻塞界面，生命周期结束后自动清空。
#[derive(Clone, Debug, Default)]
pub struct ConfettiBurst {
    particles: Vec<Particle>,
}

impl ConfettiBurst {
    /// 在按钮周围散开 10 颗低饱和迷你几何碎片。
    pub fn spawn(&mut self, around: Rect, now: f64, colors: [Color32; 4]) {
        self.clear();
        for i in 0..10usize {
            let seed = i as f32 + 1.0;
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let origin = Pos2::new(
                around.center().x
                    + side * around.width() * (0.12 + 0.30 * fract(seed * 0.618_033_9)),
                around.top() + around.height() * (0.08 + 0.32 * fract(seed * 0.377_964)),
            );
            let angle =
                -std::f32::consts::FRAC_PI_2 + side * (0.28 + 0.82 * fract(seed * 0.713_271));
            let speed = 42.0 + 38.0 * fract(seed * 0.419_123);
            let fragment = match i % 3 {
                0 => Fragment::Dot,
                1 => Fragment::Triangle,
                _ => Fragment::Square,
            };
            self.particles.push(Particle {
                origin,
                velocity: Vec2::new(angle.cos(), angle.sin()) * speed,
                born: now,
                life: 1.05 + 0.45 * fract(seed * 0.307_771),
                size: 2.2 + 1.6 * fract(seed * 0.557_319),
                angle: angle + std::f32::consts::PI,
                spin: side * (2.0 + 4.0 * fract(seed * 0.891_337)),
                color: colors[i % colors.len()].gamma_multiply(0.58),
                fragment,
            });
        }
    }

    pub fn clear(&mut self) {
        self.particles.clear();
    }

    /// 清掉已经落完的碎片，避免静止后仍保留无效状态。
    pub fn retain_active(&mut self, now: f64) {
        self.particles.retain(|p| {
            let age = now - p.born;
            age >= 0.0 && age < p.life as f64
        });
    }

    pub fn is_empty(&self) -> bool {
        self.particles.is_empty()
    }

    pub fn active(&self, now: f64) -> bool {
        self.particles.iter().any(|p| {
            let age = now - p.born;
            age >= 0.0 && age < p.life as f64
        })
    }

    pub fn paint(&self, painter: &Painter, now: f64) {
        for p in &self.particles {
            let age = (now - p.born) as f32;
            if age < 0.0 || age >= p.life {
                continue;
            }
            let t = age / p.life;
            let pos = p.origin + p.velocity * age + Vec2::new(0.0, 72.0 * age * age);
            let alpha = 0.62 * (1.0 - t).powi(2);
            let color = p.color.gamma_multiply(alpha);
            let angle = p.angle + p.spin * age;
            match p.fragment {
                Fragment::Dot => {
                    painter.circle_filled(pos, p.size * 0.55, color);
                }
                Fragment::Triangle => {
                    painter.add(EShape::convex_polygon(
                        polygon_points(pos, p.size, angle, 3),
                        color,
                        Stroke::NONE,
                    ));
                }
                Fragment::Square => {
                    painter.add(EShape::convex_polygon(
                        polygon_points(pos, p.size, angle, 4),
                        color,
                        Stroke::NONE,
                    ));
                }
            }
        }
    }
}

/// 只有动画仍未收敛时才请求下一帧；静止画面不保持 16ms 心跳。
pub fn request_if_animating(ctx: &Context, active: bool) {
    if active {
        ctx.request_repaint();
    }
}

fn fract(v: f32) -> f32 {
    v - v.floor()
}

fn polygon_points(center: Pos2, radius: f32, angle: f32, sides: usize) -> Vec<Pos2> {
    let mut points = Vec::with_capacity(sides);
    for i in 0..sides {
        let a = angle + std::f32::consts::TAU * i as f32 / sides as f32;
        points.push(center + Vec2::new(a.cos(), a.sin()) * radius);
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 指数平滑会在阈值内收敛() {
        let mut value = Smooth1::new(0.0);
        value.set_target(1.0);
        let mut active = true;
        for _ in 0..240 {
            active = value.update(1.0 / 60.0);
        }
        assert!(!active);
        assert!((value.value() - 1.0).abs() <= EPSILON);
    }

    #[test]
    fn 弹簧最终停在目标且不会永久抖动() {
        let mut spring = Spring1::new(0.0);
        spring.retarget(3.0);
        let mut active = true;
        for _ in 0..240 {
            active = spring.update(1.0 / 60.0);
        }
        assert!(!active);
        assert!((spring.value() - 3.0).abs() <= EPSILON);
    }

    #[test]
    fn 光笔在三百五十毫秒后完成() {
        let pen = LightPen::start(10.0);
        assert!(pen.active(10.0));
        assert!(pen.progress(10.175) > 0.0);
        assert!(!pen.active(10.35));
        assert!((pen.progress(10.35) - 1.0).abs() <= EPSILON);

        let quiet_pen = LightPen::complete(10.0);
        assert!(!quiet_pen.active(10.0));
        assert_eq!(quiet_pen.progress(10.0), 1.0);
    }

    #[test]
    fn 安静模式弹簧只平滑收敛不过冲() {
        let mut spring = Spring2::new(Vec2::ZERO);
        spring.retarget(Vec2::new(3.0, 4.0));
        let mut active = true;
        let mut previous = spring.value();
        for _ in 0..240 {
            active = spring.smooth_update(1.0 / 60.0, 18.0);
            let current = spring.value();
            assert!(current.x >= previous.x && current.y >= previous.y);
            previous = current;
        }
        assert!(!active);
        assert!((spring.value() - Vec2::new(3.0, 4.0)).length() <= EPSILON);
    }

    #[test]
    fn 彩屑只存活一个短周期() {
        let mut burst = ConfettiBurst::default();
        let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(120.0, 46.0));
        burst.spawn(rect, 5.0, [Color32::BLUE; 4]);
        assert_eq!(burst.particles.len(), 10);
        assert!(burst.active(5.2));
        assert!(!burst.active(6.6));
        burst.retain_active(6.6);
        assert!(burst.is_empty());
    }
}
