//! 内置 AI 推演抽屉：OpenAI 兼容接口、后台线程流式输出、思考折叠与实验指令执行。
//!
//! 密钥只写入 `geolens_ai.local.json`（已 gitignore），不进入日志与仓库。
//! 网络请求在独立线程运行，UI 线程只消费 mpsc 事件。

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Duration;

use egui::{CornerRadius, RichText, ScrollArea, Stroke, TextEdit, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::app_bus::{
    AiReactionSpec, AppCommand, ChemistryCommand, PhysicsCommand, PhysicsParticleKind, PhysicsScene,
    PrismMaterial, RareGas,
};

const CONFIG_FILE: &str = "geolens_ai.local.json";

const SYSTEM_PROMPT: &str = "你是 GeoLens 实验推演助手。用克制、简洁的中文回答，先给结论，再给 1–3 条可观察的现象或操作建议。\
如果用户需要你直接驱动实验台，在回复末尾附一个 ```json 代码块，内容为以下两种之一：\n\
{\"commands\":[AppCommand...]}\n\
{\"reaction\":{\"name\":\"...\",\"color\":\"#RRGGBB\",\"glow\":1.2,\"bubble_rate\":0.5,\"precipitate\":false,\"temperature_delta\":0,\"prompt\":\"机理说明\"}}\n\
AppCommand 示例：{\"set_subject\":\"chemistry\"}、{\"set_darkroom\":true}、{\"chemistry\":{\"pour\":{\"reagent\":\"luminol\",\"amount\":0.6}}}、{\"chemistry\":{\"set_uv\":{\"x\":0.62,\"y\":0.3,\"on\":true}}}、{\"physics\":{\"set_scene\":\"lorentz\"}}、{\"physics\":{\"set_magnetic_field\":0.008}}、{\"physics\":{\"emit_particle\":{\"x\":0.5,\"y\":0.5,\"angle_deg\":0}}}。\
不要编造不存在的字段。需要展示推理时可用 <thinking>...</thinking> 包裹，界面会折叠。";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct AiConfig {
    #[serde(default = "default_base_url")]
    base_url: String,
    #[serde(default = "default_model")]
    model: String,
    #[serde(default)]
    api_key: String,
    #[serde(default)]
    auto_execute: bool,
}

fn default_base_url() -> String {
    "https://api.openai.com/v1".into()
}

fn default_model() -> String {
    "gpt-4o-mini".into()
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            base_url: default_base_url(),
            model: default_model(),
            api_key: String::new(),
            auto_execute: false,
        }
    }
}

impl AiConfig {
    fn load() -> Self {
        fs::read_to_string(CONFIG_FILE)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self) -> std::io::Result<()> {
        let path = PathBuf::from(CONFIG_FILE);
        fs::write(path, serde_json::to_string_pretty(self).unwrap_or_default())
    }
}

#[derive(Clone)]
struct ChatMessage {
    role: String,
    content: String,
    thinking: String,
}

struct PendingAction {
    label: String,
    command: AppCommand,
}

enum AiEvent {
    Delta { content: String, reasoning: String },
    Done,
    Error(String),
}

pub(super) struct AiPanel {
    pub(super) open: bool,
    config: AiConfig,
    config_open: bool,
    input: String,
    messages: Vec<ChatMessage>,
    streaming: bool,
    rx: Option<Receiver<AiEvent>>,
    pending: Vec<PendingAction>,
    status: Option<String>,
}

impl AiPanel {
    pub(super) fn new() -> Self {
        Self {
            open: false,
            config: AiConfig::load(),
            config_open: false,
            input: String::new(),
            messages: Vec::new(),
            streaming: false,
            rx: None,
            pending: Vec::new(),
            status: None,
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        pal: &crate::theme::Palette,
        commands: &mut Vec<AppCommand>,
    ) {
        self.pump(ctx, commands);
        if !self.open {
            return;
        }
        let screen = ctx.content_rect();
        let width = 372.0_f32.min((screen.width() - 24.0).max(300.0));
        let top = screen.top() + 78.0;
        let rect = egui::Rect::from_min_max(
            egui::pos2(screen.right() - width - 12.0, top),
            egui::pos2(screen.right() - 12.0, screen.bottom() - 12.0),
        );
        egui::Area::new(egui::Id::unique("geolens-ai-drawer"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                ui.set_width(rect.width());
                ui.set_height(rect.height());
                let fill = pal.card;
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, pal.hairline))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(rect.width() - 28.0);
                        ui.set_min_height(rect.height() - 28.0);
                        self.draw(ui, ctx, pal, commands);
                    });
            });
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &crate::theme::Palette,
        commands: &mut Vec<AppCommand>,
    ) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("AI 推演")
                    .size(15.5)
                    .color(pal.text)
                    .family(crate::fonts::strong_family()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(RichText::new("收起").size(10.5).color(pal.text_dim)).frame(false))
                    .clicked()
                {
                    self.open = false;
                }
                if ui
                    .add(egui::Button::new(RichText::new("配置").size(10.5).color(pal.text_dim)).frame(false))
                    .clicked()
                {
                    self.config_open = !self.config_open;
                }
            });
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new("后台流式推演 · 指令需确认后执行")
                .size(10.5)
                .color(pal.text_dim),
        );
        ui.add_space(6.0);

        if self.config_open {
            self.draw_config(ui, pal);
            ui.add_space(6.0);
        }

        let footer_height = if self.streaming { 104.0 } else { 88.0 };
        let list_height = (ui.available_height() - footer_height).max(150.0);
        ScrollArea::vertical()
            .max_height(list_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.draw_messages(ui, pal);
                self.draw_pending(ui, pal, commands);
            });

        ui.add_space(4.0);
        ui.add(
            TextEdit::multiline(&mut self.input)
                .hint_text("描述你想做的实验，或让 AI 根据当前状态推演…")
                .font(egui::FontId::proportional(11.8))
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let send = ui
                .add_enabled(
                    !self.streaming,
                    egui::Button::new(
                        RichText::new(if self.streaming { "推演中…" } else { "开始推演" })
                            .size(11.5)
                            .color(if self.streaming { pal.text_dim } else { pal.text }),
                    )
                    .fill(if self.streaming {
                        pal.canvas
                    } else {
                        pal.given.gamma_multiply(0.16)
                    })
                    .stroke(Stroke::new(1.0, pal.hairline))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(egui::vec2(96.0, 28.0)),
                )
                .clicked();
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command);
            if (send || enter) && !self.streaming {
                self.start_request(ctx, pal);
            }
            ui.label(RichText::new("Cmd/Ctrl+Enter 发送").size(9.5).color(pal.text_dim));
        });
        if let Some(status) = &self.status {
            ui.add_space(4.0);
            ui.label(RichText::new(status).size(10.5).color(pal.text_dim));
        }
    }

    fn draw_config(&mut self, ui: &mut Ui, pal: &crate::theme::Palette) {
        egui::Frame::new()
            .fill(pal.canvas)
            .stroke(Stroke::new(1.0, pal.hairline))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(egui::Margin::same(9))
            .show(ui, |ui| {
                config_field(ui, "Base URL", &mut self.config.base_url, false, pal);
                config_field(ui, "Model", &mut self.config.model, false, pal);
                config_field(ui, "API Key", &mut self.config.api_key, true, pal);
                ui.checkbox(
                    &mut self.config.auto_execute,
                    RichText::new("自动执行 AI 指令").size(11.0).color(pal.text_dim),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("保存配置").size(11.0).color(pal.text))
                                .fill(pal.card)
                                .stroke(Stroke::new(1.0, pal.hairline))
                                .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        self.status = Some(match self.config.save() {
                            Ok(()) => "配置已保存到 geolens_ai.local.json".into(),
                            Err(error) => format!("配置保存失败：{error}"),
                        });
                    }
                    ui.label(
                        RichText::new("密钥仅存本机，已 gitignore")
                            .size(9.5)
                            .color(pal.text_dim),
                    );
                });
            });
    }

    fn draw_messages(&self, ui: &mut Ui, pal: &crate::theme::Palette) {
        if self.messages.is_empty() {
            ui.label(
                RichText::new("例如：把反应调成暗室冷光，注入一个青蓝色发光反应，并解释现象。")
                    .size(11.0)
                    .color(pal.text_dim),
            );
            ui.add_space(6.0);
        }
        for (index, message) in self.messages.iter().enumerate() {
            let is_user = message.role == "user";
            ui.label(
                RichText::new(if is_user { "你" } else { "AI" })
                    .size(9.8)
                    .color(pal.text_dim),
            );
            egui::Frame::new()
                .fill(pal.canvas)
                .stroke(Stroke::new(1.0, pal.hairline))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    let text = if message.content.is_empty() && !is_user && self.streaming {
                        "推演中…".to_string()
                    } else {
                        message.content.clone()
                    };
                    ui.label(RichText::new(text).size(11.3).color(pal.text));
                    if !message.thinking.is_empty() {
                        egui::CollapsingHeader::new(
                            RichText::new("思考过程").size(10.0).color(pal.text_dim),
                        )
                        .id_salt(("ai-thinking", index))
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&message.thinking)
                                    .size(10.2)
                                    .color(pal.text_dim),
                            );
                        });
                    }
                });
            ui.add_space(6.0);
        }
    }

    fn draw_pending(
        &mut self,
        ui: &mut Ui,
        pal: &crate::theme::Palette,
        commands: &mut Vec<AppCommand>,
    ) {
        if self.pending.is_empty() {
            return;
        }
        ui.add_space(2.0);
        ui.label(
            RichText::new("待执行的实验指令")
                .size(10.5)
                .color(pal.text_dim),
        );
        let mut execute_one = None;
        for (index, action) in self.pending.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&action.label).size(10.8).color(pal.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("执行").size(10.0).color(pal.text))
                                .fill(pal.card)
                                .stroke(Stroke::new(1.0, pal.hairline))
                                .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        execute_one = Some(index);
                    }
                });
            });
        }
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new("全部执行").size(10.5).color(pal.text))
                        .fill(pal.given.gamma_multiply(0.14))
                        .stroke(Stroke::new(1.0, pal.hairline))
                        .corner_radius(CornerRadius::same(7)),
                )
                .clicked()
            {
                commands.extend(self.pending.drain(..).map(|action| action.command));
                self.status = Some("已提交 AI 指令".into());
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("忽略").size(10.0).color(pal.text_dim))
                        .frame(false),
                )
                .clicked()
            {
                self.pending.clear();
            }
        });
        if let Some(index) = execute_one {
            let action = self.pending.remove(index);
            commands.push(action.command);
            self.status = Some("已执行一条 AI 指令".into());
        }
        ui.add_space(4.0);
    }

    fn start_request(&mut self, ctx: &egui::Context, pal: &crate::theme::Palette) {
        let prompt = self.input.trim().to_string();
        if prompt.is_empty() {
            self.status = Some("先输入一个实验问题".into());
            return;
        }
        if self.config.model.trim().is_empty() || self.config.base_url.trim().is_empty() {
            self.config_open = true;
            self.status = Some("请先填写 Base URL 与 Model".into());
            return;
        }
        let _ = self.config.save();
        self.input.clear();
        self.pending.clear();
        self.status = None;
        self.messages.push(ChatMessage {
            role: "user".into(),
            content: prompt,
            thinking: String::new(),
        });
        self.messages.push(ChatMessage {
            role: "assistant".into(),
            content: String::new(),
            thinking: String::new(),
        });
        let history = self.build_messages();
        let config = self.config.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.streaming = true;
        let ctx = ctx.clone();
        let _ = thread::Builder::new()
            .name("geolens-ai-stream".into())
            .spawn(move || stream_chat(config, history, tx, ctx));
        let _ = pal;
    }

    fn build_messages(&self) -> Vec<Value> {
        let mut messages = vec![json!({ "role": "system", "content": SYSTEM_PROMPT })];
        for message in &self.messages {
            if message.content.is_empty() {
                continue;
            }
            let role = if message.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            messages.push(json!({ "role": role, "content": message.content }));
        }
        messages
    }

    fn pump(&mut self, ctx: &egui::Context, commands: &mut Vec<AppCommand>) {
        let Some(rx) = self.rx.take() else {
            return;
        };
        let mut finished = false;
        loop {
            match rx.try_recv() {
                Ok(AiEvent::Delta {
                    content,
                    reasoning,
                }) => {
                    if let Some(last) = self.messages.last_mut() {
                        last.content.push_str(&content);
                        last.thinking.push_str(&reasoning);
                    }
                    ctx.request_repaint();
                }
                Ok(AiEvent::Done) => {
                    finished = true;
                    break;
                }
                Ok(AiEvent::Error(message)) => {
                    self.status = Some(message.clone());
                    if let Some(last) = self.messages.last_mut() {
                        if last.content.is_empty() {
                            last.content = format!("（{message}）");
                        }
                    }
                    finished = true;
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    finished = true;
                    break;
                }
            }
        }
        if !finished {
            self.rx = Some(rx);
            return;
        }
        self.streaming = false;
        self.rx = None;
        if let Some(last) = self.messages.last_mut() {
            let raw = std::mem::take(&mut last.content);
            let (visible, thinking) = split_thinking(&raw);
            last.content = visible;
            if !thinking.is_empty() {
                if !last.thinking.is_empty() {
                    last.thinking.push('\n');
                }
                last.thinking.push_str(&thinking);
            }
        }
        let text = self
            .messages
            .last()
            .map(|message| message.content.clone())
            .unwrap_or_default();
        let actions = parse_actions(&text);
        if actions.is_empty() {
            return;
        }
        if self.config.auto_execute {
            let count = actions.len();
            commands.extend(actions.into_iter().map(|action| action.command));
            self.status = Some(format!("已自动执行 {count} 条指令"));
        } else {
            self.pending = actions;
        }
    }
}

fn config_field(
    ui: &mut Ui,
    label: &str,
    value: &mut String,
    password: bool,
    pal: &crate::theme::Palette,
) {
    ui.label(RichText::new(label).size(10.0).color(pal.text_dim));
    ui.add(
        TextEdit::singleline(value)
            .password(password)
            .font(egui::FontId::proportional(11.2))
            .desired_width(f32::INFINITY),
    );
    ui.add_space(3.0);
}

fn stream_chat(
    config: AiConfig,
    messages: Vec<Value>,
    tx: mpsc::Sender<AiEvent>,
    ctx: egui::Context,
) {
    let url = format!(
        "{}/chat/completions",
        config.base_url.trim_end_matches('/')
    );
    let payload = json!({
        "model": config.model,
        "stream": true,
        "temperature": 0.6,
        "messages": messages
    });
    let mut request = ureq::post(&url)
        .timeout(Duration::from_secs(180))
        .set("Content-Type", "application/json");
    if !config.api_key.trim().is_empty() {
        request = request.set("Authorization", &format!("Bearer {}", config.api_key.trim()));
    }
    let response = match request.send_json(payload) {
        Ok(response) => response,
        Err(error) => {
            let _ = tx.send(AiEvent::Error(format!("请求失败：{error}")));
            ctx.request_repaint();
            return;
        }
    };
    let reader = BufReader::new(response.into_reader());
    for line in reader.lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if !line.starts_with("data:") {
            continue;
        }
        let data = line[5..].trim();
        if data == "[DONE]" {
            break;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        let Some(choice) = value.pointer("/choices/0") else {
            continue;
        };
        let delta = choice.get("delta").unwrap_or(choice);
        let content = delta
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let reasoning = delta
            .get("reasoning_content")
            .and_then(Value::as_str)
            .or_else(|| delta.get("reasoning").and_then(Value::as_str))
            .unwrap_or_default()
            .to_string();
        if !content.is_empty() || !reasoning.is_empty() {
            let _ = tx.send(AiEvent::Delta {
                content,
                reasoning,
            });
            ctx.request_repaint();
        }
    }
    let _ = tx.send(AiEvent::Done);
    ctx.request_repaint();
}

/// 把 `<think>` / `<thinking>` 段落从正文中剥离，返回（可见正文，思考内容）。
fn split_thinking(text: &str) -> (String, String) {
    let mut visible = String::new();
    let mut thinking = String::new();
    let mut rest = text;
    loop {
        let open = match (rest.find("<think"), rest.find("<thinking")) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(start) = open else {
            visible.push_str(rest);
            break;
        };
        visible.push_str(&rest[..start]);
        let after = &rest[start..];
        let Some(tag_end) = after.find('>') else {
            break;
        };
        let inner = &after[tag_end + 1..];
        let Some(close) = inner.find("</think") else {
            break;
        };
        let chunk = inner[..close].trim();
        if !chunk.is_empty() {
            if !thinking.is_empty() {
                thinking.push('\n');
            }
            thinking.push_str(chunk);
        }
        let after_close = &inner[close..];
        let Some(close_end) = after_close.find('>') else {
            break;
        };
        rest = &after_close[close_end + 1..];
    }
    (visible.trim().to_string(), thinking.trim().to_string())
}

fn parse_actions(text: &str) -> Vec<PendingAction> {
    let mut actions = Vec::new();
    for block in extract_json_blocks(text) {
        collect_block(&block, &mut actions);
    }
    actions
}

fn extract_json_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let body_start = after.find('\n').map(|index| index + 1).unwrap_or(0);
        let body = &after[body_start..];
        let Some(end) = body.find("```") else {
            break;
        };
        let block = body[..end].trim();
        if !block.is_empty() {
            blocks.push(block.to_string());
        }
        rest = &body[end + 3..];
    }
    if blocks.is_empty() {
        let trimmed = text.trim();
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            blocks.push(trimmed.to_string());
        }
    }
    blocks
}

fn collect_block(block: &str, actions: &mut Vec<PendingAction>) {
    let Ok(value) = serde_json::from_str::<Value>(block) else {
        return;
    };
    if let Some(list) = value.get("commands").and_then(Value::as_array) {
        for item in list {
            if let Ok(command) = serde_json::from_value::<AppCommand>(item.clone()) {
                let label = describe_command(&command);
                actions.push(PendingAction { label, command });
            }
        }
        return;
    }
    if let Some(reaction) = value.get("reaction") {
        if let Ok(spec) = serde_json::from_value::<AiReactionSpec>(reaction.clone()) {
            let label = format!("注入反应「{}」", spec.name);
            actions.push(PendingAction {
                label,
                command: AppCommand::InjectReaction(spec),
            });
        }
        return;
    }
    if let Some(list) = value.as_array() {
        for item in list {
            if let Ok(command) = serde_json::from_value::<AppCommand>(item.clone()) {
                let label = describe_command(&command);
                actions.push(PendingAction { label, command });
            }
        }
        return;
    }
    if let Ok(command) = serde_json::from_value::<AppCommand>(value) {
        let label = describe_command(&command);
        actions.push(PendingAction { label, command });
    }
}

fn describe_command(command: &AppCommand) -> String {
    match command {
        AppCommand::SetSubject(subject) => format!("切换到「{}」", subject.label()),
        AppCommand::SetDarkroom(on) => {
            if *on {
                "打开暗室".into()
            } else {
                "切回米白主题".into()
            }
        }
        AppCommand::SetQuiet(on) => {
            if *on {
                "开启安静模式".into()
            } else {
                "关闭安静模式".into()
            }
        }
        AppCommand::Chemistry(command) => match command {
            ChemistryCommand::Pour { reagent, amount } => {
                format!("倒入 {reagent}（{amount:.2}）")
            }
            ChemistryCommand::SetTemperature(value) => format!("设定温度 {value:.0}°C"),
            ChemistryCommand::SetStirring(on) => {
                if *on {
                    "开始搅拌".into()
                } else {
                    "停止搅拌".into()
                }
            }
            ChemistryCommand::SetVentilation(on) => {
                if *on {
                    "打开通风橱".into()
                } else {
                    "关闭通风橱".into()
                }
            }
            ChemistryCommand::SetUv { on, .. } => {
                if *on {
                    "打开紫外灯".into()
                } else {
                    "关闭紫外灯".into()
                }
            }
            ChemistryCommand::SetTilt(value) => format!("倾斜烧杯 {value:.0}°"),
            ChemistryCommand::Seed => "投下晶种".into(),
            ChemistryCommand::Filter => "过滤晶体".into(),
            ChemistryCommand::Clean => "洗净烧杯".into(),
            ChemistryCommand::Shake => "摇一摇".into(),
            ChemistryCommand::SetQuality(value) => format!("画质设为 {value}"),
        },
        AppCommand::Physics(command) => match command {
            PhysicsCommand::SetScene(scene) => match scene {
                PhysicsScene::Prism => "切换到棱镜色散".into(),
                PhysicsScene::GasDischarge => "切换到气体光谱".into(),
                PhysicsScene::Lorentz => "切换到洛伦兹力".into(),
            },
            PhysicsCommand::SetPrismMaterial(material) => match material {
                PrismMaterial::CrownGlass => "棱镜：冠冕玻璃".into(),
                PrismMaterial::FlintGlass => "棱镜：燧石玻璃".into(),
                PrismMaterial::Diamond => "棱镜：金刚石".into(),
            },
            PhysicsCommand::SetGas(gas) => match gas {
                RareGas::Hydrogen => "放电气体：氢".into(),
                RareGas::Helium => "放电气体：氦".into(),
                RareGas::Neon => "放电气体：氖".into(),
                RareGas::Argon => "放电气体：氩".into(),
                RareGas::Sodium => "放电气体：钠".into(),
            },
            PhysicsCommand::SetParticleKind(kind) => match kind {
                PhysicsParticleKind::Electron => "粒子：电子".into(),
                PhysicsParticleKind::Proton => "粒子：质子".into(),
                PhysicsParticleKind::Alpha => "粒子：α".into(),
            },
            PhysicsCommand::EmitParticle { .. } => "发射带电粒子".into(),
            PhysicsCommand::ClearParticles => "清空粒子轨迹".into(),
            PhysicsCommand::SetIncidence(value) => format!("入射角 {value:.1}°"),
            PhysicsCommand::SetDischargeVoltage(value) => format!("放电电压 {value:.1} kV"),
            PhysicsCommand::SetMagneticField(value) => format!("磁场 B = {value:.4} T"),
            PhysicsCommand::SetFieldReversed(on) => {
                if *on {
                    "反转磁场方向".into()
                } else {
                    "恢复磁场方向".into()
                }
            }
            PhysicsCommand::SetParticleSpeed(value) => format!("初速度 {value:.2e} m/s"),
        },
        AppCommand::InjectReaction(spec) => format!("注入反应「{}」", spec.name),
        _ => "执行实验指令".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 思考标签被折叠并从正文剥离() {
        let (visible, thinking) =
            split_thinking("结论：会变蓝。<thinking>先判断 pH </thinking>观察 30 秒。");
        assert_eq!(visible, "结论：会变蓝。观察 30 秒。");
        assert!(thinking.contains("pH"));
    }

    #[test]
    fn 解析命令块与自定义反应块() {
        let text = "试试这个：\n```json\n{\"commands\":[{\"set_subject\":\"physics\"},{\"chemistry\":{\"pour\":{\"reagent\":\"luminol\",\"amount\":0.6}}}]}\n```";
        let actions = parse_actions(text);
        assert_eq!(actions.len(), 2);
        let reaction = "```json\n{\"reaction\":{\"name\":\"月尘\",\"color\":\"#8FD8FF\",\"glow\":1.2,\"bubble_rate\":0.4,\"precipitate\":false,\"temperature_delta\":2.0,\"prompt\":\"测试\"}}\n```";
        let actions = parse_actions(reaction);
        assert_eq!(actions.len(), 1);
        assert!(actions[0].label.contains("月尘"));
    }

    #[test]
    fn 配置可往返且默认值安全() {
        let config = AiConfig::default();
        let json = serde_json::to_string(&config).unwrap();
        let back: AiConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.base_url, config.base_url);
        assert!(back.api_key.is_empty());
        assert!(!back.auto_execute);
    }
}
