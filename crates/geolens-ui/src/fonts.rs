//! 中文字体：内置 vivo Sans（SIL OFL 1.1），偏粗一档，缺资源时退回系统字体。
//!
//! 选型理由：
//! * **字形偏粗、字面开阔**，小字号下也压得住，护眼而且不用靠加粗去“喊”；
//! * 覆盖 29000+ 字，`∠ ∥ ° △` 这些几何符号自带，不需要跨字体回退；
//! * Windows 与安卓的中文字体路径完全不同，靠 family 回退很容易翻车，
//!   所以直接内置，把“本机有没有装中文字体”这个变量从产品里删掉。
//!
//! 两个字重：
//! * `vivoSans-Medium.ttf` —— 默认正文（比常规略粗一点）；
//! * `vivoSans-DemiBold.ttf` —— 标题 / 强调 / 图上的点名（更粗，但不至于糊）。
//!
//! 字体文件由 `build.rs` 探测后决定是否内嵌：缺少资源时仍可编译运行，
//! 自动退回系统字体（`system_candidate`）。

#[cfg(any(target_os = "android", not(has_embed_cjk)))]
use std::path::PathBuf;
use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

const FAMILY_TEXT: &str = "geolens-cjk";
const FAMILY_STRONG: &str = "geolens-cjk-strong";

#[cfg(has_embed_cjk)]
const TEXT_BYTES: &[u8] = include_bytes!("../assets/vivoSans-Medium.ttf");
#[cfg(all(has_embed_cjk, has_embed_cjk_strong))]
const STRONG_BYTES: &[u8] = include_bytes!("../assets/vivoSans-DemiBold.ttf");
#[cfg(all(has_embed_cjk, not(has_embed_cjk_strong)))]
const STRONG_BYTES: &[u8] = TEXT_BYTES;

/// 字体装载结果的说明（界面上会显示，出问题时便于自查）。
#[derive(Clone, Debug)]
pub struct FontReport {
    pub source: String,
    /// 是否用了内置字体（true 表示不会出现乱码风险）。
    pub embedded: bool,
}

/// 安装字体，返回装载来源。
pub fn install(ctx: &egui::Context) -> FontReport {
    let mut defs = FontDefinitions::default();
    let mut report = FontReport {
        source: String::new(),
        embedded: false,
    };

    let add = |defs: &mut FontDefinitions, key: &str, bytes: Vec<u8>, index: u32| {
        let mut data = FontData::from_owned(bytes);
        data.index = index;
        defs.font_data.insert(key.to_owned(), Arc::new(data));
    };

    let mut loaded = false;

    // 安卓真机的系统 CJK 字体覆盖通常比内置字体更广，优先使用；
    // 路径不存在（模拟器 / 定制 ROM）时回落到内置 vivo Sans。
    #[cfg(target_os = "android")]
    {
        if let Some((path, index)) = system_candidate() {
            if let Ok(bytes) = std::fs::read(&path) {
                add(&mut defs, FAMILY_TEXT, bytes, index);
                report.source = format!("系统字体 {}", path.display());
                report.embedded = true;
                loaded = true;
            }
        }
    }

    #[cfg(has_embed_cjk)]
    if !loaded {
        add(&mut defs, FAMILY_TEXT, TEXT_BYTES.to_vec(), 0);
        add(&mut defs, FAMILY_STRONG, STRONG_BYTES.to_vec(), 0);
        report.source = "vivo Sans（SIL OFL）".into();
        report.embedded = true;
        loaded = true;
    }

    #[cfg(not(has_embed_cjk))]
    if !loaded {
        if let Some((path, index)) = system_candidate() {
            if let Ok(bytes) = std::fs::read(&path) {
                add(&mut defs, FAMILY_TEXT, bytes, index);
                report.source = format!("系统字体 {}", path.display());
                report.embedded = true;
                loaded = true;
            }
        }
    }

    if !loaded {
        report.source = "未找到中文字体：中文可能显示为方块".into();
    }
    // 中文字体放在**最前面**：egui 按顺序逐字回退，
    // 生僻符号会自动回落到默认字体，两边都不缺字。
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        if defs.font_data.contains_key(FAMILY_TEXT) {
            defs.families
                .entry(family)
                .or_default()
                .insert(0, FAMILY_TEXT.to_owned());
        }
    }

    // 更粗的一档单独注册成 family：`egui::FontFamily::Name("geolens-cjk-strong")`
    if defs.font_data.contains_key(FAMILY_STRONG) {
        defs.families
            .entry(strong_family())
            .or_default()
            .insert(0, FAMILY_STRONG.to_owned());
    } else if defs.font_data.contains_key(FAMILY_TEXT) {
        // 安卓系统字体只有一个字重：把强调 family 指向同一份数据，避免标题变成方块。
        defs.families
            .entry(strong_family())
            .or_default()
            .insert(0, FAMILY_TEXT.to_owned());
    }

    ctx.set_fonts(defs);
    report
}

/// 标题 / 强调用的更粗字重。
pub fn strong_family() -> FontFamily {
    FontFamily::Name(FAMILY_STRONG.into())
}

pub fn strong_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, strong_family())
}

/// 系统字体候选（内置字体缺失或安卓优先扫描时的兜底）。
#[cfg(any(target_os = "android", not(has_embed_cjk)))]
fn system_candidate() -> Option<(PathBuf, u32)> {
    // 安卓：优先 SC 专用字面，再退 CJK TTC / Droid 兜底；桌面：微软雅黑 -> 等线 -> 黑体。
    let candidates: &[(&str, u32)] = &[
        ("/system/fonts/NotoSansSC-Regular.otf", 0),
        ("/system/fonts/NotoSansCJKsc-Regular.otf", 0),
        ("/system/fonts/NotoSansCJK-Regular.ttc", 0),
        ("/system/fonts/DroidSansFallbackFull.ttf", 0),
        ("/system/fonts/DroidSansFallback.ttf", 0),
        ("C:/Windows/Fonts/msyh.ttc", 0),
        ("C:/Windows/Fonts/msyhbd.ttc", 0),
        ("C:/Windows/Fonts/Deng.ttf", 0),
        ("C:/Windows/Fonts/simhei.ttf", 0),
    ];
    candidates
        .iter()
        .map(|(p, i)| (PathBuf::from(p), *i))
        .find(|(p, _)| p.exists())
}
