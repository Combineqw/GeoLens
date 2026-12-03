# GeoLens 本地 MCP 接入

GeoLens 桌面窗口启动时会在 `127.0.0.1:38917` 开启仅本机可达的 JSON-RPC 桥；外部 MCP 客户端通过 `geolens.exe --mcp` 以 stdio 方式接入，命令会实时驱动正在运行的实验台。

## 1. 启动顺序

1. 正常打开 GeoLens 桌面窗口（保持运行）。
2. 让 MCP 客户端拉起 `geolens.exe --mcp`（stdio 代理）。

> `--mcp` 进程本身不开窗；若 GUI 未运行，会在 3 秒内退出并在 stderr 提示。

## 2. MCP 客户端配置（stdio）

把路径替换为你的实际安装位置：

```json
{
  "mcpServers": {
    "geolens": {
      "command": "C:\\Users\\Administrator\\WorkBuddy\\2026-11-30-22-00-51\\geolens\\target\\release\\geolens.exe",
      "args": ["--mcp"]
    }
  }
}
```

JSON-RPC 传输为逐行协议（MCP stdio，每行一个 JSON 消息）。本地桥只绑定回环地址，不对局域网暴露。

## 3. 工具清单

| Tool | 说明 | 关键参数 |
|---|---|---|
| `get_app_snapshot` | 读取当前学科、几何点/角、化学温度/pH/浓度、物理场景/光谱/磁场、暗室与静音状态 | 无 |
| `dispatch_command` | 执行任意 `AppCommand` | `command`: AppCommand JSON |
| `inject_custom_reaction` | 注入自定义化学发光/沉淀/温变反应 | `name`, `color`, `glow`, `bubble_rate`, `precipitate`, `temperature_delta`, `prompt` |

## 4. 常用命令示例

```json
{"command":{"set_subject":"chemistry"}}
{"command":{"set_darkroom":true}}
{"command":{"chemistry":{"pour":{"reagent":"luminol","amount":0.6}}}}
{"command":{"chemistry":{"set_uv":{"x":0.62,"y":0.3,"on":true}}}}
{"command":{"physics":{"set_scene":"lorentz"}}}
{"command":{"physics":{"set_magnetic_field":0.008}}}
{"command":{"physics":{"emit_particle":{"x":0.5,"y":0.5,"angle_deg":0}}}}
```

自定义反应：

```json
{
  "name": "月尘冷光",
  "color": "#8FD8FF",
  "glow": 1.6,
  "bubble_rate": 0.5,
  "precipitate": false,
  "temperature_delta": -2.0,
  "prompt": "AI 注入的抽象冷光反应，观察蓝色羽流。"
}
```

## 5. 内置 AI 面板

右下抽屉由顶栏「AI 推演」打开。填写 OpenAI 兼容的 Base URL / Model / API Key 后即可后台流式推演；配置保存在根目录 `geolens_ai.local.json`，该文件已被 `.gitignore` 排除，请勿提交或分享。
