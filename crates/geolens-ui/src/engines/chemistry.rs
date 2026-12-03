//! 化学魔药台：JSON 试剂库 + 多相流体 + WGSL HDR 画布 + 矢量实验效果。
//!
//! 所有按钮只向 `AppCommand` 队列写入意图；真实状态变化集中在
//! [`ChemistryEngine::handle_command`]，因此后续 MCP 与人工点击完全同路。

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Painter, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use serde::Deserialize;

use super::{ActionSpec, EngineCtx, EngineOutcome, EngineSnapshot, LabEngine, Readout, Subject};
use crate::app_bus::{
    AiReactionSpec, AppCommand, ChemistryCommand, ChemistrySnapshot, ReactionRecord, ThoughtPrompt,
};
use crate::fluid_sim::{
    FluidEnv, FluidPhase, FluidSim, CUP_BOTTOM, CUP_CORNER_RADIUS, CUP_LEFT, CUP_RIGHT, CUP_TOP,
    DEFAULT_PARTICLES, LOW_PARTICLES, MAX_PARTICLES,
};
use crate::gpu_lab_renderer::{GpuLabCallback, LabRenderData, LabUniforms, ParticleGpu};
use crate::widgets;

pub fn build(data_dir: Option<std::path::PathBuf>) -> ChemistryEngine {
    ChemistryEngine::new(data_dir)
}

#[derive(Clone, Debug, Deserialize)]
struct Reagent {
    id: String,
    name: String,
    category: String,
    color: String,
    phase: String,
    density: f32,
    emission: f32,
    uv_color: String,
    system_hint: String,
    wonder_prompt: String,
}

#[derive(Clone, Debug, Deserialize)]
struct ReactionDef {
    id: String,
    name: String,
    ingredients: Vec<String>,
    effect: String,
    prompt: String,
}

#[derive(Clone, Copy, Debug)]
struct SmokeParticle {
    pos: [f32; 2],
    vel: [f32; 2],
    age: f32,
    life: f32,
    color: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
struct GardenTree {
    origin: [f32; 2],
    color: [f32; 4],
    seed: f32,
    growth: f32,
}

#[derive(Clone, Debug)]
struct HoldState {
    reagent: String,
    started: f64,
    last_emit: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShelfView {
    Category,
    Recipe,
}

pub struct ChemistryEngine {
    fluid: FluidSim,
    reagents: Vec<Reagent>,
    reactions: Vec<ReactionDef>,
    quality: usize,
    temperature_c: f32,
    target_temperature: f32,
    ph: f32,
    heating: bool,
    ice_bath: bool,
    stirring: bool,
    ventilation: bool,
    uv_on: bool,
    uv_pos: [f32; 2],
    uv_drag: bool,
    tilt_degrees: f32,
    concentrations: BTreeMap<String, f32>,
    added: BTreeSet<String>,
    triggered: BTreeSet<String>,
    effects: BTreeMap<String, f64>,
    recent: VecDeque<ReactionRecord>,
    prompt: Option<ThoughtPrompt>,
    time: f64,
    sequence: u64,
    smoke: Vec<SmokeParticle>,
    trees: Vec<GardenTree>,
    hidden_unlocked: bool,
    hidden_at: Option<f64>,
    purity: f32,
    safety_badge: Option<String>,
    pending_commands: Vec<AppCommand>,
    hold: Option<HoldState>,
    spawn_accumulator: f32,
    shake_until: f64,
    chameleon_at: Option<f64>,
    shelf_view: ShelfView,
    reagent_category: usize,
    reagent_filter: String,
    expanded_recipe: Option<String>,
}

impl ChemistryEngine {
    pub fn new(_data_dir: Option<std::path::PathBuf>) -> Self {
        let reagents = load_reagents();
        let reactions = load_reactions();
        let quality = std::env::var("GEOLENS_QUALITY")
            .ok()
            .and_then(|raw| raw.trim().parse::<usize>().ok())
            .unwrap_or(DEFAULT_PARTICLES)
            .clamp(LOW_PARTICLES, MAX_PARTICLES);
        Self {
            fluid: FluidSim::new(quality),
            reagents,
            reactions,
            quality,
            temperature_c: 22.0,
            target_temperature: 22.0,
            ph: 7.0,
            heating: false,
            ice_bath: false,
            stirring: false,
            ventilation: false,
            uv_on: false,
            uv_pos: [0.86, 0.22],
            uv_drag: false,
            tilt_degrees: 0.0,
            concentrations: BTreeMap::new(),
            added: BTreeSet::new(),
            triggered: BTreeSet::new(),
            effects: BTreeMap::new(),
            recent: VecDeque::new(),
            prompt: None,
            time: 0.0,
            sequence: 0,
            smoke: Vec::new(),
            trees: Vec::new(),
            hidden_unlocked: false,
            hidden_at: None,
            purity: 0.0,
            safety_badge: None,
            pending_commands: Vec::new(),
            hold: None,
            spawn_accumulator: 0.0,
            shake_until: 0.0,
            chameleon_at: None,
            shelf_view: ShelfView::Category,
            reagent_category: 0,
            reagent_filter: String::new(),
            expanded_recipe: None,
        }
    }

    fn reagent(&self, id: &str) -> Option<Reagent> {
        self.reagents.iter().find(|r| r.id == id).cloned()
    }

    fn push_command(&mut self, command: ChemistryCommand) {
        self.pending_commands.push(AppCommand::Chemistry(command));
    }

    fn handle_chemistry(&mut self, command: ChemistryCommand) -> bool {
        match command {
            ChemistryCommand::Pour { reagent, amount } => self.pour(&reagent, amount),
            ChemistryCommand::SetTemperature(target) => {
                self.target_temperature = target.clamp(-5.0, 120.0);
                self.heating = self.target_temperature > self.temperature_c + 1.0;
                self.ice_bath = self.target_temperature < self.temperature_c - 1.0;
                true
            }
            ChemistryCommand::SetStirring(on) => {
                self.stirring = on;
                true
            }
            ChemistryCommand::SetVentilation(on) => {
                self.ventilation = on;
                if on {
                    self.safety_badge = None;
                }
                true
            }
            ChemistryCommand::SetUv { x, y, on } => {
                self.uv_pos = [x.clamp(0.04, 0.96), y.clamp(0.04, 0.96)];
                self.uv_on = on;
                true
            }
            ChemistryCommand::SetTilt(degrees) => {
                self.tilt_degrees = degrees.clamp(-38.0, 38.0);
                true
            }
            ChemistryCommand::Seed => self.seed(),
            ChemistryCommand::Filter => {
                let before = self.fluid.particles.len();
                self.fluid.remove_phase(FluidPhase::Crystal);
                before != self.fluid.particles.len()
            }
            ChemistryCommand::Clean => {
                self.clean();
                true
            }
            ChemistryCommand::Shake => {
                self.fluid.shake(1.0);
                self.shake_until = self.time + 1.1;
                true
            }
            ChemistryCommand::SetQuality(quality) => {
                self.quality = quality.clamp(LOW_PARTICLES, MAX_PARTICLES);
                self.fluid.set_quality(self.quality);
                true
            }
        }
    }

    fn pour(&mut self, reagent_id: &str, amount: f32) -> bool {
        let Some(reagent) = self.reagent(reagent_id) else {
            return false;
        };
        let amount = amount.clamp(0.05, 2.0);
        let color = parse_hex(&reagent.color);
        let uv_color = parse_hex(&reagent.uv_color);
        let phase = parse_phase(&reagent.phase);
        *self.concentrations.entry(reagent.id.clone()).or_insert(0.0) += amount * 0.1;
        self.added.insert(reagent.id.clone());
        let count = ((amount * 54.0) as usize).clamp(6, 90);
        if phase == FluidPhase::Sodium {
            self.fluid.pour(phase, reagent.density, color, reagent.emission, uv_color, 1);
        } else {
            self.fluid.pour(phase, reagent.density, color, reagent.emission, uv_color, count);
        }

        if reagent.id == "sodium_metal" {
            self.ph = (self.ph + 1.8).min(14.0);
        }
        if reagent.id == "alkali" {
            self.ph = (self.ph + 1.2).min(14.0);
        }
        if reagent.id == "ammonia" {
            self.ph = (self.ph + 0.8).min(14.0);
        }
        if reagent.id == "dilute_acid" {
            self.ph = (self.ph - 1.6).max(0.0);
        }
        if reagent.id == "concentrated_nitric" || reagent.id == "concentrated_sulfuric" {
            self.ph = (self.ph - 1.2).max(0.0);
        }

        self.prompt = Some(ThoughtPrompt {
            title: reagent.name.clone(),
            text: reagent.wonder_prompt.clone(),
            system_hint: Some(reagent.system_hint.clone()),
        });
        self.check_reactions();
        // 指示剂颜色由当前 pH 决定，而不是只播放一次反应，因此可反复酸碱切换。
        self.refresh_phenolphthalein();
        true
    }

    fn refresh_phenolphthalein(&mut self) {
        if !self.added.contains("phenolphthalein") {
            return;
        }
        let pinkness = ((self.ph - 7.0) / 1.2).clamp(0.0, 1.0);
        let clear = [0.78, 0.90, 0.94, 0.72];
        let pink = [0.96, 0.10, 0.46, 0.94];
        let mut color = [0.0; 4];
        for channel in 0..4 {
            color[channel] = clear[channel] + (pink[channel] - clear[channel]) * pinkness;
        }
        for particle in &mut self.fluid.particles {
            if particle.phase == FluidPhase::Water {
                particle.color = color;
            }
        }
    }

    fn check_reactions(&mut self) {
        let candidates: Vec<_> = self
            .reactions
            .iter()
            .filter(|r| {
                !self.triggered.contains(&r.id)
                    && r.ingredients.iter().all(|id| self.added.contains(id))
            })
            .cloned()
            .collect();
        for reaction in candidates {
            self.triggered.insert(reaction.id.clone());
            self.trigger_reaction(&reaction);
        }
    }

    fn trigger_reaction(&mut self, reaction: &ReactionDef) {
        self.sequence += 1;
        self.recent.push_back(ReactionRecord {
            sequence: self.sequence,
            id: reaction.id.clone(),
            name: reaction.name.clone(),
            prompt: reaction.prompt.clone(),
            elapsed: 0.0,
        });
        if self.recent.len() > 12 {
            self.recent.pop_front();
        }
        self.prompt = Some(ThoughtPrompt {
            title: reaction.name.clone(),
            text: reaction.prompt.clone(),
            system_hint: None,
        });
        self.effects.insert(reaction.id.clone(), self.time + 30.0);

        match reaction.effect.as_str() {
            "luminol_glow" => {
                for p in &mut self.fluid.particles {
                    if p.phase == FluidPhase::Water {
                        p.emission = (p.emission + 1.8).min(3.0);
                        p.uv_color = [0.0, 0.9, 1.0, 0.9];
                        p.color = [0.08, 0.72, 1.0, 0.92];
                    }
                }
            }
            "fluorescence_green" | "fluorescence_pink" | "fluorescence_blue" => {
                let uv = match reaction.effect.as_str() {
                    "fluorescence_pink" => [1.0, 0.08, 0.48, 1.0],
                    "fluorescence_blue" => [0.30, 0.78, 1.0, 1.0],
                    _ => [0.20, 1.0, 0.12, 1.0],
                };
                for p in self.fluid.particles.iter_mut().rev().take(90) {
                    p.uv_color = uv;
                }
            }
            "extraction" => {
                for p in &mut self.fluid.particles {
                    if p.phase == FluidPhase::Organic {
                        p.color = [0.58, 0.08, 0.72, 0.92];
                    }
                }
            }
            "bz_oscillation" => {
                self.effects.insert("bz".into(), self.time + 36.0);
            }
            "golden_rain" => {
                self.fluid.pour(
                    FluidPhase::Crystal,
                    1.4,
                    [1.0, 0.72, 0.08, 1.0],
                    0.18,
                    [0.0, 0.0, 0.0, 0.0],
                    42,
                );
            }
            "hot_ice" => {
                self.prompt = Some(ThoughtPrompt {
                    title: "瞬冻热冰 · 等待晶种".into(),
                    text: "过饱和醋酸钠已就位：点击实验工具里的「投晶种」，观察凝结波扩散。".into(),
                    system_hint: Some("结晶会从投种点向外推进，并释放热量".into()),
                });
            }
            "phenolphthalein_color" => self.refresh_phenolphthalein(),
            "garden_blue" | "garden_pink" | "garden_green" | "garden_amber" => {
                let color = match reaction.effect.as_str() {
                    "garden_pink" => [1.0, 0.42, 0.68, 1.0],
                    "garden_green" => [0.28, 0.9, 0.56, 1.0],
                    "garden_amber" => [0.96, 0.62, 0.18, 1.0],
                    _ => [0.18, 0.55, 1.0, 1.0],
                };
                let origin = [0.34 + (self.trees.len() as f32 * 0.11) % 0.32, 0.84];
                self.trees.push(GardenTree {
                    origin,
                    color,
                    seed: self.trees.len() as f32 + 1.0,
                    growth: 0.0,
                });
                self.fluid.pour(FluidPhase::Crystal, 1.3, color, 0.0, [0.0, 0.0, 0.0, 0.0], 12);
            }
            "chameleon" => {
                self.chameleon_at = Some(self.time);
                self.fluid.pour(
                    FluidPhase::Water,
                    1.0,
                    [0.55, 0.05, 0.72, 0.9],
                    0.0,
                    [0.0, 0.0, 0.0, 0.0],
                    36,
                );
            }
            "copper_complex" => {
                let ammonia = self.concentrations.get("ammonia").copied().unwrap_or(0.0);
                let color = if ammonia > 0.35 {
                    [0.06, 0.16, 0.72, 0.92]
                } else {
                    [0.32, 0.72, 0.92, 0.9]
                };
                for p in &mut self.fluid.particles {
                    if p.phase == FluidPhase::Water {
                        p.color = color;
                    }
                }
            }
            "blood_complex" => {
                self.fluid.pour(
                    FluidPhase::Water,
                    1.0,
                    [0.72, 0.02, 0.06, 0.9],
                    0.04,
                    [0.0, 0.0, 0.0, 0.0],
                    48,
                );
            }
            "foam_column" => {
                self.fluid.trigger_bubbles(110, [1.0, 0.35, 0.62, 0.9]);
                self.effects.insert("foam".into(), self.time + 7.0);
            }
            "sodium_dance" => {
                self.fluid.pour(
                    FluidPhase::Sodium,
                    1.8,
                    [0.82, 0.82, 0.76, 1.0],
                    0.6,
                    [1.0, 0.72, 0.08, 1.0],
                    1,
                );
                self.fluid.pour(
                    FluidPhase::Water,
                    1.0,
                    [0.82, 0.12, 0.55, 0.8],
                    0.1,
                    [0.0, 0.0, 0.0, 0.0],
                    28,
                );
                self.temperature_c += 8.0;
                self.effects.insert("sodium".into(), self.time + 7.0);
            }
            "copper_nitric" => {
                for p in &mut self.fluid.particles {
                    if p.phase == FluidPhase::Water {
                        p.color = [0.05, 0.62, 0.38, 0.9];
                    }
                }
                if !self.ventilation {
                    self.safety_badge = Some("红棕 NO₂ 烟雾正在积聚，请打开通风橱".into());
                }
                self.effects.insert("no2".into(), self.time + 10.0);
            }
            "acid_splash" => {
                self.temperature_c += 24.0;
                self.fluid.shake(1.5);
                self.safety_badge = Some("向浓硫酸中倒水会剧烈放热，请记住正确顺序".into());
                self.effects.insert("splash".into(), self.time + 3.0);
            }
            "hidden_ending" => {
                self.hidden_at = Some(self.time + 1.0);
                self.fluid.pour(
                    FluidPhase::Crystal,
                    1.2,
                    [0.05, 0.28, 1.0, 1.0],
                    0.45,
                    [0.05, 0.28, 1.0, 1.0],
                    54,
                );
                self.purity = 96.0;
            }
            _ => {}
        }
    }

    fn seed(&mut self) -> bool {
        if !self.triggered.contains("hot_ice") {
            self.prompt = Some(ThoughtPrompt {
                title: "还差一颗晶种".into(),
                text: "先加入过饱和醋酸钠，再投下晶种。".into(),
                system_hint: None,
            });
            return true;
        }
        if self.effects.get("freeze").copied().unwrap_or(0.0) > self.time {
            self.prompt = Some(ThoughtPrompt {
                title: "凝结波正在扩散".into(),
                text: "等这一波结晶完成，再决定是否重新洗杯观察。".into(),
                system_hint: None,
            });
            return true;
        }
        self.fluid
            .trigger_crystallization([0.5, 0.72], [0.72, 0.92, 1.0, 0.96]);
        self.temperature_c += 12.0;
        self.effects.insert("freeze".into(), self.time + 4.0);
        self.prompt = Some(ThoughtPrompt {
            title: "晶种已落下".into(),
            text: "凝结波正从投种点向整杯扩散，温度读数会随放热上升。".into(),
            system_hint: None,
        });
        true
    }

    fn clean(&mut self) {
        self.fluid.clear();
        self.concentrations.clear();
        self.added.clear();
        self.triggered.clear();
        self.effects.clear();
        self.smoke.clear();
        self.trees.clear();
        self.temperature_c = 22.0;
        self.target_temperature = 22.0;
        self.ph = 7.0;
        self.heating = false;
        self.ice_bath = false;
        self.stirring = false;
        self.tilt_degrees = 0.0;
        self.hidden_unlocked = false;
        self.hidden_at = None;
        self.purity = 0.0;
        self.safety_badge = None;
        self.chameleon_at = None;
        self.prompt = Some(ThoughtPrompt {
            title: "烧杯已洗净".into(),
            text: "新的观察，从一杯清水开始。".into(),
            system_hint: None,
        });
    }

    fn inject_reaction(&mut self, spec: &AiReactionSpec) -> bool {
        let color = parse_hex(&spec.color);
        self.fluid.pour(
            FluidPhase::Water,
            1.0,
            color,
            spec.glow.clamp(0.0, 4.0),
            [color[0], color[1], color[2], spec.glow.clamp(0.0, 1.0)],
            48,
        );
        if spec.precipitate {
            self.fluid.pour(
                FluidPhase::Crystal,
                1.3,
                color,
                spec.glow * 0.3,
                [0.0, 0.0, 0.0, 0.0],
                24,
            );
        }
        let bubbles = (spec.bubble_rate.clamp(0.0, 5.0) * 18.0) as usize;
        self.fluid.trigger_bubbles(bubbles, color);
        self.temperature_c += spec.temperature_delta.clamp(-30.0, 60.0);
        self.sequence += 1;
        self.recent.push_back(ReactionRecord {
            sequence: self.sequence,
            id: "ai-custom".into(),
            name: spec.name.clone(),
            prompt: spec.prompt.clone(),
            elapsed: 0.0,
        });
        self.prompt = Some(ThoughtPrompt {
            title: spec.name.clone(),
            text: spec.prompt.clone(),
            system_hint: Some("MCP 注入的自定义反应".into()),
        });
        true
    }

    fn update_effects(&mut self, dt: f32) -> bool {
        let mut active = false;
        let now = self.time;

        let temp_delta = self.target_temperature - self.temperature_c;
        if temp_delta.abs() > 0.15 {
            let rate = if temp_delta > 0.0 { 12.0 } else { 8.0 };
            self.temperature_c += temp_delta.signum() * rate * dt;
            if (self.target_temperature - self.temperature_c).abs() < 0.15 {
                self.temperature_c = self.target_temperature;
            }
            active = true;
        }

        if let Some(end) = self.effects.get("bz").copied() {
            if now < end {
                active = true;
                for p in &mut self.fluid.particles {
                    if p.phase == FluidPhase::Water {
                        let wave = (p.pos[0] * 8.0 + p.pos[1] * 5.0 - now as f32 * 2.2).sin();
                        p.color = if wave > 0.45 {
                            [0.10, 0.24, 0.72, 0.9]
                        } else if wave < -0.45 {
                            [0.62, 0.08, 0.34, 0.9]
                        } else {
                            [0.92, 0.52, 0.06, 0.9]
                        };
                    }
                }
            }
        }

        if let Some(start) = self.chameleon_at {
            let age = (now - start) as f32;
            if age < 12.0 {
                active = true;
                for p in &mut self.fluid.particles {
                    if p.phase == FluidPhase::Water {
                        let local = (age * 0.55 - p.pos[1] * 5.0 - p.pos[0] * 1.5).clamp(0.0, 3.0);
                        p.color = if local < 1.0 {
                            [0.55, 0.05, 0.72, 0.9]
                        } else if local < 2.0 {
                            [0.04, 0.42, 0.24, 0.9]
                        } else if local < 2.8 {
                            [0.52, 0.30, 0.06, 0.9]
                        } else {
                            [0.86, 0.90, 0.88, 0.82]
                        };
                    }
                }
            }
        }

        if let Some(end) = self.effects.get("luminol").copied() {
            if now > end {
                for p in &mut self.fluid.particles {
                    p.emission *= (1.0 - dt * 0.7).max(0.0);
                }
                active |= self.fluid.particles.iter().any(|p| p.emission > 0.02);
            } else {
                active = true;
            }
        }

        if self.effects.get("foam").copied().unwrap_or(0.0) > now {
            active = true;
            self.spawn_accumulator += dt;
            while self.spawn_accumulator > 0.06 {
                self.spawn_accumulator -= 0.06;
                self.fluid.trigger_bubbles(2, [1.0, 0.30, 0.58, 0.9]);
            }
        }

        if self.ice_bath && self.triggered.contains("golden_rain") {
            active = true;
            self.spawn_accumulator += dt;
            while self.spawn_accumulator > 0.09 {
                self.spawn_accumulator -= 0.09;
                self.fluid.pour(
                    FluidPhase::Crystal,
                    1.4,
                    [1.0, 0.72, 0.08, 1.0],
                    0.22,
                    [0.0, 0.0, 0.0, 0.0],
                    1,
                );
            }
        } else if self.heating && self.triggered.contains("golden_rain") {
            self.fluid.remove_phase(FluidPhase::Crystal);
        }

        if self.effects.get("no2").copied().unwrap_or(0.0) > now {
            active = true;
            self.spawn_accumulator += dt;
            while self.spawn_accumulator > 0.05 {
                self.spawn_accumulator -= 0.05;
                self.smoke.push(SmokeParticle {
                    pos: [0.46 + pseudo(self.time as f32 * 3.1) * 0.08, 0.24],
                    vel: [0.01 + pseudo(self.time as f32 * 7.7) * 0.02, -0.06],
                    age: 0.0,
                    life: 3.5,
                    color: [0.42, 0.16, 0.06, 0.55],
                });
            }
        }

        for smoke in &mut self.smoke {
            smoke.age += dt;
            smoke.pos[0] += smoke.vel[0] * dt;
            smoke.pos[1] += smoke.vel[1] * dt;
            smoke.vel[1] -= dt * 0.004;
        }
        self.smoke.retain(|s| s.age < s.life);
        active |= !self.smoke.is_empty();

        for tree in &mut self.trees {
            if tree.growth < 1.0 {
                tree.growth = (tree.growth + dt * 0.22).min(1.0);
                active = true;
            }
        }

        if let Some(unlock_at) = self.hidden_at {
            if now >= unlock_at && !self.hidden_unlocked {
                self.hidden_unlocked = true;
                self.purity = 99.1;
                self.prompt = Some(ThoughtPrompt {
                    title: "解锁隐藏结局：狱中化学家".into(),
                    text: "喜提银手镯一对（严禁触碰现实受控化学品）".into(),
                    system_hint: Some("纯游戏化抽象彩蛋".into()),
                });
            }
            if now < unlock_at + 2.5 {
                active = true;
            }
        }

        for reaction in &mut self.recent {
            reaction.elapsed += dt;
        }
        active
    }

    fn snapshot(&self) -> ChemistrySnapshot {
        ChemistrySnapshot {
            particle_count: self.fluid.particles.len(),
            quality: self.quality,
            temperature_c: self.temperature_c,
            ph: self.ph,
            concentrations: self.concentrations.clone(),
            heating: self.heating,
            ice_bath: self.ice_bath,
            stirring: self.stirring,
            ventilation: self.ventilation,
            uv_on: self.uv_on,
            uv_position: self.uv_pos,
            tilt_degrees: self.tilt_degrees,
            purity: self.purity,
            hidden_unlocked: self.hidden_unlocked,
            safety_badge: self.safety_badge.clone(),
            instruments: BTreeMap::from([
                ("heating".into(), self.heating),
                ("ice_bath".into(), self.ice_bath),
                ("stirring".into(), self.stirring),
                ("ventilation".into(), self.ventilation),
                ("uv".into(), self.uv_on),
            ]),
        }
    }
}

impl ChemistryEngine {
    fn render_tools(&mut self, ui: &mut Ui, pal: &crate::theme::Palette) {
        let temperature = if self.heating {
            2
        } else if self.ice_bath {
            1
        } else {
            0
        };
        if let Some(index) = segmented_control(ui, &["常温", "冰浴", "加热"], temperature, pal) {
            self.push_command(ChemistryCommand::SetTemperature(match index {
                1 => 4.0,
                2 => 95.0,
                _ => 22.0,
            }));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::pill_button(ui, "紫外灯", self.uv_on, pal).clicked() {
                self.push_command(ChemistryCommand::SetUv {
                    x: self.uv_pos[0],
                    y: self.uv_pos[1],
                    on: !self.uv_on,
                });
            }
            if widgets::pill_button(ui, "通风橱", self.ventilation, pal).clicked() {
                self.push_command(ChemistryCommand::SetVentilation(!self.ventilation));
            }
        });
        ui.add_space(8.0);
        let width = ((ui.available_width() - 18.0) / 4.0).max(52.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if compact_action(ui, "搅拌", self.stirring, pal, width) {
                self.push_command(ChemistryCommand::SetStirring(!self.stirring));
            }
            if compact_action(ui, "摇一摇", false, pal, width) {
                self.push_command(ChemistryCommand::Shake);
            }
            if compact_action(ui, "投晶种", false, pal, width) {
                self.push_command(ChemistryCommand::Seed);
            }
            if compact_action(ui, "过滤", false, pal, width) {
                self.push_command(ChemistryCommand::Filter);
            }
        });
    }

    fn render_category_shelf(&mut self, ui: &mut Ui, pal: &crate::theme::Palette) {
        let categories = ["酸碱基础", "金属与盐", "暗室光影", "特种彩蛋"];
        if let Some(index) = segmented_control(ui, &categories, self.reagent_category.min(3), pal) {
            self.reagent_category = index;
        }
        ui.add_space(7.0);
        egui::Frame::new()
            .fill(pal.canvas)
            .stroke(Stroke::new(1.0, pal.hairline))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(egui::Margin {
                left: 9,
                right: 9,
                top: 5,
                bottom: 5,
            })
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.reagent_filter)
                        .hint_text("筛选试剂…")
                        .font(FontId::proportional(12.0))
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY),
                );
            });
        ui.add_space(8.0);

        let filter = self.reagent_filter.trim().to_lowercase();
        let visible: Vec<Reagent> = self
            .reagents
            .iter()
            .filter(|reagent| {
                reagent_group(&reagent.id, &reagent.category) == self.reagent_category
                    && (filter.is_empty()
                        || reagent.name.to_lowercase().contains(&filter)
                        || reagent.category.to_lowercase().contains(&filter)
                        || reagent.id.contains(&filter))
            })
            .cloned()
            .collect();
        if visible.is_empty() {
            ui.label(RichText::new("没有匹配的试剂").size(11.5).color(pal.text_dim));
            return;
        }

        let highlighted: BTreeSet<String> = self
            .expanded_recipe
            .as_ref()
            .and_then(|id| self.reactions.iter().find(|reaction| &reaction.id == id))
            .map(|reaction| reaction.ingredients.iter().cloned().collect())
            .unwrap_or_default();
        let hold = self.hold.clone();
        let mut any_down = false;
        let mut pour: Option<(String, f32, f64, bool)> = None;
        let width = ((ui.available_width() - 8.0) / 2.0).max(88.0);
        for row in visible.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for reagent in row {
                    let response = reagent_chip(ui, reagent, width, pal, highlighted.contains(&reagent.id));
                    if response.contains_pointer() && ui.input(|i| i.pointer.primary_down()) {
                        any_down = true;
                        let now = ui.input(|i| i.time);
                        if let Some(existing) = hold.as_ref().filter(|h| h.reagent == reagent.id) {
                            if now - existing.last_emit > 0.18 {
                                pour = Some((reagent.id.clone(), 0.18, now, false));
                            }
                        } else {
                            pour = Some((reagent.id.clone(), 0.28, now, true));
                        }
                    }
                }
            });
            ui.add_space(6.0);
        }
        if let Some((id, amount, now, new_hold)) = pour {
            self.hold = Some(HoldState {
                reagent: id.clone(),
                started: if new_hold {
                    now
                } else {
                    self.hold.as_ref().map(|h| h.started).unwrap_or(now)
                },
                last_emit: now,
            });
            self.push_command(ChemistryCommand::Pour { reagent: id, amount });
        }
        if !any_down {
            self.hold = None;
        }
    }

    fn render_recipe_shelf(&mut self, ui: &mut Ui, pal: &crate::theme::Palette) {
        let reactions = self.reactions.clone();
        let groups = ["冷光荧光", "结晶沉淀", "变色振荡", "高能彩蛋"];
        let mut pours = Vec::new();
        for (index, group) in groups.iter().enumerate() {
            let items: Vec<&ReactionDef> = reactions
                .iter()
                .filter(|reaction| reaction_group(&reaction.id, &reaction.effect) == index)
                .collect();
            let header = format!("{} · {}", group, items.len());
            egui::CollapsingHeader::new(RichText::new(header).size(12.5).color(pal.text))
                .id_salt(("recipe-group", index))
                .default_open(index == 0)
                .show(ui, |ui| {
                    for reaction in items {
                        let open = self.expanded_recipe.as_deref() == Some(reaction.id.as_str());
                        let response = ui.add(
                            egui::Button::new(
                                RichText::new(format!(
                                    "{}  {}",
                                    reaction.name,
                                    effect_tag(&reaction.effect)
                                ))
                                .size(11.5)
                                .color(if open { pal.text } else { pal.text_dim }),
                            )
                            .frame(false)
                            .min_size(Vec2::new(ui.available_width(), 24.0)),
                        );
                        if response.clicked() {
                            self.expanded_recipe = if open {
                                None
                            } else {
                                Some(reaction.id.clone())
                            };
                        }
                        if open {
                            ui.label(
                                RichText::new(recipe_hint(&reaction.id, &reaction.effect))
                                    .size(10.8)
                                    .color(pal.text_dim),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for id in &reaction.ingredients {
                                    if let Some(reagent) = self.reagent(id) {
                                        if mini_pour_chip(ui, &reagent, pal) {
                                            pours.push(ChemistryCommand::Pour {
                                                reagent: id.clone(),
                                                amount: 0.6,
                                            });
                                        }
                                    }
                                }
                            });
                            ui.add_space(6.0);
                        }
                    }
                });
            ui.add_space(4.0);
        }
        for command in pours {
            self.push_command(command);
        }
    }
}

impl LabEngine for ChemistryEngine {
    fn subject(&self) -> Subject {
        Subject::Chemistry
    }

    fn header_caption(&self) -> String {
        "多相流体 · HDR 实验台".into()
    }

    fn update(&mut self, dt: f32) -> bool {
        self.time += dt.max(0.0) as f64;
        let tilt = self.tilt_degrees.to_radians();
        let gravity = [tilt.sin() * 1.35, tilt.cos() * 1.35];
        let fluid_active = self.fluid.step(
            dt,
            FluidEnv {
                gravity,
                stirring: self.stirring,
                heating: if self.heating { 1.0 } else { 0.0 },
                cooling: if self.ice_bath { 1.0 } else { 0.0 },
                shaking: if self.time < self.shake_until { 1.0 } else { 0.0 },
            },
        );
        let effects_active = self.update_effects(dt);
        fluid_active || effects_active
    }

    fn render_board(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let size = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if rect.width() < 40.0 || rect.height() < 40.0 {
            return;
        }

        if response.drag_started() {
            if let Some(pos) = response.interact_pointer_pos() {
                let uv_screen = Pos2::new(
                    rect.left() + self.uv_pos[0] * rect.width(),
                    rect.top() + self.uv_pos[1] * rect.height(),
                );
                self.uv_drag = uv_screen.distance(pos) < 42.0;
            }
        }
        if self.uv_drag {
            if let Some(pos) = response.interact_pointer_pos() {
                let x = ((pos.x - rect.left()) / rect.width()).clamp(0.04, 0.96);
                let y = ((pos.y - rect.top()) / rect.height()).clamp(0.04, 0.96);
                if (x - self.uv_pos[0]).abs() + (y - self.uv_pos[1]).abs() > 0.002 {
                    self.uv_pos = [x, y];
                    self.push_command(ChemistryCommand::SetUv {
                        x,
                        y,
                        on: self.uv_on,
                    });
                }
            }
            if response.drag_stopped() {
                self.uv_drag = false;
            }
        }

        let particles: Vec<ParticleGpu> = self
            .fluid
            .particles
            .iter()
            .map(|p| {
                let radius = match p.phase {
                    FluidPhase::Bubble => 0.026,
                    FluidPhase::Sodium => 0.032,
                    FluidPhase::Crystal => 0.012,
                    FluidPhase::Organic => 0.020,
                    FluidPhase::Water => 0.018,
                };
                ParticleGpu {
                    pos_radius: [p.pos[0], p.pos[1], radius, phase_code(p.phase) as f32],
                    color_emission: [p.color[0], p.color[1], p.color[2], p.emission],
                    uv_fluorescence: p.uv_color,
                    motion: [p.seed, p.age, p.life, 0.0],
                }
            })
            .collect();
        let uniforms = LabUniforms {
            viewport: [rect.width(), rect.height(), ui.input(|i| i.pixels_per_point), particles.len() as f32],
            params: [self.time as f32, if cx.darkroom { 1.8 } else { 1.0 }, if self.uv_on { 1.0 } else { 0.0 }, if cx.darkroom { 1.0 } else { 0.0 }],
            uv: [self.uv_pos[0], self.uv_pos[1], -0.32, -0.95],
            gravity: [self.tilt_degrees.to_radians().sin(), self.tilt_degrees.to_radians().cos(), if self.heating { 1.0 } else { 0.0 }, if self.ice_bath { 1.0 } else { 0.0 }],
            flags: [if self.stirring { 1.0 } else { 0.0 }, if cx.quiet { 1.0 } else { 0.0 }, CUP_CORNER_RADIUS, 0.0],
            cup: [CUP_LEFT, CUP_RIGHT, CUP_TOP, CUP_BOTTOM],
        };
        let callback = egui_wgpu::Callback::new_paint_callback(
            rect,
            GpuLabCallback::new(LabRenderData {
                particles: Arc::new(particles),
                uniforms,
            }),
        );
        ui.painter().add(egui::Shape::Callback(callback));

        let painter = ui.painter_at(rect);
        draw_smoke(&painter, rect, &self.smoke);
        if self.triggered.contains("golden_rain")
            && (self.ice_bath || self.effects.get("golden_rain").copied().unwrap_or(0.0) > self.time)
        {
            draw_golden_rain(&painter, rect, self.time, cx.quiet);
        }
        for tree in &self.trees {
            draw_garden_tree(&painter, rect, *tree, cx.quiet);
        }
        if self.effects.get("foam").copied().unwrap_or(0.0) > self.time {
            draw_foam(&painter, rect, self.time, cx.quiet);
        }
        if self.effects.get("sodium").copied().unwrap_or(0.0) > self.time {
            draw_sparks(&painter, rect, self.time, cx.quiet);
        }
        if self.effects.get("splash").copied().unwrap_or(0.0) > self.time {
            draw_splash(&painter, rect, self.time, cx.quiet);
        }
        if self.hidden_unlocked {
            draw_handcuffs(&painter, rect, self.time, self.hidden_at.unwrap_or(self.time), cx.quiet, cx.pal);
        }
        draw_beaker_scale(&painter, rect, cx.pal);
        let wash_rect = Rect::from_min_size(
            Pos2::new(rect.right() - 54.0, rect.bottom() - 30.0),
            Vec2::new(44.0, 22.0),
        );
        let wash = ui.put(
            wash_rect,
            egui::Button::new(RichText::new("洗杯").size(10.5).color(cx.pal.text_dim)).frame(false),
        );
        if wash.clicked() {
            self.push_command(ChemistryCommand::Clean);
        }
        if self.uv_on {
            draw_uv_lamp(&painter, rect, self.uv_pos, cx.pal);
        }
    }

    fn render_panel(&mut self, ui: &mut Ui, cx: &EngineCtx<'_>) {
        let pal = *cx.pal;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(cx.bp.text_width(ui.available_width()));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("化学魔药台")
                            .size(20.0)
                            .color(pal.text)
                            .family(crate::fonts::strong_family()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if self.quality <= LOW_PARTICLES {
                            "画质 · 省电".to_string()
                        } else {
                            format!("画质 · {}", self.quality)
                        };
                        if widgets::pill_button(ui, &label, false, &pal).clicked() {
                            self.push_command(ChemistryCommand::SetQuality(if self.quality <= LOW_PARTICLES {
                                DEFAULT_PARTICLES
                            } else {
                                LOW_PARTICLES
                            }));
                        }
                    });
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new("倾倒、倾斜、搅拌，再观察颜色与光如何移动。")
                        .size(13.0)
                        .color(pal.text_dim),
                );
                ui.add_space(11.0);

                if let Some(prompt) = &self.prompt {
                    widgets::gentle_note(ui, &format!("{} · {}", prompt.title, prompt.text), &pal);
                    ui.add_space(9.0);
                }
                if let Some(badge) = &self.safety_badge {
                    widgets::gentle_note(ui, badge, &pal);
                    ui.add_space(9.0);
                }

                let readings = self.live_readouts();
                let banner = self.invariant_banner();
                widgets::readout_card(ui, "实时状态", "每次操作都会改变体系", &readings, banner.as_ref(), &pal);
                ui.add_space(12.0);

                section_label(ui, "实验工具", &pal);
                ui.add_space(6.0);
                self.render_tools(ui, &pal);

                ui.add_space(9.0);
                let mut tilt = self.tilt_degrees;
                if ui.add(egui::Slider::new(&mut tilt, -38.0..=38.0).text("烧杯倾斜")).changed() {
                    self.push_command(ChemistryCommand::SetTilt(tilt));
                }

                ui.add_space(14.0);
                section_label(ui, "试剂架", &pal);
                ui.add_space(6.0);
                let view = match self.shelf_view {
                    ShelfView::Category => 0,
                    ShelfView::Recipe => 1,
                };
                if let Some(index) = segmented_control(ui, &["按类取药", "配方速览"], view, &pal) {
                    self.shelf_view = if index == 0 { ShelfView::Category } else { ShelfView::Recipe };
                }
                ui.add_space(8.0);
                match self.shelf_view {
                    ShelfView::Category => self.render_category_shelf(ui, &pal),
                    ShelfView::Recipe => self.render_recipe_shelf(ui, &pal),
                }

                if self.hidden_unlocked {
                    ui.add_space(10.0);
                    widgets::success_note(ui, "隐藏结局：狱中化学家 · 喜提银手镯一对", &pal);
                    if widgets::primary_button(ui, "认罪洗杯", &pal).clicked() {
                        self.push_command(ChemistryCommand::Clean);
                    }
                }
            });
    }

    fn live_readouts(&self) -> Vec<Readout> {
        vec![
            Readout::new("温度", format!("{:.1}°C", self.temperature_c)),
            Readout::new("pH", format!("{:.1}", self.ph)),
            Readout::new("粒子", format!("{}", self.fluid.particles.len())),
            Readout::new("纯度", format!("{:.1}%", self.purity)),
        ]
    }

    fn invariant_banner(&self) -> Option<super::InvariantBanner> {
        if self.hidden_unlocked {
            Some(super::InvariantBanner::new(
                "纯度 99.1% · 隐藏结局已解锁",
                "银手镯已闭合，现实化学品不可模仿",
            ))
        } else {
            None
        }
    }

    fn header_actions(&self) -> Vec<ActionSpec> {
        vec![ActionSpec::header("ventilation", "通风橱", self.ventilation)]
    }

    fn dispatch(&mut self, action: &str) -> EngineOutcome {
        if action == "ventilation" {
            self.handle_chemistry(ChemistryCommand::SetVentilation(!self.ventilation));
            EngineOutcome::CHANGED
        } else {
            EngineOutcome::IGNORED
        }
    }

    fn handle_command(&mut self, command: &AppCommand) -> bool {
        match command {
            AppCommand::Chemistry(command) => self.handle_chemistry(command.clone()),
            AppCommand::InjectReaction(spec) => self.inject_reaction(spec),
            AppCommand::EngineAction { subject, action, .. } if *subject == Subject::Chemistry => self.dispatch(action).changed,
            _ => false,
        }
    }

    fn drain_commands(&mut self) -> Vec<AppCommand> {
        std::mem::take(&mut self.pending_commands)
    }

    fn reset(&mut self) {
        self.clean();
    }

    fn recent_reactions(&self) -> Vec<ReactionRecord> {
        self.recent.iter().cloned().collect()
    }

    fn thought_prompt(&self) -> Option<ThoughtPrompt> {
        self.prompt.clone()
    }

    fn snapshot(&self) -> EngineSnapshot {
        EngineSnapshot {
            subject: Subject::Chemistry,
            geometry: None,
            chemistry: Some(self.snapshot()),
            raw: serde_json::json!({}),
        }
    }
}

fn section_label(ui: &mut Ui, text: &str, pal: &crate::theme::Palette) {
    ui.label(
        RichText::new(text)
            .size(13.5)
            .color(pal.text)
            .family(crate::fonts::strong_family()),
    );
}

/// 极简分段开关：整条圆角底槽 + 选中段浅色填充，返回被点击的段号。
fn segmented_control(
    ui: &mut Ui,
    labels: &[&str],
    selected: usize,
    pal: &crate::theme::Palette,
) -> Option<usize> {
    if labels.is_empty() {
        return None;
    }
    let width = ui.available_width().max(120.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(9), pal.canvas);
    painter.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0, pal.hairline),
        StrokeKind::Inside,
    );
    let segment_width = rect.width() / labels.len() as f32;
    let selected = selected.min(labels.len() - 1);
    for (index, label) in labels.iter().enumerate() {
        let segment = Rect::from_min_size(
            Pos2::new(rect.left() + index as f32 * segment_width, rect.top()),
            Vec2::new(segment_width, rect.height()),
        );
        if index == selected {
            let inner = segment.shrink2(Vec2::new(2.0, 2.0));
            painter.rect_filled(inner, CornerRadius::same(7), pal.card);
            painter.rect_stroke(
                inner,
                CornerRadius::same(7),
                Stroke::new(1.0, pal.hairline),
                StrokeKind::Inside,
            );
        }
        if index > 0 {
            painter.vline(
                segment.left(),
                egui::Rangef::new(segment.top() + 6.0, segment.bottom() - 6.0),
                Stroke::new(1.0, pal.hairline.gamma_multiply(0.7)),
            );
        }
        painter.text(
            segment.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(11.5),
            if index == selected { pal.text } else { pal.text_dim },
        );
    }
    if response.clicked() {
        response.interact_pointer_pos().map(|pos| {
            (((pos.x - rect.left()) / segment_width).floor() as usize).min(labels.len() - 1)
        })
    } else {
        None
    }
}

fn compact_action(
    ui: &mut Ui,
    label: &str,
    active: bool,
    pal: &crate::theme::Palette,
    width: f32,
) -> bool {
    ui.add_sized(
        [width, 28.0],
        egui::Button::new(
            RichText::new(label)
                .size(11.5)
                .color(if active { pal.text } else { pal.text_dim }),
        )
        .fill(if active {
            pal.given.gamma_multiply(0.16)
        } else {
            pal.canvas
        })
        .stroke(Stroke::new(
            1.0,
            if active {
                pal.given.gamma_multiply(0.55)
            } else {
                pal.hairline
            },
        ))
        .corner_radius(CornerRadius::same(8)),
    )
    .clicked()
}

/// 2 列试剂胶囊：左侧 6px 色点 + 名称，配方高亮时用细绿描边提示。
fn reagent_chip(
    ui: &mut Ui,
    reagent: &Reagent,
    width: f32,
    pal: &crate::theme::Palette,
    highlighted: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 31.0), Sense::click_and_drag());
    let hovered = response.hovered();
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(
        rect,
        CornerRadius::same(9),
        if hovered { pal.card } else { pal.canvas },
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(
            if highlighted { 1.4 } else { 1.0 },
            if highlighted {
                pal.given
            } else if hovered {
                pal.text_dim
            } else {
                pal.hairline
            },
        ),
        StrokeKind::Inside,
    );
    let color = parse_hex(&reagent.color);
    painter.circle_filled(
        Pos2::new(rect.left() + 13.0, rect.center().y),
        3.0,
        Color32::from_rgba_unmultiplied(
            (color[0] * 255.0) as u8,
            (color[1] * 255.0) as u8,
            (color[2] * 255.0) as u8,
            235,
        ),
    );
    painter.text(
        Pos2::new(rect.left() + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        &reagent.name,
        FontId::proportional(11.5),
        pal.text,
    );
    response
}

fn mini_pour_chip(ui: &mut Ui, reagent: &Reagent, pal: &crate::theme::Palette) -> bool {
    let color = parse_hex(&reagent.color);
    let response = ui.add(
        egui::Button::new(
            RichText::new(format!("  {}", reagent.name))
                .size(10.8)
                .color(pal.text),
        )
        .fill(pal.canvas)
        .stroke(Stroke::new(1.0, pal.hairline))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(94.0, 25.0)),
    );
    ui.painter().circle_filled(
        Pos2::new(response.rect.left() + 9.0, response.rect.center().y),
        2.6,
        Color32::from_rgba_unmultiplied(
            (color[0] * 255.0) as u8,
            (color[1] * 255.0) as u8,
            (color[2] * 255.0) as u8,
            220,
        ),
    );
    response.clicked()
}

fn reagent_group(id: &str, category: &str) -> usize {
    match id {
        "luminol" | "fluorescein_sodium" | "rhodamine_b" | "quinine" => 2,
        "sodium_metal" | "copper_metal" | "concentrated_nitric" | "concentrated_sulfuric"
        | "blue_crystal_a" | "catalyst_b" | "bz_reagent" | "sodium_acetate"
        | "concentrated_peroxide" | "foam_pigment" => 3,
        "water" | "hydrogen_peroxide" | "dilute_acid" | "alkali" | "phenolphthalein"
        | "reducer" | "potassium_permanganate" | "ammonia" | "chloroform" | "iodine" => 0,
        _ => {
            if category.contains("紫外") || category.contains("冷光") {
                2
            } else if category.contains("彩蛋") || category.contains("安全") {
                3
            } else if category.contains("基础") || category.contains("指示") {
                0
            } else {
                1
            }
        }
    }
}

fn reaction_group(id: &str, effect: &str) -> usize {
    if matches!(id, "luminol" | "fluorescein" | "rhodamine" | "quinine") {
        0
    } else if id.starts_with("garden_") || matches!(id, "golden_rain" | "hot_ice") {
        1
    } else if matches!(
        id,
        "elephant_toothpaste" | "sodium" | "copper_nitric" | "acid_splash" | "hidden_ending"
    ) {
        3
    } else if id.starts_with("chameleon_")
        || id.starts_with("phenolphthalein_")
        || matches!(id, "extraction" | "bz" | "copper_complex" | "blood_complex")
    {
        2
    } else {
        match effect {
            "luminol_glow" | "fluorescence_green" | "fluorescence_pink" | "fluorescence_blue" => 0,
            "golden_rain" | "hot_ice" | "garden_blue" | "garden_pink" | "garden_green"
            | "garden_amber" => 1,
            "foam_column" | "sodium_dance" | "copper_nitric" | "acid_splash" | "hidden_ending" => 3,
            _ => 2,
        }
    }
}

fn effect_tag(effect: &str) -> &'static str {
    match effect {
        "luminol_glow" => "冷光",
        "fluorescence_green" | "fluorescence_pink" | "fluorescence_blue" => "荧光",
        "extraction" => "萃取",
        "bz_oscillation" => "振荡",
        "golden_rain" | "hot_ice" => "结晶",
        "garden_blue" | "garden_pink" | "garden_green" | "garden_amber" => "晶枝",
        "chameleon" => "变色",
        "copper_complex" | "blood_complex" => "配合",
        "phenolphthalein_color" => "酸碱",
        "foam_column" => "发泡",
        "sodium_dance" => "高能",
        "copper_nitric" => "烟雾",
        "acid_splash" => "安全",
        "hidden_ending" => "彩蛋",
        _ => "实验",
    }
}

fn recipe_hint(id: &str, effect: &str) -> &'static str {
    match id {
        "luminol" => "暗室中依次加入鲁米诺、过氧化氢、铁氰化钾，冷光会沿羽流扩散。",
        "fluorescein" | "rhodamine" | "quinine" => "倒入荧光试剂后打开紫外灯并进入暗室，沿光锥观察。",
        "hot_ice" => "倒入过饱和醋酸钠后点「投晶种」，凝结波会从投种点扩散。",
        "golden_rain" => "先加热让沉淀溶解，再切冰浴，金色晶体雨会缓慢落下。",
        "garden_copper" | "garden_cobalt" | "garden_nickel" | "garden_iron" => {
            "先倒硅酸钠水玻璃，再加对应金属盐，晶枝会从杯底向上生长。"
        }
        "phenolphthalein_alkali" => "先加酚酞，再加碱液，溶液会晕开成紫红色。",
        "phenolphthalein_acid" => "在粉红溶液中加入稀酸，颜色会褪回无色，可再加碱反复。",
        "bz" => "倒入 BZ 振荡试剂后静置约 30 秒，观察颜色波在杯中传递。",
        "elephant_toothpaste" => "建议先开通风橱，再依次加入浓过氧化氢、发泡色素与碘化钾。",
        "sodium" => "高风险演示：先开通风橱，再投入金属钠块观察弹跳与火花。",
        "copper_nitric" => "高风险演示：先开通风橱，再让铜片与浓硝酸接触。",
        "acid_splash" => "安全演示：向浓硫酸中倒水会剧烈放热，请记住正确顺序。",
        "hidden_ending" => "加入蓝晶前体 A 与催化剂 B，静置约 1 秒解锁 99.1%。",
        "extraction" => "倒入重质有机溶剂与碘水，静置分层后再摇一摇观察紫色迁移。",
        "copper_complex" => "先倒硫酸铜，再加氨水；少量生成浅蓝沉淀，过量转为深蓝。",
        "blood_complex" => "氯化铁与硫氰酸钾相遇即出现血红色配合物。",
        _ if id.starts_with("chameleon_") => "高锰酸钾加入碱或还原剂，颜色会从接触点逐层推进。",
        _ => match effect {
            "luminol_glow" => "需要暗室环境，三种冷光试剂相遇后观察蓝色辉光。",
            "fluorescence_green" | "fluorescence_pink" | "fluorescence_blue" => {
                "需要暗室 + 紫外灯，沿光锥扫过液面观察荧光。"
            }
            "golden_rain" | "hot_ice" | "garden_blue" | "garden_pink" | "garden_green"
            | "garden_amber" => "注意温度与加料顺序，结晶会沿杯底缓慢生长。",
            "foam_column" | "sodium_dance" | "copper_nitric" | "acid_splash" => {
                "高能演示，建议先打开通风橱再操作。"
            }
            "hidden_ending" => "按提示加入两种隐藏试剂并静置。",
            _ => "按配方顺序加入所需试剂，观察颜色变化。",
        },
    }
}

fn phase_code(phase: FluidPhase) -> u8 {
    match phase {
        FluidPhase::Water => 0,
        FluidPhase::Organic => 1,
        FluidPhase::Crystal => 2,
        FluidPhase::Bubble => 3,
        FluidPhase::Sodium => 4,
    }
}

fn parse_phase(raw: &str) -> FluidPhase {
    match raw {
        "organic" => FluidPhase::Organic,
        "crystal" => FluidPhase::Crystal,
        "bubble" => FluidPhase::Bubble,
        "sodium" => FluidPhase::Sodium,
        _ => FluidPhase::Water,
    }
}

fn parse_hex(raw: &str) -> [f32; 4] {
    let hex = raw.trim_start_matches('#');
    if hex.len() != 6 {
        return [0.7, 0.8, 0.9, 1.0];
    }
    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(180) as f32 / 255.0;
    let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(200) as f32 / 255.0;
    let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(220) as f32 / 255.0;
    [r, g, b, 1.0]
}

fn pseudo(seed: f32) -> f32 {
    let x = seed.sin() * 43758.5453;
    x - x.floor()
}

fn draw_smoke(painter: &Painter, rect: Rect, smoke: &[SmokeParticle]) {
    for s in smoke {
        let alpha = (1.0 - s.age / s.life).clamp(0.0, 1.0) * s.color[3];
        let color = Color32::from_rgba_unmultiplied(
            (s.color[0] * 255.0) as u8,
            (s.color[1] * 255.0) as u8,
            (s.color[2] * 255.0) as u8,
            (alpha * 255.0) as u8,
        );
        let radius = 7.0 + s.age * 13.0;
        painter.circle_filled(
            Pos2::new(rect.left() + s.pos[0] * rect.width(), rect.top() + s.pos[1] * rect.height()),
            radius,
            color,
        );
    }
}

fn draw_golden_rain(painter: &Painter, rect: Rect, time: f64, quiet: bool) {
    for i in 0..24 {
        let seed = i as f32 + 1.0;
        let x = 0.28 + pseudo(seed * 3.7) * 0.44;
        let progress = if quiet {
            pseudo(seed * 5.1)
        } else {
            (time as f32 * 0.16 + pseudo(seed * 5.1)) % 1.0
        };
        let y = 0.22 + progress * 0.62;
        let p = Pos2::new(rect.left() + x * rect.width(), rect.top() + y * rect.height());
        let r = 1.8 + pseudo(seed * 8.3) * 2.2;
        let color = Color32::from_rgba_unmultiplied(255, 196, 48, 220);
        painter.add(egui::Shape::convex_polygon(
            vec![
                p + Vec2::new(0.0, -r),
                p + Vec2::new(r, 0.0),
                p + Vec2::new(0.0, r),
                p + Vec2::new(-r, 0.0),
            ],
            color,
            Stroke::NONE,
        ));
    }
}

fn draw_garden_tree(painter: &Painter, rect: Rect, tree: GardenTree, quiet: bool) {
    let origin = Pos2::new(rect.left() + tree.origin[0] * rect.width(), rect.top() + tree.origin[1] * rect.height());
    let color = Color32::from_rgba_unmultiplied(
        (tree.color[0] * 255.0) as u8,
        (tree.color[1] * 255.0) as u8,
        (tree.color[2] * 255.0) as u8,
        210,
    );
    let sway = if quiet { 0.0 } else { (tree.seed * 4.0 + tree.growth * 5.0).sin() * 0.05 };
    draw_branch(painter, origin, 34.0 * tree.growth, -std::f32::consts::FRAC_PI_2 + sway, 4, color, tree.seed);
}

fn draw_branch(painter: &Painter, start: Pos2, length: f32, angle: f32, depth: usize, color: Color32, seed: f32) {
    if depth == 0 || length < 2.0 {
        return;
    }
    let end = start + Vec2::new(angle.cos(), angle.sin()) * length;
    painter.line_segment([start, end], Stroke::new((depth as f32 * 0.55).max(1.0), color));
    let spread = 0.42 + pseudo(seed + depth as f32) * 0.28;
    draw_branch(painter, end, length * 0.70, angle - spread, depth - 1, color, seed + 1.7);
    draw_branch(painter, end, length * 0.66, angle + spread, depth - 1, color, seed + 3.1);
}

fn draw_foam(painter: &Painter, rect: Rect, time: f64, quiet: bool) {
    let center = Pos2::new(rect.left() + rect.width() * 0.5, rect.top() + rect.height() * 0.18);
    for i in 0..22 {
        let phase = if quiet { i as f32 } else { i as f32 + time as f32 * 1.4 };
        let x = center.x + (pseudo(phase * 2.3) - 0.5) * 150.0;
        let y = center.y - pseudo(phase * 4.7) * 78.0;
        let r = 5.0 + pseudo(phase * 6.1) * 13.0;
        let color = [Color32::from_rgba_unmultiplied(255, 105, 170, 125), Color32::from_rgba_unmultiplied(95, 220, 235, 120), Color32::from_rgba_unmultiplied(250, 205, 70, 120)][i % 3];
        painter.circle_filled(Pos2::new(x, y), r, color);
    }
}

fn draw_sparks(painter: &Painter, rect: Rect, time: f64, quiet: bool) {
    let center = Pos2::new(rect.left() + rect.width() * 0.5, rect.top() + rect.height() * 0.64);
    for i in 0..18 {
        let angle = if quiet { i as f32 * 0.7 } else { i as f32 * 0.7 + time as f32 * 2.0 };
        let inner = 12.0 + pseudo(i as f32) * 10.0;
        let outer = inner + 8.0 + pseudo(i as f32 + 9.0) * 18.0;
        let dir = Vec2::new(angle.cos(), angle.sin());
        painter.line_segment([center + dir * inner, center + dir * outer], Stroke::new(1.6, Color32::from_rgba_unmultiplied(255, 205, 70, 190)));
    }
}

fn draw_splash(painter: &Painter, rect: Rect, time: f64, quiet: bool) {
    let center = Pos2::new(rect.left() + rect.width() * 0.5, rect.top() + rect.height() * 0.42);
    for i in 0..16 {
        let angle = std::f32::consts::PI + i as f32 / 15.0 * std::f32::consts::PI;
        let distance = if quiet { 34.0 } else { 28.0 + pseudo(i as f32 + time as f32) * 42.0 };
        let p = center + Vec2::new(angle.cos(), angle.sin()) * distance;
        painter.circle_filled(p, 2.5, Color32::from_rgba_unmultiplied(190, 220, 235, 170));
    }
}

fn draw_beaker_scale(painter: &Painter, rect: Rect, pal: &crate::theme::Palette) {
    let color = pal.text_dim.gamma_multiply(0.62);
    for (milliliters, y) in [(50, 0.72), (100, 0.58), (150, 0.44), (200, 0.30)] {
        let start = Pos2::new(
            rect.left() + (CUP_RIGHT - 0.048) * rect.width(),
            rect.top() + y * rect.height(),
        );
        let end = Pos2::new(
            rect.left() + (CUP_RIGHT - 0.014) * rect.width(),
            start.y,
        );
        painter.line_segment([start, end], Stroke::new(0.8, color));
        let label = if milliliters == 200 {
            "200 mL".to_string()
        } else {
            milliliters.to_string()
        };
        painter.text(
            Pos2::new(start.x - 4.0, start.y),
            Align2::RIGHT_CENTER,
            label,
            FontId::proportional(9.5),
            color,
        );
    }
}

fn draw_uv_lamp(painter: &Painter, rect: Rect, uv: [f32; 2], pal: &crate::theme::Palette) {
    let p = Pos2::new(rect.left() + uv[0] * rect.width(), rect.top() + uv[1] * rect.height());
    let dir = Vec2::new(-0.32, -0.95).normalized();
    let normal = Vec2::new(-dir.y, dir.x);
    let tip = p + dir * 18.0;
    let a = tip + normal * 42.0;
    let b = tip - normal * 42.0;
    let cone = Color32::from_rgba_unmultiplied(120, 80, 255, 24);
    painter.add(egui::Shape::convex_polygon(vec![p, a, b], cone, Stroke::NONE));
    painter.circle_filled(p, 10.0, pal.card);
    painter.circle_stroke(p, 10.0, Stroke::new(1.4, pal.given));
    painter.circle_filled(tip, 3.2, Color32::from_rgb(155, 110, 255));
}

fn draw_handcuffs(painter: &Painter, rect: Rect, now: f64, start: f64, quiet: bool, pal: &crate::theme::Palette) {
    let t = if quiet {
        1.0
    } else {
        ((now - start) / 0.8).clamp(0.0, 1.0) as f32
    };
    let center = rect.center();
    let separation = 46.0 + (1.0 - t) * 54.0;
    let silver = Color32::from_rgb(196, 204, 214);
    for side in [-1.0_f32, 1.0] {
        let c = center + Vec2::new(side * separation, 8.0);
        painter.circle_stroke(c, 25.0, Stroke::new(5.0, silver));
        painter.circle_stroke(c, 18.0, Stroke::new(1.2, pal.text_dim));
    }
    let y = center.y + 8.0;
    painter.line_segment([center + Vec2::new(-separation + 25.0, y), center + Vec2::new(separation - 25.0, y)], Stroke::new(4.0, silver));
    for i in 0..4 {
        let x = center.x - 18.0 + i as f32 * 12.0;
        painter.circle_stroke(Pos2::new(x, y), 6.0, Stroke::new(1.5, pal.text_dim));
    }
}

fn load_reagents() -> Vec<Reagent> {
    let raw = include_str!("../../assets/chem/reagents.json");
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("reagents").cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_else(fallback_reagents)
}

fn load_reactions() -> Vec<ReactionDef> {
    let raw = include_str!("../../assets/chem/reactions.json");
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("reactions").cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_else(fallback_reactions)
}

fn fallback_reagents() -> Vec<Reagent> {
    macro_rules! r {
        ($id:expr,$name:expr,$cat:expr,$color:expr,$phase:expr,$density:expr,$emission:expr,$uv:expr,$hint:expr,$prompt:expr) => {
            Reagent { id:$id.into(), name:$name.into(), category:$cat.into(), color:$color.into(), phase:$phase.into(), density:$density, emission:$emission, uv_color:$uv.into(), system_hint:$hint.into(), wonder_prompt:$prompt.into() }
        };
    }
    vec![
        r!("water","清水","基础液体","#BFD9E8","water",1.0,0.0,"#000000","中性水相","先倒一点清水。"),
        r!("luminol","鲁米诺","冷光试剂","#D8F6FF","water",1.0,0.12,"#00E5FF","化学发光","等三种试剂相遇。"),
        r!("hydrogen_peroxide","过氧化氢","氧化剂","#D9EFF5","water",1.05,0.0,"#000000","氧化剂","它会释放氧气。"),
        r!("potassium_ferricyanide","铁氰化钾","催化剂","#E6D7A8","water",1.1,0.0,"#000000","电子转移介体","少量加入。"),
        r!("fluorescein_sodium","荧光素钠","紫外荧光","#9CF25C","water",1.1,0.02,"#39FF14","绿色荧光","用紫外扫一扫。"),
        r!("rhodamine_b","罗丹明B","紫外荧光","#FF4FA3","water",1.1,0.02,"#FF1F8F","玫红荧光","紫外下醒来。"),
        r!("quinine","硫酸奎宁","紫外荧光","#BFE9FF","water",1.1,0.02,"#66CCFF","蓝色荧光","冰透蓝。"),
        r!("chloroform","重质有机溶剂","有机相","#E7D8C7","organic",1.5,0.0,"#000000","不溶于水","静置分层。"),
        r!("iodine","碘水","萃取试剂","#9B5BC2","water",1.08,0.0,"#000000","萃取","摇一摇。"),
        r!("bz_reagent","BZ振荡试剂","振荡反应","#D99A2B","water",1.05,0.08,"#000000","化学振荡","颜色会呼吸。"),
        r!("lead_nitrate","硝酸铅","沉淀试剂","#E8E2C8","water",1.12,0.0,"#000000","铅离子","黄沉淀。"),
        r!("potassium_iodide","碘化钾","沉淀试剂","#E5E9DF","water",1.1,0.0,"#000000","碘离子","金雨。"),
        r!("sodium_acetate","过饱和醋酸钠","结晶试剂","#E4F1EE","water",1.1,0.0,"#000000","亚稳溶液","投晶种。"),
        r!("sodium_silicate","硅酸钠水玻璃","晶体花园","#C9E4DF","water",1.15,0.0,"#000000","硅酸盐","长出晶枝。"),
        r!("copper_sulfate","硫酸铜","金属盐","#58A9E8","water",1.12,0.0,"#000000","铜离子","蓝色珊瑚。"),
        r!("cobalt_chloride","氯化钴","金属盐","#FF8FB8","crystal",1.2,0.0,"#000000","钴盐","粉色晶枝。"),
        r!("nickel_sulfate","硫酸镍","金属盐","#69D6A4","crystal",1.2,0.0,"#000000","镍盐","绿色晶枝。"),
        r!("ferric_chloride","氯化铁","金属盐","#C98A45","water",1.15,0.0,"#000000","铁离子","等待另一滴。"),
        r!("potassium_permanganate","高锰酸钾","变色试剂","#8E2DBE","water",1.08,0.0,"#000000","强氧化剂","慢慢变色。"),
        r!("ammonia","氨水","配合试剂","#D8F1F2","water",0.96,0.0,"#000000","铜配合物","先浅蓝后深蓝。"),
        r!("potassium_thiocyanate","硫氰酸钾","配合试剂","#E7E9F0","water",1.1,0.0,"#000000","血红配合物","红色拉丝。"),
        r!("concentrated_peroxide","浓过氧化氢","发泡试剂","#D8F2F7","water",1.1,0.0,"#000000","快速分解","泡沫涌出。"),
        r!("foam_pigment","发泡色素","发泡试剂","#FF6FAE","water",1.0,0.08,"#FF6FAE","泡沫颜色","给泡沫颜色。"),
        r!("sodium_metal","金属钠块","高能彩蛋","#E7E3D8","sodium",1.8,0.15,"#FFD24A","抽象演示","弹跳火花。"),
        r!("copper_metal","铜片","高能彩蛋","#C9793E","crystal",1.5,0.0,"#000000","抽象演示","打开通风橱。"),
        r!("concentrated_nitric","浓硝酸","高能彩蛋","#E8DCA6","water",1.25,0.0,"#000000","抽象演示","红棕烟雾。"),
        r!("concentrated_sulfuric","浓硫酸","安全彩蛋","#E6D9B8","water",1.4,0.0,"#000000","抽象演示","顺序很重要。"),
        r!("phenolphthalein","酚酞","指示剂","#F3D9E8","water",1.0,0.0,"#000000","碱性紫红，酸性或中性无色","遇碱变红，遇酸褪去。"),
        r!("dilute_acid","稀酸","指示剂","#E8F1F3","water",1.02,0.0,"#000000","抽象酸性显色试剂","让酚酞褪色。"),
        r!("blue_crystal_a","蓝晶前体A","隐藏结局","#2D7CFF","water",1.1,0.12,"#2D7CFF","游戏化代号","等待蓝色。"),
        r!("catalyst_b","特种催化剂B","隐藏结局","#A66BFF","water",1.1,0.1,"#A66BFF","游戏化代号","升温之后。"),
        r!("reducer","还原剂","变色试剂","#E6E0C9","water",1.05,0.0,"#000000","还原","紫色退去。"),
        r!("alkali","碱液","变色试剂","#D7E9E2","water",1.1,0.0,"#000000","碱性环境","换一条路。"),
    ]
}

fn fallback_reactions() -> Vec<ReactionDef> {
    macro_rules! r {
        ($id:expr,$name:expr,$ingredients:expr,$effect:expr,$prompt:expr) => {
            ReactionDef { id:$id.into(), name:$name.into(), ingredients:$ingredients.iter().map(|s| s.to_string()).collect(), effect:$effect.into(), prompt:$prompt.into() }
        };
    }
    vec![
        r!("luminol","鲁米诺冷光",["luminol","hydrogen_peroxide","potassium_ferricyanide"],"luminol_glow","冰川蓝星河。"),
        r!("fluorescein","霓虹绿荧光",["fluorescein_sodium"],"fluorescence_green","紫外下发亮。"),
        r!("rhodamine","赛博玫红荧光",["rhodamine_b"],"fluorescence_pink","局部发亮。"),
        r!("quinine","冰透蓝荧光",["quinine"],"fluorescence_blue","冰透蓝。"),
        r!("extraction","双相萃取",["chloroform","iodine"],"extraction","紫色到底层。"),
        r!("bz","BZ 化学振荡",["bz_reagent"],"bz_oscillation","颜色呼吸。"),
        r!("golden_rain","黄金雨",["lead_nitrate","potassium_iodide"],"golden_rain","金色晶体雨。"),
        r!("hot_ice","瞬冻热冰",["sodium_acetate"],"hot_ice","投下晶种。"),
        r!("garden_copper","铜之化学花园",["sodium_silicate","copper_sulfate"],"garden_blue","蓝色珊瑚树。"),
        r!("garden_cobalt","钴之化学花园",["sodium_silicate","cobalt_chloride"],"garden_pink","粉色晶枝。"),
        r!("garden_nickel","镍之化学花园",["sodium_silicate","nickel_sulfate"],"garden_green","绿色晶枝。"),
        r!("garden_iron","铁之化学花园",["sodium_silicate","ferric_chloride"],"garden_amber","暖金晶枝。"),
        r!("chameleon_alkali","化学变色龙·碱",["potassium_permanganate","alkali"],"chameleon","渐变羽流。"),
        r!("chameleon_reducer","化学变色龙·还原",["potassium_permanganate","reducer"],"chameleon","逐层退色。"),
        r!("copper_complex","铜氨配合物",["copper_sulfate","ammonia"],"copper_complex","浅蓝变深蓝。"),
        r!("blood_complex","血红色配合物",["ferric_chloride","potassium_thiocyanate"],"blood_complex","血红十字。"),
        r!("elephant_toothpaste","大象牙膏",["concentrated_peroxide","foam_pigment","potassium_iodide"],"foam_column","彩色泡沫柱。"),
        r!("sodium","钠块弹跳",["sodium_metal"],"sodium_dance","火花与紫尾迹。"),
        r!("copper_nitric","铜与浓硝酸",["copper_metal","concentrated_nitric"],"copper_nitric","红棕烟雾。"),
        r!("acid_splash","向酸中倒水",["concentrated_sulfuric","water"],"acid_splash","记住安全顺序。"),
        r!("phenolphthalein_alkali","酚酞遇碱变红",["phenolphthalein","alkali"],"phenolphthalein_color","碱性紫红。"),
        r!("phenolphthalein_acid","酚酞遇酸褪色",["phenolphthalein","dilute_acid"],"phenolphthalein_color","酸性无色。"),
        r!("hidden_ending","隐藏结局·狱中化学家",["blue_crystal_a","catalyst_b"],"hidden_ending","纯度 99.1%。"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_试剂与反应库完整加载() {
        assert!(load_reagents().len() >= 30);
        assert!(load_reactions().len() >= 20);
    }

    #[test]
    fn 鲁米诺三试剂触发冷光并记录快照() {
        let mut engine = ChemistryEngine::new(None);
        engine.pour("luminol", 0.6);
        engine.pour("hydrogen_peroxide", 0.6);
        engine.pour("potassium_ferricyanide", 0.6);
        assert!(engine.triggered.contains("luminol"));
        assert!(engine.fluid.particles.iter().any(|p| p.emission > 1.0));
        let snapshot = engine.snapshot();
        assert!(snapshot.particle_count >= DEFAULT_PARTICLES);
        assert!(snapshot.concentrations.contains_key("luminol"));
    }

    #[test]
    fn 隐藏结局延迟解锁且纯度跳到九十九点一() {
        let mut engine = ChemistryEngine::new(None);
        engine.pour("blue_crystal_a", 0.6);
        engine.pour("catalyst_b", 0.6);
        assert!(!engine.hidden_unlocked);
        engine.time = 1.1;
        engine.update_effects(1.1);
        assert!(engine.hidden_unlocked);
        assert!((engine.purity - 99.1).abs() < 0.01);
        assert!(engine
            .recent_reactions()
            .iter()
            .any(|r| r.id == "hidden_ending"));
    }

    #[test]
    fn 统一化学命令改变仪器状态() {
        let mut engine = ChemistryEngine::new(None);
        assert!(engine.handle_command(&AppCommand::Chemistry(ChemistryCommand::SetStirring(true))));
        assert!(engine.stirring);
        assert!(engine.handle_command(&AppCommand::Chemistry(ChemistryCommand::SetVentilation(true))));
        assert!(engine.ventilation);
        assert!(engine.handle_command(&AppCommand::Chemistry(ChemistryCommand::SetTilt(20.0))));
        assert_eq!(engine.tilt_degrees, 20.0);
    }

    #[test]
    fn 酚酞可随酸碱切换变红并褪色() {
        let mut engine = ChemistryEngine::new(None);
        engine.pour("phenolphthalein", 0.6);
        engine.pour("alkali", 0.6);
        assert!(engine.triggered.contains("phenolphthalein_alkali"));
        assert!(engine.fluid.particles.iter().any(|p| {
            p.phase == FluidPhase::Water && p.color[0] > 0.9 && p.color[1] < 0.2
        }));
        engine.pour("dilute_acid", 0.6);
        assert!(engine.triggered.contains("phenolphthalein_acid"));
        assert!(engine.ph < 7.0);
        assert!(engine.fluid.particles.iter().any(|p| {
            p.phase == FluidPhase::Water && p.color[1] > 0.8 && p.color[2] > 0.8
        }));
        engine.pour("alkali", 0.6);
        assert!(engine.ph > 7.0);
    }

    #[test]
    fn 热冰由投晶种触发且有明确提示() {
        let mut engine = ChemistryEngine::new(None);
        engine.pour("sodium_acetate", 0.6);
        assert!(engine.triggered.contains("hot_ice"));
        assert!(engine.prompt.as_ref().is_some_and(|p| p.text.contains("投晶种")));
        let before = engine.temperature_c;
        engine.seed();
        assert!(engine.temperature_c > before);
        assert!(engine.prompt.as_ref().is_some_and(|p| p.title == "晶种已落下"));
    }

    #[test]
    fn 试剂四分类覆盖全部试剂且无遗漏() {
        let reagents = load_reagents();
        let mut counts = [0usize; 4];
        for reagent in &reagents {
            let group = reagent_group(&reagent.id, &reagent.category);
            assert!(group < 4, "{} 未归入四分类", reagent.id);
            counts[group] += 1;
        }
        assert!(counts.iter().all(|count| *count > 0));
        assert_eq!(counts.iter().sum::<usize>(), reagents.len());
    }

    #[test]
    fn 配方四分组覆盖全部反应且都有步骤提示() {
        let reactions = load_reactions();
        let mut counts = [0usize; 4];
        for reaction in &reactions {
            let group = reaction_group(&reaction.id, &reaction.effect);
            assert!(group < 4, "{} 未归入四分组", reaction.id);
            counts[group] += 1;
            assert!(!recipe_hint(&reaction.id, &reaction.effect).is_empty());
            assert!(!effect_tag(&reaction.effect).is_empty());
        }
        assert!(counts.iter().all(|count| *count > 0));
        assert_eq!(counts.iter().sum::<usize>(), reactions.len());
    }
}
