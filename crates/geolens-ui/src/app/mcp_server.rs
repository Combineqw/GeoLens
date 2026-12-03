//! 极简本地 MCP 桥：桌面 GUI 内监听 `127.0.0.1`，`--mcp` 进程把 stdin/stdout 代理到它。
//!
//! 协议为逐行 JSON-RPC 2.0（MCP stdio 传输）。快照必须回到 UI 线程生成，
//! 因此通过 [`SnapshotRequest`] 回环；命令直接走 `app_bus` 的 mpsc 通道，
//! 任何网络 I/O 都在独立线程，绝不阻塞渲染线程。
//!
//! 安卓端不监听任何本地端口：`android_main` 只需要 UI，MCP 属于桌面调试能力。
//! 所有 socket/stdio 实现都用 `cfg(not(target_os = "android"))` 隔离，
//! 安卓侧只保留无副作用的空实现，保证零警告。

use std::sync::mpsc::{Receiver, Sender};

use crate::app_bus::AppCommand;

pub(super) struct SnapshotRequest {
    pub reply: Sender<String>,
}

pub(super) struct McpServer {
    snapshot_rx: Option<Receiver<SnapshotRequest>>,
}

impl McpServer {
    pub(super) fn take_requests(&mut self) -> Vec<SnapshotRequest> {
        let mut requests = Vec::new();
        if let Some(rx) = &self.snapshot_rx {
            while let Ok(request) = rx.try_recv() {
                requests.push(request);
            }
        }
        requests
    }
}

// ---------------------------------------------------------------- 桌面实现

#[cfg(not(target_os = "android"))]
use std::io::{BufRead, BufReader, BufWriter, Write};
#[cfg(not(target_os = "android"))]
use std::net::{TcpListener, TcpStream};
#[cfg(not(target_os = "android"))]
use std::sync::mpsc::{self, Sender as DesktopSender};
#[cfg(not(target_os = "android"))]
use std::thread;
#[cfg(not(target_os = "android"))]
use std::time::Duration;

#[cfg(not(target_os = "android"))]
use serde_json::{json, Value};

#[cfg(not(target_os = "android"))]
use crate::app_bus::AiReactionSpec;

/// 只绑定回环地址，外部网络不可达。
#[cfg(not(target_os = "android"))]
pub(super) const MCP_BIND: &str = "127.0.0.1:38917";
#[cfg(not(target_os = "android"))]
const MAX_LINE_BYTES: usize = 1_048_576;

#[cfg(not(target_os = "android"))]
pub(super) fn start(ctx: egui::Context, command_tx: DesktopSender<AppCommand>) -> McpServer {
    let (snapshot_tx, snapshot_rx) = mpsc::channel::<SnapshotRequest>();
    let listener = match TcpListener::bind(MCP_BIND) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("[mcp] 本地桥接端口 {MCP_BIND} 绑定失败：{error}");
            return McpServer {
                snapshot_rx: None,
            };
        }
    };
    let _ = thread::Builder::new()
        .name("geolens-mcp-accept".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let ctx = ctx.clone();
                let command_tx = command_tx.clone();
                let snapshot_tx = snapshot_tx.clone();
                let _ = thread::Builder::new()
                    .name("geolens-mcp-client".into())
                    .spawn(move || {
                        if let Err(error) = serve_client(stream, ctx, command_tx, snapshot_tx) {
                            eprintln!("[mcp] 客户端连接结束：{error}");
                        }
                    });
            }
        });
    McpServer {
        snapshot_rx: Some(snapshot_rx),
    }
}

#[cfg(not(target_os = "android"))]
fn serve_client(
    stream: TcpStream,
    ctx: egui::Context,
    command_tx: DesktopSender<AppCommand>,
    snapshot_tx: DesktopSender<SnapshotRequest>,
) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let reader_stream = stream.try_clone()?;
    let mut reader = BufReader::new(reader_stream);
    let mut writer = BufWriter::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            break;
        }
        if line.len() > MAX_LINE_BYTES {
            write_message(
                &mut writer,
                &error_response(Value::Null, -32700, "请求行过长"),
            )?;
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(trimmed) {
            Ok(request) => request,
            Err(error) => {
                write_message(
                    &mut writer,
                    &error_response(Value::Null, -32700, &format!("JSON 解析失败：{error}")),
                )?;
                continue;
            }
        };
        // MCP 通知没有 id，不需要回包。
        let Some(id) = request.get("id").cloned() else {
            continue;
        };
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let response = match method {
            "initialize" => ok_response(
                id,
                json!({
                    "protocolVersion": request
                        .pointer("/params/protocolVersion")
                        .cloned()
                        .unwrap_or_else(|| json!("2024-11-05")),
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "geolens",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            ),
            "ping" => ok_response(id, json!({})),
            "tools/list" => ok_response(id, json!({ "tools": tool_definitions() })),
            "tools/call" => match call_tool(&request, &ctx, &command_tx, &snapshot_tx) {
                Ok(result) => ok_response(id, result),
                Err((code, message)) => error_response(id, code, &message),
            },
            other => error_response(id, -32601, &format!("未知方法：{other}")),
        };
        write_message(&mut writer, &response)?;
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn call_tool(
    request: &Value,
    ctx: &egui::Context,
    command_tx: &DesktopSender<AppCommand>,
    snapshot_tx: &DesktopSender<SnapshotRequest>,
) -> Result<Value, (i64, String)> {
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "tools/call 缺少 name".to_string()))?;
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    match name {
        "get_app_snapshot" => {
            let (reply_tx, reply_rx) = mpsc::channel();
            snapshot_tx
                .send(SnapshotRequest { reply: reply_tx })
                .map_err(|_| (-32603, "GUI 快照通道已关闭".to_string()))?;
            ctx.request_repaint();
            let text = reply_rx
                .recv_timeout(Duration::from_secs(3))
                .map_err(|_| (-32603, "GUI 未在 3 秒内返回快照".to_string()))?;
            Ok(tool_result(text))
        }
        "dispatch_command" => {
            let value = arguments.get("command").cloned().unwrap_or(arguments);
            let command: AppCommand = serde_json::from_value(value)
                .map_err(|error| (-32602, format!("无效的 AppCommand：{error}")))?;
            command_tx
                .send(command)
                .map_err(|_| (-32603, "GUI 指令通道已关闭".to_string()))?;
            ctx.request_repaint();
            Ok(tool_result(r#"{"accepted":true}"#.to_string()))
        }
        "inject_custom_reaction" => {
            let spec = parse_reaction(&arguments)?;
            command_tx
                .send(AppCommand::InjectReaction(spec))
                .map_err(|_| (-32603, "GUI 指令通道已关闭".to_string()))?;
            ctx.request_repaint();
            Ok(tool_result(r#"{"accepted":true}"#.to_string()))
        }
        other => Err((-32602, format!("未知工具：{other}"))),
    }
}

#[cfg(not(target_os = "android"))]
fn parse_reaction(arguments: &Value) -> Result<AiReactionSpec, (i64, String)> {
    let name = arguments
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "缺少 name".to_string()))?;
    if name.trim().is_empty() {
        return Err((-32602, "name 不能为空".to_string()));
    }
    let color = arguments
        .get("color")
        .and_then(Value::as_str)
        .unwrap_or("#5AC8FA");
    if !(color.len() == 7 && color.starts_with('#')) {
        return Err((-32602, "color 需为 #RRGGBB".to_string()));
    }
    Ok(AiReactionSpec {
        name: name.to_string(),
        color: color.to_string(),
        glow: arguments
            .get("glow")
            .and_then(Value::as_f64)
            .unwrap_or(0.8) as f32,
        bubble_rate: arguments
            .get("bubble_rate")
            .and_then(Value::as_f64)
            .unwrap_or(0.4) as f32,
        precipitate: arguments
            .get("precipitate")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        temperature_delta: arguments
            .get("temperature_delta")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32,
        prompt: arguments
            .get("prompt")
            .and_then(Value::as_str)
            .unwrap_or("MCP 注入的自定义反应")
            .to_string(),
    })
}

#[cfg(not(target_os = "android"))]
fn tool_result(text: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

#[cfg(not(target_os = "android"))]
fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_app_snapshot",
            "description": "读取 GeoLens 当前全量状态：当前学科、几何点/角、化学温度/pH/浓度、物理场景/光谱/磁场参数，以及暗室与静音状态。",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "dispatch_command",
            "description": "向 GUI 派发任意 AppCommand（切学科/场景、暗室、紫外、倾倒试剂、调节棱镜/气体/磁场并发射粒子、几何辅助线等）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "command": {
                        "type": "object",
                        "description": "AppCommand 的 JSON 形式，例如 {\"set_subject\":\"chemistry\"}、{\"chemistry\":{\"pour\":{\"reagent\":\"luminol\",\"amount\":0.6}}}、{\"physics\":{\"set_scene\":\"lorentz\"}}、{\"physics\":{\"emit_particle\":{\"x\":0.5,\"y\":0.5,\"angle_deg\":0}}}。"
                    }
                },
                "required": ["command"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "inject_custom_reaction",
            "description": "向化学流体引擎注入自定义反应：液色、HDR 辉光、气泡、沉淀、温变与说明卡片。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "反应名称，显示在机理卡片标题" },
                    "color": { "type": "string", "description": "#RRGGBB 液体颜色" },
                    "glow": { "type": "number", "minimum": 0, "maximum": 4, "description": "HDR 发光强度（0–4）" },
                    "bubble_rate": { "type": "number", "minimum": 0, "maximum": 5, "description": "气泡速率（0–5）" },
                    "precipitate": { "type": "boolean", "description": "是否生成沉淀晶体" },
                    "temperature_delta": { "type": "number", "minimum": -30, "maximum": 60, "description": "温度变化（°C）" },
                    "prompt": { "type": "string", "description": "机理说明" }
                },
                "required": ["name", "color"],
                "additionalProperties": false
            }
        }),
    ]
}

#[cfg(not(target_os = "android"))]
fn ok_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

#[cfg(not(target_os = "android"))]
fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

#[cfg(not(target_os = "android"))]
fn write_message(writer: &mut BufWriter<TcpStream>, value: &Value) -> std::io::Result<()> {
    serde_json::to_writer(&mut *writer, value)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// `geolens.exe --mcp`：把 MCP stdio 逐行转发到已运行的 GUI 本地桥。
#[cfg(not(target_os = "android"))]
pub(super) fn run_stdio_proxy() {
    let mut stream = None;
    for _ in 0..30 {
        match TcpStream::connect(MCP_BIND) {
            Ok(candidate) => {
                stream = Some(candidate);
                break;
            }
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
    let Some(stream) = stream else {
        eprintln!("[mcp] 无法连接 {MCP_BIND}：请先启动 GeoLens 桌面窗口，再运行 --mcp");
        return;
    };
    let _ = stream.set_nodelay(true);
    let Ok(read_stream) = stream.try_clone() else {
        eprintln!("[mcp] 无法复制本地桥连接");
        return;
    };

    // TCP → stdout
    thread::spawn(move || {
        let mut reader = BufReader::new(read_stream);
        let stdout = std::io::stdout();
        let mut writer = BufWriter::new(stdout.lock());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            if writer.write_all(line.as_bytes()).is_err() || writer.flush().is_err() {
                break;
            }
            line.clear();
        }
    });

    // stdin → TCP
    let stdin = std::io::stdin();
    let mut writer = BufWriter::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        match stdin.lock().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if line.trim().is_empty() {
                    continue;
                }
                if writer.write_all(line.as_bytes()).is_err() {
                    break;
                }
                if !line.ends_with('\n') && writer.write_all(b"\n").is_err() {
                    break;
                }
                if writer.flush().is_err() {
                    break;
                }
            }
        }
    }
    // stdin 关闭后给 TCP→stdout 线程一点时间，把已收到的响应写完（MCP 客户端通常不会立刻断开）。
    let _ = writer.flush();
    thread::sleep(Duration::from_millis(250));
}

// ---------------------------------------------------------------- 安卓空实现

/// 安卓不监听本地端口：返回一个永远没有请求的桥。
#[cfg(target_os = "android")]
pub(super) fn start(_ctx: egui::Context, _command_tx: Sender<AppCommand>) -> McpServer {
    McpServer { snapshot_rx: None }
}

/// 安卓没有 `--mcp` stdio 入口。
#[cfg(target_os = "android")]
pub(super) fn run_stdio_proxy() {}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mcp_暴露三个核心工具() {
        let tools = tool_definitions();
        assert_eq!(tools.len(), 3);
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|tool| tool.get("name").and_then(Value::as_str))
            .collect();
        assert_eq!(
            names,
            ["get_app_snapshot", "dispatch_command", "inject_custom_reaction"]
        );
        assert!(tools.iter().all(|tool| tool.get("inputSchema").is_some()));
    }

    #[test]
    fn dispatch_可解析化学与物理命令() {
        let pour: AppCommand = serde_json::from_value(json!({
            "chemistry": { "pour": { "reagent": "luminol", "amount": 0.6 } }
        }))
        .unwrap();
        assert!(matches!(pour, AppCommand::Chemistry(_)));
        let emit: AppCommand = serde_json::from_value(json!({
            "physics": { "emit_particle": { "x": 0.5, "y": 0.5, "angle_deg": 0.0 } }
        }))
        .unwrap();
        assert!(matches!(emit, AppCommand::Physics(_)));
    }

    #[test]
    fn 自定义反应默认值合理且拒绝坏颜色() {
        let spec = parse_reaction(&json!({
            "name": "月尘",
            "color": "#8FD8FF",
            "glow": 1.4
        }))
        .unwrap();
        assert_eq!(spec.name, "月尘");
        assert!(spec.glow > 1.0);
        assert!(!spec.precipitate);
        assert!(parse_reaction(&json!({ "name": "x", "color": "blue" })).is_err());
    }
}
