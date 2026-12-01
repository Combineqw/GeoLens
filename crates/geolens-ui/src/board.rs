//! 2D 画板：`egui::Painter` 直绘，无 WebView、无纹理图图集。
//!
//! 这里集中了所有“让手指和鼠标都觉得顺手”的细节：
//! * 数学坐标 ↔ 屏幕坐标的翻转只在这一层做；
//! * 拖动有投影约束、磁吸弹簧和 300ms 水波纹；
//! * 辅助线使用 350ms 光笔生长，线头带柔和琥珀光点；
//! * X 光干扰线在 250ms 内淡到 12%，骨干线保持原样；
//! * 所有长生命动效收敛后停止重绘，安静模式只保留基础淡入淡出。

use std::collections::{HashMap, HashSet};

use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape as EShape, Stroke,
    StrokeKind, Ui, Vec2,
};
use geolens_core::geom::Aabb;
use geolens_core::{Pt, Role, Session, Shape, ShapeId};

use crate::anim::{request_if_animating, LightPen, Ripple, Smooth1, Spring2};
use crate::layout::Breakpoint;
use crate::theme::Palette;

/// 数学坐标 → 屏幕坐标的映射。
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub rect: Rect,
    /// 每 1 个图形单位对应多少屏幕像素。
    pub scale: f32,
    /// 落在 `rect.center()` 上的图形坐标。
    pub origin: Pt,
}

impl View {
    pub fn fit(rect: Rect, bbox: Aabb, pad: f32) -> Self {
        let bw = bbox.width().max(1.0);
        let bh = bbox.height().max(1.0);
        let avail_w = (rect.width() - pad * 2.0).max(40.0);
        let avail_h = (rect.height() - pad * 2.0).max(40.0);
        let scale = (avail_w / bw).min(avail_h / bh).clamp(4.0, 260.0);
        Self {
            rect,
            scale,
            origin: bbox.center(),
        }
    }

    pub fn to_screen(&self, p: Pt) -> Pos2 {
        let c = self.rect.center();
        Pos2::new(
            c.x + (p.x - self.origin.x) * self.scale,
            c.y - (p.y - self.origin.y) * self.scale,
        )
    }

    pub fn to_math(&self, pos: Pos2) -> Pt {
        let c = self.rect.center();
        Pt::new(
            self.origin.x + (pos.x - c.x) / self.scale,
            self.origin.y + (c.y - pos.y) / self.scale,
        )
    }

    fn px(&self, units: f32) -> f32 {
        (units * self.scale).clamp(2.0, 400.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct DragTarget {
    id: ShapeId,
    point: Pt,
    magnet: f32,
}

/// 画板动画状态。所有状态都在 UI 层，几何内核只通过既有 `Session` API 更新。
#[derive(Default)]
pub struct Board {
    drag: Option<ShapeId>,
    drag_target: Option<DragTarget>,
    drag_spring: Spring2,
    drag_released: bool,
    last_snap: Option<ShapeId>,
    last_ripple_at: f64,

    /// 只在演示步出现的图元。
    reveal: HashSet<ShapeId>,
    /// 每个图元的显隐透明度。
    visibility: HashMap<ShapeId, Smooth1>,
    /// X 光透明度：干扰线目标值为 0.12。
    xray: HashMap<ShapeId, Smooth1>,
    /// 选中 / 图文联动高亮。
    glow: HashMap<ShapeId, Smooth1>,
    /// 角度接近 90° 时的方框形变量。
    square: HashMap<ShapeId, Smooth1>,
    /// 辅助线光笔。
    pens: HashMap<ShapeId, LightPen>,
    /// 点阵透明度随画板缩放平滑变化。
    grid_alpha: Smooth1,
    ripples: Vec<Ripple>,
}

impl Board {
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换关卡 / 重来时清掉所有动效状态。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        pal: &Palette,
        bp: Breakpoint,
        quiet: bool,
    ) {
        let size = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if rect.width() < 40.0 || rect.height() < 40.0 {
            return;
        }

        let painter = ui.painter_at(rect);
        let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.05);
        let now = ui.input(|i| i.time);
        let mut animating = false;

        let view = View::fit(rect.shrink(14.0), session.fig.bbox().expand(0.9), 16.0);

        // 点阵不闪烁，只随缩放平滑改变透明度。
        let grid_target = (view.scale / 120.0).clamp(0.32, 1.0);
        self.grid_alpha.set_target(grid_target);
        animating |= self.grid_alpha.update(dt);

        // ------------------------------------------------ 输入与磁吸弹簧
        let snap_px = bp.snap_radius();
        if resp.drag_started() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let mut best: Option<(ShapeId, f32)> = None;
                for id in session.fig.handles() {
                    if let Some(p) = session.point_of(id) {
                        let d = view.to_screen(p).distance(pos);
                        if d <= snap_px * 1.8 && best.map(|b| d < b.1).unwrap_or(true) {
                            best = Some((id, d));
                        }
                    }
                }
                self.drag = best.map(|b| b.0);
                if let Some(id) = self.drag {
                    if let Some(p) = session.point_of(id) {
                        self.drag_spring = Spring2::new(Vec2::new(p.x, p.y));
                    }
                    self.drag_target = None;
                    self.drag_released = false;
                    self.last_snap = None;
                }
            }
        }

        if let Some(id) = self.drag {
            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    self.drag_target = Some(DragTarget {
                        id,
                        point: view.to_math(pos),
                        magnet: snap_px / view.scale,
                    });
                    self.drag_released = false;
                }
            }
            if resp.drag_stopped() {
                self.drag_released = true;
            }
        }

        if let Some(target) = self.drag_target {
            self.drag_spring
                .retarget(Vec2::new(target.point.x, target.point.y));
            let moving = if quiet {
                self.drag_spring.smooth_update(dt, 18.0)
            } else {
                self.drag_spring.update(dt)
            };
            animating |= moving;

            let spring = self.drag_spring.value();
            let point = Pt::new(spring.x, spring.y);
            if let Some(out) = session.drag_to(target.id, point, target.magnet) {
                if !quiet && out.snapped.is_some() && out.pull > 0.55 {
                    let changed = self.last_snap != out.snapped;
                    if changed || now - self.last_ripple_at > 0.45 {
                        self.ripples
                            .push(Ripple::new(view.to_screen(out.pos), now, out.pull));
                        if self.ripples.len() > 4 {
                            self.ripples.remove(0);
                        }
                        self.last_ripple_at = now;
                    }
                }
                self.last_snap = out.snapped;
            } else {
                self.drag = None;
                self.drag_target = None;
                self.drag_released = false;
            }

            if self.drag_released && !moving {
                self.drag = None;
                self.drag_target = None;
                self.drag_released = false;
            }
        }

        // ------------------------------------------------ 动效目标
        let reveal_ids = session.reveal_only_shapes();
        self.reveal = reveal_ids.iter().copied().collect();
        let reveal_now = session.has_revealed() || session.demo;
        let hidden_ids = session.hidden_shapes();

        let mut glow_targets: Vec<ShapeId> = session.step().highlighted();
        glow_targets.extend(session.pinned_shapes());
        if let geolens_core::Feedback::Gentle { shapes, .. } = &session.feedback {
            glow_targets.extend(shapes.iter().copied());
        }

        for shape in &session.fig.shapes {
            let id = shape.id();
            let hidden = hidden_ids.contains(&id);
            let reveal_only = self.reveal.contains(&id);
            let visibility_target = if hidden || (reveal_only && !reveal_now) {
                0.0
            } else {
                1.0
            };
            let visibility = self
                .visibility
                .entry(id)
                .or_insert_with(|| Smooth1::new(visibility_target).with_rate(10.0));
            visibility.set_target(visibility_target);
            animating |= visibility.update(dt);

            if reveal_only && reveal_now {
                if !self.pens.contains_key(&id) {
                    self.pens.insert(
                        id,
                        if quiet {
                            LightPen::complete(now)
                        } else {
                            LightPen::start(now)
                        },
                    );
                    animating = true;
                }
            } else if reveal_only {
                self.pens.remove(&id);
            }

            let xray_target = if session.xray && !shape.core() {
                0.12
            } else {
                1.0
            };
            let xray = self
                .xray
                .entry(id)
                .or_insert_with(|| Smooth1::new(xray_target).with_rate(12.0));
            xray.set_target(xray_target);
            animating |= xray.update(dt);

            let glow_target = if glow_targets.contains(&id) { 1.0 } else { 0.0 };
            let glow = self
                .glow
                .entry(id)
                .or_insert_with(|| Smooth1::new(glow_target).with_rate(9.0));
            glow.set_target(glow_target);
            animating |= glow.update(dt);

            if let Shape::Arc { from, to, .. } = shape {
                let square_target = right_angle_amount((*to - *from).abs());
                let square = self
                    .square
                    .entry(id)
                    .or_insert_with(|| Smooth1::new(square_target).with_rate(12.0));
                square.set_target(square_target);
                animating |= square.update(dt);
            }
        }

        animating |= self.pens.values().any(|pen| pen.active(now));
        if quiet {
            self.ripples.clear();
            for pen in self.pens.values_mut() {
                *pen = LightPen::complete(now);
            }
        } else {
            self.ripples.retain(|ripple| ripple.active(now));
            animating |= !self.ripples.is_empty();
        }

        // ------------------------------------------------ 绘制
        self.paint_dot_grid(&painter, rect, pal);
        self.paint_fills(&painter, &view, session, pal);
        self.paint_lines(&painter, &view, session, pal, now, quiet);
        self.paint_points(&painter, &view, session, pal, now);
        paint_parallel_aliases(&painter, &view, session, pal);
        self.paint_ripples(&painter, pal, now);

        // 左上角模式徽标：一眼看出“这一步只用玩”，不必读说明。
        let mut badge = if session.finished {
            "已完成"
        } else {
            match session.kind() {
                geolens_core::StepKind::Explore { .. } => "只玩不考",
                geolens_core::StepKind::Reveal { .. } => "看演示",
                geolens_core::StepKind::Puzzle { .. } => "拼一拼",
                geolens_core::StepKind::Choice { .. } => "想一想",
            }
        }
        .to_string();
        if session.xray {
            badge.push_str(" · X 光骨架");
        }
        paint_badge(ui, &painter, &badge, rect, pal);

        // 可拖动顶点只留一圈静态提示环；导轨虚线和端点散点已移除，保持探索步干净。
        if !quiet && matches!(session.kind(), geolens_core::StepKind::Explore { .. }) {
            for id in session.fig.handles() {
                if let Some(p) = session.point_of(id) {
                    painter.circle_stroke(
                        view.to_screen(p),
                        snap_px * 0.62 + 1.5,
                        Stroke::new(1.0, pal.focus.gamma_multiply(0.20)),
                    );
                }
            }
        }

        request_if_animating(ui.ctx(), animating);
    }

    // ------------------------------------------------------------ 各层绘制

    fn opacity(&self, id: ShapeId) -> f32 {
        let visibility = self.visibility.get(&id).map(Smooth1::value).unwrap_or(1.0);
        let xray = self.xray.get(&id).map(Smooth1::value).unwrap_or(1.0);
        (visibility * xray).clamp(0.0, 1.0)
    }

    fn growth(&self, id: ShapeId, now: f64) -> f32 {
        if self.reveal.contains(&id) {
            self.pens
                .get(&id)
                .map(|pen| pen.progress(now))
                .unwrap_or(0.0)
        } else {
            1.0
        }
    }

    fn glow_strength(&self, shape: &Shape) -> f32 {
        let selected = self
            .glow
            .get(&shape.id())
            .map(Smooth1::value)
            .unwrap_or(0.0);
        let core = if shape.core() { 0.24 } else { 0.0 };
        selected.max(core).clamp(0.0, 1.0)
    }

    fn paint_dot_grid(&self, painter: &Painter, rect: Rect, pal: &Palette) {
        let step = 26.0;
        let alpha = self.grid_alpha.value().clamp(0.0, 1.0);
        let color = pal.grid_dot.gamma_multiply(alpha);
        let r = 0.85 + 0.25 * alpha;
        let mut y = rect.top() + step * 0.5;
        while y < rect.bottom() {
            let mut x = rect.left() + step * 0.5;
            while x < rect.right() {
                painter.circle_filled(Pos2::new(x, y), r, color);
                x += step;
            }
            y += step;
        }
    }

    fn paint_fills(&self, painter: &Painter, view: &View, session: &Session, pal: &Palette) {
        for shape in &session.fig.shapes {
            let opacity = self.opacity(shape.id());
            if opacity <= 0.001 {
                continue;
            }
            match shape {
                Shape::Poly { pts, role, .. } => {
                    if pts.len() < 3 {
                        continue;
                    }
                    let screen: Vec<Pos2> = pts.iter().map(|p| view.to_screen(*p)).collect();
                    painter.add(EShape::convex_polygon(
                        screen,
                        pal.role(*role).gamma_multiply(0.18 * opacity),
                        Stroke::NONE,
                    ));
                }
                Shape::Circ {
                    at, radius, role, ..
                } => {
                    painter.circle_filled(
                        view.to_screen(*at),
                        view.px(*radius),
                        pal.role(*role).gamma_multiply(0.12 * opacity),
                    );
                }
                _ => {}
            }
        }
    }

    fn paint_lines(
        &self,
        painter: &Painter,
        view: &View,
        session: &Session,
        pal: &Palette,
        now: f64,
        quiet: bool,
    ) {
        for shape in &session.fig.shapes {
            let id = shape.id();
            let opacity = self.opacity(id);
            let grow = self.growth(id, now);
            if opacity <= 0.001 || grow <= 0.001 {
                continue;
            }
            let glow = self.glow_strength(shape);
            let color = pal.role(shape.role());

            match shape {
                Shape::Seg {
                    a, b, dashed, role, ..
                } => {
                    let pa = view.to_screen(*a);
                    let mut pb = view.to_screen(*b);
                    if grow < 1.0 {
                        pb = pa + (pb - pa) * grow;
                    }
                    if glow > 0.01 {
                        paint_line_glow(painter, [pa, pb], color, opacity * glow);
                    }
                    let width = match role {
                        Role::Aux => 1.8,
                        Role::Focus | Role::Target => 2.6,
                        _ => 2.2,
                    };
                    let stroke = Stroke::new(width, color.gamma_multiply(opacity));
                    if *dashed {
                        painter.extend(EShape::dashed_line(&[pa, pb], stroke, 7.0, 5.5));
                    } else {
                        painter.line_segment([pa, pb], stroke);
                    }
                    if !quiet && matches!(role, Role::Aux) && grow < 0.999 {
                        paint_pen_head(painter, pa + (pb - pa) * grow, pal.aux, opacity);
                    }
                }
                Shape::Arc {
                    at,
                    radius,
                    from,
                    to,
                    ..
                } => {
                    let full_span = (*to - *from).max(0.1);
                    let span = full_span * grow;
                    let end = *from + span;
                    let steps = ((span / 6.0).ceil() as usize).clamp(3, 48);
                    let mut pts = Vec::with_capacity(steps + 1);
                    for i in 0..=steps {
                        let ang = *from + (end - *from) * i as f32 / steps as f32;
                        let rad = ang.to_radians();
                        let p = Pt::new(at.x + radius * rad.cos(), at.y + radius * rad.sin());
                        pts.push(view.to_screen(p));
                    }

                    // 低饱和角扇面：15% 透明度，既看清角的范围，又不压住图形。
                    let mut sector = Vec::with_capacity(steps + 2);
                    sector.push(view.to_screen(*at));
                    sector.extend(pts.iter().copied());
                    painter.add(EShape::convex_polygon(
                        sector,
                        color.gamma_multiply(0.15 * opacity),
                        Stroke::NONE,
                    ));

                    let square = self.square.get(&id).map(Smooth1::value).unwrap_or(0.0);
                    if glow > 0.01 {
                        paint_polyline_glow(painter, &pts, color, opacity * glow);
                    }
                    let width = if matches!(shape.role(), Role::Aux) {
                        1.6
                    } else {
                        2.0
                    };
                    painter.add(EShape::line(
                        pts.clone(),
                        Stroke::new(width, color.gamma_multiply(opacity * (1.0 - 0.88 * square))),
                    ));

                    if square > 0.01 {
                        paint_right_angle(
                            painter,
                            view,
                            *at,
                            *radius,
                            *from,
                            *to,
                            color,
                            opacity * square * grow,
                        );
                    }

                    if !quiet && matches!(shape.role(), Role::Aux) && grow < 0.999 {
                        if let Some(head) = pts.last() {
                            paint_pen_head(painter, *head, pal.aux, opacity);
                        }
                    }

                    // 角标：数字放在角平分线上，半径外一点。
                    if let Shape::Arc {
                        label: Some(label), ..
                    } = shape
                    {
                        if !label.is_empty() {
                            let mid = (*from + *to) * 0.5;
                            let rad = mid.to_radians();
                            let p = Pt::new(
                                at.x + (radius + 0.16) * rad.cos(),
                                at.y + (radius + 0.16) * rad.sin(),
                            );
                            painter.text(
                                view.to_screen(p),
                                Align2::CENTER_CENTER,
                                label,
                                FontId::proportional(13.5),
                                color.gamma_multiply(opacity * grow),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn paint_points(
        &self,
        painter: &Painter,
        view: &View,
        session: &Session,
        pal: &Palette,
        now: f64,
    ) {
        let center = session.fig.bbox().center();
        for shape in &session.fig.shapes {
            let id = shape.id();
            let opacity = self.opacity(id);
            let grow = self.growth(id, now);
            if opacity <= 0.001 || grow <= 0.01 {
                continue;
            }
            let glow = self.glow_strength(shape);
            let color = pal.role(shape.role()).gamma_multiply(opacity * grow);

            match shape {
                Shape::Dot {
                    at,
                    label,
                    draggable,
                    ..
                } => {
                    let c = view.to_screen(*at);
                    let base = if *draggable { 6.0 } else { 4.5 };
                    if *draggable && self.drag == Some(id) {
                        painter.circle_filled(c, 17.0, pal.focus.gamma_multiply(0.12 * opacity));
                    }
                    if glow > 0.01 {
                        painter.circle_filled(c, base + 11.0, color.gamma_multiply(0.06 * glow));
                        painter.circle_filled(c, base + 5.5, color.gamma_multiply(0.14 * glow));
                    }
                    if *draggable {
                        painter.circle_filled(
                            c,
                            base + 2.5,
                            pal.card.gamma_multiply(0.95 * opacity),
                        );
                        painter.circle_stroke(c, base + 2.5, Stroke::new(1.4, color));
                        painter.circle_filled(c, base - 1.0, color);
                    } else {
                        painter.circle_filled(c, base, color);
                    }
                    if let Some(text) = label {
                        let off = label_offset(at, center, 21.0);
                        painter.text(
                            c + off,
                            Align2::CENTER_CENTER,
                            text,
                            FontId::new(14.0, crate::fonts::strong_family()),
                            color,
                        );
                    }
                }
                Shape::Tag { at, text, .. } => {
                    painter.text(
                        view.to_screen(*at),
                        Align2::CENTER_CENTER,
                        text,
                        FontId::new(15.0, crate::fonts::strong_family()),
                        color,
                    );
                }
                _ => {}
            }
        }
    }

    fn paint_ripples(&self, painter: &Painter, pal: &Palette, now: f64) {
        for ripple in &self.ripples {
            ripple.paint(painter, pal.success, now);
        }
    }
}

/// 两层柔光：内层 14%、外层 6%，不使用模糊或高亮爆炸。
fn paint_line_glow(painter: &Painter, points: [Pos2; 2], color: Color32, strength: f32) {
    let strength = strength.clamp(0.0, 1.0);
    painter.line_segment(
        points,
        Stroke::new(15.0, color.gamma_multiply(0.06 * strength)),
    );
    painter.line_segment(
        points,
        Stroke::new(7.5, color.gamma_multiply(0.14 * strength)),
    );
}

fn paint_polyline_glow(painter: &Painter, points: &[Pos2], color: Color32, strength: f32) {
    let strength = strength.clamp(0.0, 1.0);
    painter.add(EShape::line(
        points.to_vec(),
        Stroke::new(14.0, color.gamma_multiply(0.06 * strength)),
    ));
    painter.add(EShape::line(
        points.to_vec(),
        Stroke::new(7.0, color.gamma_multiply(0.14 * strength)),
    ));
}

fn paint_pen_head(painter: &Painter, at: Pos2, color: Color32, opacity: f32) {
    painter.circle_filled(at, 5.0, color.gamma_multiply(0.10 * opacity));
    painter.circle_filled(at, 1.8, color.gamma_multiply(0.88 * opacity));
}

fn paint_right_angle(
    painter: &Painter,
    view: &View,
    at: Pt,
    radius: f32,
    from: f32,
    to: f32,
    color: Color32,
    alpha: f32,
) {
    let r = radius * 0.72;
    let a = from.to_radians();
    let b = to.to_radians();
    let (ux, uy) = (a.cos(), a.sin());
    let (vx, vy) = (b.cos(), b.sin());
    let p1 = Pt::new(at.x + ux * r, at.y + uy * r);
    let p2 = Pt::new(at.x + (ux + vx) * r, at.y + (uy + vy) * r);
    let p3 = Pt::new(at.x + vx * r, at.y + vy * r);
    painter.add(EShape::line(
        vec![view.to_screen(p1), view.to_screen(p2), view.to_screen(p3)],
        Stroke::new(2.0, color.gamma_multiply(alpha)),
    ));
}

/// 90° 附近 10° 范围内平滑变成直角方框。
fn right_angle_amount(span: f32) -> f32 {
    let closeness = 1.0 - ((span - 90.0).abs() / 10.0).clamp(0.0, 1.0);
    crate::anim::smoothstep(closeness)
}

/// 锯齿 / 铅笔头没有完整的 A、B、C、D 四个端点，直接在两条平行线上标 l₁ / l₂。
/// 只改 UI 标注，课程数据与几何求解保持不变。
fn paint_parallel_aliases(painter: &Painter, view: &View, session: &Session, pal: &Palette) {
    if !matches!(
        session.level.id.as_str(),
        "parallel-zigzag" | "parallel-pencil"
    ) {
        return;
    }

    for (id, label) in [(1u16, "l₁"), (2u16, "l₂")] {
        let Some(Shape::Seg { a, b, .. }) = session.fig.get(id) else {
            continue;
        };
        let mut pa = view.to_screen(*a);
        let mut pb = view.to_screen(*b);
        if pa.x > pb.x {
            std::mem::swap(&mut pa, &mut pb);
        }
        let delta = pb - pa;
        if delta.length() < 1.0 {
            continue;
        }
        let dir = delta.normalized();
        let mut normal = Vec2::new(-dir.y, dir.x);
        if (id == 1 && normal.y > 0.0) || (id == 2 && normal.y < 0.0) {
            normal = -normal;
        }
        let pos = pa + delta * 0.09 + normal * 18.0;
        painter.text(
            pos,
            Align2::CENTER_CENTER,
            label,
            FontId::new(14.0, crate::fonts::strong_family()),
            pal.given.gamma_multiply(0.92),
        );
    }
}

/// 标签相对顶点的偏移：朝远离图形中心的方向挪 18px。
fn label_offset(at: &Pt, center: Pt, dist: f32) -> Vec2 {
    let d = center.to(*at);
    let len = d.len();
    if len < 1e-3 {
        return Vec2::new(dist * 0.6, -dist * 0.7);
    }
    let dir = Vec2::new(d.x / len, -d.y / len);
    dir * dist
}

/// 画板左上角的小徽标（不占布局，直接用 painter 画）。
fn paint_badge(ui: &Ui, painter: &Painter, text: &str, rect: Rect, pal: &Palette) {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), FontId::proportional(12.5), pal.text_dim);
    let pad = Vec2::new(9.0, 5.0);
    let box_rect = Rect::from_min_size(
        rect.left_top() + Vec2::new(12.0, 12.0),
        galley.size() + pad * 2.0,
    );
    painter.rect_filled(
        box_rect,
        CornerRadius::same(9),
        pal.card.gamma_multiply(0.90),
    );
    painter.rect_stroke(
        box_rect,
        CornerRadius::same(9),
        Stroke::new(1.0, pal.hairline),
        StrokeKind::Inside,
    );
    painter.galley(box_rect.min + pad, galley, pal.text_dim);
}

/// 供 app 使用的画布底色。
pub fn canvas_color(p: &Palette) -> Color32 {
    p.canvas
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::EPSILON;
    use geolens_core::geom::Aabb;

    #[test]
    fn 坐标往返不丢精度且_y_轴翻转正确() {
        let rect = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(600.0, 400.0));
        let bbox = Aabb {
            min: Pt::new(-1.0, -2.0),
            max: Pt::new(3.0, 2.0),
        };
        let v = View::fit(rect, bbox, 10.0);

        let c = v.to_screen(bbox.center());
        assert!((c.x - rect.center().x).abs() < 1e-3);
        assert!((c.y - rect.center().y).abs() < 1e-3);

        for p in [Pt::new(-1.0, -2.0), Pt::new(3.0, 2.0), Pt::new(0.5, 0.0)] {
            let back = v.to_math(v.to_screen(p));
            assert!(back.close(p, 1e-3), "{p:?} 往返丢失精度 → {back:?}");
        }

        assert!(
            v.to_screen(Pt::new(0.0, 2.0)).y < v.to_screen(Pt::new(0.0, -2.0)).y,
            "屏幕 y 轴没有翻转"
        );
    }

    #[test]
    fn 直角形变只在九十度附近出现() {
        assert!((right_angle_amount(90.0) - 1.0).abs() <= EPSILON);
        assert!((right_angle_amount(85.0) - 0.5).abs() <= EPSILON);
        assert_eq!(right_angle_amount(70.0), 0.0);
    }
}
