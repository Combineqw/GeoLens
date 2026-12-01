//! 2D 画板：`egui::Painter` 直绘，无 WebView、无纹理图集。
//!
//! 这里集中了所有“让手指和鼠标都觉得顺手”的细节：
//! * 数学坐标 ↔ 屏幕坐标的翻转只在这一层做；
//! * 拖动有**投影约束**（只能沿线滑动）和**磁吸**（靠近关键点轻轻吸住 + 水波纹）；
//! * 所有动效都用阻尼插值（指数趋近），没有一帧跳变、没有闪烁；
//! * X 光模式下干扰线淡到 15%，骨干线保持原样。

use std::collections::HashMap;

use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape as EShape, Stroke, Ui, Vec2};
use geolens_core::geom::Aabb;
use geolens_core::{Pt, Role, Session, Shape, ShapeId};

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
            self.origin.y - (pos.y - c.y) / self.scale,
        )
    }

    fn px(&self, units: f32) -> f32 {
        (units * self.scale).clamp(2.0, 400.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct Ripple {
    at: Pt,
    born: f64,
}

#[derive(Default)]
pub struct Board {
    drag: Option<ShapeId>,
    /// 辅助线生长进度 0..1（阻尼插值）。
    grow: HashMap<ShapeId, f32>,
    /// 高亮脉冲强度 0..1（阻尼插值）。
    glow: HashMap<ShapeId, f32>,
    ripple: Option<Ripple>,
}

impl Board {
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换关卡 / 重来时清掉所有动效状态。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn show(&mut self, ui: &mut Ui, session: &mut Session, pal: &Palette, bp: Breakpoint) {
        let size = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if rect.width() < 40.0 || rect.height() < 40.0 {
            return;
        }

        let painter = ui.painter_at(rect);
        let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.05);
        let now = ui.input(|i| i.time);

        // 点阵背景：极淡，只提供“这是一块可以动手的板子”的暗示。
        self.paint_dot_grid(&painter, rect, pal);

        let view = View::fit(rect.shrink(14.0), session.fig.bbox().expand(0.9), 16.0);

        // ------------------------------------------------ 输入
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
            }
        }

        if let Some(id) = self.drag {
            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let target = view.to_math(pos);
                    // 磁吸半径与触控半径一致：手指拖不准时，图形替你找准。
                    let magnet = snap_px / view.scale;
                    if let Some(out) = session.drag_to(id, target, magnet) {
                        if out.snapped.is_some() && out.pull > 0.55 {
                            self.ripple = Some(Ripple { at: out.pos, born: now });
                        }
                    }
                }
                ui.ctx().request_repaint();
            }
            if resp.drag_stopped() || !resp.dragged() {
                self.drag = None;
            }
        }

        // ------------------------------------------------ 动效目标
        // “只属于演示”的图形（辅助线、结论标签）：平时完全隐形，
        // 只有走到演示步骤、或者用户点了「直接演示」时才生长出来。
        let reveal_ids = session.reveal_only_shapes();
        let reveal_now = session.has_revealed() || session.demo;
        let hidden_ids = session.hidden_shapes();

        let mut glow_targets: Vec<ShapeId> = session.step().highlighted();
        glow_targets.extend(session.pinned_shapes());
        if let geolens_core::Feedback::Gentle { shapes, .. } = &session.feedback {
            glow_targets.extend(shapes.iter().copied());
        }

        for id in session.fig.shapes.iter().map(|s| s.id()) {
            let target_grow = if hidden_ids.contains(&id) {
                0.0
            } else if reveal_ids.contains(&id) {
                if reveal_now {
                    1.0
                } else {
                    0.0
                }
            } else {
                1.0
            };
            let g = self.grow.entry(id).or_insert(target_grow);
            *g = damp(*g, target_grow, dt, 7.0);

            let target_glow = if glow_targets.contains(&id) { 1.0 } else { 0.0 };
            let e = self.glow.entry(id).or_insert(0.0);
            *e = damp(*e, target_glow, dt, 9.0);
        }
        if self.grow.values().any(|v| *v > 0.001 && *v < 0.999) {
            ui.ctx().request_repaint();
        }

        // ------------------------------------------------ 绘制
        self.paint_fills(&painter, &view, session, pal);
        self.paint_lines(&painter, &view, session, pal, now);
        self.paint_points(&painter, &view, session, pal, now);
        self.paint_ripple(&painter, &view, pal, now);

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

        if session.fig.handles().is_empty() {
            return;
        }
        // 探索步：把“这个点能往哪儿拖”描出来（极淡虚线 + 两端小刻度）。
        // 没有它，导轨式拖动会变成“手指按上去发现只能横着走”的谜题。
        if matches!(session.kind(), geolens_core::StepKind::Explore { .. }) {
            for id in session.fig.handles() {
                let Some(binding) = session.level.binding_for(id) else {
                    continue;
                };
                let rail = binding.track.or_else(|| {
                    match binding.on.and_then(|sid| session.fig.get(sid)) {
                        Some(Shape::Seg { a, b, .. }) => Some(geolens_core::geom::Seg::new(*a, *b)),
                        _ => None,
                    }
                });
                let Some(rail) = rail else { continue };
                let a = view.to_screen(rail.a);
                let b = view.to_screen(rail.b);
                painter.extend(EShape::dashed_line(
                    &[a, b],
                    Stroke::new(1.2, pal.focus.gamma_multiply(0.22)),
                    4.0,
                    6.0,
                ));
                for p in [a, b] {
                    painter.circle_filled(p, 2.0, pal.focus.gamma_multiply(0.35));
                }
            }
        }

        // 可拖动的顶点在探索步骤里给一圈极淡的呼吸环，提示“这里能动手”。
        if matches!(session.kind(), geolens_core::StepKind::Explore { .. }) {
            for id in session.fig.handles() {
                if let Some(p) = session.point_of(id) {
                    let c = view.to_screen(p);
                    let breath = 0.55 + 0.45 * ((now * 1.9) as f32).sin();
                    painter.circle_stroke(
                        c,
                        snap_px * 0.62 + 2.0 * breath,
                        Stroke::new(1.0, pal.focus.gamma_multiply(0.18 + 0.16 * breath)),
                    );
                }
            }
        }
    }

    // ------------------------------------------------------------ 各层绘制

    fn paint_dot_grid(&self, painter: &Painter, rect: Rect, pal: &Palette) {
        let step = 26.0;
        let r = 1.0;
        let mut y = rect.top() + step * 0.5;
        while y < rect.bottom() {
            let mut x = rect.left() + step * 0.5;
            while x < rect.right() {
                painter.circle_filled(Pos2::new(x, y), r, pal.grid_dot);
                x += step;
            }
            y += step;
        }
    }

    fn paint_fills(&self, painter: &Painter, view: &View, session: &Session, pal: &Palette) {
        for shape in &session.fig.shapes {
            match shape {
                Shape::Poly { pts, role, .. } => {
                    if pts.len() < 3 {
                        continue;
                    }
                    let screen: Vec<Pos2> = pts.iter().map(|p| view.to_screen(*p)).collect();
                    painter.add(EShape::convex_polygon(
                        screen,
                        pal.role(*role).gamma_multiply(0.18),
                        Stroke::NONE,
                    ));
                }
                Shape::Circ { at, radius, role, .. } => {
                    let c = view.to_screen(*at);
                    painter.circle_filled(c, view.px(*radius), pal.role(*role).gamma_multiply(0.12));
                }
                _ => {}
            }
        }
    }

    fn paint_lines(&self, painter: &Painter, view: &View, session: &Session, pal: &Palette, now: f64) {
        let pulse = 0.6 + 0.4 * ((now * 2.4) as f32).sin();

        for shape in &session.fig.shapes {
            let id = shape.id();
            let dim = if session.xray && !shape.core() { 0.15 } else { 1.0 };
            let grow = self.grow.get(&id).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            if grow <= 0.001 {
                continue;
            }
            let glow = self.glow.get(&id).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let color = pal.role(shape.role());

            match shape {
                Shape::Seg { a, b, dashed, role, .. } => {
                    let pa = view.to_screen(*a);
                    let mut pb = view.to_screen(*b);
                    if grow < 1.0 {
                        pb = pa + (pb - pa) * grow;
                    }
                    // 高亮：先铺一层很淡的宽描边，形成“柔和发光”而不是光晕爆炸
                    if glow > 0.02 {
                        painter.line_segment(
                            [pa, pb],
                            Stroke::new(9.0, color.gamma_multiply(0.10 * glow * pulse * dim)),
                        );
                    }
                    let width = match role {
                        Role::Aux => 1.8,
                        Role::Focus | Role::Target => 2.6,
                        _ => 2.2,
                    };
                    let stroke = Stroke::new(width, color.gamma_multiply(dim));
                    if *dashed {
                        let dash = 7.0;
                        let gap = 5.5;
                        painter.extend(EShape::dashed_line(&[pa, pb], stroke, dash, gap));
                    } else {
                        painter.line_segment([pa, pb], stroke);
                    }
                }
                Shape::Arc { at, radius, from, to, .. } => {
                    let span = (*to - *from).max(0.1) * grow;
                    let (from, to) = (*from, *from + span);
                    let steps = ((span / 6.0).ceil() as usize).clamp(3, 48);
                    let mut pts = Vec::with_capacity(steps + 1);
                    for i in 0..=steps {
                        let ang = from + (to - from) * i as f32 / steps as f32;
                        let rad = ang.to_radians();
                        let p = Pt::new(at.x + radius * rad.cos(), at.y + radius * rad.sin());
                        pts.push(view.to_screen(p));
                    }
                    if glow > 0.02 {
                        painter.add(EShape::line(
                            pts.clone(),
                            Stroke::new(8.0, color.gamma_multiply(0.09 * glow * pulse * dim)),
                        ));
                    }
                    let width = if matches!(shape.role(), Role::Aux) { 1.6 } else { 2.0 };
                    painter.add(EShape::line(
                        pts,
                        Stroke::new(width, color.gamma_multiply(dim)),
                    ));

                    // 角标：数字放在角平分线上，半径外一点
                    if let Shape::Arc { label: Some(label), .. } = shape {
                        if !label.is_empty() {
                            let mid = (from + to) * 0.5;
                            let rad = mid.to_radians();
                            let p = Pt::new(
                                at.x + (radius + 0.42) * rad.cos(),
                                at.y + (radius + 0.42) * rad.sin(),
                            );
                            painter.text(
                                view.to_screen(p),
                                Align2::CENTER_CENTER,
                                label,
                                FontId::proportional(13.5),
                                color.gamma_multiply(dim),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn paint_points(&self, painter: &Painter, view: &View, session: &Session, pal: &Palette, now: f64) {
        let pulse = 0.6 + 0.4 * ((now * 2.4) as f32).sin();
        let center = session.fig.bbox().center();
        for shape in &session.fig.shapes {
            let id = shape.id();
            let dim = if session.xray && !shape.core() { 0.2 } else { 1.0 };
            let grow = self.grow.get(&id).copied().unwrap_or(1.0).clamp(0.0, 1.0);
            if grow <= 0.01 {
                continue;
            }
            let glow = self.glow.get(&id).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let color = pal.role(shape.role()).gamma_multiply(dim);

            match shape {
                Shape::Dot { at, label, draggable, .. } => {
                    let c = view.to_screen(*at);
                    let base = if *draggable { 6.0 } else { 4.5 };
                    if *draggable && self.drag == Some(id) {
                        painter.circle_filled(c, 17.0, pal.focus.gamma_multiply(0.14));
                    }
                    if glow > 0.02 {
                        painter.circle_filled(
                            c,
                            base + 7.0 * glow * pulse,
                            color.gamma_multiply(0.10 * glow),
                        );
                    }
                    if *draggable {
                        painter.circle_filled(c, base + 2.5, pal.card.gamma_multiply(0.95));
                        painter.circle_stroke(c, base + 2.5, Stroke::new(1.4, color));
                        painter.circle_filled(c, base - 1.0, color);
                    } else {
                        painter.circle_filled(c, base, color);
                    }
                    if let Some(text) = label {
                        // 标签朝**远离图形中心**的方向偏移：既不压线，也不用垫底色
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
                        color.gamma_multiply(grow),
                    );
                }
                _ => {}
            }
        }
    }

    fn paint_ripple(&self, painter: &Painter, view: &View, pal: &Palette, now: f64) {
        let Some(ripple) = self.ripple else { return };
        let age = (now - ripple.born) as f32;
        if !(0.0..0.9).contains(&age) {
            return;
        }
        let t = age / 0.9;
        let r = 14.0 + 26.0 * t;
        painter.circle_stroke(
            view.to_screen(ripple.at),
            r,
            Stroke::new(1.6, pal.success.gamma_multiply(0.5 * (1.0 - t))),
        );
    }
}

/// 指数阻尼：`dt` 越大追得越快，但永远不会过冲。
fn damp(current: f32, target: f32, dt: f32, rate: f32) -> f32 {
    let k = 1.0 - (-rate * dt).exp();
    current + (target - current) * k
}

/// 标签相对顶点的偏移：朝远离图形中心的方向挪 18px。
///
/// 这样 A/B 在线的两端往外、G/H 在内部也各走各的，不会压在线上，
/// 也就不需要给文字垫底色（垫底色会把线切断，看起来像断线）。
fn label_offset(at: &Pt, center: Pt, dist: f32) -> Vec2 {
    let d = center.to(*at);
    let len = d.len();
    if len < 1e-3 {
        return Vec2::new(dist * 0.6, -dist * 0.7);
    }
    let dir = Vec2::new(d.x / len, -d.y / len); // 屏幕 y 轴朝下
    dir * dist
}

/// 画板左上角的小徽标（不占布局，直接用 painter 画）。
fn paint_badge(ui: &Ui, painter: &Painter, text: &str, rect: Rect, pal: &Palette) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(12.5), pal.text_dim);
    let pad = Vec2::new(9.0, 5.0);
    let box_rect = Rect::from_min_size(
        rect.left_top() + Vec2::new(12.0, 12.0),
        galley.size() + pad * 2.0,
    );
    painter.rect_filled(box_rect, CornerRadius::same(9), pal.card.gamma_multiply(0.90));
    painter.rect_stroke(
        box_rect,
        CornerRadius::same(9),
        Stroke::new(1.0, pal.hairline),
        egui::StrokeKind::Inside,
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
    use geolens_core::geom::Aabb;

    #[test]
    fn 坐标往返不丢精度且_y_轴翻转正确() {
        let rect = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(600.0, 400.0));
        let bbox = Aabb {
            min: Pt::new(-1.0, -2.0),
            max: Pt::new(3.0, 2.0),
        };
        let v = View::fit(rect, bbox, 10.0);

        // 图形中心映射到画板中心
        let c = v.to_screen(bbox.center());
        assert!((c.x - rect.center().x).abs() < 1e-3);
        assert!((c.y - rect.center().y).abs() < 1e-3);

        // 往返
        for p in [Pt::new(-1.0, -2.0), Pt::new(3.0, 2.0), Pt::new(0.5, 0.0)] {
            let back = v.to_math(v.to_screen(p));
            assert!(back.close(p, 1e-3), "{p:?} 往返丢失精度 → {back:?}");
        }

        // 数学上更高的点，屏幕上更靠上（y 轴翻转只能发生在这一层）
        assert!(
            v.to_screen(Pt::new(0.0, 2.0)).y < v.to_screen(Pt::new(0.0, -2.0)).y,
            "屏幕 y 轴没有翻转"
        );
    }
}
