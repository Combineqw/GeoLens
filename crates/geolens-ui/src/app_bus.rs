//! 统一指令总线与全状态快照。
//!
//! 人工点击、截图工具、后续 MCP 都只构造 [`AppCommand`]，由主 App 的
//! `VecDeque<AppCommand>` 顺序派发；任何引擎都不允许绕过队列直接改另一个学科。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use geolens_core::Subject;

/// 化学台仪器与试剂动作。所有按钮最终都会转成这个枚举。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChemistryCommand {
    Pour { reagent: String, amount: f32 },
    SetTemperature(f32),
    SetStirring(bool),
    SetVentilation(bool),
    SetUv { x: f32, y: f32, on: bool },
    SetTilt(f32),
    Seed,
    Filter,
    Clean,
    Shake,
    SetQuality(usize),
}

/// AI/MCP 注入的未知反应；只描述可观察效果，不包含任何现实操作指导。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiReactionSpec {
    pub name: String,
    pub color: String,
    pub glow: f32,
    pub bubble_rate: f32,
    pub precipitate: bool,
    pub temperature_delta: f32,
    pub prompt: String,
}

/// 全软件统一可执行操作。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppCommand {
    SetSubject(Subject),
    LoadLevel(String),
    SetDarkroom(bool),
    SetQuiet(bool),
    SetXray(bool),
    SetDemo(bool),
    MoveGeometryPoint { index: usize, x: f32, y: f32 },
    Chemistry(ChemistryCommand),
    InjectReaction(AiReactionSpec),
    /// 预留的引擎顶栏动作，新增学科无需修改 AppCommand。
    EngineAction {
        subject: Subject,
        action: String,
        active: bool,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct GeometryPointSnapshot {
    pub index: usize,
    pub label: Option<String>,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct GeometryAngleSnapshot {
    pub label: String,
    pub degrees: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct GeometrySnapshot {
    pub level_id: String,
    pub title: String,
    pub step_index: usize,
    pub step_text: String,
    pub finished: bool,
    pub xray: bool,
    pub demo: bool,
    pub points: Vec<GeometryPointSnapshot>,
    pub angles: Vec<GeometryAngleSnapshot>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChemistrySnapshot {
    pub particle_count: usize,
    pub quality: usize,
    pub temperature_c: f32,
    pub ph: f32,
    pub concentrations: BTreeMap<String, f32>,
    pub heating: bool,
    pub ice_bath: bool,
    pub stirring: bool,
    pub ventilation: bool,
    pub uv_on: bool,
    pub uv_position: [f32; 2],
    pub tilt_degrees: f32,
    pub purity: f32,
    pub hidden_unlocked: bool,
    pub safety_badge: Option<String>,
    pub instruments: BTreeMap<String, bool>,
}

/// 单个引擎的可读快照。几何/化学有强类型字段，其他引擎保留原始 JSON。
#[derive(Clone, Debug, Serialize)]
pub struct EngineSnapshot {
    pub subject: Subject,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geometry: Option<GeometrySnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chemistry: Option<ChemistrySnapshot>,
    pub raw: serde_json::Value,
}

impl EngineSnapshot {
    pub fn other(subject: Subject, raw: serde_json::Value) -> Self {
        Self {
            subject,
            geometry: None,
            chemistry: None,
            raw,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ReactionRecord {
    pub sequence: u64,
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub elapsed: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct ThoughtPrompt {
    pub title: String,
    pub text: String,
    pub system_hint: Option<String>,
}

/// 一键导出的完整软件快照。
#[derive(Clone, Debug, Serialize)]
pub struct AppSnapshot {
    pub active_subject: Subject,
    pub darkroom: bool,
    pub quiet: bool,
    pub engines: BTreeMap<String, EngineSnapshot>,
    pub recent_reactions: Vec<ReactionRecord>,
    pub thought_prompt: Option<ThoughtPrompt>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 指令可以_serde_往返() {
        let command = AppCommand::Chemistry(ChemistryCommand::Pour {
            reagent: "luminol".into(),
            amount: 0.4,
        });
        let json = serde_json::to_string(&command).unwrap();
        let back: AppCommand = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, AppCommand::Chemistry(ChemistryCommand::Pour { .. })));
    }

    #[test]
    fn 学科枚举使用稳定小写_key() {
        let subject: Subject = serde_json::from_str("\"chemistry\"").unwrap();
        assert_eq!(subject, Subject::Chemistry);
        assert_eq!(serde_json::to_string(&subject).unwrap(), "\"chemistry\"");
    }
}
