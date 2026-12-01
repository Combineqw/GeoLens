# GeoLens · 几何透镜

纯 Rust（`egui` / `eframe`）写的初中几何学习软件，Windows 与 Android 双端共用一套代码。
核心不是“知识库”，而是**节奏**：每关 2~3 分钟、一步一件事、零惩罚、随时可求助。

> **进度：第一、二阶段完成。**
> 第一阶段 = 架构 + 低刺激设计系统 + 内核状态机 + 可运行窗口；
> 第二阶段 = 「平行线」单元三关闭环：**猪蹄（单拐点）→ 锯齿（双拐点）→ 铅笔头（同向双拐点）**，
> 每关都走完 拖动 → 演示 → 拼图 → 判断 → 微变式。
> 第三阶段做安卓入口与其余单元。

---

## 一、目录结构

```
geolens/
├── Cargo.toml                  # workspace（安卓入口在第三阶段，先 exclude）
├── crates/
│   ├── geolens-core/           # 纯计算内核：不依赖 egui，可单独跑测试
│   │   └── src/
│   │       ├── geom.rs         # 点 / 向量 / 线段 / 角度 / 包围盒
│   │       ├── figure.rs       # 图元 + 语义角色（已知/关注/辅助/骨架）+ 微变式变换
│   │       ├── model.rs        # 微关卡数据模型 + 内容自检 validate()
│   │       ├── state.rs        # 微关卡状态机（零计时、零惩罚、随时求助）
│   │       ├── progress.rs     # 本地进度（单 JSON、原子写入、无连续打卡）
│   │       └── curriculum.rs   # 课程骨架 + 猪蹄模型关卡 + 回归用样例关
│   ├── geolens-ui/             # 界面与画板：纯 Rust + Painter，无 WebView
│   │   ├── build.rs            # 探测字体资源，决定是否内嵌
│   │   ├── assets/             # vivoSans-Medium.ttf / vivoSans-DemiBold.ttf
│   │   └── src/
│   │       ├── theme.rs        # 两套色板 + 圆角/边距/字号规范
│   │       ├── fonts.rs        # 中文字体装载（内置，缺资源退回系统字体）
│   │       ├── layout.rs       # 720dp 断点：65/35 或 55/45
│   │       ├── widgets.rs      # 圆点进度、柔和按钮、拼图块、提示条
│   │       ├── board.rs        # 2D 画板：拖动、磁吸、水波纹、X 光、阻尼动效
│   │       └── app.rs          # 应用外壳（顶栏 + 单步卡片）
│   ├── geolens-desktop/        # Windows 入口（eframe）+ 开发期截图自检
│   └── geolens-android/        # 安卓入口（第三阶段，不参与构建）
```

## 二、跑起来

```bash
cargo run -p geolens-desktop          # 启动
cargo test --workspace                # 25 项测试（内核 21 + 界面 4）
cargo build --release -p geolens-desktop
```

进度文件：`%APPDATA%\GeoLens\geolens-progress.json`（取不到就放可执行文件旁）。

开发期自检（不需要图形工具就能验界面）：

```bash
GEOLENS_SNAPSHOT=shots/wide.bmp cargo run -p geolens-desktop
GEOLENS_SIZE=430x900 GEOLENS_SNAPSHOT=shots/phone.bmp cargo run -p geolens-desktop
GEOLENS_STEP=3 GEOLENS_SNAPSHOT=shots/step3.bmp cargo run -p geolens-desktop
GEOLENS_VARIANT=1 GEOLENS_SNAPSHOT=shots/variant.bmp cargo run -p geolens-desktop
GEOLENS_DARK=1 GEOLENS_SNAPSHOT=shots/dark.bmp cargo run -p geolens-desktop
GEOLENS_LEVEL=parallel-zigzag GEOLENS_SNAPSHOT=shots/z.bmp cargo run -p geolens-desktop
GEOLENS_DRAG=-5.0,3.0 GEOLENS_SNAPSHOT=shots/drag.bmp cargo run -p geolens-desktop
```

## 三、主线关卡：「平行线」单元

三关，同一套方法（**过拐点作平行线**）。变化只有两处：拐点有几个、朝哪边凸。

| 关卡 id | 名称 | 结论 | 4 步结构 |
|---|---|---|---|
| `parallel-pigfoot` | 平行线拐点（猪蹄模型） | `∠BED = ∠1 + ∠2` | 拖 E → 演示 → 拼图 → X 光 + 迁移 |
| `parallel-zigzag` | 锯齿模型（两个拐点） | `∠1 + ∠2 = ∠3 + ∠4` | 拖 P/Q → 双辅助线 → 拼图 → X 光 + 迁移 |
| `parallel-pencil` | 铅笔头（同向两拐点） | `∠1+∠2+∠3+∠4 = 540°` | 沿导轨拖 → 双辅助线 → 拼图 → 判断 |

猪蹄与锯齿把**干扰线留到最后一步**才放出来——前 3 步图是干净的，
第 4 步图一乱，右上角的「X 光」才真正有用武之地。

三关走完都有**微变式**：整张图旋转一个角度，并附一句「只变了摆放角度，做法一点没变」。
每关结束页只出现一个「下一关：XXX」按钮——不是目录，是一步。

### 为什么每条结论都有测试守着

画板最怕“拖两下就变假图”。所以两关各有一条测试，把顶点拖遍 6 个位置（含故意越界），
每一处都要求结论式恒成立：

* 猪蹄：`∠B = ∠1`、`∠D = ∠2`、`∠1 + ∠2 = ∠BED`；
* 锯齿：`∠1 + ∠2 = ∠3 + ∠4`，且 `P` 始终在 `Q` 下方（折线的“交替拐弯”前提）；
* 铅笔头：`∠1+∠2+∠3+∠4 = 540°`，且两个拐点拖不出各自的斜向导轨。

### 拖动范围是数学的一部分

* 猪蹄：E 被夹在两条平行线**之间**——跑出去，结论就换成三百六十度那一套；
* 锯齿：P 只能在下半带、Q 只能在上半带——P 跑到 Q 上方，折线不再是锯齿，结论同样不成立；
* 铅笔头：两个拐点沿**斜向导轨**滑动（画板会把导轨描成极淡虚线）——拐点一拐反向，
  铅笔头就变成锯齿，540° 立刻不成立。这条导轨是我用 225 组位置扫过才定下来的。

宁可拖不到，也不给错的画面。

## 四、题型校准：中考真题池

课程不是凭感觉排的。平行线拐点这一族（猪蹄 / 铅笔头 / 锯齿 / 鹰嘴）的真题与教材结论，
整理在 [`docs/zhongkao.md`](docs/zhongkao.md)：含来源链接、题干摘要、答案，
以及「哪几道值得做成关卡、优先级如何」。

## 五、设计规范落地

| 规范 | 落地位置 |
|---|---|
| 画布 `#F8FAFC` + 点阵 `#E5E9F0` | `theme.rs` / `board.rs::paint_dot_grid` |
| 卡片 `#FFFFFF`、16px 圆角、1px `#E2E8F0` | `Theme::card` / `Theme::apply` |
| 语义色：湖蓝 `#2B6CB0` / 珊瑚 `#D65A4F` / 琥珀 `#D97706` / 翡翠 18% | `Palette::role` |
| 护眼深灰蓝一键切换 | `Theme::toggle` + `Palette::NIGHT` |
| 内置中文开源字体 | `fonts.rs`（vivo Sans，OFL 1.1，Medium + DemiBold） |
| 720dp 断点 | `layout.rs::Breakpoint::of` |
| 触控吸附 18dp / 28dp | `Breakpoint::snap_radius` |
| 动效一律阻尼插值 | `board.rs::damp`（无跳变、无闪烁） |

## 六、低焦虑机制 ↔ 代码对照

| 机制 | 实现 |
|---|---|
| Step 0 只玩不考 | `StepKind::Explore` + 画板左上角「只玩不考」徽标 |
| 一步 1~2 句、≤35 字 | `MicroLevel::validate` 硬校验，超长直接报错 |
| 每次只展示一件事 | `app.rs`：一屏一步；课程树不进学习界面 |
| 严禁倒计时/生命值 | `state.rs` 里不存在任何计时字段（注释里写明） |
| 选错只给琥珀提示 | `Feedback::Gentle` + `widgets::gentle_note`（文案池轮换） |
| 无负担求助 | `Session::hint` 无限次递增提示；`toggle_demo` 不扣分 |
| 图文联动高亮 | `Step::conditions` → 点标签 → `Session::pin_condition` → 画板脉冲 |
| 拼图式证明 | `StepKind::Puzzle`（2~3 张卡片，错一个只退回一张） |
| 磁吸 + 水波纹 | `Session::drag_to`（投影 → 夹取 → 磁吸 → `pull` 驱动波纹） |
| 拖动不散架 | `DragBinding::clamp` / `::on_track`：拐点被夹在带子或导轨里（也是结论成立的前提） |
| 看得见能往哪拖 | 探索步自动把导轨描成极淡虚线 + 两端小刻度（`board.rs`） |
| 演示不长回去 | `Session::has_revealed`：辅助线一旦长出就保持可见 |
| 一次只亮一组弧 | `Step::hidden`：按步淡出（大角 / 干扰线） |
| X 光极简 | `Session::xray` → 非骨架图元降到 15% |
| 单变量微变式 | `Variant` + `Xform::Rotate`，并强制附一句「只变了什么」 |

## 七、刻意的边界

* 没有章节树、没有排行榜、没有每日打卡——这些是焦虑源，不是功能；
* 没有联网、没有账号：进度只在本机，一个 JSON 文件；
* 安卓入口只有骨架（第三阶段实现，且不参与 `cargo build`，保证主干永远全绿）；
* 关卡目前 3 个：主线猪蹄关 + 锯齿关 + 1 个「内错角」样例关（后者只做回归测试，不上线）；

## 八、下一步（第三阶段）

1. `android-activity` + `eframe(glow)` 入口，触控手感核对（吸附半径、无 hover 依赖）；
2. 字体子集化：3500 常用字 + 几何符号，把 APK 里 15MB 的字体压到 1.5MB 左右；
3. 「平行线」单元再补一关**多拐点**（3 个以上，把“朝左角和 = 朝右角和”讲成一般规律）；
4. 沿基础筑基线扩关：三角形外角 → 全等（SSS/SAS/ASA）→ 等腰与轴对称 → 勾股直觉
   → 平行四边形 → 相似 → 圆，以及进阶区（倍长中线、将军饮马、一线三垂直……）。
