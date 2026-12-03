# GeoLens

GeoLens 是一个纯 Rust 编写的跨平台理化实验应用：同一套 `egui` + `wgpu` 代码承载几何、函数、物理、化学四门学科的交互式实验台，桌面端可直接运行，安卓入口保留为独立骨架。

项目坚持本地优先：无账号、无云端依赖；实验状态、进度与 AI 配置只保存在本机。

## 核心特性

| 模块 | 实现要点 |
|---|---|
| 渲染与外壳 | `egui` / `eframe` + `wgpu`，无 WebView；米白纸感与暗室两套色板，720dp 响应式断点，静置时停止重绘 |
| 几何 | `Session` + `Board` 动态求解：拖动顶点实时更新角度标记与不变量，磁吸、辅助线、微变式与单步卡片均复用同一状态机 |
| 化学魔药台 | 33 种试剂、23 个反应；实例化粒子面片 → 半分辨率 `Rgba16Float` HDR 离屏场 → 单遍全屏合成，ACES 色调映射与暗室辉光；支持自由倾倒、倾斜、温控、紫外、搅拌、投晶种与自定义反应 |
| 物理暗室 | 三场景共用一套命令入口：棱镜色散（冠冕玻璃/燧石玻璃/金刚石）、稀有气体光谱（氢/氦/氖/氩/钠）、匀强磁场洛伦兹力（电子/质子/α 粒子，可调 B 与初速度） |
| 本地 MCP | GUI 内监听 `127.0.0.1:38917`，`geolens.exe --mcp` 提供 stdio JSON-RPC 2.0 代理；三个工具覆盖快照、任意命令与自定义反应注入 |
| 内置 AI | OpenAI 兼容接口，后台线程流式输出；`<think>` / `reasoning_content` 折叠展示；解析结构化指令并支持单条、全部或自动执行；配置区可在线拉取模型列表并缓存 |
| Android | `crates/geolens-android` 提供 NativeActivity + eframe/wgpu 入口（arm64-v8a，`sensorLandscape`，INTERNET 权限）；由 GitHub Actions 云打包 APK |

化学与物理的 GPU/动画循环都遵循同一原则：只有粒子、辉光或动效仍活跃时才请求下一帧，静置后自动降帧。

## 快速开始

要求 Rust 1.85+ 与可用的图形驱动。

```bash
# 启动 GUI
cargo run -p geolens-desktop

# 全量测试（内核 + 界面）
cargo test --workspace

# Release 构建
cargo build --release -p geolens-desktop
```

Windows 下产物位于 `target/release/geolens.exe`。进度文件默认写入 `%APPDATA%\GeoLens`，取不到时退回可执行文件旁。

开发期可用环境变量做无头截图自检：

```bash
GEOLENS_SNAPSHOT=shots/wide.bmp cargo run -p geolens-desktop
GEOLENS_SUBJECT=chemistry GEOLENS_DARK=1 GEOLENS_SIZE=1120x900 \
  GEOLENS_SNAPSHOT=shots/chem.bmp cargo run -p geolens-desktop
```

`GEOLENS_SUBJECT`、`GEOLENS_DARK`、`GEOLENS_SIZE`、`GEOLENS_CHEM_REAGENTS`、`GEOLENS_CHEM_UV` 等变量详见 `crates/geolens-desktop/src/snapshot.rs`。

### Android APK

安卓入口是独立 workspace，不在桌面 `cargo build` 中。手动触发或推送命中 `crates/geolens-android|geolens-ui|geolens-core` 的变更时，GitHub Actions（`.github/workflows/android-apk.yml`）会在 `ubuntu-latest` 上构建 arm64-v8a APK，并上传为 `geolens-apk-arm64-v8a` 产物。

## MCP 接入

GUI 启动后会在回环地址开启本地桥；外部客户端通过 stdio 代理接入，命令实时驱动正在运行的实验台。

```json
{
  "mcpServers": {
    "geolens": {
      "command": "C:\\path\\to\\geolens\\target\\release\\geolens.exe",
      "args": ["--mcp"]
    }
  }
}
```

| Tool | 作用 |
|---|---|
| `get_app_snapshot` | 读取当前学科、几何点/角、化学温度/pH/浓度、物理场景/光谱/磁场、暗室与静音状态 |
| `dispatch_command` | 执行任意 `AppCommand`：切学科/场景、开关暗室与紫外、倾倒试剂、调节棱镜/气体/磁场并发射粒子、操作几何辅助线 |
| `inject_custom_reaction` | 注入自定义反应：液色、HDR 辉光、气泡、沉淀、温变与机理卡片 |

完整配置、命令示例与本地端口说明见 [`MCP_SETUP.md`](MCP_SETUP.md)。桥接只绑定 `127.0.0.1`，不对局域网暴露。

## 内置 AI 推演

顶栏「AI 推演」打开右侧抽屉：

1. 在「配置」中填写 OpenAI 兼容的 Base URL、Model 与 API Key；
2. 点击 Model 旁的「拉取列表」在线获取模型（优先 `{base}/models`，无版本号且 404 时回退 `{base}/v1/models`），也可继续手填；
3. 输入实验问题开始流式推演；思考过程默认折叠；
4. AI 回复中的 ```json 指令块会解析为待执行动作，支持单条执行、全部执行或自动执行。

配置保存在根目录 `geolens_ai.local.json`，已被 `.gitignore` 排除；请勿提交或分享该文件。

## 工程结构

```
geolens/
├── Cargo.toml                 # workspace：core / ui / desktop；android 单独 exclude
├── MCP_SETUP.md               # MCP 客户端配置与工具示例
├── crates/
│   ├── geolens-core/          # 无 UI 依赖的计算内核：几何、状态机、课程、进度
│   ├── geolens-ui/            # 界面、画板与四学科引擎
│   │   ├── assets/chem/       # reagents.json（33 种）/ reactions.json（23 个）
│   │   └── src/
│   │       ├── app.rs         # 外壳、顶栏、响应式分栏
│   │       ├── app/           # mcp_server.rs（本地桥）/ ai_panel.rs（AI 抽屉）
│   │       ├── app_bus.rs     # AppCommand / AppSnapshot 统一契约
│   │       ├── engines/       # geometry / algebra / physics / chemistry
│   │       ├── fluid_sim.rs   # 化学粒子求解与边界
│   │       ├── gpu_lab_renderer.rs + lab_shader.wgsl
│   │       ├── theme.rs / fonts.rs / layout.rs / widgets.rs / board.rs
│   └── geolens-desktop/       # eframe 入口、进度目录、截图自检、--mcp 代理
│   └── geolens-android/       # 安卓 NativeActivity 入口（独立 workspace，桌面构建不感知）
└── docs/zhongkao.md           # 几何题型校准资料
```

`geolens-core` 不依赖 `egui`，可独立测试；`geolens-ui` 通过 `LabEngine` trait 隔离四学科，应用外壳只认识 `Box<dyn LabEngine>`。新增学科只需增加一个引擎文件并在注册表登记。

## 设计边界

- 不设章节树、排行榜与打卡；几何仍以单步、零计时、可随时求助的微关卡呈现。
- 无账号与云同步；网络仅用于用户主动配置的 AI 接口。
- 安卓 crate 独立于主 workspace，桌面构建在未安装 Android SDK/NDK 时仍然全绿；APK 由 CI 交叉编译。
- 当前测试覆盖内核与界面共 82 项；化学/物理的 GPU、命令与快照契约均有回归用例。
