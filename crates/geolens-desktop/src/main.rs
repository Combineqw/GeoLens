//! GeoLens 桌面启动器（Windows / macOS / Linux 通用，`eframe` 负责窗口与渲染上下文）。
//!
//! 这里只做三件事：开窗、决定进度文件放哪、把 [`GeoLensApp`] 交给 eframe。
//! 所有教学逻辑都在 `geolens-core`，所有界面都在 `geolens-ui`，
//! 所以安卓入口将来只需要换掉这个文件的启动代码。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use eframe::egui;

mod snapshot;

/// 进度文件目录：优先 `%APPDATA%\GeoLens`，取不到就放在可执行文件旁边。
fn data_dir() -> Option<PathBuf> {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(appdata).join("GeoLens"));
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("geolens-data")))
}

/// `GEOLENS_SIZE=420x900`：开发期用来验证窄屏（手机竖屏）布局。
fn window_size() -> [f32; 2] {
    if let Ok(raw) = std::env::var("GEOLENS_SIZE") {
        let mut it = raw.split(['x', 'X', '*']);
        if let (Some(w), Some(h)) = (it.next(), it.next()) {
            if let (Ok(w), Ok(h)) = (w.trim().parse::<f32>(), h.trim().parse::<f32>()) {
                return [w, h];
            }
        }
    }
    [1120.0, 760.0]
}

fn main() -> eframe::Result<()> {
    // MCP stdio 模式：不创建窗口，只把 JSON-RPC 行转发到已运行的 GUI 本地桥。
    if std::env::args().any(|argument| argument == "--mcp") {
        geolens_ui::GeoLensApp::run_mcp_stdio();
        return Ok(());
    }

    let size = window_size();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size([400.0, 520.0])
            .with_title("GeoLens · 几何透镜"),
        ..Default::default()
    };

    let dir = data_dir();
    eframe::run_native(
        "GeoLens",
        options,
        Box::new(move |cc| {
            let app = geolens_ui::GeoLensApp::new(cc, dir.clone());
            // 开发期截图自检（见 snapshot.rs），正常启动不会走到这里
            let app: Box<dyn eframe::App> = match std::env::var_os("GEOLENS_SNAPSHOT") {
                Some(path) => Box::new(snapshot::Snapshot::new(app, PathBuf::from(path))),
                None => Box::new(app),
            };
            Ok(app)
        }),
    )
}
