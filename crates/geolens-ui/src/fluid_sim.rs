//! 确定性、无 UI 依赖的二维多相流体求解器。
//!
//! 位置使用归一化烧杯坐标；空间哈希每帧重建，密度约束采用 PBF 风格的
//! 三次位置修正。随机扰动全部来自 xorshift，因此相同操作序列可复现。

use std::collections::HashMap;

pub const MAX_PARTICLES: usize = 640;
pub const DEFAULT_PARTICLES: usize = 450;
pub const LOW_PARTICLES: usize = 250;

const CELL_SIZE: f32 = 0.045;
const SUPPORT: f32 = CELL_SIZE * 2.0;
const SUPPORT_SQ: f32 = SUPPORT * SUPPORT;
const GRID_RADIUS: i32 = 2;
const GRID_OFFSETS: i32 = (GRID_RADIUS * 2 + 1) * (GRID_RADIUS * 2 + 1);
// 以初始粒子间距下的 Poly6 核密度为静止密度；旧值 1350 比核密度大约四个
// 数量级，导致压力约束完全失效，液体只能像松散点阵一样运动。
const REST_DENSITY: f32 = 0.1488;
const PRESSURE_EPSILON: f32 = 180.0;
/// 烧杯几何的唯一坐标真源：归一化屏幕 UV，原点在左上，Y 轴向下。
pub const CUP_LEFT: f32 = 0.23;
pub const CUP_RIGHT: f32 = 0.77;
pub const CUP_TOP: f32 = 0.16;
pub const CUP_BOTTOM: f32 = 0.93;
pub const CUP_CORNER_RADIUS: f32 = 0.04;
const PI: f32 = std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FluidPhase {
    Water,
    Organic,
    Crystal,
    Bubble,
    Sodium,
}

#[derive(Clone, Copy, Debug)]
pub struct Particle {
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    pub mass: f32,
    pub density: f32,
    pub color: [f32; 4],
    pub emission: f32,
    pub uv_color: [f32; 4],
    pub phase: FluidPhase,
    pub age: f32,
    pub life: f32,
    pub seed: f32,
}

impl Particle {
    pub fn new(pos: [f32; 2], phase: FluidPhase, color: [f32; 4]) -> Self {
        let mass = match phase {
            FluidPhase::Water => 1.0,
            FluidPhase::Organic => 1.5,
            FluidPhase::Crystal => 2.2,
            FluidPhase::Bubble => 0.22,
            FluidPhase::Sodium => 2.6,
        };
        let life = match phase {
            FluidPhase::Bubble => 7.0,
            FluidPhase::Crystal => 18.0,
            _ => 0.0,
        };
        Self {
            pos: finite_pos(pos),
            vel: [0.0; 2],
            mass,
            density: REST_DENSITY,
            color: finite_color(color),
            emission: match phase {
                FluidPhase::Crystal => 0.28,
                FluidPhase::Sodium => 0.12,
                _ => 0.0,
            },
            uv_color: finite_color(color),
            phase,
            age: 0.0,
            life,
            seed: 0.5,
        }
    }

    pub fn with_mass(mut self, mass: f32) -> Self {
        self.mass = finite_nonnegative(mass);
        self
    }

    pub fn with_emission(mut self, emission: f32) -> Self {
        self.emission = finite_nonnegative(emission);
        self
    }

    pub fn with_uv_color(mut self, color: [f32; 4]) -> Self {
        self.uv_color = finite_color(color);
        self
    }

    pub fn with_life(mut self, life: f32) -> Self {
        self.life = finite_nonnegative(life);
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FluidEnv {
    pub gravity: [f32; 2],
    pub stirring: bool,
    pub heating: f32,
    pub cooling: f32,
    pub shaking: f32,
}

impl Default for FluidEnv {
    fn default() -> Self {
        Self {
            gravity: [0.0, 1.35],
            stirring: false,
            heating: 0.0,
            cooling: 0.0,
            shaking: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Crystallization {
    origin: [f32; 2],
    color: [f32; 4],
    radius: f32,
    active: bool,
}

pub struct FluidSim {
    pub particles: Vec<Particle>,
    quality: usize,
    temperatures: Vec<f32>,
    rng: u32,
    gravity_tilt: f32,
    last_gravity: [f32; 2],
    stirring: bool,
    shaking: f32,
    crystallization: Option<Crystallization>,
    sleeping: bool,
    calm_frames: u8,
}

impl FluidSim {
    pub fn new(quality: usize) -> Self {
        let quality = normalized_quality(quality);
        let mut rng = XorShift::new(0x6d2b_79f5);
        let mut sim = Self {
            particles: Vec::with_capacity(quality),
            quality,
            temperatures: Vec::with_capacity(quality),
            rng: 0,
            gravity_tilt: 0.0,
            last_gravity: [0.0, 1.35],
            stirring: false,
            shaking: 0.0,
            crystallization: None,
            sleeping: false,
            calm_frames: 0,
        };
        // 25 列可整除 250/450 两档，避免顶面出现半排粒子造成的“台阶”。
        let spacing = 0.021;
        let columns = 25;
        for index in 0..quality {
            let column = index % columns;
            let row = index / columns;
            let jitter_x = (rng.unit() - 0.5) * 0.004;
            let jitter_y = (rng.unit() - 0.5) * 0.004;
            let particle = Particle::new(
                [
                    CUP_LEFT + 0.018 + column as f32 * spacing + jitter_x,
                    CUP_BOTTOM - 0.028 - row as f32 * spacing + jitter_y,
                ],
                FluidPhase::Water,
                [0.20, 0.63, 0.92, 0.82],
            )
            .with_seed(rng.unit());
            sim.temperatures.push(0.5);
            sim.particles.push(particle);
        }
        sim
    }

    pub fn set_quality(&mut self, quality: usize) {
        let target = normalized_quality(quality);
        self.quality = target;
        self.particles.truncate(target);
        self.temperatures.truncate(target);
        let missing = target.saturating_sub(self.particles.len());
        if missing > 0 {
            // 升档时补齐真实粒子，而不只是修改“画质”数字。
            self.pour(
                FluidPhase::Water,
                1.0,
                [0.20, 0.63, 0.92, 0.82],
                0.0,
                [0.0; 4],
                missing,
            );
        }
    }

    pub fn pour(
        &mut self,
        phase: FluidPhase,
        mass: f32,
        color: [f32; 4],
        emission: f32,
        uv_color: [f32; 4],
        amount: usize,
    ) {
        let amount = amount.min(self.quality);
        for _ in 0..amount {
            let x = 0.5 + (self.next_random() - 0.5) * 0.055;
            let y = CUP_TOP + 0.035 + self.next_random() * 0.018;
            let mut particle = Particle::new([x, y], phase, color)
                .with_mass(mass)
                .with_emission(emission)
                .with_uv_color(uv_color)
                .with_seed(self.next_random());
            particle.vel = [
                (self.next_random() - 0.5) * 0.055,
                0.24 + self.next_random() * 0.12,
            ];
            self.push_poured_particle(particle);
        }
    }

    pub fn spawn_particle(&mut self, mut particle: Particle) -> Option<usize> {
        if self.particles.len() >= self.quality {
            return None;
        }
        particle.pos = finite_pos(particle.pos);
        particle.vel = finite_vec(particle.vel);
        particle.mass = finite_nonnegative(particle.mass);
        particle.density = finite_nonnegative(particle.density);
        particle.color = finite_color(particle.color);
        particle.uv_color = finite_color(particle.uv_color);
        particle.emission = finite_nonnegative(particle.emission);
        particle.age = finite_nonnegative(particle.age);
        particle.life = finite_nonnegative(particle.life);
        particle.seed = self.next_random();
        self.push_particle(particle)
    }

    fn push_particle(&mut self, particle: Particle) -> Option<usize> {
        if self.particles.len() >= self.quality {
            return None;
        }
        let index = self.particles.len();
        self.particles.push(particle);
        self.temperatures.push(0.5);
        self.wake();
        Some(index)
    }

    fn push_poured_particle(&mut self, particle: Particle) {
        if self.particles.len() < self.quality {
            self.push_particle(particle);
            return;
        }
        // 初始清水已经占满画质配额；满杯时回收水/气泡槽位，不能静默丢弃新试剂。
        let len = self.particles.len();
        let start = ((particle.seed * len as f32) as usize).min(len - 1);
        if let Some(index) = (0..len)
            .map(|offset| (start + offset) % len)
            .find(|&index| {
                matches!(
                    self.particles[index].phase,
                    FluidPhase::Water | FluidPhase::Bubble
                )
            })
        {
            self.particles[index] = particle;
            self.temperatures[index] = 0.5;
            self.wake();
        }
    }

    pub fn set_gravity_tilt(&mut self, degrees: f32) {
        self.wake();
        self.gravity_tilt = if degrees.is_finite() {
            degrees.clamp(-75.0, 75.0)
        } else {
            0.0
        };
    }

    pub fn set_stirring(&mut self, on: bool) {
        self.stirring = on;
        if on {
            self.wake();
        }
    }

    pub fn shake(&mut self, strength: f32) {
        self.shaking = finite_nonnegative(strength).min(2.0);
        if self.shaking > 0.0 {
            self.wake();
        }
    }

    pub fn trigger_crystallization(&mut self, origin: [f32; 2], color: [f32; 4]) {
        self.crystallization = Some(Crystallization {
            origin: finite_pos(origin),
            color: finite_color(color),
            radius: 0.0,
            active: true,
        });
        self.wake();
    }

    pub fn trigger_bubbles(&mut self, count: usize, color: [f32; 4]) {
        let count = count.min(self.quality.saturating_sub(self.particles.len()));
        for _ in 0..count {
            let x = CUP_LEFT + 0.05 + self.next_random() * (CUP_RIGHT - CUP_LEFT - 0.10);
            let mut particle = Particle::new(
                [x, CUP_BOTTOM - 0.025],
                FluidPhase::Bubble,
                color,
            )
                .with_emission(0.08)
                .with_uv_color(color)
                .with_life(5.0 + self.next_random() * 3.0)
                .with_seed(self.next_random());
            particle.vel = [
                (self.next_random() - 0.5) * 0.05,
                -0.14 - self.next_random() * 0.08,
            ];
            self.push_particle(particle);
        }
    }

    pub fn remove_phase(&mut self, phase: FluidPhase) {
        let mut index = 0;
        while index < self.particles.len() {
            if self.particles[index].phase == phase {
                self.particles.remove(index);
                self.temperatures.remove(index);
            } else {
                index += 1;
            }
        }
    }

    pub fn clear(&mut self) {
        self.particles.clear();
        self.temperatures.clear();
        self.crystallization = None;
        self.stirring = false;
        self.shaking = 0.0;
        self.sleeping = false;
        self.calm_frames = 0;
    }

    pub fn energy(&self) -> f32 {
        if self.particles.is_empty() {
            return 0.0;
        }
        let sum = self
            .particles
            .iter()
            .map(|particle| particle.vel[0].powi(2) + particle.vel[1].powi(2))
            .sum::<f32>();
        sum / self.particles.len() as f32
    }

    pub fn count_phase(&self, phase: FluidPhase) -> usize {
        self.particles
            .iter()
            .filter(|particle| particle.phase == phase)
            .count()
    }

    pub fn step(&mut self, dt: f32, env: FluidEnv) -> bool {
        if !dt.is_finite() || dt <= 0.0 || self.particles.is_empty() {
            return false;
        }
        let gravity = self.effective_gravity(env);
        let gravity_changed = (gravity[0] - self.last_gravity[0]).abs() > 1.0e-5
            || (gravity[1] - self.last_gravity[1]).abs() > 1.0e-5;
        self.last_gravity = gravity;
        let externally_driven = gravity_changed
            || self.stirring
            || env.stirring
            || env.heating > 0.001
            || env.cooling > 0.001
            || env.shaking > 0.001
            || self.shaking > 0.001
            || self.crystallization.is_some_and(|wave| wave.active);
        if externally_driven {
            self.wake();
        }
        if self.sleeping {
            return false;
        }
        let dt = dt.clamp(1.0 / 240.0, 1.0 / 30.0);
        let substeps = ((dt / (1.0 / 90.0)).ceil() as usize).clamp(1, 3);
        let h = dt / substeps as f32;
        for _ in 0..substeps {
            self.integrate(h, env);
            self.solve_density(h);
            self.mix_neighborhood(h);
            self.update_temperatures(h, env);
            self.apply_boundaries();
            self.update_lifetimes(h);
        }
        self.advance_crystallization(dt);
        let energy = self.energy();
        if !externally_driven && energy < 5.0e-6 {
            // PBF 在静水/倾斜静水附近仍会有极小压力抖动；连续安静一段时间后
            // 主动休眠并清零速度，使节能降帧与“最终停稳”同时成立。
            self.calm_frames = self.calm_frames.saturating_add(1);
            if self.calm_frames >= 24 {
                for particle in &mut self.particles {
                    particle.vel = [0.0; 2];
                }
                self.sleeping = true;
            }
        } else {
            self.calm_frames = 0;
        }
        if self.sleeping {
            return false;
        }
        energy > 1.0e-6 || externally_driven
    }

    fn effective_gravity(&self, env: FluidEnv) -> [f32; 2] {
        let base = finite_vec(env.gravity);
        let tilt = self.gravity_tilt.to_radians();
        if self.gravity_tilt.abs() > f32::EPSILON {
            let magnitude = base[0].hypot(base[1]).clamp(0.0, 3.0);
            [tilt.sin() * magnitude, tilt.cos() * magnitude]
        } else {
            [base[0].clamp(-3.0, 3.0), base[1].clamp(-3.0, 3.0)]
        }
    }

    fn integrate(&mut self, dt: f32, env: FluidEnv) {
        let gravity = self.effective_gravity(env);
        let damping = (-2.8 * dt).exp();
        self.shaking *= (-3.5 * dt).exp();
        for (index, particle) in self.particles.iter_mut().enumerate() {
            let mut acceleration = gravity;
            match particle.phase {
                FluidPhase::Organic => acceleration[1] += 0.035,
                FluidPhase::Crystal => acceleration[1] += 0.10,
                FluidPhase::Bubble => {
                    acceleration[1] -= 0.28;
                    acceleration[0] += (particle.seed - 0.5) * 0.025;
                }
                FluidPhase::Sodium => acceleration[1] += 0.12,
                FluidPhase::Water => {}
            }
            if self.stirring || env.stirring {
                let dx = particle.pos[0] - 0.5;
                let dy = particle.pos[1] - (CUP_BOTTOM - 0.10);
                let falloff = 1.0 - (dy.abs() / 0.36).clamp(0.0, 1.0);
                acceleration[0] += -dy * 8.0 * falloff;
                acceleration[1] += dx * 8.0 * falloff;
            }
            let shake = env.shaking.clamp(0.0, 2.0) + self.shaking;
            if shake > 0.0 {
                let phase = self.rng as f32 * 0.000001 + index as f32 * 1.713;
                acceleration[0] += phase.sin() * shake * 2.4;
                acceleration[1] += (phase * 1.37).cos() * shake * 2.0;
            }
            for axis in 0..2 {
                particle.vel[axis] = (particle.vel[axis] + acceleration[axis] * dt) * damping;
                particle.vel[axis] = particle.vel[axis].clamp(-2.5, 2.5);
                particle.pos[axis] += particle.vel[axis] * dt;
            }
        }
    }

    fn solve_density(&mut self, dt: f32) {
        if self.particles.is_empty() {
            return;
        }
        let previous: Vec<[f32; 2]> = self.particles.iter().map(|particle| particle.pos).collect();
        let integrated_velocities: Vec<[f32; 2]> =
            self.particles.iter().map(|particle| particle.vel).collect();
        let mut densities = vec![0.0; self.particles.len()];
        let mut lambdas = vec![0.0; self.particles.len()];
        for _ in 0..3 {
            let grid = self.build_grid();
            self.compute_densities(&grid, &mut densities);
            self.compute_lambdas(&grid, &densities, &mut lambdas);
            let corrections = self.compute_corrections(&grid, &lambdas);
            for (index, particle) in self.particles.iter_mut().enumerate() {
                let correction = corrections[index];
                particle.pos[0] += correction[0];
                particle.pos[1] += correction[1];
                particle.density = densities[index];
            }
        }
        for (index, particle) in self.particles.iter_mut().enumerate() {
            for axis in 0..2 {
                // previous 是积分后的位置；保留积分速度，只叠加密度投影造成的位移，
                // 否则自由下落的速度会被每帧清零，液体永远无法在重力下移动。
                let projected = (particle.pos[axis] - previous[index][axis]) / dt;
                particle.vel[axis] = (integrated_velocities[index][axis] + projected)
                    .clamp(-2.5, 2.5);
            }
        }
    }

    fn compute_densities(&self, grid: &Grid, densities: &mut [f32]) {
        for (index, particle) in self.particles.iter().enumerate() {
            let mut density = particle.mass * kernel(0.0);
            for neighbor in grid.neighbors(particle.pos) {
                if neighbor == index {
                    continue;
                }
                let other = self.particles[neighbor];
                let distance_sq = distance_sq(particle.pos, other.pos);
                if distance_sq < SUPPORT_SQ {
                    density += other.mass * kernel(distance_sq);
                }
            }
            densities[index] = density;
        }
    }

    fn compute_lambdas(&self, grid: &Grid, densities: &[f32], lambdas: &mut [f32]) {
        for (index, particle) in self.particles.iter().enumerate() {
            let gradient_sum = kernel_gradient_magnitude_sq(0.0) * particle.mass.powi(2);
            let mut gradient_sum = gradient_sum;
            let mut density_gradient_sum = 0.0;
            for neighbor in grid.neighbors(particle.pos) {
                if neighbor == index {
                    continue;
                }
                let other = self.particles[neighbor];
                let distance_sq = distance_sq(particle.pos, other.pos);
                if distance_sq >= SUPPORT_SQ {
                    continue;
                }
                let gradient = kernel_gradient(distance_sq);
                gradient_sum += gradient * gradient * other.mass.powi(2);
                let dx = particle.pos[0] - other.pos[0];
                let dy = particle.pos[1] - other.pos[1];
                density_gradient_sum += gradient * gradient * (dx * dx + dy * dy);
            }
            // 只抵抗压缩，不产生张力：稀疏的倒入液滴若被 PBF“吸”成一点，
            // 会在杯口附近静止，这正是旧版试剂不落底的另一层原因。
            let constraint = (densities[index] / REST_DENSITY - 1.0).max(0.0);
            // 少量人工压力抑制高密度粒子簇的塌陷。
            let scorr = -0.0008 * density_gradient_sum.max(0.0);
            let denominator = gradient_sum + scorr + PRESSURE_EPSILON;
            lambdas[index] = if denominator > f32::EPSILON && constraint > 0.0 {
                (-constraint / denominator).clamp(-0.08, 0.0)
            } else {
                0.0
            };
        }
    }

    fn compute_corrections(&self, grid: &Grid, lambdas: &[f32]) -> Vec<[f32; 2]> {
        let mut corrections = vec![[0.0; 2]; self.particles.len()];
        for (index, particle) in self.particles.iter().enumerate() {
            for neighbor in grid.neighbors(particle.pos) {
                if neighbor == index {
                    continue;
                }
                let other = self.particles[neighbor];
                let distance_sq = distance_sq(particle.pos, other.pos);
                if distance_sq >= SUPPORT_SQ {
                    continue;
                }
                let dx = particle.pos[0] - other.pos[0];
                let dy = particle.pos[1] - other.pos[1];
                let gradient = kernel_gradient(distance_sq);
                let scale = (lambdas[index] + lambdas[neighbor]) * gradient / REST_DENSITY;
                corrections[index][0] += scale * dx;
                corrections[index][1] += scale * dy;
            }
        }
        for correction in &mut corrections {
            correction[0] = (correction[0] * 0.72).clamp(-0.012, 0.012);
            correction[1] = (correction[1] * 0.72).clamp(-0.012, 0.012);
        }
        corrections
    }

    fn mix_neighborhood(&mut self, dt: f32) {
        let grid = self.build_grid();
        let mut color_delta = vec![[0.0; 4]; self.particles.len()];
        let mut uv_delta = vec![[0.0; 4]; self.particles.len()];
        let mut emission_delta = vec![0.0; self.particles.len()];
        let mut weights = vec![0.0; self.particles.len()];
        let color_rate = 1.0 - (-2.2 * dt).exp();
        let uv_rate = 1.0 - (-1.7 * dt).exp();
        let emission_rate = 1.0 - (-2.8 * dt).exp();
        for (index, particle) in self.particles.iter().enumerate() {
            for neighbor in grid.neighbors(particle.pos) {
                if neighbor == index {
                    continue;
                }
                let other = self.particles[neighbor];
                let distance_sq = distance_sq(particle.pos, other.pos);
                if distance_sq >= SUPPORT_SQ {
                    continue;
                }
                let weight = (1.0 - distance_sq / SUPPORT_SQ).powi(2);
                weights[index] += weight;
                for channel in 0..4 {
                    color_delta[index][channel] +=
                        (other.color[channel] - particle.color[channel]) * weight;
                    uv_delta[index][channel] +=
                        (other.uv_color[channel] - particle.uv_color[channel]) * weight;
                }
                emission_delta[index] += (other.emission - particle.emission) * weight;
            }
        }
        for (index, particle) in self.particles.iter_mut().enumerate() {
            if weights[index] <= f32::EPSILON {
                continue;
            }
            for channel in 0..4 {
                particle.color[channel] +=
                    color_delta[index][channel] / weights[index] * color_rate;
                particle.uv_color[channel] += uv_delta[index][channel] / weights[index] * uv_rate;
            }
            particle.emission += emission_delta[index] / weights[index] * emission_rate;
        }
    }

    fn update_temperatures(&mut self, dt: f32, env: FluidEnv) {
        let heat = env.heating.clamp(0.0, 2.0);
        let cool = env.cooling.clamp(0.0, 2.0);
        let ambient = 0.5 + heat * 0.32 - cool * 0.32;
        let mut temperatures = self.temperatures.clone();
        let grid = self.build_grid();
        for (index, particle) in self.particles.iter().enumerate() {
            let mut sum = 0.0;
            let mut weight_sum = 0.0;
            for neighbor in grid.neighbors(particle.pos) {
                if neighbor == index {
                    continue;
                }
                let distance_sq = distance_sq(particle.pos, self.particles[neighbor].pos);
                if distance_sq < SUPPORT_SQ {
                    let weight = 1.0 - distance_sq / SUPPORT_SQ;
                    sum += self.temperatures[neighbor] * weight;
                    weight_sum += weight;
                }
            }
            let local = if weight_sum > 0.0 {
                sum / weight_sum
            } else {
                ambient
            };
            temperatures[index] += ((local - temperatures[index]) * 1.8
                + (ambient - temperatures[index]) * (heat + cool) * 0.8)
                * dt;
            temperatures[index] = temperatures[index].clamp(0.0, 1.0);
        }
        self.temperatures = temperatures;
        for (index, particle) in self.particles.iter_mut().enumerate() {
            let temperature = self.temperatures[index];
            let warmth = (temperature - 0.5) * 0.035;
            particle.color[0] = (particle.color[0] + warmth * dt).clamp(0.0, 1.0);
            particle.color[2] = (particle.color[2] - warmth * dt).clamp(0.0, 1.0);
        }
    }

    fn apply_boundaries(&mut self) {
        for particle in &mut self.particles {
            let restitution = match particle.phase {
                FluidPhase::Sodium => 0.58,
                FluidPhase::Bubble => 0.05,
                FluidPhase::Crystal => 0.16,
                _ => 0.12,
            };
            if particle.pos[1] > CUP_BOTTOM {
                particle.pos[1] = CUP_BOTTOM;
                particle.vel[1] = -particle.vel[1].abs() * restitution;
            }

            // 杯底是圆角而非矩形：越接近底边，可用横向范围越小，避免粒子穿模。
            let corner_start = CUP_BOTTOM - CUP_CORNER_RADIUS;
            let corner_t = ((particle.pos[1] - corner_start) / CUP_CORNER_RADIUS)
                .clamp(0.0, 1.0);
            let inset = CUP_CORNER_RADIUS
                * (1.0 - (1.0 - corner_t * corner_t).max(0.0).sqrt());
            let left = CUP_LEFT + inset;
            let right = CUP_RIGHT - inset;
            if particle.pos[0] < left {
                particle.pos[0] = left;
                particle.vel[0] = particle.vel[0].abs() * restitution;
            } else if particle.pos[0] > right {
                particle.pos[0] = right;
                particle.vel[0] = -particle.vel[0].abs() * restitution;
            }

            // 顶部开口仍允许少量喷溅；向上的气泡到达杯口后柔和回落。
            if particle.pos[1] < CUP_TOP {
                if particle.phase == FluidPhase::Bubble {
                    particle.pos[1] = CUP_TOP;
                    particle.vel[1] = particle.vel[1].abs() * restitution;
                } else if particle.vel[1] < 0.0 && particle.pos[1] > CUP_TOP - 0.035 {
                    // 保留杯口附近的喷溅，重力会在下一步把它带回杯内。
                } else {
                    particle.pos[1] = CUP_TOP;
                    particle.vel[1] = particle.vel[1].abs() * restitution;
                }
            }
            if particle.vel[0].abs() < 0.0015 {
                particle.vel[0] = 0.0;
            }
            if particle.vel[1].abs() < 0.0015 {
                particle.vel[1] = 0.0;
            }
        }
    }

    fn update_lifetimes(&mut self, dt: f32) {
        let mut index = 0;
        while index < self.particles.len() {
            self.particles[index].age += dt;
            let expired = self.particles[index].life > 0.0
                && self.particles[index].age >= self.particles[index].life;
            if expired {
                self.particles.remove(index);
                self.temperatures.remove(index);
            } else {
                index += 1;
            }
        }
    }

    fn advance_crystallization(&mut self, dt: f32) {
        let Some(mut wave) = self.crystallization else {
            return;
        };
        wave.radius += dt * 0.19;
        if wave.radius > 0.85 {
            wave.active = false;
        }
        for (index, particle) in self.particles.iter_mut().enumerate() {
            if particle.phase != FluidPhase::Water {
                continue;
            }
            let distance =
                (particle.pos[0] - wave.origin[0]).hypot(particle.pos[1] - wave.origin[1]);
            if distance <= wave.radius && (distance < wave.radius - 0.045 || particle.seed < 0.82) {
                particle.phase = FluidPhase::Crystal;
                particle.mass = 2.2;
                particle.life = 18.0;
                particle.emission = (particle.emission + 0.24).min(1.0);
                for channel in 0..4 {
                    particle.color[channel] +=
                        (wave.color[channel] - particle.color[channel]) * 0.38;
                    particle.uv_color[channel] +=
                        (wave.color[channel] - particle.uv_color[channel]) * 0.38;
                }
                self.temperatures[index] = (self.temperatures[index] + 0.08).min(1.0);
            }
        }
        self.crystallization = Some(wave);
    }

    fn build_grid(&self) -> Grid {
        let mut cells: HashMap<(i32, i32), Vec<usize>> =
            HashMap::with_capacity(self.particles.len() * 2);
        for (index, particle) in self.particles.iter().enumerate() {
            let key = (
                (particle.pos[0] / CELL_SIZE).floor() as i32,
                (particle.pos[1] / CELL_SIZE).floor() as i32,
            );
            cells.entry(key).or_default().push(index);
        }
        Grid { cells }
    }

    fn wake(&mut self) {
        self.sleeping = false;
        self.calm_frames = 0;
    }

    fn next_random(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.rng >> 8) as f32 / 16_777_216.0
    }
}

struct Grid {
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl Grid {
    fn neighbors(&self, pos: [f32; 2]) -> Neighbors<'_> {
        let cell_x = (pos[0] / CELL_SIZE).floor() as i32;
        let cell_y = (pos[1] / CELL_SIZE).floor() as i32;
        Neighbors {
            grid: self,
            cell_x,
            cell_y,
            offset: 0,
            current: &[][..],
        }
    }
}

struct Neighbors<'a> {
    grid: &'a Grid,
    cell_x: i32,
    cell_y: i32,
    offset: i32,
    current: &'a [usize],
}

impl Iterator for Neighbors<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(index) = self.current.first().copied() {
                self.current = &self.current[1..];
                return Some(index);
            }
            if self.offset >= GRID_OFFSETS {
                return None;
            }
            let span = GRID_RADIUS * 2 + 1;
            let dx = self.offset % span - GRID_RADIUS;
            let dy = self.offset / span - GRID_RADIUS;
            self.offset += 1;
            self.current = self
                .grid
                .cells
                .get(&(self.cell_x + dx, self.cell_y + dy))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
        }
    }
}

struct XorShift(u32);

impl XorShift {
    fn new(seed: u32) -> Self {
        Self(if seed == 0 { 0x9e37_79b9 } else { seed })
    }

    fn next(&mut self) -> u32 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 17;
        value ^= value << 5;
        self.0 = value;
        value
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / 16_777_216.0
    }
}

// 供 Particle 构建器使用的确定性 seed，不引入额外随机源。
trait WithSeed {
    fn with_seed(self, seed: f32) -> Self;
}

impl WithSeed for Particle {
    fn with_seed(mut self, seed: f32) -> Self {
        self.seed = seed.clamp(0.0, 1.0);
        self
    }
}

fn normalized_quality(quality: usize) -> usize {
    if quality <= LOW_PARTICLES {
        LOW_PARTICLES
    } else if quality <= DEFAULT_PARTICLES {
        DEFAULT_PARTICLES
    } else {
        MAX_PARTICLES
    }
}

fn kernel(distance_sq: f32) -> f32 {
    if distance_sq >= SUPPORT_SQ {
        return 0.0;
    }
    4.0 / (PI * SUPPORT.powi(4)) * (SUPPORT_SQ - distance_sq).powi(3)
}

fn kernel_gradient(distance_sq: f32) -> f32 {
    if distance_sq >= SUPPORT_SQ {
        return 0.0;
    }
    -24.0 / (PI * SUPPORT.powi(6)) * (SUPPORT_SQ - distance_sq).powi(2)
}

fn kernel_gradient_magnitude_sq(distance_sq: f32) -> f32 {
    if distance_sq >= SUPPORT_SQ {
        return 0.0;
    }
    let term = SUPPORT_SQ - distance_sq;
    (24.0 / (PI * SUPPORT.powi(6))).powi(2) * term.powi(4) * distance_sq
}

fn distance_sq(a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

fn finite_vec(value: [f32; 2]) -> [f32; 2] {
    [finite(value[0]), finite(value[1])]
}

fn finite_pos(value: [f32; 2]) -> [f32; 2] {
    [
        finite(value[0]).clamp(CUP_LEFT, CUP_RIGHT),
        finite(value[1]).clamp(CUP_TOP, CUP_BOTTOM),
    ]
}

fn finite(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

fn finite_nonnegative(value: f32) -> f32 {
    finite(value).max(0.0)
}

fn finite_color(value: [f32; 4]) -> [f32; 4] {
    [
        finite(value[0]).clamp(0.0, 1.0),
        finite(value[1]).clamp(0.0, 1.0),
        finite(value[2]).clamp(0.0, 1.0),
        finite(value[3]).clamp(0.0, 1.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particles_stay_finite_and_inside_cup() {
        let mut sim = FluidSim::new(LOW_PARTICLES);
        sim.shake(1.4);
        for _ in 0..90 {
            sim.step(1.0 / 60.0, FluidEnv::default());
        }
        for particle in &sim.particles {
            assert!(particle.pos[0].is_finite() && particle.pos[1].is_finite());
            assert!(particle.vel[0].is_finite() && particle.vel[1].is_finite());
            assert!(particle.pos[0] >= CUP_LEFT - 1.0e-5 && particle.pos[0] <= CUP_RIGHT + 1.0e-5);
            assert!(particle.pos[1] >= CUP_TOP - 1.0e-5 && particle.pos[1] <= CUP_BOTTOM + 1.0e-5);
        }
    }

    #[test]
    fn low_quality_caps_particle_count_at_250() {
        let mut sim = FluidSim::new(1);
        assert_eq!(sim.particles.len(), LOW_PARTICLES);
        for index in 0..LOW_PARTICLES + 20 {
            let result = sim.spawn_particle(Particle::new(
                [0.5, 0.8],
                FluidPhase::Water,
                [0.2, 0.6, 0.9, 1.0 + index as f32],
            ));
            assert!(result.is_none());
        }
        assert_eq!(sim.particles.len(), LOW_PARTICLES);
    }

    #[test]
    fn quality_changes_match_real_particle_count() {
        let mut sim = FluidSim::new(DEFAULT_PARTICLES);
        sim.set_quality(LOW_PARTICLES);
        assert_eq!(sim.particles.len(), LOW_PARTICLES);
        assert_eq!(sim.temperatures.len(), LOW_PARTICLES);
        sim.set_quality(DEFAULT_PARTICLES);
        assert_eq!(sim.particles.len(), DEFAULT_PARTICLES);
        assert_eq!(sim.temperatures.len(), DEFAULT_PARTICLES);
    }

    #[test]
    fn pouring_into_full_cup_recycles_water_slots() {
        let mut sim = FluidSim::new(LOW_PARTICLES);
        assert_eq!(sim.particles.len(), LOW_PARTICLES);
        sim.pour(
            FluidPhase::Organic,
            1.5,
            [0.5, 0.1, 0.7, 1.0],
            0.0,
            [0.0; 4],
            24,
        );
        assert_eq!(sim.particles.len(), LOW_PARTICLES);
        assert_eq!(sim.count_phase(FluidPhase::Organic), 24);
        assert_eq!(sim.temperatures.len(), sim.particles.len());
    }

    #[test]
    fn neighborhood_diffusion_is_local() {
        let mut sim = FluidSim::new(LOW_PARTICLES);
        sim.clear();
        sim.spawn_particle(Particle::new(
            [0.4, 0.5],
            FluidPhase::Water,
            [1.0, 0.0, 0.0, 1.0],
        ));
        sim.spawn_particle(Particle::new(
            [0.42, 0.5],
            FluidPhase::Water,
            [0.0, 0.0, 1.0, 1.0],
        ));
        sim.spawn_particle(Particle::new(
            [0.7, 0.5],
            FluidPhase::Water,
            [0.0, 1.0, 0.0, 1.0],
        ));
        sim.mix_neighborhood(0.1);
        assert!(sim.particles[0].color[2] > 0.01);
        assert!(sim.particles[1].color[0] > 0.01);
        assert_eq!(sim.particles[2].color, [0.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn still_fluid_converges_and_stops_repainting() {
        let mut sim = FluidSim::new(LOW_PARTICLES);
        let env = FluidEnv::default();
        let mut moving = true;
        for _ in 0..900 {
            moving = sim.step(1.0 / 60.0, env);
            if !moving {
                break;
            }
        }
        assert!(!moving);
        assert!(sim.energy() < 1.0e-6);
    }

    #[test]
    fn liquid_settles_against_rounded_bottom() {
        let mut sim = FluidSim::new(LOW_PARTICLES);
        let mut moving = true;
        for _ in 0..600 {
            moving = sim.step(1.0 / 60.0, FluidEnv::default());
            if !moving {
                break;
            }
        }
        assert!(!moving, "液体应在静置后停止重绘");
        assert!(sim
            .particles
            .iter()
            .any(|particle| particle.pos[1] >= CUP_BOTTOM - 0.04));
        let near_bottom = sim
            .particles
            .iter()
            .filter(|particle| particle.pos[1] >= CUP_BOTTOM - 0.32)
            .count();
        assert!(near_bottom * 10 >= sim.particles.len() * 9);
    }

    #[test]
    fn poured_reagent_enters_at_rim_and_falls_downward() {
        let mut sim = FluidSim::new(LOW_PARTICLES);
        sim.clear();
        sim.pour(
            FluidPhase::Water,
            1.0,
            [0.2, 0.6, 0.9, 1.0],
            0.0,
            [0.0; 4],
            8,
        );
        assert!(sim.particles.iter().all(|particle| {
            (CUP_TOP + 0.03..CUP_TOP + 0.06).contains(&particle.pos[1])
                && particle.vel[1] > 0.0
        }));
        for _ in 0..180 {
            sim.step(1.0 / 60.0, FluidEnv::default());
        }
        assert!(sim
            .particles
            .iter()
            .all(|particle| particle.pos[1] >= CUP_BOTTOM - 0.04));
    }

    #[test]
    fn tilt_wakes_fluid_forms_sloped_surface_then_settles() {
        let mut sim = FluidSim::new(LOW_PARTICLES);
        for _ in 0..600 {
            if !sim.step(1.0 / 60.0, FluidEnv::default()) {
                break;
            }
        }
        let angle = -10.0_f32.to_radians();
        let tilted = FluidEnv {
            gravity: [angle.sin() * 1.35, angle.cos() * 1.35],
            ..FluidEnv::default()
        };
        assert!(sim.step(1.0 / 60.0, tilted), "倾斜必须唤醒流体");
        let mut moving = true;
        for _ in 0..600 {
            moving = sim.step(1.0 / 60.0, tilted);
            if !moving {
                break;
            }
        }
        assert!(!moving, "倾斜后的液体也应最终停稳");
        let left_top = sim
            .particles
            .iter()
            .filter(|particle| particle.pos[0] < CUP_LEFT + 0.10)
            .map(|particle| particle.pos[1])
            .min_by(f32::total_cmp)
            .unwrap_or(CUP_BOTTOM);
        let right_top = sim
            .particles
            .iter()
            .filter(|particle| particle.pos[0] > CUP_RIGHT - 0.10)
            .map(|particle| particle.pos[1])
            .min_by(f32::total_cmp)
            .unwrap_or(CUP_BOTTOM);
        assert!(
            right_top - left_top > 0.010,
            "液面应沿重力方向形成可见斜度: left={left_top}, right={right_top}"
        );
    }

    #[test]
    fn crystallization_wave_is_not_instant() {
        let mut sim = FluidSim::new(LOW_PARTICLES);
        sim.trigger_crystallization([0.5, 0.3], [0.8, 0.6, 1.0, 1.0]);
        sim.step(1.0 / 60.0, FluidEnv::default());
        assert!(sim.count_phase(FluidPhase::Crystal) < LOW_PARTICLES / 4);
        for _ in 0..240 {
            sim.step(1.0 / 60.0, FluidEnv::default());
        }
        assert!(sim.count_phase(FluidPhase::Crystal) > LOW_PARTICLES / 2);
    }
}
