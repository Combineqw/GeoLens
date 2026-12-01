//! 开发期自检工具：让应用给自己拍一张截图，落到 BMP。
//!
//! 只在 debug 构建里启用，用来在没有图形审核工具的环境下检查
//! 布局、字体、配色是否真的对（尤其是“中文有没有变成方块”）。
//!
//! 用法：
//! ```text
//! GEOLENS_SNAPSHOT=out.bmp GEOLENS_SIZE=420x900 cargo run -p geolens-desktop
//! ```

use std::path::{Path, PathBuf};

use eframe::egui;
use eframe::egui::ColorImage;

use geolens_ui::GeoLensApp;

pub struct Snapshot {
    inner: GeoLensApp,
    path: PathBuf,
    frame: u32,
    requested: bool,
    capture_frame: u32,
}

impl Snapshot {
    pub fn new(mut inner: GeoLensApp, path: PathBuf) -> Self {
        // GEOLENS_STEP=3 可以把镜头停在第三步；GEOLENS_FINISH=1 停在结束页
        if std::env::var("GEOLENS_DARK").is_ok() {
            inner.set_dark(true);
        }
        if let Ok(key) = std::env::var("GEOLENS_SUBJECT") {
            if let Some(subject) = geolens_core::Subject::from_key(key.trim()) {
                inner.set_subject(subject);
            }
        }
        if let Ok(id) = std::env::var("GEOLENS_LEVEL") {
            inner.preview_level(id.trim());
        }
        if let Ok(list) = std::env::var("GEOLENS_CHEM_REAGENTS") {
            for reagent in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                inner.enqueue(geolens_ui::AppCommand::Chemistry(
                    geolens_ui::ChemistryCommand::Pour {
                        reagent: reagent.to_string(),
                        amount: 0.6,
                    },
                ));
            }
        }
        if std::env::var("GEOLENS_CHEM_UV").is_ok() {
            inner.enqueue(geolens_ui::AppCommand::Chemistry(
                geolens_ui::ChemistryCommand::SetUv {
                    x: 0.62,
                    y: 0.30,
                    on: true,
                },
            ));
        }
        if std::env::var("GEOLENS_CHEM_STIR").is_ok() {
            inner.enqueue(geolens_ui::AppCommand::Chemistry(
                geolens_ui::ChemistryCommand::SetStirring(true),
            ));
        }
        if let Ok(temp) = std::env::var("GEOLENS_CHEM_TEMP") {
            if let Ok(target) = temp.trim().parse::<f32>() {
                inner.enqueue(geolens_ui::AppCommand::Chemistry(
                    geolens_ui::ChemistryCommand::SetTemperature(target),
                ));
            }
        }
        if let Ok(raw) = std::env::var("GEOLENS_DRAG") {
            let mut it = raw.split(',');
            if let (Some(x), Some(y)) = (it.next(), it.next()) {
                if let (Ok(x), Ok(y)) = (x.trim().parse::<f32>(), y.trim().parse::<f32>()) {
                    inner.preview_drag((x, y));
                }
            }
        }
        if std::env::var("GEOLENS_VARIANT").is_ok() {
            inner.jump_to_finish();
            inner.preview_variant();
        } else if std::env::var("GEOLENS_FINISH").is_ok() {
            inner.jump_to_finish();
        } else if let Ok(step) = std::env::var("GEOLENS_STEP") {
            if let Ok(n) = step.trim().parse::<usize>() {
                inner.jump_to_step(n);
            }
        }
        let capture_frame = std::env::var("GEOLENS_SNAPSHOT_FRAMES")
            .ok()
            .and_then(|raw| raw.trim().parse::<u32>().ok())
            .unwrap_or(12)
            .max(1);
        Self {
            inner,
            path,
            frame: 0,
            requested: false,
            capture_frame,
        }
    }
}

impl eframe::App for Snapshot {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        eframe::App::ui(&mut self.inner, ui, frame);
        self.frame += 1;

        // 等字体上屏、阻尼动画收敛之后再截，否则抓到的是半透明中间帧
        if self.frame == self.capture_frame && !self.requested {
            self.requested = true;
            let path = self.path.clone();
            ui.ctx().request_screenshot(move |image| {
                if let Err(e) = write_bmp(&path, &image) {
                    eprintln!("截图写入失败：{e}");
                } else {
                    println!("已保存截图：{}", path.display());
                }
            });
        }
        if self.frame > self.capture_frame + 4 {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// 24 位无压缩 BMP（不引入图像编码依赖，自己拼头就行）。
fn write_bmp(path: &Path, image: &ColorImage) -> std::io::Result<()> {
    let [w, h] = image.size;
    if w == 0 || h == 0 {
        return Ok(());
    }
    let row = (w * 3 + 3) & !3;
    let data_size = row * h;
    let file_size = 54 + data_size;

    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(data_size as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    for y in (0..h).rev() {
        for x in 0..w {
            let c = image.pixels[y * w + x];
            out.push(c.b());
            out.push(c.g());
            out.push(c.r());
        }
        for _ in 0..(row - w * 3) {
            out.push(0);
        }
    }

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, out)
}
