//! # geolens-android
//!
//! 安卓入口的**骨架**，第三阶段实现。
//!
//! 它被主工程 `exclude` 在 workspace 之外，`cargo build` 永远不会碰它，
//! 所以在没有装 Android SDK / NDK 的机器上，主干构建依旧是全绿的。
//!
//! 第三阶段要做的事（顺序即实现顺序）：
//!
//! 1. 用 `android-activity` 的 `NativeActivity` 起步，拿到 `ndk` 的 `ANativeWindow`；
//! 2. 把 `eframe` 的 `glow` 后端接到同一个 EGL 上下文上
//!    （`eframe::NativeOptions { renderer: Renderer::Glow, .. }`）；
//! 3. 进度目录用 `ndk_context` 拿到 `filesDir`，传给
//!    `geolens_ui::GeoLensApp::new(cc, Some(files_dir))`——
//!    `geolens-core` / `geolens-ui` 一行都不用改，这也是第一阶段把
//!    “数据目录由外部注入”的原因；
//! 4. 触控侧只需要把 `Breakpoint::Compact` 的吸附半径 28dp 再核一遍，
//!    以及确认 `egui` 的 `pixels_per_point` 与系统密度一致；
//! 5. 打包：`cargo apk build --release`（需要 `cargo-apk` 与 `cargo-ndk`）。
//!
//! 详细步骤见同目录 `README.md`。

/// 第三阶段接入点。桌面端不会链接到它。
pub const ENTRY: &str = "geolens-android: android-activity + eframe(glow) 入口（第三阶段）";

/// 安卓数据目录在运行期由 `ndk_context` 提供，这里只声明约定。
pub const PROGRESS_FILE: &str = "geolens-progress.json";
