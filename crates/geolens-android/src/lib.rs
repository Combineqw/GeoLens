//! # geolens-android
//!
//! GeoLens 安卓入口：`android-activity` 的 NativeActivity + `eframe`/`wgpu`。
//!
//! 该 crate 被主工程 `exclude` 在 workspace 之外，桌面构建永远不会碰它；
//! 云打包见 `.github/workflows/android-apk.yml`。
//!
//! 设计约定：
//! * 进度与 AI 配置都写入 `AndroidApp::internal_data_path()`，不依赖只读工作目录；
//! * 默认横屏（`sensorLandscape`），保持桌面端左右分栏的实验台布局；
//! * 触摸由 egui/winit 统一处理，`Breakpoint::Compact` 在窄屏下自动切换上下分栏；
//! * MCP 本地桥在安卓端编译为空实现，不会绑定任何端口。

/// 入口说明，供构建脚本或诊断使用。
pub const ENTRY: &str = "geolens-android: android-activity + eframe(wgpu) 入口";

/// 进度文件名约定；真实目录在运行期由 `AndroidApp` 注入。
pub const PROGRESS_FILE: &str = "geolens-progress.json";

#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;

#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: AndroidApp) {
    let data_dir = app
        .internal_data_path()
        .or_else(|| app.external_data_path());

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        android_app: Some(app),
        ..Default::default()
    };

    if let Err(error) = eframe::run_native(
        "GeoLens",
        options,
        Box::new(move |cc| {
            Ok(Box::new(geolens_ui::GeoLensApp::new(
                cc,
                data_dir.clone(),
            )))
        }),
    ) {
        eprintln!("GeoLens 安卓启动失败：{error}");
    }
}
