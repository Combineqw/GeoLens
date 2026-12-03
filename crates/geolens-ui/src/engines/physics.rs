//! 暗室物理实验室：棱镜色散、稀有气体光谱与匀强磁场洛伦兹力。
//!
//! 三个场景共享同一套 `AppCommand` 入口。光学与光谱使用轻量矢量辉光，
//! 只有洛伦兹粒子存活时 `update` 才请求下一帧，避免静置持续高帧率重绘。

use std::collections::VecDeque;
use std::path::PathBuf;

use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};

use super::{ActionSpec, EngineCtx, EngineOutcome, EngineSnapshot, LabEngine, Readout, Subject};
use crate::app_bus::{
    AppCommand, PhysicsCommand, PhysicsParticleKind, PhysicsScene, PhysicsSnapshot,
    PhysicsSpectralLine, PrismMaterial, RareGas,
};
use crate::widgets;

const HELIUM_D_NM: f32 = 587.6;
const HELIUM_F_NM: f32 = 486.1;
const HELIUM_C_NM: f32 = 656.3;
const MAX_LORENTZ_PARTICLES: usize = 8;
const TRAIL_POINTS: usize = 120;

pub fn build(_data_dir: Option<PathBuf>) -> PhysicsEngine {
    PhysicsEngine::new()
}

#[derive(Clone, Copy, Debug)]
struct Glass {
    n_d: f32,
    abbe: f32,
}

#[derive(Clone, Copy, Debug)]
struct SpectralLine {
    wavelength_nm: f32,
    intensity: f32,
}

#[derive(Clone, Debug)]
struct LorentzParticle {
    center: [f32; 2],
    radius: f32,
    phase: f32,
    omega: f32,
    age: f32,
    life: f32,
    color: [f32; 3],
    trail: VecDeque<[f32; 2]>,
}

pub struct PhysicsEngine {
    scene: PhysicsScene,
    incidence_deg: f32,
    prism_material: PrismMaterial,
    gas: RareGas,
    discharge_voltage_kv: f32,
    magnetic_field_t: f32,
    field_reversed: bool,
    particle_kind: PhysicsParticleKind,
    particle_speed_mps: f32,
    particles: Vec<LorentzParticle>,
    time: f32,
    pending_commands: Vec<AppCommand>,
    dragging_source: bool,
    launch_drag: Option<Pos2>,
    launch_current: Option<Pos2>,
}

impl PhysicsEngine {
    pub fn new() -> Self {
        Self {
            scene: PhysicsScene::Prism,
            incidence_deg: 48.0,
            prism_material: PrismMaterial::CrownGlass,
            gas: RareGas::Neon,
            discharge_voltage_kv: 7.5,
            magnetic_field_t: 0.008,
            field_reversed: false,
            particle_kind: PhysicsParticleKind::Electron,
            particle_speed_mps: default_speed(PhysicsParticleKind::Electron),
            particles: Vec::new(),
            time: 0.0,
            pending_commands: Vec::new(),
            dragging_source: false,
            launch_drag: None,
            launch_current: None,
        }
    }

    fn push_command(&mut self, command: PhysicsCommand) {
        self.pending_commands
            .push(AppCommand::Physics(command));
    }

    fn handle_physics(&mut self, command: PhysicsCommand) -> bool {
        match command {
            PhysicsCommand::SetScene(scene) => {
                if self.scene == scene {
                    return false;
                }
                self.scene = scene;
                if scene != PhysicsScene::Lorentz {
                    self.particles.clear();
                }
                self.launch_drag = None;
                self.launch_current = None;
                true
            }
            PhysicsCommand::SetIncidence(degrees) => {
                let next = degrees.clamp(15.0, 75.0);
                let changed = (self.incidence_deg - next).abs() > 1.0e-4;
                self.incidence_deg = next;
                changed
            }
            PhysicsCommand::SetPrismMaterial(material) => {
                let changed = self.prism_material != material;
                self.prism_material = material;
                changed
            }
            PhysicsCommand::SetGas(gas) => {
                let changed = self.gas != gas;
                self.gas = gas;
                changed
            }
            PhysicsCommand::SetDischargeVoltage(kv) => {
                let next = kv.clamp(0.0, 12.0);
                let changed = (self.discharge_voltage_kv - next).abs() > 1.0e-4;
                self.discharge_voltage_kv = next;
                changed
            }
            PhysicsCommand::SetMagneticField(tesla) => {
                let next = tesla.clamp(0.0005, 0.02);
                let changed = (self.magnetic_field_t - next).abs() > 1.0e-7;
                self.magnetic_field_t = next;
                if changed {
                    self.particles.clear();
                }
                changed
            }
            PhysicsCommand::SetFieldReversed(reversed) => {
                let changed = self.field_reversed != reversed;
                self.field_reversed = reversed;
                if changed {
                    self.particles.clear();
                }
                changed
            }
            PhysicsCommand::SetParticleSpeed(speed) => {
                let (min, max) = speed_range(self.particle_kind);
                let next = speed.clamp(min, max);
                let changed = (self.particle_speed_mps - next).abs() > 1.0;
                self.particle_speed_mps = next;
                if changed {
                    self.particles.clear();
                }
                changed
            }
            PhysicsCommand::SetParticleKind(kind) => {
                let changed = self.particle_kind != kind;
                self.particle_kind = kind;
                self.particle_speed_mps = default_speed(kind);
                if changed {
                    self.particles.clear();
                }
                changed
            }
            PhysicsCommand::EmitParticle { x, y, angle_deg } => {
                if self.scene != PhysicsScene::Lorentz {
                    return false;
                }
                self.emit_lorentz(x, y, angle_deg);
                true
            }
            PhysicsCommand::ClearParticles => {
                let changed = !self.particles.is_empty();
                self.particles.clear();
                changed
            }
        }
    }

    fn emit_lorentz(&mut self, x: f32, y: f32, angle_deg: f32) {
        let x = x.clamp(0.04, 0.96);
        let y = y.clamp(0.04, 0.96);
        let radius_m = gyro_radius_m(self.particle_kind, self.particle_speed_mps, self.magnetic_field_t);
        let display_radius = visual_radius(radius_m, self.particle_kind);
        let display_speed = 0.22;
        let field_sign = if self.field_reversed { -1.0 } else { 1.0 };
        let charge_sign = if self.particle_kind == PhysicsParticleKind::Electron { -1.0 } else { 1.0 };
        let omega = field_sign * charge_sign * display_speed / display_radius;

        // 物理计算使用 y 向上，绘制时再翻回屏幕坐标。
        let position = [x, 1.0 - y];
        let velocity_angle = -angle_deg.to_radians();
        let velocity = [
            velocity_angle.cos() * display_speed,
            velocity_angle.sin() * display_speed,
        ];
        let center = [
            position[0] + velocity[1] / omega,
            position[1] - velocity[0] / omega,
        ];
        let phase = (position[1] - center[1]).atan2(position[0] - center[0]);
        let mut trail = VecDeque::with_capacity(TRAIL_POINTS);
        trail.push_back(position);
        if self.particles.len() >= MAX_LORENTZ_PARTICLES {
            self.particles.remove(0);
        }
        self.particles.push(LorentzParticle {
            center,
            radius: display_radius,
            phase,
            omega,
            age: 0.0,
            life: 18.0,
            color: self.particle_kind.color(),
            trail,
        });
    }

    fn update(&mut self, dt: f32) -> bool {
        self.time += dt.max(0.0);
        if self.scene != PhysicsScene::Lorentz || self.particles.is_empty() {
            return false;
        }
        for particle in &mut self.particles {
            particle.age += dt;
            particle.phase += particle.omega * dt;
            let position = [
                particle.center[0] + particle.phase.cos() * particle.radius,
                particle.center[1] + particle.phase.sin() * particle.radius,
            ];
            particle.trail.push_back(position);
            if particle.trail.len() > TRAIL_POINTS {
                particle.trail.pop_front();
            }
        }
        self.particles.retain(|particle| particle.age < particle.life);
        !self.particles.is_empty()
    }

    fn render_board(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let size = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if rect.width() < 80.0 || rect.height() < 80.0 {
            return;
        }
        let painter = ui.painter_at(rect).with_clip_rect(rect);
        draw_grid(&painter, rect, cx.pal);
        let plot = Rect::from_min_size(
            rect.min + Vec2::new(18.0, 48.0),
            Vec2::new((rect.width() - 36.0).max(1.0), (rect.height() - 76.0).max(1.0)),
        );
        let glow = if cx.darkroom { 1.0 } else { 0.58 };

        match self.scene {
            PhysicsScene::Prism => {
                self.render_prism(&painter, plot, &response, cx, glow);
            }
            PhysicsScene::GasDischarge => self.render_gas(&painter, plot, cx, glow),
            PhysicsScene::Lorentz => self.render_lorentz(&painter, plot, &response, cx, glow),
        }
        painter.text(
            rect.min + Vec2::new(18.0, 20.0),
            Align2::LEFT_CENTER,
            self.scene.title(),
            FontId::new(16.0, crate::fonts::strong_family()),
            cx.pal.text,
        );
    }

    fn render_prism(
        &mut self,
        painter: &Painter,
        plot: Rect,
        response: &egui::Response,
        cx: &EngineCtx<'_>,
        glow: f32,
    ) {
        let center = plot.center();
        let apex = Pos2::new(center.x, plot.top() + plot.height() * 0.14);
        let left = Pos2::new(plot.left() + plot.width() * 0.30, plot.bottom() - plot.height() * 0.18);
        let right = Pos2::new(plot.right() - plot.width() * 0.30, left.y);
        let entry = Pos2::new(center.x - plot.width() * 0.065, center.y + plot.height() * 0.02);
        let exit = Pos2::new(center.x + plot.width() * 0.065, entry.y);
        let source = Pos2::new(
            plot.left() + plot.width() * 0.06,
            entry.y - (self.incidence_deg / 75.0) * plot.height() * 0.30,
        );

        if response.drag_started() && source.distance(response.interact_pointer_pos().unwrap_or(source)) < 34.0 {
            self.dragging_source = true;
        }
        if self.dragging_source && response.dragged() {
            let next = self.incidence_deg - response.drag_delta().y * 0.28;
            self.push_command(PhysicsCommand::SetIncidence(next));
        }
        if response.drag_stopped() {
            self.dragging_source = false;
        }

        let prism_fill = Color32::from_rgba_unmultiplied(120, 178, 218, if cx.darkroom { 34 } else { 24 });
        painter.add(egui::Shape::convex_polygon(
            vec![apex, left, right],
            prism_fill,
            Stroke::NONE,
        ));
        painter.line_segment([apex, left], Stroke::new(1.5, cx.pal.text_dim));
        painter.line_segment([apex, right], Stroke::new(1.5, cx.pal.text_dim));
        painter.line_segment([left, right], Stroke::new(1.5, cx.pal.text_dim));

        let incoming = [1.0, 0.93, 0.72];
        glow_line(painter, source, entry, incoming, 1.8, glow);
        glow_line(painter, entry, exit, [0.70, 0.88, 1.0], 1.5, glow * 0.75);
        glow_dot(painter, source, 5.0, incoming, glow);
        painter.circle_stroke(source, 11.0, Stroke::new(1.0, cx.pal.text_dim));
        painter.text(
            source + Vec2::new(0.0, 22.0),
            Align2::CENTER_CENTER,
            "拖动光源",
            FontId::proportional(10.5),
            cx.pal.text_dim,
        );

        let red = prism_deviation(self.prism_material, self.incidence_deg, 650.0);
        let violet = prism_deviation(self.prism_material, self.incidence_deg, 420.0);
        if red.is_some() && violet.is_some() {
            for nm in (400..=700).step_by(5) {
                let Some(deviation) = prism_deviation(self.prism_material, self.incidence_deg, nm as f32) else {
                    continue;
                };
                let angle = deviation.to_radians();
                let length = plot.width() * 0.34;
                let end = exit + Vec2::new(angle.cos() * length, angle.sin() * length);
                let color = wavelength_rgb(nm as f32);
                glow_line(painter, exit, end, color, 1.05, glow * 0.55);
            }
            let length = plot.width() * 0.35;
            for (deviation, nm, offset) in [(red.unwrap(), 650.0, -14.0), (violet.unwrap(), 420.0, 14.0)] {
                let angle = deviation.to_radians();
                let end = exit + Vec2::new(angle.cos() * length, angle.sin() * length);
                let color = wavelength_rgb(nm);
                glow_line(painter, exit, end, color, 2.0, glow);
                painter.text(
                    end + Vec2::new(5.0, offset),
                    Align2::LEFT_CENTER,
                    format!("{} nm  δ {:.1}°", nm as u32, deviation),
                    FontId::proportional(10.5),
                    rgba(color, 0.95),
                );
            }
        } else {
            painter.text(
                plot.center() + Vec2::new(0.0, plot.height() * 0.30),
                Align2::CENTER_CENTER,
                "发生全反射：请减小入射角",
                FontId::proportional(12.0),
                cx.pal.text_dim,
            );
        }

        let glass = glass_properties(self.prism_material);
        painter.text(
            Pos2::new(plot.left(), plot.bottom() - 8.0),
            Align2::LEFT_BOTTOM,
            format!(
                "{} · n_d {:.4} · 阿贝数 {:.2} · 等效顶角 {:.0}°",
                material_name(self.prism_material),
                glass.n_d,
                glass.abbe,
                prism_apex_deg(self.prism_material)
            ),
            FontId::proportional(11.0),
            cx.pal.text_dim,
        );
    }

    fn render_gas(&mut self, painter: &Painter, plot: Rect, cx: &EngineCtx<'_>, glow: f32) {
        let gas_color = gas_color(self.gas);
        let intensity = ((self.discharge_voltage_kv - 2.0) / 8.0).clamp(0.0, 1.0);
        let tube = Rect::from_center_size(
            Pos2::new(plot.center().x, plot.top() + plot.height() * 0.24),
            Vec2::new(plot.width() * 0.70, (plot.height() * 0.12).clamp(34.0, 62.0)),
        );
        for layer in (0..6).rev() {
            let expand = layer as f32 * 5.0;
            let fill = rgba(
                gas_color,
                (0.018 + intensity * 0.028) * glow * (6 - layer) as f32,
            );
            painter.rect_filled(
                Rect::from_min_size(tube.min - Vec2::splat(expand), tube.size() + Vec2::splat(expand * 2.0)),
                CornerRadius::same((tube.height() * 0.5 + expand) as u8),
                fill,
            );
        }
        painter.rect_filled(
            tube,
            CornerRadius::same((tube.height() * 0.5) as u8),
            rgba(gas_color, (0.10 + intensity * 0.34) * glow),
        );
        painter.rect_stroke(
            tube,
            CornerRadius::same((tube.height() * 0.5) as u8),
            Stroke::new(1.4, rgba([0.76, 0.86, 0.94], 0.55)),
            StrokeKind::Inside,
        );
        let core = Rect::from_center_size(tube.center(), Vec2::new(tube.width() * 0.88, 4.0 + intensity * 5.0));
        painter.rect_filled(core, CornerRadius::same(6), rgba(gas_color, (0.20 + intensity * 0.72) * glow));
        for side in [tube.left(), tube.right()] {
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(side, tube.center().y), Vec2::new(10.0, tube.height() * 0.72)),
                CornerRadius::same(3),
                Color32::from_rgb(104, 116, 128),
            );
        }
        painter.text(
            Pos2::new(plot.left(), tube.top() - 12.0),
            Align2::LEFT_BOTTOM,
            format!("{} 放电管 · {:.1} kV", gas_name(self.gas), self.discharge_voltage_kv),
            FontId::proportional(11.5),
            cx.pal.text,
        );

        let spectrum = Rect::from_min_size(
            Pos2::new(plot.left(), plot.top() + plot.height() * 0.52),
            Vec2::new(plot.width(), plot.height() * 0.32),
        );
        painter.rect_filled(spectrum, CornerRadius::same(8), Color32::from_rgba_unmultiplied(8, 14, 24, 150));
        for nm in (380..750).step_by(5) {
            let x0 = spectrum_x(spectrum, nm as f32);
            let x1 = spectrum_x(spectrum, (nm + 5) as f32);
            let color = wavelength_rgb(nm as f32);
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, spectrum.top() + 6.0), Pos2::new(x1, spectrum.bottom() - 18.0)),
                CornerRadius::ZERO,
                rgba(color, 0.10),
            );
        }
        let lines = gas_lines(self.gas);
        let key_indices = spectrum_key_indices(self.gas, lines.len());
        for (index, line) in lines.iter().enumerate() {
            let x = spectrum_x(spectrum, line.wavelength_nm);
            let top = spectrum.top() + 8.0;
            let bottom = spectrum.bottom() - 20.0;
            let color = wavelength_rgb(line.wavelength_nm);
            painter.line_segment(
                [Pos2::new(x, top), Pos2::new(x, bottom)],
                Stroke::new(7.0, rgba(color, 0.05 * intensity * glow)),
            );
            painter.line_segment(
                [Pos2::new(x, top), Pos2::new(x, bottom)],
                Stroke::new(2.2, rgba(color, (0.30 + line.intensity * 0.70) * glow)),
            );
            if key_indices.contains(&index) {
                painter.text(
                    Pos2::new(x, bottom + 7.0),
                    Align2::CENTER_TOP,
                    format!("{:.1}", line.wavelength_nm),
                    FontId::proportional(9.5),
                    rgba(color, 0.92),
                );
            }
        }
        for (nm, align) in [(380.0, Align2::LEFT_TOP), (750.0, Align2::RIGHT_TOP)] {
            painter.text(
                Pos2::new(spectrum_x(spectrum, nm), spectrum.bottom() - 3.0),
                align,
                format!("{}", nm as u32),
                FontId::proportional(9.0),
                cx.pal.text_dim,
            );
        }
        painter.text(
            Pos2::new(spectrum.center().x, spectrum.bottom() + 8.0),
            Align2::CENTER_TOP,
            "特征发射光谱 / nm",
            FontId::proportional(10.5),
            cx.pal.text_dim,
        );
    }

    fn render_lorentz(
        &mut self,
        painter: &Painter,
        plot: Rect,
        response: &egui::Response,
        cx: &EngineCtx<'_>,
        glow: f32,
    ) {
        let mut y = plot.top() + 12.0;
        while y < plot.bottom() - 34.0 {
            let mut x = plot.left() + 12.0;
            while x < plot.right() - 8.0 {
                let p = Pos2::new(x, y);
                if self.field_reversed {
                    painter.line_segment([p + Vec2::new(-2.5, -2.5), p + Vec2::new(2.5, 2.5)], Stroke::new(1.0, cx.pal.text_dim.gamma_multiply(0.28)));
                    painter.line_segment([p + Vec2::new(2.5, -2.5), p + Vec2::new(-2.5, 2.5)], Stroke::new(1.0, cx.pal.text_dim.gamma_multiply(0.28)));
                } else {
                    painter.circle_filled(p, 1.2, cx.pal.text_dim.gamma_multiply(0.34));
                }
                x += 30.0;
            }
            y += 30.0;
        }

        for particle in &self.particles {
            let count = particle.trail.len();
            for index in 1..count {
                let a = lorentz_screen(plot, particle.trail[index - 1]);
                let b = lorentz_screen(plot, particle.trail[index]);
                let freshness = index as f32 / count as f32;
                let life_fade = (1.0 - particle.age / particle.life).clamp(0.0, 1.0);
                glow_line(painter, a, b, particle.color, 1.5, glow * freshness * life_fade);
            }
            let head = lorentz_screen(plot, *particle.trail.back().expect("trail seeded on emit"));
            glow_dot(painter, head, 4.2, particle.color, glow);
        }

        if let (Some(start), Some(current)) = (self.launch_drag, self.launch_current) {
            let delta = current - start;
            if delta.length() > 3.0 {
                glow_line(painter, start, current, [0.72, 0.90, 1.0], 1.4, glow);
                glow_dot(painter, current, 3.0, [0.72, 0.90, 1.0], glow);
            }
        }

        if response.drag_started() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.launch_drag = Some(pos);
                self.launch_current = Some(pos);
            }
        }
        if response.dragged() {
            if let Some(pos) = response.interact_pointer_pos() {
                self.launch_current = Some(pos);
            }
        }
        if response.drag_stopped() {
            if let (Some(start), Some(end)) = (self.launch_drag, self.launch_current) {
                let delta = end - start;
                if delta.length() > 4.0 && plot.contains(start) {
                    let x = (start.x - plot.left()) / plot.width();
                    let y = (start.y - plot.top()) / plot.height();
                    let angle = delta.y.atan2(delta.x).to_degrees();
                    self.push_command(PhysicsCommand::EmitParticle { x, y, angle_deg: angle });
                }
            }
            self.launch_drag = None;
            self.launch_current = None;
        } else if response.clicked() {
            if let Some(pos) = response.interact_pointer_pos().filter(|p| plot.contains(*p)) {
                let x = (pos.x - plot.left()) / plot.width();
                let y = (pos.y - plot.top()) / plot.height();
                self.push_command(PhysicsCommand::EmitParticle { x, y, angle_deg: 0.0 });
            }
        }

        let radius = gyro_radius_m(self.particle_kind, self.particle_speed_mps, self.magnetic_field_t);
        let formula = format!(
            "R = mv / (qB) = {:.3} mm   ·   B {:.4} T {}",
            radius * 1000.0,
            self.magnetic_field_t,
            if self.field_reversed { "⊗ 向内" } else { "⊙ 向外" }
        );
        painter.text(
            Pos2::new(plot.center().x, plot.bottom() - 12.0),
            Align2::CENTER_BOTTOM,
            formula,
            FontId::proportional(12.0),
            cx.pal.text,
        );
        if self.particles.is_empty() && self.launch_drag.is_none() {
            painter.text(
                plot.center() - Vec2::new(0.0, 12.0),
                Align2::CENTER_CENTER,
                "点击发射 · 拖拽指定初速度方向",
                FontId::proportional(12.0),
                cx.pal.text_dim,
            );
        }
    }

    fn render_panel(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let pal = *cx.pal;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(cx.bp.text_width(ui.available_width()));
                ui.label(
                    RichText::new("暗室物理实验室")
                        .size(20.0)
                        .color(pal.text)
                        .family(crate::fonts::strong_family()),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for scene in [PhysicsScene::Prism, PhysicsScene::GasDischarge, PhysicsScene::Lorentz] {
                        if widgets::pill_button(ui, scene.short_label(), self.scene == scene, &pal).clicked() {
                            self.push_command(PhysicsCommand::SetScene(scene));
                        }
                    }
                });
                ui.add_space(10.0);
                let hint = match self.scene {
                    PhysicsScene::Prism => "拖动左侧光源改变入射角；红/紫光偏折差来自柯西色散公式。",
                    PhysicsScene::GasDischarge => "切换气体并调节电压，下方谱线位置对应真实特征波长。",
                    PhysicsScene::Lorentz => "调节 B、粒子类型与初速度；点击或拖拽画板发射粒子。",
                };
                widgets::gentle_note(ui, hint, &pal);
                ui.add_space(10.0);

                match self.scene {
                    PhysicsScene::Prism => self.prism_controls(ui, &pal),
                    PhysicsScene::GasDischarge => self.gas_controls(ui, &pal),
                    PhysicsScene::Lorentz => self.lorentz_controls(ui, &pal),
                }

                ui.add_space(12.0);
                let readings = self.live_readouts();
                let banner = self.invariant_banner();
                widgets::readout_card(ui, "实时状态", "参数变化即时更新", &readings, banner.as_ref(), &pal);
                if !cx.darkroom {
                    ui.add_space(10.0);
                    widgets::gentle_note(ui, "打开右上角「暗室」，光谱与轨迹辉光会更通透。", &pal);
                }
            });
    }

    fn prism_controls(&mut self, ui: &mut Ui, pal: &crate::theme::Palette) {
        ui.label(RichText::new("入射角").size(13.0).color(pal.text));
        let mut incidence = self.incidence_deg;
        if ui.add(egui::Slider::new(&mut incidence, 15.0..=75.0).text("°")).changed() {
            self.push_command(PhysicsCommand::SetIncidence(incidence));
        }
        ui.add_space(8.0);
        ui.label(RichText::new("棱镜材质").size(13.0).color(pal.text));
        ui.horizontal_wrapped(|ui| {
            for material in [PrismMaterial::CrownGlass, PrismMaterial::FlintGlass, PrismMaterial::Diamond] {
                if widgets::pill_button(ui, material_name(material), self.prism_material == material, pal).clicked() {
                    self.push_command(PhysicsCommand::SetPrismMaterial(material));
                }
            }
        });
    }

    fn gas_controls(&mut self, ui: &mut Ui, pal: &crate::theme::Palette) {
        ui.label(RichText::new("气体").size(13.0).color(pal.text));
        ui.horizontal_wrapped(|ui| {
            for gas in [RareGas::Hydrogen, RareGas::Helium, RareGas::Neon, RareGas::Argon, RareGas::Sodium] {
                if widgets::pill_button(ui, gas_name(gas), self.gas == gas, pal).clicked() {
                    self.push_command(PhysicsCommand::SetGas(gas));
                }
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new("放电电压").size(13.0).color(pal.text));
        let mut voltage = self.discharge_voltage_kv;
        if ui.add(egui::Slider::new(&mut voltage, 0.0..=12.0).text("kV")).changed() {
            self.push_command(PhysicsCommand::SetDischargeVoltage(voltage));
        }
    }

    fn lorentz_controls(&mut self, ui: &mut Ui, pal: &crate::theme::Palette) {
        ui.label(RichText::new("磁感应强度 B").size(13.0).color(pal.text));
        let mut field = self.magnetic_field_t;
        if ui.add(egui::Slider::new(&mut field, 0.0005..=0.02).text("T")).changed() {
            self.push_command(PhysicsCommand::SetMagneticField(field));
        }
        if widgets::pill_button(ui, "反转 B 方向", self.field_reversed, pal).clicked() {
            self.push_command(PhysicsCommand::SetFieldReversed(!self.field_reversed));
        }
        ui.add_space(8.0);
        ui.label(RichText::new("粒子类型").size(13.0).color(pal.text));
        ui.horizontal_wrapped(|ui| {
            for kind in [PhysicsParticleKind::Electron, PhysicsParticleKind::Proton, PhysicsParticleKind::Alpha] {
                if widgets::pill_button(ui, kind.label(), self.particle_kind == kind, pal).clicked() {
                    self.push_command(PhysicsCommand::SetParticleKind(kind));
                }
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new("初速度").size(13.0).color(pal.text));
        let (min, max) = speed_range(self.particle_kind);
        let mut speed = self.particle_speed_mps;
        if ui.add(egui::Slider::new(&mut speed, min..=max).text("m/s")).changed() {
            self.push_command(PhysicsCommand::SetParticleSpeed(speed));
        }
        ui.horizontal_wrapped(|ui| {
            if widgets::soft_button(ui, "从中心发射", pal).clicked() {
                self.push_command(PhysicsCommand::EmitParticle { x: 0.42, y: 0.52, angle_deg: 0.0 });
            }
            if widgets::soft_button(ui, "清空轨迹", pal).clicked() {
                self.push_command(PhysicsCommand::ClearParticles);
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("轨迹按粒子类型自适应缩放；半径读数始终为 SI 真实计算值。")
                .size(11.0)
                .color(pal.text_dim),
        );
    }

    fn live_readouts(&self) -> Vec<Readout> {
        match self.scene {
            PhysicsScene::Prism => {
                let glass = glass_properties(self.prism_material);
                let red = prism_deviation(self.prism_material, self.incidence_deg, 650.0).unwrap_or(f32::NAN);
                let violet = prism_deviation(self.prism_material, self.incidence_deg, 420.0).unwrap_or(f32::NAN);
                vec![
                    Readout::new("入射角", format!("{:.1}°", self.incidence_deg)),
                    Readout::new("材料", material_name(self.prism_material)),
                    Readout::new("n_d / 阿贝数", format!("{:.4} / {:.2}", glass.n_d, glass.abbe)),
                    Readout::new("红 / 紫偏折", format!("{:.1}° / {:.1}°", red, violet)),
                ]
            }
            PhysicsScene::GasDischarge => vec![
                Readout::new("气体", gas_name(self.gas)),
                Readout::new("电压", format!("{:.1} kV", self.discharge_voltage_kv)),
                Readout::new("谱线数", format!("{}", gas_lines(self.gas).len())),
                Readout::new("波段", "380–750 nm"),
            ],
            PhysicsScene::Lorentz => {
                let radius = gyro_radius_m(self.particle_kind, self.particle_speed_mps, self.magnetic_field_t);
                vec![
                    Readout::new("磁场", format!("{:.4} T {}", self.magnetic_field_t, if self.field_reversed { "向内" } else { "向外" })),
                    Readout::new("粒子", self.particle_kind.label()),
                    Readout::new("初速度", format!("{:.2e} m/s", self.particle_speed_mps)),
                    Readout::new("回旋半径", format!("{:.3} mm", radius * 1000.0)),
                ]
            }
        }
    }

    fn invariant_banner(&self) -> Option<super::InvariantBanner> {
        if self.scene != PhysicsScene::Lorentz {
            return None;
        }
        let radius = gyro_radius_m(self.particle_kind, self.particle_speed_mps, self.magnetic_field_t);
        Some(super::InvariantBanner::new(
            "R = mv / (qB)",
            format!("当前 R = {:.3} mm；B 反向时旋转方向反转", radius * 1000.0),
        ))
    }

    fn header_actions(&self) -> Vec<ActionSpec> {
        if self.scene == PhysicsScene::Lorentz {
            vec![ActionSpec::header("clear-particles", "清空轨迹", false)]
        } else {
            Vec::new()
        }
    }

    fn dispatch(&mut self, action: &str) -> EngineOutcome {
        if action == "clear-particles" {
            self.handle_physics(PhysicsCommand::ClearParticles);
            EngineOutcome::CHANGED
        } else {
            EngineOutcome::IGNORED
        }
    }

    fn handle_command(&mut self, command: &AppCommand) -> bool {
        match command {
            AppCommand::Physics(command) => self.handle_physics(command.clone()),
            AppCommand::EngineAction { subject, action, .. } if *subject == Subject::Physics => {
                self.dispatch(action).changed
            }
            _ => false,
        }
    }

    fn drain_commands(&mut self) -> Vec<AppCommand> {
        std::mem::take(&mut self.pending_commands)
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    fn snapshot(&self) -> EngineSnapshot {
        let physics = self.make_snapshot();
        let raw = serde_json::to_value(&physics).unwrap_or_else(|_| serde_json::json!({}));
        EngineSnapshot::other(Subject::Physics, raw)
    }

    fn make_snapshot(&self) -> PhysicsSnapshot {
        let glass = glass_properties(self.prism_material);
        PhysicsSnapshot {
            scene: self.scene,
            incidence_deg: self.incidence_deg,
            prism_material: self.prism_material,
            prism_n_d: glass.n_d,
            prism_abbe: glass.abbe,
            red_deviation_deg: prism_deviation(self.prism_material, self.incidence_deg, 650.0),
            violet_deviation_deg: prism_deviation(self.prism_material, self.incidence_deg, 420.0),
            gas: self.gas,
            discharge_voltage_kv: self.discharge_voltage_kv,
            spectrum: gas_lines(self.gas)
                .iter()
                .map(|line| PhysicsSpectralLine {
                    wavelength_nm: line.wavelength_nm,
                    intensity: line.intensity,
                })
                .collect(),
            magnetic_field_t: self.magnetic_field_t,
            field_reversed: self.field_reversed,
            particle_kind: self.particle_kind,
            particle_speed_mps: self.particle_speed_mps,
            gyro_radius_m: Some(gyro_radius_m(
                self.particle_kind,
                self.particle_speed_mps,
                self.magnetic_field_t,
            )),
            active_particles: self.particles.len(),
        }
    }
}

impl Default for PhysicsEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LabEngine for PhysicsEngine {
    fn subject(&self) -> Subject {
        Subject::Physics
    }

    fn header_caption(&self) -> String {
        "暗室光学 · 光谱 · 磁场".into()
    }

    fn update(&mut self, dt: f32) -> bool {
        PhysicsEngine::update(self, dt)
    }

    fn render_board(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        PhysicsEngine::render_board(self, ui, cx);
    }

    fn render_panel(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        PhysicsEngine::render_panel(self, ui, cx);
    }

    fn live_readouts(&self) -> Vec<Readout> {
        PhysicsEngine::live_readouts(self)
    }

    fn invariant_banner(&self) -> Option<super::InvariantBanner> {
        PhysicsEngine::invariant_banner(self)
    }

    fn header_actions(&self) -> Vec<ActionSpec> {
        PhysicsEngine::header_actions(self)
    }

    fn dispatch(&mut self, action: &str) -> EngineOutcome {
        PhysicsEngine::dispatch(self, action)
    }

    fn handle_command(&mut self, command: &AppCommand) -> bool {
        PhysicsEngine::handle_command(self, command)
    }

    fn drain_commands(&mut self) -> Vec<AppCommand> {
        PhysicsEngine::drain_commands(self)
    }

    fn reset(&mut self) {
        PhysicsEngine::reset(self);
    }

    fn snapshot(&self) -> EngineSnapshot {
        PhysicsEngine::snapshot(self)
    }
}

impl PhysicsScene {
    fn short_label(self) -> &'static str {
        match self {
            Self::Prism => "棱镜",
            Self::GasDischarge => "光谱",
            Self::Lorentz => "磁场",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Prism => "暗室三棱镜 · 连续可见光谱",
            Self::GasDischarge => "稀有气体 · 特征发射光谱",
            Self::Lorentz => "匀强磁场 · 洛伦兹力粒子轨道",
        }
    }
}

impl PrismMaterial {
    fn properties(self) -> Glass {
        match self {
            Self::CrownGlass => Glass { n_d: 1.5168, abbe: 64.17 },
            Self::FlintGlass => Glass { n_d: 1.6200, abbe: 36.37 },
            Self::Diamond => Glass { n_d: 2.4170, abbe: 55.10 },
        }
    }
}

impl PhysicsParticleKind {
    fn label(self) -> &'static str {
        match self {
            Self::Electron => "电子 e⁻",
            Self::Proton => "质子 p⁺",
            Self::Alpha => "α 粒子",
        }
    }

    fn mass_kg(self) -> f32 {
        match self {
            Self::Electron => 9.109_383_7e-31,
            Self::Proton => 1.672_621_9e-27,
            Self::Alpha => 6.644_657_3e-27,
        }
    }

    fn charge_c(self) -> f32 {
        match self {
            Self::Electron => -1.602_176_634e-19,
            Self::Proton => 1.602_176_634e-19,
            Self::Alpha => 3.204_353_268e-19,
        }
    }

    fn color(self) -> [f32; 3] {
        match self {
            Self::Electron => [0.24, 0.86, 1.0],
            Self::Proton => [1.0, 0.62, 0.22],
            Self::Alpha => [1.0, 0.36, 0.70],
        }
    }
}

impl RareGas {
    fn lines(self) -> &'static [SpectralLine] {
        match self {
            Self::Hydrogen => &[
                SpectralLine { wavelength_nm: 410.2, intensity: 0.55 },
                SpectralLine { wavelength_nm: 434.0, intensity: 0.72 },
                SpectralLine { wavelength_nm: 486.1, intensity: 0.95 },
                SpectralLine { wavelength_nm: 656.3, intensity: 1.0 },
            ],
            Self::Helium => &[
                SpectralLine { wavelength_nm: 447.1, intensity: 0.62 },
                SpectralLine { wavelength_nm: 471.3, intensity: 0.48 },
                SpectralLine { wavelength_nm: 501.6, intensity: 0.58 },
                SpectralLine { wavelength_nm: 587.6, intensity: 1.0 },
                SpectralLine { wavelength_nm: 667.8, intensity: 0.68 },
                SpectralLine { wavelength_nm: 706.5, intensity: 0.55 },
            ],
            Self::Neon => &[
                SpectralLine { wavelength_nm: 540.1, intensity: 0.55 },
                SpectralLine { wavelength_nm: 585.2, intensity: 0.90 },
                SpectralLine { wavelength_nm: 614.3, intensity: 0.82 },
                SpectralLine { wavelength_nm: 640.2, intensity: 1.0 },
                SpectralLine { wavelength_nm: 650.7, intensity: 0.72 },
                SpectralLine { wavelength_nm: 659.9, intensity: 0.60 },
                SpectralLine { wavelength_nm: 692.9, intensity: 0.48 },
                SpectralLine { wavelength_nm: 703.2, intensity: 0.44 },
            ],
            Self::Argon => &[
                SpectralLine { wavelength_nm: 415.9, intensity: 0.52 },
                SpectralLine { wavelength_nm: 420.1, intensity: 0.48 },
                SpectralLine { wavelength_nm: 427.2, intensity: 0.44 },
                SpectralLine { wavelength_nm: 696.5, intensity: 1.0 },
                SpectralLine { wavelength_nm: 706.7, intensity: 0.86 },
                SpectralLine { wavelength_nm: 738.4, intensity: 0.62 },
            ],
            Self::Sodium => &[
                SpectralLine { wavelength_nm: 589.0, intensity: 1.0 },
                SpectralLine { wavelength_nm: 589.6, intensity: 0.92 },
            ],
        }
    }
}

fn glass_properties(material: PrismMaterial) -> Glass {
    material.properties()
}

fn material_name(material: PrismMaterial) -> &'static str {
    match material {
        PrismMaterial::CrownGlass => "冠冕玻璃",
        PrismMaterial::FlintGlass => "燧石玻璃",
        PrismMaterial::Diamond => "金刚石",
    }
}

fn gas_name(gas: RareGas) -> &'static str {
    match gas {
        RareGas::Hydrogen => "H 氢",
        RareGas::Helium => "He 氦",
        RareGas::Neon => "Ne 氖",
        RareGas::Argon => "Ar 氩",
        RareGas::Sodium => "Na 钠",
    }
}

fn gas_color(gas: RareGas) -> [f32; 3] {
    match gas {
        RareGas::Hydrogen => [1.0, 0.38, 0.58],
        RareGas::Helium => [1.0, 0.70, 0.42],
        RareGas::Neon => [1.0, 0.20, 0.08],
        RareGas::Argon => [0.56, 0.40, 1.0],
        RareGas::Sodium => [1.0, 0.72, 0.12],
    }
}

fn gas_lines(gas: RareGas) -> &'static [SpectralLine] {
    gas.lines()
}

fn default_speed(kind: PhysicsParticleKind) -> f32 {
    match kind {
        PhysicsParticleKind::Electron => 1.2e6,
        PhysicsParticleKind::Proton => 1.2e5,
        PhysicsParticleKind::Alpha => 1.0e5,
    }
}

fn speed_range(kind: PhysicsParticleKind) -> (f32, f32) {
    match kind {
        PhysicsParticleKind::Electron => (2.0e5, 4.0e6),
        PhysicsParticleKind::Proton => (2.0e4, 2.0e5),
        PhysicsParticleKind::Alpha => (2.0e4, 1.5e5),
    }
}

fn cauchy_index(glass: Glass, wavelength_nm: f32) -> f32 {
    let lambda_d = HELIUM_D_NM / 1000.0;
    let lambda_f = HELIUM_F_NM / 1000.0;
    let lambda_c = HELIUM_C_NM / 1000.0;
    let b = (glass.n_d - 1.0)
        / (glass.abbe * (1.0 / (lambda_f * lambda_f) - 1.0 / (lambda_c * lambda_c)));
    let a = glass.n_d - b / (lambda_d * lambda_d);
    let lambda = (wavelength_nm / 1000.0).max(0.05);
    a + b / (lambda * lambda)
}

fn prism_apex_deg(material: PrismMaterial) -> f32 {
    match material {
        PrismMaterial::Diamond => 35.0,
        PrismMaterial::CrownGlass | PrismMaterial::FlintGlass => 60.0,
    }
}

fn prism_deviation(material: PrismMaterial, incidence_deg: f32, wavelength_nm: f32) -> Option<f32> {
    let n = cauchy_index(glass_properties(material), wavelength_nm);
    let incidence = incidence_deg.to_radians();
    let apex = prism_apex_deg(material).to_radians();
    let sin_r1 = incidence.sin() / n;
    if sin_r1.abs() > 1.0 {
        return None;
    }
    let r1 = sin_r1.asin();
    let r2 = apex - r1;
    let sin_exit = n * r2.sin();
    if sin_exit.abs() > 1.0 {
        return None;
    }
    Some((incidence + sin_exit.asin() - apex).to_degrees())
}

fn gyro_radius_m(kind: PhysicsParticleKind, speed_mps: f32, field_t: f32) -> f32 {
    kind.mass_kg() * speed_mps.max(0.0) / (kind.charge_c().abs() * field_t.abs().max(1.0e-6))
}

fn visual_radius(radius_m: f32, kind: PhysicsParticleKind) -> f32 {
    let scale = match kind {
        PhysicsParticleKind::Electron => 0.005,
        PhysicsParticleKind::Proton => 0.20,
        PhysicsParticleKind::Alpha => 0.30,
    };
    (radius_m / scale).clamp(0.055, 0.34)
}

fn lorentz_screen(plot: Rect, position: [f32; 2]) -> Pos2 {
    Pos2::new(
        plot.left() + position[0] * plot.width(),
        plot.bottom() - position[1] * plot.height(),
    )
}

fn spectrum_x(rect: Rect, wavelength_nm: f32) -> f32 {
    rect.left() + ((wavelength_nm - 380.0) / 370.0).clamp(0.0, 1.0) * rect.width()
}

fn spectrum_key_indices(gas: RareGas, len: usize) -> Vec<usize> {
    match gas {
        RareGas::Sodium => vec![0],
        _ => {
            let target = 5.min(len);
            (0..target)
                .map(|index| (index * (len - 1)) / (target - 1).max(1))
                .collect()
        }
    }
}

fn wavelength_rgb(wavelength_nm: f32) -> [f32; 3] {
    let (r, g, b) = if wavelength_nm < 440.0 {
        (-(wavelength_nm - 440.0) / 60.0, 0.0, 1.0)
    } else if wavelength_nm < 490.0 {
        (0.0, (wavelength_nm - 440.0) / 50.0, 1.0)
    } else if wavelength_nm < 510.0 {
        (0.0, 1.0, -(wavelength_nm - 510.0) / 20.0)
    } else if wavelength_nm < 580.0 {
        ((wavelength_nm - 510.0) / 70.0, 1.0, 0.0)
    } else if wavelength_nm < 645.0 {
        (1.0, -(wavelength_nm - 645.0) / 65.0, 0.0)
    } else {
        (1.0, 0.0, 0.0)
    };
    let edge = if wavelength_nm < 420.0 {
        0.35 + 0.65 * (wavelength_nm - 380.0) / 40.0
    } else if wavelength_nm > 700.0 {
        0.35 + 0.65 * (750.0 - wavelength_nm) / 50.0
    } else {
        1.0
    };
    [r * edge, g * edge, b * edge]
}

fn rgba(color: [f32; 3], alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (color[0].clamp(0.0, 1.0) * 255.0) as u8,
        (color[1].clamp(0.0, 1.0) * 255.0) as u8,
        (color[2].clamp(0.0, 1.0) * 255.0) as u8,
        (alpha.clamp(0.0, 1.0) * 255.0) as u8,
    )
}

fn glow_line(painter: &Painter, a: Pos2, b: Pos2, color: [f32; 3], width: f32, strength: f32) {
    let strength = strength.clamp(0.0, 1.0);
    painter.line_segment([a, b], Stroke::new(width * 6.0, rgba(color, 0.025 * strength)));
    painter.line_segment([a, b], Stroke::new(width * 3.0, rgba(color, 0.075 * strength)));
    painter.line_segment([a, b], Stroke::new(width, rgba(color, 0.82 * strength)));
}

fn glow_dot(painter: &Painter, center: Pos2, radius: f32, color: [f32; 3], strength: f32) {
    let strength = strength.clamp(0.0, 1.0);
    painter.circle_filled(center, radius * 4.5, rgba(color, 0.025 * strength));
    painter.circle_filled(center, radius * 2.6, rgba(color, 0.08 * strength));
    painter.circle_filled(center, radius, rgba(color, 0.95 * strength));
}

fn draw_grid(painter: &Painter, rect: Rect, pal: &crate::theme::Palette) {
    let mut y = rect.top() + 36.0;
    while y < rect.bottom() - 12.0 {
        let mut x = rect.left() + 14.0;
        while x < rect.right() - 8.0 {
            painter.circle_filled(Pos2::new(x, y), 0.8, pal.hairline.gamma_multiply(0.55));
            x += 28.0;
        }
        y += 28.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 柯西公式还原材质折射率与阿贝数() {
        for material in [PrismMaterial::CrownGlass, PrismMaterial::FlintGlass, PrismMaterial::Diamond] {
            let glass = glass_properties(material);
            assert!((cauchy_index(glass, HELIUM_D_NM) - glass.n_d).abs() < 1.0e-4);
            let nf = cauchy_index(glass, HELIUM_F_NM);
            let nc = cauchy_index(glass, HELIUM_C_NM);
            let abbe = (glass.n_d - 1.0) / (nf - nc);
            assert!((abbe - glass.abbe).abs() < 0.02);
        }
    }

    #[test]
    fn 正常色散下紫光偏折大于红光() {
        for material in [PrismMaterial::CrownGlass, PrismMaterial::FlintGlass, PrismMaterial::Diamond] {
            let red = prism_deviation(material, 48.0, 650.0).unwrap();
            let violet = prism_deviation(material, 48.0, 420.0).unwrap();
            assert!(violet > red);
        }
    }

    #[test]
    fn 五种气体谱线均在可见光波段且有序() {
        for gas in [RareGas::Hydrogen, RareGas::Helium, RareGas::Neon, RareGas::Argon, RareGas::Sodium] {
            let lines = gas_lines(gas);
            assert!(!lines.is_empty());
            assert!(lines.windows(2).all(|pair| pair[0].wavelength_nm < pair[1].wavelength_nm));
            assert!(lines.iter().all(|line| (380.0..=750.0).contains(&line.wavelength_nm)));
        }
        assert!((gas_lines(RareGas::Sodium)[0].wavelength_nm - 589.0).abs() < 0.01);
    }

    #[test]
    fn 洛伦兹半径符合公式且电子最小() {
        let electron = gyro_radius_m(PhysicsParticleKind::Electron, 1.2e6, 0.008);
        let proton = gyro_radius_m(PhysicsParticleKind::Proton, 1.2e5, 0.008);
        let alpha = gyro_radius_m(PhysicsParticleKind::Alpha, 1.0e5, 0.008);
        assert!(electron > 0.0 && electron < proton && proton < alpha);
        assert!((gyro_radius_m(PhysicsParticleKind::Electron, 1.2e6, 0.016) * 2.0 - electron).abs() < 1.0e-9);
    }

    #[test]
    fn 物理命令与场景状态可被外部读写() {
        let mut engine = PhysicsEngine::new();
        assert!(engine.handle_command(&AppCommand::Physics(PhysicsCommand::SetScene(PhysicsScene::Lorentz))));
        assert!(engine.handle_command(&AppCommand::Physics(PhysicsCommand::EmitParticle {
            x: 0.5,
            y: 0.5,
            angle_deg: 0.0,
        })));
        let snapshot = engine.make_snapshot();
        assert_eq!(snapshot.scene, PhysicsScene::Lorentz);
        assert_eq!(snapshot.active_particles, 1);
        assert!(snapshot.gyro_radius_m.unwrap() > 0.0);
        let json = serde_json::to_string(&AppCommand::Physics(PhysicsCommand::SetGas(RareGas::Neon))).unwrap();
        let back: AppCommand = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, AppCommand::Physics(PhysicsCommand::SetGas(RareGas::Neon))));
    }
}
